//! App state, persistence, undo/redo and the window shell (header + sidebar).

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};
use eframe::egui::{
    self, Frame, Key, KeyboardShortcut, Margin, Modifiers, Stroke,
};

use crate::db::Db;
use crate::editor::CardDraft;
use crate::model::Board;
use crate::fig::{FigHost, Kind};
use crate::theme::{self, Palette, R_SM, Weight, sans};
use crate::widgets::{self, IconButton, Tone, icon};

const UNDO_LIMIT: usize = 100;
const SAVE_DEBOUNCE: Duration = Duration::from_millis(400);

#[derive(Clone)]
pub(crate) struct Snapshot {
    boards: Vec<Board>,
    active: usize,
}

/// Which screen the sidebar has open.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Page {
    Home,
    MyTasks,
    Board,
}

pub(crate) enum Confirm {
    Board(String),
    Column(String),
    Card(String),
    /// Empty a card's canvas (its FigCraft document), keeping the card.
    ClearCanvas(String),
}

pub struct KanbasApp {
    pub(crate) db: Db,
    pub(crate) boards: Vec<Board>,
    /// Index into `boards`. `boards` is never empty.
    pub(crate) active: usize,
    pub(crate) pal: Palette,

    pub(crate) undo: Vec<Snapshot>,
    pub(crate) redo: Vec<Snapshot>,
    /// Boards whose contents changed since the last save.
    pub(crate) dirty: HashSet<String>,
    /// Rewrite every board on next save (after undo/redo).
    pub(crate) full_sync: bool,
    pub(crate) last_change: Option<Instant>,

    // Transient UI state.
    pub(crate) rename_board: Option<(String, String)>,
    pub(crate) rename_column: Option<(String, String)>,
    pub(crate) adding_card: Option<(String, String)>,
    pub(crate) adding_column: Option<String>,
    pub(crate) editor: Option<CardDraft>,
    pub(crate) confirm: Option<Confirm>,
    pub(crate) search: String,
    pub(crate) tag_filter: HashSet<String>,
    pub(crate) error: Option<String>,
    /// FigCraft, the card canvas editor. A card's canvas, while open, replaces the board view.
    pub(crate) fig: FigHost,
    /// The database's `data_version` when the boards were last loaded: when it moves, another
    /// process (the MCP server) changed them.
    pub(crate) data_version: i64,
    /// Set by the watcher thread when the database file changed (maybe by this app).
    pub(crate) db_touched: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Export dialog, while open.
    pub(crate) export: Option<crate::data_ui::ExportDialog>,
    /// My tasks: how it is grouped and filtered.
    pub(crate) tasks: crate::tasks::TasksView,
    /// A short confirmation (bottom toast) and when it was shown.
    pub(crate) notice: Option<(String, Instant)>,
    pub(crate) page: Page,
    /// Cards expanded inline on the board (`expandedCardIds`).
    pub(crate) expanded: Vec<String>,
    /// Cards open in floating windows (double-click a card), back to front:
    /// the last one is the most recently opened or clicked.
    pub(crate) card_windows: Vec<String>,
    /// Text widget currently being typed into; its edits share one undo step.
    text_session: Option<egui::Id>,
    pub(crate) home_query: String,
    /// The Home search box should take focus (sidebar search button).
    pub(crate) focus_home_search: bool,
    /// The board search box should take focus (Ctrl+F).
    focus_board_search: bool,
    /// Boards whose tag list is unfolded in the sidebar.
    pub(crate) sidebar_tags_open: HashSet<String>,
    /// A form just opened and its field should take focus (`autoFocus`).
    pub(crate) focus_request: bool,
    /// Column being recoloured from the colour wheel (one undo step).
    pub(crate) color_session: Option<String>,
    /// Confirm dialog: Tab moves focus between Cancel (0) and Delete (1).
    confirm_focus: usize,
    /// Name of the local workspace group in the sidebar (a setting).
    pub(crate) workspace_name: String,
    pub(crate) rename_workspace: Option<String>,
}

fn data_dir() -> PathBuf {
    kanbas::data_dir()
}

/// Where the app kept its data when it was called Lienzo.
fn lienzo_data_dir() -> Option<PathBuf> {
    directories::ProjectDirs::from("", "", "Lienzo").map(|d| d.data_dir().to_path_buf())
}

/// First start as Kanbas: copy the Lienzo database (`lienzo.db`, and its write-ahead log if any)
/// to `kanbas.db` in `new_dir`. The old folder is left as it was, as a backup. Returns whether
/// anything was copied.
fn migrate_from_lienzo(old_dir: Option<&std::path::Path>, new_dir: &std::path::Path) -> Result<bool> {
    let Some(old_dir) = old_dir else { return Ok(false) };
    let old_db = old_dir.join("lienzo.db");
    if new_dir.join("kanbas.db").exists() || !old_db.exists() {
        return Ok(false);
    }
    std::fs::create_dir_all(new_dir).with_context(|| format!("creating {}", new_dir.display()))?;
    for suffix in ["", "-wal", "-shm"] {
        let from = old_dir.join(format!("lienzo.db{suffix}"));
        if from.exists() {
            std::fs::copy(&from, new_dir.join(format!("kanbas.db{suffix}"))).with_context(|| format!("copying {}", from.display()))?;
        }
    }
    Ok(true)
}

