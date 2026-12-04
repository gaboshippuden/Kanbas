//! The boards' data in the app: changes made from outside (the MCP server, `kanbas-mcp`) and
//! JSON import and export.
//!
//! A watcher thread polls the database's `data_version` and wakes the UI when the file changed.
//! The app then checks its own connection's `data_version`, which only moves for other
//! processes' writes, and reloads: boards with unsaved edits here keep them, everything else comes
//! from the database. Each such reload is one undo step, so Ctrl+Z takes back what the assistant did.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use eframe::egui::{self, Frame, Key, Margin, Sense, Stroke};

use crate::app::{KanbasApp, Page};
use crate::model::Board;
use crate::theme::{self, Weight, sans};
use crate::transfer;
use crate::widgets::{self, TextButton};

const WATCH_EVERY: Duration = Duration::from_millis(700);
const NOTICE_FOR: Duration = Duration::from_secs(5);

/// Poll the database at `path` on a thread of its own; the flag goes up when it changed.
pub fn watch_database(path: &Path, ctx: &egui::Context) -> Arc<AtomicBool> {
    let flag = Arc::new(AtomicBool::new(false));
    let (path, ctx, out) = (path.to_path_buf(), ctx.clone(), flag.clone());
    std::thread::Builder::new()
        .name("kanbas-db-watch".into())
        .spawn(move || {
            let Ok(conn) = rusqlite::Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY) else { return };
            let version = || conn.pragma_query_value(None, "data_version", |r| r.get::<_, i64>(0)).ok();
            let mut last = version();
            loop {
                std::thread::sleep(WATCH_EVERY);
                let now = version();
                if now != last {
                    last = now;
                    out.store(true, Ordering::Relaxed);
                    ctx.request_repaint();
                }
            }
        })
        .ok();
    flag
}

/// The export dialog's choices.
pub(crate) struct ExportDialog {
    only_current: bool,
    canvases: bool,
}

impl KanbasApp {
    pub(crate) fn notify(&mut self, msg: impl Into<String>) {
        self.notice = Some((msg.into(), Instant::now()));
    }

    /// Each frame: if the database file changed, see whether another process changed the boards.
    pub(crate) fn watch_tick(&mut self, _ctx: &egui::Context) {
        if self.db_touched.swap(false, Ordering::Relaxed) {
            self.check_external();
        }
    }

    /// Reload when another process wrote to the database since the boards were last loaded.
    pub(crate) fn check_external(&mut self) {
        match self.db.data_version() {
            Ok(v) if v != self.data_version => {
                self.data_version = v;
                self.reload_external();
            }
            Ok(_) => {}
            Err(e) => self.error = Some(format!("Couldn't check for outside changes: {e:#}")),
        }
    }

    fn reload_external(&mut self) {
        let fresh = match self.db.load_boards() {
            Ok(b) => b,
            Err(e) => {
                self.error = Some(format!("Couldn't load the changed boards: {e:#}"));
                return;
            }
        };
        let merged = merge_external(&self.boards, fresh, self.last_change.is_some(), self.full_sync, &self.dirty);
        if merged == self.boards {
            return;
        }
        let open_doc_before = self.open_doc();
        let active_id = self.board().id.clone();
        // One undo step: Ctrl+Z restores the boards as they were before (and saves that).
        self.checkpoint();
        self.boards = merged;
        self.active = self.boards.iter().position(|b| b.id == active_id).unwrap_or(0);
        // An open canvas whose document was replaced (a JSON import with canvases): show the new one.
        if let Some(card_id) = self.fig.card_id.clone()
            && self.open_doc() != open_doc_before
            && !self.fig.has_unsaved()
        {
            let doc = self.open_doc();
            if let Err(e) = self.fig.open(&card_id, doc.as_deref().map(Vec::as_slice)) {
                self.error = Some(format!("{e:#}"));
            }
        }
    }

    /// The open canvas's document as stored on its card.
    fn open_doc(&self) -> Option<Arc<Vec<u8>>> {
        let id = self.fig.card_id.as_deref()?;
        self.boards.iter().flat_map(|b| &b.cards).find(|c| c.id == id)?.canvas_doc.clone()
    }

    // ── Export ───────────────────────────────────────────────────────────

    pub(crate) fn open_export(&mut self) {
        self.export = Some(ExportDialog { only_current: false, canvases: true });
    }