impl KanbasApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Result<Self> {
        if let Err(e) = migrate_from_lienzo(lienzo_data_dir().as_deref(), &data_dir()) {
            eprintln!("couldn't bring over Lienzo's data: {e:#}");
        }
        let path = kanbas::db_path();
        let mut db = Db::open(&path)?;
        let mut boards = db.load_boards().context("loading boards")?;
        if boards.is_empty() {
            boards.push(welcome_board());
            db.save_boards(&boards, None)?;
        }
        let data_version = db.data_version()?;
        let db_touched = crate::data_ui::watch_database(&path, &cc.egui_ctx);
        let workspace_name = db.setting("workspace_name")?.filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "Personal".to_owned());
        let active_id = db.setting("active_board")?;
        let active = active_id
            .and_then(|id| boards.iter().position(|b| b.id == id))
            .unwrap_or(0);

        match db.purge_orphan_docs() {
            Ok(0) | Err(_) => {}
            Ok(n) => eprintln!("removed {n} canvas document(s) of deleted cards"),
        }
        let prefs = db.setting(crate::fig::PREFS_SETTING)?.and_then(|s| crate::fig::prefs_from_json(&s));
        let fig = FigHost::new(&cc.egui_ctx, prefs);
        let pal = theme::apply(&cc.egui_ctx, fig.dark(&cc.egui_ctx));
        let tasks = crate::tasks::TasksView::load(&db);

        Ok(Self {
            db,
            boards,
            active,
            pal,
            undo: Vec::new(),
            redo: Vec::new(),
            dirty: HashSet::new(),
            full_sync: false,
            last_change: None,
            rename_board: None,
            rename_column: None,
            adding_card: None,
            adding_column: None,
            editor: None,
            confirm: None,
            search: String::new(),
            tag_filter: HashSet::new(),
            error: None,
            fig,
            data_version,
            db_touched,
            export: None,
            notice: None,
            tasks,
            page: Page::Board,
            expanded: Vec::new(),
            card_windows: Vec::new(),
            text_session: None,
            home_query: String::new(),
            focus_home_search: false,
            focus_board_search: false,
            sidebar_tags_open: HashSet::new(),
            focus_request: false,
            color_session: None,
            confirm_focus: 1,
            workspace_name,
            rename_workspace: None,
        })
    }

    pub(crate) fn set_workspace_name(&mut self, name: String) {
        if let Err(e) = self.db.set_setting("workspace_name", &name) {
            self.error = Some(format!("Couldn't save workspace name: {e:#}"));
        }
        self.workspace_name = name;
    }

    pub(crate) fn data_dir(&self) -> PathBuf {
        data_dir()
    }

    // ── Mutation + history ────────────────────────────────────────────────

    pub(crate) fn board(&self) -> &Board {
        &self.boards[self.active]
    }

    pub(crate) fn checkpoint(&mut self) {
        self.text_session = None;
        self.undo.push(Snapshot { boards: self.boards.clone(), active: self.active });
        if self.undo.len() > UNDO_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    fn touch(&mut self) {
        self.last_change = Some(Instant::now());
    }

    /// Apply an undoable change to the active board.
    pub(crate) fn edit_board(&mut self, f: impl FnOnce(&mut Board)) {
        self.checkpoint();
        let board = &mut self.boards[self.active];
        f(board);
        self.dirty.insert(board.id.clone());
        self.touch();
    }

    /// Like [`Self::edit_board`], but consecutive edits from the same text
    /// widget (`session`) collapse into one undo step.
    /// A change that only checkpoints when `first` (continuous gestures such
    /// as dragging in the colour wheel).
    pub(crate) fn edit_board_live(&mut self, first: bool, f: impl FnOnce(&mut Board)) {
        if first {
            self.checkpoint();
        }
        let board = &mut self.boards[self.active];
        f(board);
        self.dirty.insert(board.id.clone());
        self.touch();
    }

    pub(crate) fn edit_board_grouped(&mut self, session: Option<egui::Id>, f: impl FnOnce(&mut Board)) {
        if session.is_none() || session != self.text_session {
            self.checkpoint();
        }
        self.text_session = session;
        let board = &mut self.boards[self.active];
        f(board);
        self.dirty.insert(board.id.clone());
        self.touch();
    }

    /// One undoable change to these cards, on whichever boards they are (My tasks).
    pub(crate) fn edit_cards(&mut self, ids: &[String], f: impl Fn(&mut crate::model::Card)) {
        if ids.is_empty() {
            return;
        }
        self.checkpoint();
        for board in &mut self.boards {
            let mut touched = false;
            for card in board.cards.iter_mut().filter(|c| ids.contains(&c.id)) {
                f(card);
                touched = true;
            }
            if touched {
                self.dirty.insert(board.id.clone());
            }
        }
        self.touch();
    }

    /// Apply an undoable change to the board list itself.
    pub(crate) fn edit_boards(&mut self, f: impl FnOnce(&mut Vec<Board>, &mut usize)) {
        self.checkpoint();
        f(&mut self.boards, &mut self.active);
        if self.boards.is_empty() {
            self.boards.push(Board::new("Untitled board"));
        }
        self.active = self.active.min(self.boards.len() - 1);
        self.full_sync = true;
        self.touch();
    }

    fn restore(&mut self, snap: Snapshot) {
        // Canvas content has its own history (FigCraft's); board undo must never roll it back.
        let mut boards = snap.boards;
        type CanvasState<'a> = (&'a Option<String>, &'a Option<std::sync::Arc<Vec<u8>>>);
        let current: std::collections::HashMap<&str, CanvasState> = self
            .boards
            .iter()
            .flat_map(|b| b.cards.iter())
            .map(|c| (c.id.as_str(), (&c.canvas_data, &c.canvas_doc)))
            .collect();
        for card in boards.iter_mut().flat_map(|b| b.cards.iter_mut()) {
            if let Some((data, doc)) = current.get(card.id.as_str()) {
                card.canvas_data = (*data).clone();
                card.canvas_doc = (*doc).clone();
            }
        }
        self.boards = boards;
        self.active = snap.active.min(self.boards.len() - 1);
        self.editor = None;
        self.rename_board = None;
        self.rename_column = None;
        self.full_sync = true;
        self.touch();
    }

    pub(crate) fn undo(&mut self) {
        if let Some(snap) = self.undo.pop() {
            self.redo.push(Snapshot { boards: self.boards.clone(), active: self.active });
            self.restore(snap);
        }
    }

    pub(crate) fn redo(&mut self) {
        if let Some(snap) = self.redo.pop() {
            self.undo.push(Snapshot { boards: self.boards.clone(), active: self.active });
            self.restore(snap);
        }
    }

    /// Open a card's canvas: FigCraft with the card's document (or, for a card with none yet, the
    /// choice of a design file or a board).
    pub(crate) fn open_canvas(&mut self, card_id: &str) {
        let Some(card) = self.board().card(card_id) else { return };
        let doc = card.canvas_doc.clone();
        self.close_canvas();
        if let Err(e) = self.fig.open(card_id, doc.as_deref().map(Vec::as_slice)) {
            self.error = Some(format!("{e:#}"));
            self.fig.close();
        }
    }

    /// Keep a card's document: on the card (for its indicators and thumbnail) and in the database.
    /// Not an undo step (the canvas has its own history).
    fn store_doc(&mut self, card_id: &str, bytes: Vec<u8>) {
        if let Err(e) = self.db.save_card_doc(card_id, &bytes) {
            self.error = Some(format!("Couldn't save the canvas: {e:#}"));
            return;
        }
        let doc = std::sync::Arc::new(bytes);
        for card in self.boards.iter_mut().flat_map(|b| b.cards.iter_mut()).filter(|c| c.id == card_id) {
            card.canvas_doc = Some(doc.clone());
        }
    }

    /// Write the open document if it is due (`now`: whatever changed).
    fn save_canvas(&mut self, now: bool) {
        let Some(card_id) = self.fig.card_id.clone() else { return };
        match self.fig.take_save(now) {
            Some(Ok(bytes)) => self.store_doc(&card_id, bytes),
            Some(Err(e)) => self.error = Some(format!("Couldn't save the canvas: {e:#}")),
            None => {}
        }
    }

    /// Delete a card's canvas document (after the confirm). An open canvas on that card goes back to
    /// the choice of Design or Board. Not undoable: the confirm says so.
    fn clear_canvas(&mut self, card_id: &str) {
        if let Err(e) = self.db.delete_card_doc(card_id) {
            self.error = Some(format!("Couldn't clear the canvas: {e:#}"));
            return;
        }
        for card in self.boards.iter_mut().flat_map(|b| b.cards.iter_mut()).filter(|c| c.id == card_id) {
            card.canvas_doc = None;
        }
        if self.fig.card_id.as_deref() == Some(card_id) {
            self.fig.clear();
        }
    }

    /// Leave the canvas, writing what changed first.
    pub(crate) fn close_canvas(&mut self) {
        if self.fig.is_open() {
            self.save_canvas(true);
            self.fig.close();
        }
    }

    /// The canvas view: a slim top bar (back to the board, the card, Details) over FigCraft's
    /// editor, or the choice of a document kind for a card that has none yet.
    fn canvas_view(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let Some(card_id) = self.fig.card_id.clone() else { return };
        let title = self.board().card(&card_id).map(|c| c.title.clone()).unwrap_or_default();
        let board_name = self.board().name.clone();
        let mut back = false;
        let mut details = false;
        let mut clear = false;
        let has_doc = !self.fig.needs_kind();

        let bar = egui::Panel::top("canvas-bar")
            .resizable(false)
            .show_separator_line(false)
            .exact_size(36.0)
            .frame(Frame::new().fill(pal.header).inner_margin(Margin::symmetric(8, 4)))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if IconButton::new(icon::ARROW_LEFT, 15.0).size(26.0).hover_fill().show(ui, &pal).on_hover_text("Back to board").clicked() {
                        back = true;
                    }
                    ui.label(widgets::txt(&board_name, sans(12.5, Weight::Regular), pal.fg_muted));
                    ui.label(widgets::txt("/", sans(12.5, Weight::Regular), pal.fg_faint));
                    ui.add(egui::Label::new(widgets::txt(&title, sans(12.5, Weight::Semibold), pal.fg)).truncate());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if widgets::TextButton::secondary(&pal, Some(icon::FILE_TEXT), "Details")
                            .icon_size(12.0)
                            .pad(8.0, 3.0)
                            .show(ui)
                            .on_hover_text("Title, tags, checklist…")
                            .clicked()
                        {
                            details = true;
                        }
                        if has_doc
                            && widgets::TextButton::ghost(&pal, "Clear canvas")
                                .pad(8.0, 3.0)
                                .show(ui)
                                .on_hover_text("Empty this canvas to start it again as a design or a board")
                                .clicked()
                        {
                            clear = true;
                        }
                    });
                });
            });
        let r = bar.response.rect;
        ui.painter().hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, pal.line));

        if self.fig.needs_kind() {
            if let Some(kind) = self.kind_chooser(ui, &title) {
                match self.fig.create(kind, &title) {
                    Ok(bytes) => self.store_doc(&card_id, bytes),
                    Err(e) => self.error = Some(format!("Couldn't create the canvas: {e:#}")),
                }
            }
            if ui.input(|i| i.key_pressed(Key::Escape)) {
                back = true;
            }
        } else {
            let ctx = ui.ctx().clone();
            // While one of Kanbas's dialogs is open over the editor, its keys are the dialog's:
            // FigCraft draws without them (Enter, Delete or Escape must not reach the canvas).
            let modal = self.confirm.is_some() || self.editor.is_some();
            let held = modal.then(|| ctx.input_mut(|i| std::mem::take(&mut i.events)));
            figcraft_ui_egui::windows::guard(&mut self.fig.fig, &ctx, |f| f.ui(ui));
            if let Some(events) = held {
                ctx.input_mut(|i| i.events = events);
            }
            if self.fig.fig.wants_exit() {
                back = true;
            }
            self.save_canvas(false);
            if let Some(due) = self.fig.save_due_in() {
                ctx.request_repaint_after(due);
            }
        }

        if details && let Some(card) = self.board().card(&card_id) {
            self.editor = Some(CardDraft::new(card.clone(), self.board().tags.clone()));
        }
        if clear {
            self.confirm = Some(Confirm::ClearCanvas(card_id.clone()));
        }
        if back {
            self.close_canvas();
        }
    }

    /// Design file or board, for a card's first canvas.
    fn kind_chooser(&mut self, ui: &mut egui::Ui, title: &str) -> Option<Kind> {
        let pal = self.pal;
        let mut picked = None;
        let avail = ui.available_rect_before_wrap();
        let tile = egui::vec2(220.0, 168.0);
        let gap = 16.0;
        let total = egui::vec2(tile.x * 2.0 + gap, tile.y + 70.0);
        let area = egui::Rect::from_center_size(avail.center(), total);
        ui.scope_builder(egui::UiBuilder::new().max_rect(area).layout(egui::Layout::top_down(egui::Align::Center)), |ui| {
            ui.label(widgets::txt(format!("Start “{title}”"), sans(18.0, Weight::Semibold), pal.fg));
            ui.add_space(6.0);
            ui.label(widgets::txt("Pick what this card's canvas is. To switch later, use Clear canvas.", sans(13.0, Weight::Regular), pal.fg_muted));
            ui.add_space(20.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (kind, ch, name, sub) in [
                    (Kind::Design, icon::FRAME, "Design", "Frames, components, auto layout and prototypes."),
                    (Kind::Board, icon::PEN_LINE, "Board", "A whiteboard: stickies, shapes, connectors and templates."),
                ] {
                    let (rect, resp) = ui.allocate_exact_size(tile, egui::Sense::click());
                    let t = widgets::hover_t(ui, resp.id, resp.hovered());
                    let fill = widgets::mix(pal.raised, pal.hover, t);
                    ui.painter().rect(rect, theme::R_LG, fill, Stroke::new(1.0, widgets::mix(pal.line, pal.accent, t)), egui::StrokeKind::Inside);
                    let inner = rect.shrink(18.0);
                    widgets::paint_icon(ui, inner.left_top() + egui::vec2(14.0, 14.0), ch, 26.0, widgets::mix(pal.fg_secondary, pal.accent, t));
                    let g = ui.painter().layout_no_wrap(name.to_owned(), sans(15.0, Weight::Semibold), pal.fg);
                    ui.painter().galley(egui::pos2(inner.left(), inner.top() + 52.0), g, pal.fg);
                    let sg = ui.painter().layout(sub.to_owned(), sans(12.5, Weight::Regular), pal.fg_muted, inner.width());
                    ui.painter().galley(egui::pos2(inner.left(), inner.top() + 78.0), sg, pal.fg_muted);
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if resp.clicked() {
                        picked = Some(kind);
                    }
                }
            });
        });
        picked
    }

    pub(crate) fn switch_board(&mut self, index: usize) {
        self.page = Page::Board;
        if index < self.boards.len() && index != self.active {
            self.active = index;
            self.tag_filter.clear();
            self.adding_card = None;
            self.rename_column = None;
            self.expanded.clear();
            self.card_windows.clear();
            self.touch();
        }
    }

    // ── Persistence ───────────────────────────────────────────────────────

    pub(crate) fn flush(&mut self) {
        if self.last_change.is_none() {
            return;
        }
        // Bring in what another process (the MCP server) wrote first, so this save keeps it.
        self.check_external();
        let dirty: Vec<String> = self.dirty.iter().cloned().collect();
        let res = if self.full_sync {
            self.db.save_boards(&self.boards, None)
        } else {
            self.db.save_boards(&self.boards, Some(&dirty))
        }
        .and_then(|_| self.db.set_setting("active_board", &self.boards[self.active].id));
        match res {
            Ok(()) => {
                self.dirty.clear();
                self.full_sync = false;
                self.last_change = None;
            }
            Err(e) => {
                self.error = Some(format!("Couldn't save: {e:#}"));
                // Retry on the next debounce instead of every frame.
                self.last_change = Some(Instant::now());
            }
        }
    }

    fn autosave(&mut self, ctx: &egui::Context) {
        if let Some(t) = self.last_change {
            let elapsed = t.elapsed();
            if elapsed >= SAVE_DEBOUNCE {
                self.flush();
            } else {
                ctx.request_repaint_after(SAVE_DEBOUNCE - elapsed);
            }
        }
    }

    // ── Shell ─────────────────────────────────────────────────────────────

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if self.editor.is_some() || self.fig.is_open() || self.confirm.is_some() || self.export.is_some() {
            return;
        }
        // Ctrl+F: search cards on a board, boards & tasks elsewhere. Works
        // even while typing in another field.
        if ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::F))) {
            match self.page {
                Page::Board => self.focus_board_search = true,
                Page::MyTasks => self.tasks.focus_search = true,
                Page::Home => self.focus_home_search = true,
            }
        }
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let redo_a = KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
        let redo_b = KeyboardShortcut::new(Modifiers::COMMAND, Key::Y);
        let undo = KeyboardShortcut::new(Modifiers::COMMAND, Key::Z);
        let (r, u) = ctx.input_mut(|i| {
            let r = i.consume_shortcut(&redo_a) || i.consume_shortcut(&redo_b);
            let u = i.consume_shortcut(&undo);
            (r, u)
        });
        if r {
            self.redo();
        } else if u {
            self.undo();
        }
    }

    /// Board top bar: name, task count and the Filter button on the left;
    /// search and undo/redo on the right.
    fn header(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        ui.horizontal(|ui| {
            ui.set_min_height(30.0);
            ui.spacing_mut().item_spacing.x = 10.0;
            let name = self.board().name.clone();
            let w = ui.available_width().min(360.0);
            ui.scope(|ui| {
                ui.set_max_width(w);
                ui.add(egui::Label::new(widgets::txt(&name, sans(14.0, Weight::Semibold), pal.fg)).truncate());
            });
            let n = self.board().cards.len();
            ui.label(widgets::txt(n.to_string(), sans(13.0, Weight::Regular), pal.fg_muted))
                .on_hover_text(format!("{n} task{}", if n == 1 { "" } else { "s" }));
            ui.add_space(2.0);
            self.tag_filter_menu(ui);

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if IconButton::new(icon::REDO, 15.0)
                    .size(28.0)
                    .hover_fill()
                    .enabled(!self.redo.is_empty())
                    .show(ui, &pal)
                    .on_hover_text("Redo (Ctrl+Shift+Z)")
                    .clicked()
                {
                    self.redo();
                }
                if IconButton::new(icon::UNDO, 15.0)
                    .size(28.0)
                    .hover_fill()
                    .enabled(!self.undo.is_empty())
                    .show(ui, &pal)
                    .on_hover_text("Undo (Ctrl+Z)")
                    .clicked()
                {
                    self.undo();
                }
                ui.add_space(6.0);
                let search_id = egui::Id::unique("board-search");
                let resp = widgets::search_field(ui, &pal, search_id, &mut self.search, "Search cards…  Ctrl+F", 230.0);
                if std::mem::take(&mut self.focus_board_search) {
                    resp.request_focus();
                    widgets::select_all(ui.ctx(), search_id, &self.search);
                }
            });
        });
    }

    /// Filter button (dashed outline; accent tint with a count when tags
    /// are selected) and its dropdown of tag rows with ticks.
    fn tag_filter_menu(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let count = self.tag_filter.len();
        let font = sans(12.5, Weight::Medium);
        let text = if count > 0 { format!("Filter · {count}") } else { "Filter".to_owned() };
        let fg = if count > 0 { pal.fg } else { pal.fg_secondary };
        let label = ui.painter().layout_no_wrap(text, font, fg);
        let size = egui::vec2(8.0 + 12.0 + 6.0 + label.size().x + 9.0, 24.0);
        let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
        let t = widgets::hover_t(ui, resp.id, resp.hovered());
        let p = ui.painter();
        if count > 0 {
            p.rect(rect, R_SM, pal.accent_soft, Stroke::new(1.0, pal.accent.gamma_multiply(0.7)), egui::StrokeKind::Inside);
        } else {
            if t > 0.0 {
                p.rect_filled(rect, R_SM, pal.hover.gamma_multiply(t));
            }
            let r = rect.shrink(0.5);
            let pts = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
            p.extend(egui::Shape::dashed_line(&pts, Stroke::new(1.0, widgets::mix(pal.line_strong, pal.fg_faint, t)), 3.0, 2.0));
        }
        let ch = if count > 0 { icon::FILTER } else { icon::PLUS };
        widgets::paint_icon(ui, egui::pos2(rect.left() + 8.0 + 6.0, rect.center().y), ch, 12.0, fg);
        let lh = label.size();
        ui.painter().galley(egui::pos2(rect.left() + 26.0, rect.center().y - lh.y / 2.0), label, fg);

        let board = &self.boards[self.active];
        egui::Popup::from_toggle_button_response(&resp)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .align(egui::RectAlign::BOTTOM_START)
            .gap(6.0)
            .width(240.0)
            .frame(widgets::popover_frame(&pal).inner_margin(Margin::same(4)))
            .show(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                Frame::new().inner_margin(Margin { left: 8, right: 8, top: 4, bottom: 6 }).show(ui, |ui| {
                    ui.set_width(216.0);
                    ui.horizontal(|ui| {
                        ui.label(widgets::txt("Filter by tag", sans(12.0, Weight::Medium), pal.fg_muted));
                        if count > 0 {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if widgets::TextButton::link(&pal, Some(icon::X), "Clear", Tone::Muted).icon_gap(4.0).show(ui).clicked() {
                                    self.tag_filter.clear();
                                }
                            });
                        }
                    });
                });
                if board.tags.is_empty() {
                    Frame::new().inner_margin(Margin::symmetric(8, 12)).show(ui, |ui| {
                        ui.label(widgets::txt("No tags on this board yet", sans(12.5, Weight::Regular), pal.fg_mono));
                    });
                }
                let mut toggle = None;
                egui::ScrollArea::vertical().max_height(288.0).show(ui, |ui| {
                    for tag in &board.tags {
                        let on = self.tag_filter.contains(&tag.id);
                        let (row, rr) = ui.allocate_exact_size(egui::vec2(232.0, 30.0), egui::Sense::click());
                        let ht = widgets::hover_t(ui, rr.id, rr.hovered());
                        if ht > 0.0 {
                            ui.painter().rect_filled(row, R_SM, pal.hover.gamma_multiply(ht));
                        }
                        let tick = egui::Rect::from_min_size(egui::pos2(row.left() + 8.0, row.center().y - 8.0), egui::vec2(16.0, 16.0));
                        widgets::filter_box(ui, &pal, tick, on);
                        let pill_rect = egui::Rect::from_min_max(egui::pos2(tick.right() + 10.0, row.top()), row.max);
                        ui.scope_builder(egui::UiBuilder::new().max_rect(pill_rect).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
                            widgets::tag_pill(ui, tag, egui::Sense::hover());
                        });
                        if rr.clicked() {
                            toggle = Some(tag.id.clone());
                        }
                    }
                });
                if let Some(id) = toggle
                    && !self.tag_filter.remove(&id)
                {
                    self.tag_filter.insert(id);
                }
            });
    }

    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(confirm) = &self.confirm else { return };
        let board = self.board();
        let plural = |n: usize| if n == 1 { "" } else { "s" };
        let action = if matches!(confirm, Confirm::ClearCanvas(_)) { "Clear" } else { "Delete" };
        let (message, sub) = match confirm {
            Confirm::Board(id) => {
                let b = self.boards.iter().find(|b| &b.id == id);
                (
                    format!("Delete \"{}\"?", b.map_or("", |b| b.name.as_str())),
                    Some("All columns and cards in this board will be permanently deleted.".to_owned()),
                )
            }
            Confirm::Column(id) => {
                let title = board.columns.iter().find(|c| &c.id == id).map_or("", |c| &c.title);
                let n = board.cards_in(id).count();
                (
                    format!("Delete \"{title}\"?"),
                    (n > 0).then(|| format!("This column contains {n} card{} that will also be deleted.", plural(n))),
                )
            }
            Confirm::Card(_) => ("Delete this card?".to_owned(), None),
            Confirm::ClearCanvas(_) => (
                "Clear this canvas?".to_owned(),
                Some("Everything in it is permanently deleted. You can then start it again as a design or a board.".to_owned()),
            ),
        };
        let pal = self.pal;
        let mut decision = None;
        let modal = egui::Modal::new(egui::Id::unique("confirm"))
            .frame(widgets::dialog_frame(&pal))
            .backdrop_color(pal.scrim)
            .show(ctx, |ui| {
                ui.set_width(320.0);
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add(egui::Label::new(widgets::txt(&message, sans(14.0, Weight::Semibold), pal.fg)).wrap());
                if let Some(s) = &sub {
                    ui.add_space(8.0);
                    let mut job = egui::text::LayoutJob::single_section(
                        s.clone(),
                        egui::TextFormat { font_id: sans(13.0, Weight::Regular), color: pal.fg_muted, line_height: Some(19.5), ..Default::default() },
                    );
                    job.wrap.max_width = 320.0;
                    ui.label(job);
                }
                ui.add_space(16.0);
                // The Delete button has focus (`autoFocus`): Enter/Space press
                // the focused button, Tab moves between them, Esc cancels.
                let (tab, enter) = ui.input_mut(|i| {
                    (
                        i.consume_key(egui::Modifiers::NONE, Key::Tab) || i.consume_key(egui::Modifiers::SHIFT, Key::Tab),
                        i.consume_key(egui::Modifiers::NONE, Key::Enter) || i.consume_key(egui::Modifiers::NONE, Key::Space),
                    )
                });
                if tab {
                    self.confirm_focus = 1 - self.confirm_focus;
                }
                if enter {
                    decision = Some(self.confirm_focus == 1);
                }
                let focus = self.confirm_focus;
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if widgets::TextButton::danger(&pal, None, action).pad(12.0, 6.0).focused(focus == 1).show(ui).clicked() {
                        decision = Some(true);
                    }
                    if widgets::TextButton::secondary(&pal, None, "Cancel").pad(12.0, 6.0).focused(focus == 0).show(ui).clicked() {
                        decision = Some(false);
                    }
                });
            });
        if modal.should_close() {
            decision = Some(false);
        }
        let Some(yes) = decision else { return };
        let Some(confirm) = self.confirm.take() else { return };
        self.confirm_focus = 1;
        if !yes {
            return;
        }
        match confirm {
            Confirm::Board(id) => {
                // Deleting the open board goes back to Home (web: `/app`).
                if self.page == Page::Board && self.board().id == id {
                    self.page = Page::Home;
                    self.expanded.clear();
                    self.card_windows.clear();
                }
                self.edit_boards(|boards, active| {
                    let active_id = boards[*active].id.clone();
                    boards.retain(|b| b.id != id);
                    *active = boards.iter().position(|b| b.id == active_id).unwrap_or(0);
                });
            }
            Confirm::Column(id) => self.edit_board(|b| b.delete_column(&id)),
            Confirm::Card(id) => self.edit_board(|b| b.cards.retain(|c| c.id != id)),
            Confirm::ClearCanvas(id) => self.clear_canvas(&id),
        }
    }

    fn error_toast(&mut self, ctx: &egui::Context) {
        let Some(msg) = self.error.clone() else { return };
        let pal = self.pal;
        egui::Area::new(egui::Id::unique("error-toast"))
            .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -16.0])
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(pal.danger)
                    .corner_radius(theme::R_MD)
                    .shadow(pal.popover_shadow())
                    .inner_margin(Margin::symmetric(14, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(widgets::txt(&msg, sans(13.0, Weight::Medium), pal.accent_fg));
                            ui.add_space(6.0);
                            let (rect, r) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::click());
                            widgets::paint_icon(ui, rect.center(), icon::X, 14.0, pal.accent_fg);
                            if r.on_hover_text("Dismiss").clicked() {
                                self.error = None;
                            }
                        });
                    });
            });
    }
}

impl eframe::App for KanbasApp {
    /// FigCraft's UI runtime reads what it needs for the coming frame here, every frame.
    fn raw_input_hook(&mut self, ctx: &egui::Context, _raw_input: &mut egui::RawInput) {
        self.fig.fig.before_input(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if !self.fig.is_open() {
            // Kanbas's own UI this frame: FigCraft's theme, and the window's keys as egui input.
            self.pal = theme::apply(&ctx, self.fig.dark(&ctx));
            ui.set_style(ctx.global_style());
            figcraft_ui_egui::framework::host_frame(&ctx, egui::Id::unique("kanbas-board"));
        }
        let pal = self.pal;
        self.shortcuts(&ctx);

        // A typing session ends when its widget loses focus.
        if self.text_session.is_some() && ctx.memory(|m| m.focused()) != self.text_session {
            self.text_session = None;
        }

        // Close the canvas if its card disappeared (deleted, undo, board switch).
        if let Some(id) = &self.fig.card_id
            && self.board().card(id).is_none()
        {
            self.fig.close();
        }
        {
            let board = &self.boards[self.active];
            self.card_windows.retain(|id| board.card(id).is_some());
        }
        // Drop filter ids whose tag no longer exists (deleted, undo).
        {
            let tags: HashSet<&str> = self.boards[self.active].tags.iter().map(|t| t.id.as_str()).collect();
            self.tag_filter.retain(|id| tags.contains(id.as_str()));
        }

        // An open canvas (FigCraft's editor) takes the whole window.
        if self.fig.is_open() {
            egui::CentralPanel::default()
                .frame(Frame::new().fill(pal.app))
                .show(ui, |ui| self.canvas_view(ui));
            // FigCraft set this frame's theme: Kanbas's dialogs drawn over it follow.
            self.pal = Palette::for_dark(figcraft_ui_egui::theme::Tokens::get(&ctx).dark);
        } else {
            self.board_shell(ui);
        }
        if let Some(prefs) = self.fig.take_prefs()
            && let Some(json) = crate::fig::prefs_to_json(&prefs)
            && let Err(e) = self.db.set_setting(crate::fig::PREFS_SETTING, &json)
        {
            self.error = Some(format!("Couldn't save canvas preferences: {e:#}"));
        }

        self.card_editor(&ctx);
        self.confirm_dialog(&ctx);
        self.export_dialog(&ctx);
        self.watch_tick(&ctx);
        self.notice_toast(&ctx);
        self.error_toast(&ctx);
        self.autosave(&ctx);
    }
}

impl KanbasApp {
    fn board_shell(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        // Sidebar first so it spans the full window height (`AppShell`).
        let sidebar = egui::Panel::left("sidebar")
            .resizable(false)
            .exact_size(220.0)
            .show_separator_line(false)
            .frame(Frame::new().fill(pal.inset).inner_margin(Margin::symmetric(10, 12)))
            .show(ui, |ui| {
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| self.sidebar(ui));
            });
        let sr = sidebar.response.rect;
        ui.painter().vline(sr.right() - 0.5, sr.y_range(), Stroke::new(1.0, pal.line));