    pub(crate) fn export_dialog(&mut self, ctx: &egui::Context) {
        let Some(dialog) = &mut self.export else { return };
        let pal = self.pal;
        let board_name = self.boards[self.active].name.clone();
        let mut decision = None;
        let modal = egui::Modal::new(egui::Id::unique("export-json")).frame(widgets::dialog_frame(&pal)).backdrop_color(pal.scrim).show(ctx, |ui| {
            ui.set_width(340.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.label(widgets::txt("Export to JSON", sans(14.0, Weight::Semibold), pal.fg));
            ui.add_space(6.0);
            ui.add(
                egui::Label::new(widgets::txt(
                    "Boards, columns and cards (tags, dates, checklists) in one file you can import again here or on another computer.",
                    sans(12.5, Weight::Regular),
                    pal.fg_muted,
                ))
                .wrap(),
            );
            ui.add_space(14.0);
            check_row(ui, &pal, &mut dialog.only_current, &format!("Only “{board_name}”"));
            ui.add_space(4.0);
            check_row(ui, &pal, &mut dialog.canvases, "Include canvases (larger file)");
            ui.add_space(18.0);
            if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter)) {
                decision = Some(true);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if TextButton::primary(&pal, None, "Export…").pad(12.0, 6.0).show(ui).clicked() {
                    decision = Some(true);
                }
                if TextButton::secondary(&pal, None, "Cancel").pad(12.0, 6.0).show(ui).clicked() {
                    decision = Some(false);
                }
            });
        });
        if modal.should_close() {
            decision = Some(false);
        }
        let Some(go) = decision else { return };
        let Some(dialog) = self.export.take() else { return };
        if go {
            self.export_to_file(dialog.only_current, dialog.canvases);
        }
    }

    fn export_to_file(&mut self, only_current: bool, canvases: bool) {
        let boards: Vec<&Board> = if only_current { vec![self.board()] } else { self.boards.iter().collect() };
        let stem = if only_current { file_stem(&self.board().name) } else { "kanbas".to_owned() };
        let name = format!("{stem}-{}.json", crate::model::today());
        let Some(path) = rfd::FileDialog::new().set_title("Export to JSON").add_filter("JSON", &["json"]).set_file_name(&name).save_file() else {
            return;
        };
        let n = boards.len();
        let doc = transfer::export(boards, canvases);
        let res = serde_json::to_string_pretty(&doc).map_err(anyhow::Error::from).and_then(|text| Ok(std::fs::write(&path, text)?));
        match res {
            Ok(()) => self.notify(format!("Exported {n} board{} to {}", if n == 1 { "" } else { "s" }, path.display())),
            Err(e) => self.error = Some(format!("Couldn't export: {e:#}")),
        }
    }

    // ── Import ───────────────────────────────────────────────────────────

    pub(crate) fn import_from_file(&mut self) {
        let Some(path) = rfd::FileDialog::new().set_title("Import JSON").add_filter("JSON", &["json"]).pick_file() else { return };
        let doc = match std::fs::read_to_string(&path).map_err(anyhow::Error::from).and_then(|t| transfer::parse(&t)) {
            Ok(doc) => doc,
            Err(e) => {
                self.error = Some(format!("Couldn't read {}: {e:#}", path.display()));
                return;
            }
        };
        // The open canvas may be replaced: write it first.
        self.close_canvas();
        let mut boards = self.boards.clone();
        let summary = match transfer::import(&mut boards, &doc) {
            Ok(s) => s,
            Err(e) => {
                self.error = Some(format!("Couldn't import: {e:#}"));
                return;
            }
        };
        // Canvases that came with the file go straight to the database (like any canvas save).
        let old_docs: HashMap<&str, &Arc<Vec<u8>>> =
            self.boards.iter().flat_map(|b| &b.cards).filter_map(|c| c.canvas_doc.as_ref().map(|d| (c.id.as_str(), d))).collect();
        for card in boards.iter().flat_map(|b| &b.cards) {
            if let Some(doc) = &card.canvas_doc
                && old_docs.get(card.id.as_str()).is_none_or(|old| !Arc::ptr_eq(old, doc))
                && let Err(e) = self.db.save_card_doc(&card.id, doc)
            {
                self.error = Some(format!("Couldn't save an imported canvas: {e:#}"));
            }
        }
        let first_new = boards.iter().position(|b| !self.boards.iter().any(|o| o.id == b.id));
        self.edit_boards(move |all, active| {
            *all = boards;
            if let Some(i) = first_new {
                *active = i;
            }
        });
        self.page = Page::Board;
        self.expanded.clear();
        self.card_windows.clear();
        self.notify(format!("Imported: {summary}"));
    }

    pub(crate) fn notice_toast(&mut self, ctx: &egui::Context) {
        let Some((msg, at)) = self.notice.clone() else { return };
        if at.elapsed() >= NOTICE_FOR {
            self.notice = None;
            return;
        }
        ctx.request_repaint_after(NOTICE_FOR - at.elapsed());
        let pal = self.pal;
        let lift = if self.error.is_some() { -60.0 } else { -16.0 };
        egui::Area::new(egui::Id::unique("notice-toast")).anchor(egui::Align2::CENTER_BOTTOM, [0.0, lift]).order(egui::Order::Foreground).show(
            ctx,
            |ui| {
                Frame::new()
                    .fill(pal.raised)
                    .stroke(Stroke::new(1.0, pal.line_strong))
                    .corner_radius(theme::R_MD)
                    .shadow(pal.popover_shadow())
                    .inner_margin(Margin::symmetric(14, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(widgets::txt(&msg, sans(13.0, Weight::Medium), pal.fg));
                            ui.add_space(6.0);
                            let (rect, r) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), Sense::click());
                            widgets::paint_icon(ui, rect.center(), widgets::icon::X, 14.0, pal.fg_muted);
                            if r.on_hover_text("Dismiss").clicked() {
                                self.notice = None;
                            }
                        });
                    });
            },
        );
    }
}