        match self.page {
            Page::Home => {
                egui::CentralPanel::default()
                    .frame(Frame::new().fill(pal.app))
                    .show(ui, |ui| self.home_page(ui));
                return;
            }
            Page::MyTasks => {
                egui::CentralPanel::default()
                    .frame(Frame::new().fill(pal.app))
                    .show(ui, |ui| self.my_tasks_page(ui));
                return;
            }
            Page::Board => {}
        }

        let header = egui::Panel::top("header")
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(pal.header).inner_margin(Margin::symmetric(16, 9)))
            .show(ui, |ui| self.header(ui));
        let r = header.response.rect;
        ui.painter().hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, pal.line));

        egui::CentralPanel::default()
            .frame(Frame::new().fill(pal.app).inner_margin(Margin { left: 16, right: 16, top: 14, bottom: 16 }))
            .show(ui, |ui| self.board_view(ui));

        self.card_window_ui(ui.ctx());
    }

    /// Floating, movable card windows (several can be open): drag one by
    /// its empty areas, resize from the edges; X closes it, Esc closes the
    /// frontmost. Clicking a window brings it to the front.
    fn card_window_ui(&mut self, ctx: &egui::Context) {
        if self.card_windows.is_empty() {
            return;
        }
        let pal = self.pal;
        let esc = !ctx.egui_wants_keyboard_input()
            && self.confirm.is_none()
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        if esc {
            self.card_windows.pop();
        }
        let center = ctx.content_rect().center();
        let mut raise = None;
        for (i, id) in self.card_windows.clone().into_iter().enumerate() {
            // New windows cascade so they don't open exactly on top of each other.
            let offset = egui::vec2(28.0, 28.0) * (i % 8) as f32;
            let shown = egui::Window::new(format!("card-window-{id}"))
                .id(window_id(&id))
                .title_bar(false)
                .collapsible(false)
                .resizable(true)
                .movable(true)
                .frame(widgets::dialog_frame(&pal).inner_margin(Margin::ZERO))
                .default_size([540.0, 640.0])
                .min_size([380.0, 320.0])
                .pivot(egui::Align2::CENTER_CENTER)
                .default_pos(center + offset)
                .constrain(true)
                .show(ctx, |ui| {
                    // Lay the contents out in exactly the window's current size and
                    // allocate only that, so content can never push the window
                    // larger frame after frame (it scrolls/clips instead).
                    let rect = ui.available_rect_before_wrap();
                    let mut child = ui.new_child(
                        egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::top_down(egui::Align::Min)),
                    );
                    child.set_clip_rect(rect.intersect(ui.clip_rect()));
                    self.card_window_contents(&mut child, &id);
                    ui.allocate_rect(rect, egui::Sense::hover());
                });
            if let Some(w) = shown
                && w.response.contains_pointer()
                && ctx.input(|i| i.pointer.any_pressed())
            {
                raise = Some(id);
            }
        }
        if let Some(id) = raise
            && let Some(pos) = self.card_windows.iter().position(|c| *c == id)
        {
            let id = self.card_windows.remove(pos);
            self.card_windows.push(id);
        }
        // Keep the stacking order in sync with the list (the last is on top).
        if let Some(top) = self.card_windows.last() {
            ctx.move_to_top(egui::LayerId::new(egui::Order::Middle, window_id(top)));
        }
    }

    /// Open `card` in a floating window, or bring its window to the front.
    pub(crate) fn open_card_window(&mut self, card: String) {
        self.card_windows.retain(|c| *c != card);
        self.card_windows.push(card);
    }
}

impl Drop for KanbasApp {
    fn drop(&mut self) {
        self.close_canvas();
        self.flush();
    }
}

fn window_id(card: &str) -> egui::Id {
    egui::Id::unique(("card-window", card))
}

/// First run: an empty "My Board" with the default columns (web `useBoard`).
fn welcome_board() -> Board {
    Board::new("My Board")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lienzo_data_is_copied_once() {
        let root = std::env::temp_dir().join(format!("kanbas-migrate-{}", crate::model::new_id()));
        let (old, new) = (root.join("Lienzo"), root.join("Kanbas"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("lienzo.db"), b"boards").unwrap();

        assert!(migrate_from_lienzo(Some(&old), &new).unwrap());
        assert_eq!(std::fs::read(new.join("kanbas.db")).unwrap(), b"boards");
        assert!(old.join("lienzo.db").exists(), "the old data stays as a backup");

        // Kanbas data exists now: never overwritten again.
        std::fs::write(old.join("lienzo.db"), b"newer lienzo").unwrap();
        assert!(!migrate_from_lienzo(Some(&old), &new).unwrap());
        assert_eq!(std::fs::read(new.join("kanbas.db")).unwrap(), b"boards");
        // No Lienzo folder at all: nothing to do.
        assert!(!migrate_from_lienzo(None, &root.join("Other")).unwrap());
        let _ = std::fs::remove_dir_all(root);
    }
}