/// A tick box with its label; clicking either toggles `on`.
fn check_row(ui: &mut egui::Ui, pal: &theme::Palette, on: &mut bool, label: &str) {
    let galley = ui.painter().layout_no_wrap(label.to_owned(), sans(13.0, Weight::Regular), pal.fg);
    let size = egui::vec2(16.0 + 10.0 + galley.size().x, 24.0_f32.max(galley.size().y));
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let tick = egui::Rect::from_min_size(egui::pos2(rect.left(), rect.center().y - 8.0), egui::vec2(16.0, 16.0));
    widgets::filter_box(ui, pal, tick, *on);
    let y = rect.center().y - galley.size().y / 2.0;
    ui.painter().galley(egui::pos2(tick.right() + 10.0, y), galley, pal.fg);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if resp.clicked() {
        *on = !*on;
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, *on, label));
}

/// A board name made safe for a file name.
fn file_stem(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
    let s = s.trim_matches('-').to_lowercase();
    if s.is_empty() { "board".to_owned() } else { s }
}

/// The boards to show after another process changed the database (`fresh`): boards with unsaved
/// edits here (`pending` with `dirty`, or every board after a list change, `full`) keep the local
/// version, the rest come from the database. Canvas documents that didn't change keep their
/// shared bytes (so thumbnails aren't decoded again).
pub(crate) fn merge_external(mine: &[Board], fresh: Vec<Board>, pending: bool, full: bool, dirty: &HashSet<String>) -> Vec<Board> {
    let keep_local = |id: &str| pending && (full || dirty.contains(id));
    let local: HashMap<&str, &Board> = mine.iter().map(|b| (b.id.as_str(), b)).collect();
    let fresh_ids: HashSet<String> = fresh.iter().map(|b| b.id.clone()).collect();
    let mut out = Vec::new();
    for b in fresh {
        match local.get(b.id.as_str()) {
            Some(l) if keep_local(&b.id) => out.push((*l).clone()),
            // Deleted here, not saved yet.
            None if pending && full => {}
            _ => out.push(b),
        }
    }
    // Made here, not saved yet.
    for b in mine.iter().filter(|b| !fresh_ids.contains(&b.id) && keep_local(&b.id)) {
        out.push(b.clone());
    }
    let docs: HashMap<&str, &Arc<Vec<u8>>> =
        mine.iter().flat_map(|b| &b.cards).filter_map(|c| c.canvas_doc.as_ref().map(|d| (c.id.as_str(), d))).collect();
    for card in out.iter_mut().flat_map(|b| b.cards.iter_mut()) {
        if let Some(doc) = &card.canvas_doc
            && let Some(old) = docs.get(card.id.as_str())
            && old.as_slice() == doc.as_slice()
        {
            card.canvas_doc = Some((*old).clone());
        }
    }
    if out.is_empty() {
        out.push(Board::new("My Board"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Card;

    #[test]
    fn outside_changes_merge_with_unsaved_local_edits() {
        let mut a = Board::new("A");
        let col = a.columns[0].id.clone();
        a.cards.push(Card::new(&col, "card"));
        let b = Board::new("B");
        let mine = vec![a.clone(), b.clone()];

        // Outside: A's card renamed, B deleted, C added.
        let mut a_out = a.clone();
        a_out.cards[0].title = "renamed by the assistant".into();
        let c = Board::new("C");
        let fresh = vec![a_out.clone(), c.clone()];

        // Nothing pending here: the database wins.
        let merged = merge_external(&mine, fresh.clone(), false, false, &HashSet::new());
        assert_eq!(merged, fresh);

        // A has unsaved edits here: A stays local, the rest comes from outside.
        let mut a_local = a.clone();
        a_local.name = "A (edited here)".into();
        let mine = vec![a_local.clone(), b.clone()];
        let dirty: HashSet<String> = [a.id.clone()].into();
        let merged = merge_external(&mine, fresh, true, false, &dirty);
        assert_eq!(merged, vec![a_local, c]);
    }
}
