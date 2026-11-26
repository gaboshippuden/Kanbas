//! Home (`Dashboard`) and My tasks pages.

use eframe::egui::{self, Color32, CornerRadius, FontId, Id, Key, Margin, Rect, Sense, Stroke, StrokeKind, TextEdit};

use crate::app::{Confirm, KanbasApp, Page};
use crate::model::{Board, Card, today};
use crate::theme::{Palette, R_LG, Weight, hex, meta, sans};
use crate::widgets::{self, IconButton, TextButton, Tone, icon};

const GAP: f32 = 16.0;
const BETA: &str = "Kanbas is in beta — features may break or change";

enum Act {
    OpenBoard(usize),
    OpenCanvas(usize, String),
    NewBoard,
    Rename(usize, String),
    Delete(String),
}

/// Fixed-height top bar with a bottom hairline, content left-aligned.
fn top_bar(ui: &mut egui::Ui, pal: &Palette, add: impl FnOnce(&mut egui::Ui)) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 48.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::ZERO, pal.header);
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, pal.line));
    let inner = Rect::from_min_max(rect.min + egui::vec2(16.0, 8.0), rect.max - egui::vec2(16.0, 8.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::left_to_right(egui::Align::Center)), add);
}

/// Centred column of at most `max_w` (`max-w-[…] mx-auto px-6 py-10`).
fn main_column(ui: &mut egui::Ui, max_w: f32, add: impl FnOnce(&mut egui::Ui)) {
    let avail = ui.available_width();
    let w = (avail - 48.0).min(max_w);
    ui.horizontal(|ui| {
        ui.add_space((avail - w) / 2.0);
        ui.vertical(|ui| {
            ui.set_width(w);
            ui.add_space(32.0);
            add(ui);
            ui.add_space(32.0);
        });
    });
}

/// Section heading: small, medium weight, muted.
fn section_label(ui: &mut egui::Ui, pal: &Palette, text: &str) {
    ui.label(widgets::txt(text, sans(12.5, Weight::Medium), pal.fg_muted));
}

/// Raised tile with a border that brightens on hover.
fn tile_frame(ui: &egui::Ui, pal: &Palette, rect: Rect, id: Id, hovered: bool) {
    let t = widgets::hover_t(ui, id, hovered);
    let fill = widgets::mix(pal.raised, pal.secondary, t);
    ui.painter().rect(rect, R_LG, fill, Stroke::new(1.0, widgets::mix(pal.line, pal.line_strong, t)), StrokeKind::Inside);
}

fn mark_for(pal: &Palette, b: &Board) -> Color32 {
    b.columns.first().map_or(pal.accent, |c| hex(&c.color))
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Width of `n` "0" glyphs (CSS `ch`).
fn ch(ui: &egui::Ui, font: &FontId, n: f32) -> f32 {
    ui.painter().layout_no_wrap("0".into(), font.clone(), Color32::WHITE).size().x * n
}

/// Viewport width (Tailwind breakpoints and `vw` are viewport based).
fn vw(ui: &egui::Ui) -> f32 {
    ui.ctx().content_rect().width()
}

/// Page heading, wrapped at `max_w`.
fn heading(ui: &mut egui::Ui, text: &str, size: f32, color: Color32, max_w: f32) {
    let font = sans(size, Weight::Semibold);
    let mut job = egui::text::LayoutJob::default();
    widgets::txt(text, font.clone(), color)
        .line_height(Some(size * 1.2))
        .append_to(&mut job, ui.style(), egui::FontSelection::Default, egui::Align::Min);
    job.wrap.max_width = max_w;
    let g = ui.fonts_mut(|f| f.layout_job(job));
    let (rect, _) = ui.allocate_exact_size(egui::vec2(max_w.min(ui.available_width()), g.size().y), Sense::hover());
    ui.painter().galley(rect.min, g, color);
}

/// Bottom note (`mt-16 pt-6 border-t … uppercase tracking-[0.08em] text-fg-faint`).
fn beta_footer(ui: &mut egui::Ui, pal: &Palette) {
    ui.add_space(56.0);
    let y = ui.cursor().top();
    ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1.0, pal.line));
    ui.add_space(16.0);
    ui.label(widgets::txt(BETA, meta(10.5), pal.fg_faint));
}

impl KanbasApp {
    pub(crate) fn home_page(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
        top_bar(ui, &pal, |ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.label(widgets::txt("Home", sans(14.0, Weight::Semibold), pal.fg));
            ui.add_space(6.0);
            self.home_search_field(ui);
        });

        let mut acts = Vec::new();
        egui::ScrollArea::vertical().id_salt("home").auto_shrink(false).show(ui, |ui| {
            main_column(ui, 1120.0, |ui| {
                let q = self.home_query.trim().to_lowercase();
                if q.is_empty() {
                    self.home_default(ui, &mut acts);
                } else {
                    self.home_search(ui, &q, &mut acts);
                }
                beta_footer(ui, &pal);
            });
        });
        self.apply_page_acts(acts);
    }

    /// Search boards and tasks; `/` focuses, Esc clears and blurs.
    fn home_search_field(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let w = ui.available_width().min(360.0);
        let id = Id::unique("home-search");
        let resp = widgets::search_field(ui, &pal, id, &mut self.home_query, "Search boards & tasks…  Ctrl+F", w);
        if std::mem::take(&mut self.focus_home_search) {
            resp.request_focus();
            widgets::select_all(ui.ctx(), id, &self.home_query);
        }
        if !ui.ctx().egui_wants_keyboard_input() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Slash)) {
            resp.request_focus();
        }
    }

    fn home_default(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let pal = self.pal;
        // Cards with canvas content, most recently created first.
        let mut recent: Vec<(usize, Card)> = self
            .boards
            .iter()
            .enumerate()
            .flat_map(|(i, b)| b.cards.iter().map(move |c| (i, c)))
            .filter(|(_, c)| c.canvas_doc.is_some())
            .map(|(i, c)| (i, c.clone()))
            .collect();
        recent.sort_by(|a, b| b.1.created_at.cmp(&a.1.created_at));
        recent.truncate(4);

        // Greeting.
        ui.label(widgets::txt("Welcome back", sans(13.0, Weight::Medium), pal.accent_hover));
        ui.add_space(8.0);
        let headline = if recent.is_empty() {
            "Every task gets its own canvas.".to_owned()
        } else {
            let n = recent.len();
            format!("You left {n} canvas{} mid-thought.", if n == 1 { "" } else { "es" })
        };
        let size = (vw(ui) * 0.03).clamp(24.0, 32.0);
        let max_w = ch(ui, &sans(size, Weight::Semibold), 22.0);
        heading(ui, &headline, size, pal.fg, max_w);
        ui.add_space(8.0);
        let sub = if recent.is_empty() {
            "Create a board, add a task, and open it to start sketching."
        } else {
            "Pick one back up, or jump into a board."
        };
        let sub_w = ch(ui, &sans(14.0, Weight::Regular), 52.0);
        ui.scope(|ui| {
            ui.set_max_width(sub_w);
            ui.add(egui::Label::new(widgets::txt(sub, sans(14.0, Weight::Regular), pal.fg_muted)).wrap());
        });
        ui.add_space(36.0);

        if !recent.is_empty() {
            section_label(ui, &pal, "Pick up where you left off");
            ui.add_space(12.0);
            let cols = if vw(ui) >= 768.0 { 4 } else { 2 };
            let w = (ui.available_width() - GAP * (cols as f32 - 1.0)) / cols as f32;
            for row in recent.chunks(cols) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = GAP;
                    for (bi, card) in row {
                        // thumb h-24 + border, p-3: title 16 semibold, mt-1 board.
                        let (rect, r) = ui.allocate_exact_size(egui::vec2(w, 97.0 + 10.0 + 18.0 + 4.0 + 15.0 + 10.0), Sense::click());
                        tile_frame(ui, &pal, rect, r.id, r.hovered());
                        let thumb = Rect::from_min_size(rect.min + egui::vec2(1.0, 1.0), egui::vec2(w - 2.0, 96.0));
                        self.paint_thumbnail(ui, thumb, card);
                        ui.painter().hline(rect.x_range(), thumb.bottom(), Stroke::new(1.0, pal.line));
                        let title = egui::WidgetText::from(widgets::txt(&card.title, sans(13.5, Weight::Medium), pal.fg))
                            .into_galley(ui, Some(egui::TextWrapMode::Truncate), w - 24.0, sans(13.5, Weight::Medium));
                        let ty = thumb.bottom() + 1.0 + 10.0;
                        let th = title.size().y;
                        ui.painter().galley(egui::pos2(rect.left() + 12.0, ty), title, pal.fg);
                        let board = egui::WidgetText::from(widgets::txt(&self.boards[*bi].name, meta(10.0), pal.fg_mono))
                            .into_galley(ui, Some(egui::TextWrapMode::Truncate), w - 24.0, meta(10.0));
                        ui.painter().galley(egui::pos2(rect.left() + 12.0, ty + th + 4.0), board, pal.fg_mono);
                        if r.clicked() {
                            acts.push(Act::OpenCanvas(*bi, card.id.clone()));
                        }
                    }
                });
                ui.add_space(GAP);
            }
            ui.add_space(48.0 - GAP);
        }

        ui.horizontal(|ui| {
            ui.set_min_height(28.0);
            ui.spacing_mut().item_spacing.x = 8.0;
            section_label(ui, &pal, &self.workspace_name.clone());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if TextButton::primary(&pal, Some(icon::PLUS), "New board")
                    .icon_size(13.0)
                    .show(ui)
                    .clicked()
                {
                    acts.push(Act::NewBoard);
                }
            });
        });
        ui.add_space(12.0);
        let all: Vec<usize> = (0..self.boards.len()).collect();
        self.board_grid(ui, &all, true, acts);
    }

    fn home_search(&mut self, ui: &mut egui::Ui, q: &str, acts: &mut Vec<Act>) {
        let pal = self.pal;
        // `gap-10` between every label and its content.
        section_label(ui, &pal, "Boards");
        ui.add_space(12.0);
        let boards: Vec<usize> = (0..self.boards.len()).filter(|&i| self.boards[i].name.to_lowercase().contains(q)).collect();
        if boards.is_empty() {
            ui.label(widgets::txt(format!("No boards match “{q}”."), sans(14.0, Weight::Regular), pal.fg_mono));
        } else {
            self.board_grid(ui, &boards, false, acts);
        }
        ui.add_space(32.0);

        section_label(ui, &pal, "Tasks");
        ui.add_space(12.0);
        let tasks: Vec<(usize, Card)> = self
            .boards
            .iter()
            .enumerate()
            .flat_map(|(i, b)| b.cards.iter().map(move |c| (i, c)))
            .filter(|(_, c)| c.title.to_lowercase().contains(q))
            .map(|(i, c)| (i, c.clone()))
            .collect();
        if tasks.is_empty() {
            ui.label(widgets::txt(format!("No tasks match “{q}”."), sans(14.0, Weight::Regular), pal.fg_mono));
        }
        ui.spacing_mut().item_spacing.y = 8.0;
        for (bi, card) in tasks {
            // `px-4 py-3 flex items-center gap-3`, title medium 16.
            let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 42.0), Sense::click());
            tile_frame(ui, &pal, rect, r.id, r.hovered());
            let mut x = rect.left() + 16.0;
            if card.canvas_doc.is_some() {
                widgets::paint_icon(ui, egui::pos2(x + 7.0, rect.center().y), icon::PEN_LINE, 14.0, pal.accent);
                x += 14.0 + 12.0;
            }
            let board = egui::WidgetText::from(widgets::txt(&self.boards[bi].name, meta(11.0), pal.fg_mono))
                .into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, meta(11.0));
            let bw = board.size().x;
            ui.painter().galley(egui::pos2(rect.right() - 16.0 - bw, rect.center().y - board.size().y / 2.0), board, pal.fg_mono);
            let t = egui::WidgetText::from(widgets::txt(&card.title, sans(13.5, Weight::Medium), pal.fg))
                .into_galley(ui, Some(egui::TextWrapMode::Truncate), (rect.right() - 28.0 - bw - x).max(10.0), sans(13.5, Weight::Medium));
            ui.painter().galley(egui::pos2(x, rect.center().y - t.size().y / 2.0), t, pal.fg);
            if r.clicked() {
                acts.push(Act::OpenBoard(bi));
            }
        }
    }

    /// `BoardGrid` of `BoardCard`s (2/3/4 columns), optional dashed "New
    /// board". Cards grow with their name (min 128px).
    fn board_grid(&mut self, ui: &mut egui::Ui, boards: &[usize], show_new: bool, acts: &mut Vec<Act>) {
        let pal = self.pal;
        let width = vw(ui);
        let cols = if width >= 1024.0 {
            4usize
        } else if width >= 768.0 {
            3
        } else {
            2
        };
        let w = (ui.available_width() - GAP * (cols as f32 - 1.0)) / cols as f32;
        let inner_w = w - 32.0;
        let rename_id = Id::unique("home-rename");
        let mut renaming: Option<(String, String)> = ui.ctx().data(|d| d.get_temp(rename_id));
        let mut tiles: Vec<Option<usize>> = boards.iter().map(|&i| Some(i)).collect();
        if show_new {
            tiles.push(None);
        }
        let can_delete = self.boards.len() > 1;
        let name_font = sans(14.0, Weight::Semibold);

        ui.spacing_mut().item_spacing.y = GAP;
        for row in tiles.chunks(cols) {
            // Row height = tallest card (mark 14 + gap 20 + name + 6 + meta, p-4).
            let h = row
                .iter()
                .filter_map(|t| *t)
                .map(|bi| {
                    let g = egui::WidgetText::from(widgets::txt(&self.boards[bi].name, name_font.clone(), pal.fg))
                        .into_galley(ui, Some(egui::TextWrapMode::Wrap), inner_w, name_font.clone());
                    16.0 + 14.0 + 20.0 + g.size().y.max(18.0) + 6.0 + 15.0 + 16.0
                })
                .fold(112.0f32, f32::max);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                for tile in row {
                    let Some(bi) = *tile else {
                        // `+ New board`: dashed outline tile.
                        let (rect, r) = ui.allocate_exact_size(egui::vec2(w, h), Sense::click());
                        let t = widgets::hover_t(ui, r.id, r.hovered());
                        if t > 0.0 {
                            ui.painter().rect_filled(rect, R_LG, pal.hover.gamma_multiply(0.5 * t));
                        }
                        let border = widgets::mix(pal.line_strong, pal.fg_faint, t);
                        let rr = rect.shrink(0.5);
                        let pts = [rr.left_top(), rr.right_top(), rr.right_bottom(), rr.left_bottom(), rr.left_top()];
                        ui.painter().extend(egui::Shape::dashed_line(&pts, Stroke::new(1.0, border), 4.0, 3.0));
                        let c = widgets::mix(pal.fg_faint, pal.fg_secondary, t);
                        let g = egui::WidgetText::from(widgets::txt("+ New board", sans(13.0, Weight::Medium), c))
                            .into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, sans(13.0, Weight::Medium));
                        ui.painter().galley(rect.center() - g.size() / 2.0, g, c);
                        if r.clicked() {
                            acts.push(Act::NewBoard);
                        }
                        continue;
                    };
                    let b = &self.boards[bi];
                    let (rect, r) = ui.allocate_exact_size(egui::vec2(w, h), Sense::click());
                    let hovered = ui.rect_contains_pointer(rect);
                    tile_frame(ui, &pal, rect, r.id, hovered);
                    let inner = rect.shrink(16.0);
                    ui.painter().rect_filled(Rect::from_min_size(inner.min, egui::vec2(14.0, 14.0)), CornerRadius::same(4), mark_for(&pal, b));

                    let is_renaming = renaming.as_ref().is_some_and(|(id, _)| *id == b.id);
                    if hovered && !is_renaming {
                        let mut x = inner.right() - 8.0;
                        let mut tiny = |ui: &mut egui::Ui, ch: char, danger: bool, tip: &str| {
                            let rr = Rect::from_center_size(egui::pos2(x, inner.top() + 8.0), egui::vec2(18.0, 18.0));
                            x -= 22.0;
                            let ir = ui.interact(rr, Id::unique(("tile", ch, &b.id)), Sense::click());
                            let t = widgets::hover_t(ui, ir.id, ir.hovered());
                            let c = widgets::mix(pal.fg_mono, if danger { pal.danger } else { pal.fg }, t);
                            widgets::paint_icon(ui, rr.center(), ch, 13.0, c);
                            ir.on_hover_text(tip).clicked()
                        };
                        if can_delete && tiny(ui, icon::TRASH, true, "Delete board") {
                            acts.push(Act::Delete(b.id.clone()));
                        }
                        if tiny(ui, icon::PENCIL, false, "Rename board") {
                            renaming = Some((b.id.clone(), b.name.clone()));
                            let edit = Id::unique(("home-rename-edit", &b.id));
                            widgets::select_all(ui.ctx(), edit, &b.name);
                            ui.memory_mut(|m| m.request_focus(edit));
                        }
                    }

                    let tasks = b.cards.len();
                    let canvases = b.cards.iter().filter(|c| c.canvas_doc.is_some()).count();
                    let mut info = plural(tasks, "task", "tasks");
                    if canvases > 0 {
                        info.push_str(&format!(" · {}", plural(canvases, "canvas", "canvases")));
                    }
                    let meta_g = egui::WidgetText::from(widgets::txt(&info, meta(11.0), pal.fg_mono))
                        .into_galley(ui, Some(egui::TextWrapMode::Truncate), inner.width(), meta(11.0));
                    let meta_y = inner.bottom() - meta_g.size().y;
                    ui.painter().galley(egui::pos2(inner.left(), meta_y), meta_g, pal.fg_mono);

                    if let Some((id, buf)) = &mut renaming
                        && *id == b.id
                    {
                        let nr = Rect::from_min_max(egui::pos2(inner.left(), meta_y - 38.0), egui::pos2(inner.right(), meta_y - 6.0));
                        let mut done = None;
                        ui.scope_builder(egui::UiBuilder::new().max_rect(nr).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            let edit = Id::unique(("home-rename-edit", &b.id));
                            let te = widgets::input_pad(
                                ui,
                                &pal,
                                TextEdit::singleline(buf).id(edit).font(sans(13.0, Weight::Medium)).desired_width(nr.width() - 64.0),
                                pal.inset,
                                egui::vec2(8.0, 4.0),
                            );
                            let (ok_rect, ok) = ui.allocate_exact_size(egui::vec2(26.0, 26.0), Sense::click());
                            widgets::paint_icon(ui, ok_rect.center(), icon::CHECK, 14.0, pal.success);
                            let cancel = IconButton::new(icon::X, 14.0).size(26.0).tone(Tone::Mono).show(ui, &pal);
                            // Focus is lost on mouse-down; decide by what's under the pointer.
                            if te.lost_focus() || ok.clicked() || cancel.clicked() {
                                let esc = ui.input(|i| i.key_pressed(Key::Escape));
                                done = Some((!esc && !cancel.hovered()).then(|| buf.trim().to_owned()));
                            }
                        });
                        if let Some(name) = done {
                            if let Some(name) = name.filter(|n| !n.is_empty() && *n != b.name) {
                                acts.push(Act::Rename(bi, name));
                            }
                            renaming = None;
                        }
                    } else {
                        let name = egui::WidgetText::from(widgets::txt(&b.name, name_font.clone(), pal.fg))
                            .into_galley(ui, Some(egui::TextWrapMode::Wrap), inner.width(), name_font.clone());
                        let y = meta_y - 6.0 - name.size().y;
                        ui.painter().galley(egui::pos2(inner.left(), y), name, pal.fg);
                        if r.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if r.clicked() {
                            acts.push(Act::OpenBoard(bi));
                        }
                    }
                }
            });
        }
        ui.ctx().data_mut(|d| match renaming {
            Some(r) => {
                d.insert_temp(rename_id, r);
            }
            None => d.remove::<(String, String)>(rename_id),
        });
    }

    /// `MyTasks`: every card (all are yours locally), due-dated first.
    pub(crate) fn my_tasks_page(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
        let total: usize = self.boards.iter().map(|b| b.cards.len()).sum();
        top_bar(ui, &pal, |ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.label(widgets::txt("My tasks", sans(14.0, Weight::Semibold), pal.fg));
            ui.label(widgets::txt(total.to_string(), sans(13.0, Weight::Regular), pal.fg_muted));
        });

        let mut tasks: Vec<(usize, Card)> = self
            .boards
            .iter()
            .enumerate()
            .flat_map(|(i, b)| b.cards.iter().map(move |c| (i, c.clone())))
            .collect();
        tasks.sort_by(|a, b| match (a.1.due_date, b.1.due_date) {
            (Some(x), Some(y)) => x.cmp(&y),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        });

        let mut acts = Vec::new();
        let today = today();
        egui::ScrollArea::vertical().id_salt("my-tasks").auto_shrink(false).show(ui, |ui| {
            main_column(ui, 820.0, |ui| {
                section_label(ui, &pal, "Soonest due first");
                ui.add_space(12.0);
                if tasks.is_empty() {
                    // `py-20 gap-3`, centred.
                    ui.vertical_centered(|ui| {
                        ui.add_space(80.0);
                        ui.label(widgets::icon_text(icon::LIST_TODO, 26.0, pal.fg_faint));
                        ui.add_space(12.0);
                        ui.label(widgets::txt("Nothing here yet.", sans(16.0, Weight::Regular), pal.fg_muted));
                        ui.add_space(12.0);
                        ui.label(widgets::txt("Cards from all your boards show up here, soonest due first.", meta(11.0), pal.fg_mono));
                        ui.add_space(80.0);
                    });
                    return;
                }
                ui.spacing_mut().item_spacing.y = 6.0;
                for (bi, card) in &tasks {
                    let board = &self.boards[*bi];
                    let col = board.columns.iter().find(|c| c.id == card.column_id);
                    let r = egui::Frame::new()
                        .fill(pal.raised)
                        .corner_radius(crate::theme::R_MD)
                        .inner_margin(Margin::symmetric(14, 10))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal_top(|ui| {
                                ui.spacing_mut().item_spacing.x = 12.0;
                                if card.canvas_doc.is_some() {
                                    ui.label(widgets::icon_text(icon::PEN_LINE, 14.0, pal.accent));
                                }
                                let due_w = if card.due_date.is_some() { 70.0 } else { 0.0 };
                                ui.vertical(|ui| {
                                    ui.set_width(ui.available_width() - due_w);
                                    ui.spacing_mut().item_spacing.y = 6.0;
                                    ui.add(egui::Label::new(widgets::txt(&card.title, sans(13.5, Weight::Medium), pal.fg)).truncate());
                                    let tags: Vec<_> = card.tag_ids.iter().filter_map(|t| board.tag(t)).collect();
                                    if !tags.is_empty() {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                                            for t in tags {
                                                widgets::tag_pill(ui, t, Sense::hover());
                                            }
                                        });
                                    }
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        let (m, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), Sense::hover());
                                        ui.painter().circle_stroke(m.center(), 4.0, Stroke::new(1.4, col.map_or(pal.fg_muted, |c| hex(&c.color))));
                                        if let Some(col) = col {
                                            ui.label(widgets::txt(&col.title, meta(10.0), pal.fg_mono));
                                            ui.label(widgets::txt("·", meta(10.0), pal.fg_mono));
                                        }
                                        ui.add(egui::Label::new(widgets::txt(format!("{} · {}", board.name, self.workspace_name), meta(10.0), pal.fg_mono)).truncate());
                                    });
                                });
                                if let Some(due) = card.due_date {
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        let c = widgets::due_color(&pal, due, today);
                                        ui.label(widgets::txt(due.strftime("%b %-d").to_string(), meta(10.0), c));
                                        ui.label(widgets::icon_text(icon::CALENDAR, 11.0, c));
                                    });
                                }
                            });
                        });
                    let rect = r.response.rect;
                    let resp = ui.interact(rect, Id::unique(("task", &card.id)), Sense::click());
                    let t = widgets::hover_t(ui, resp.id, resp.hovered());
                    ui.painter().rect_stroke(rect, crate::theme::R_MD, Stroke::new(1.0, widgets::mix(pal.line, pal.line_strong, t)), StrokeKind::Inside);
                    if resp.clicked() {
                        acts.push(Act::OpenBoard(*bi));
                    }
                }
            });
        });
        self.apply_page_acts(acts);
    }

    /// A card's canvas thumbnail (the one FigCraft stores in the document), cropped to fill
    /// `rect`; a placeholder when there is none.
    fn paint_thumbnail(&mut self, ui: &egui::Ui, rect: Rect, card: &Card) {
        let pal = self.pal;
        let tex = card.canvas_doc.as_ref().and_then(|doc| self.fig.thumbnail(ui.ctx(), &card.id, doc));
        let radius = CornerRadius { nw: R_LG.nw, ne: R_LG.ne, sw: 0, se: 0 };
        ui.painter().rect_filled(rect, radius, pal.app);
        match tex {
            Some(tex) => {
                // Cover: scale to fill, crop the overflow (centred).
                let [w, h] = tex.size().map(|v| v as f32);
                let (rw, rh) = (rect.width(), rect.height());
                let scale = (rw / w).max(rh / h);
                let (u, v) = ((rw / (w * scale)).min(1.0), (rh / (h * scale)).min(1.0));
                let uv = Rect::from_center_size(egui::pos2(0.5, 0.5), egui::vec2(u, v));
                ui.painter().add(egui::epaint::RectShape::filled(rect, radius, Color32::WHITE).with_texture(tex.id(), uv));
            }
            None => widgets::paint_icon(ui, rect.center(), icon::PEN_LINE, 18.0, pal.fg_faint),
        }
    }

    fn apply_page_acts(&mut self, acts: Vec<Act>) {
        for a in acts {
            match a {
                Act::OpenBoard(i) => self.switch_board(i),
                Act::OpenCanvas(i, card) => {
                    self.switch_board(i);
                    self.open_canvas(&card);
                }
                Act::NewBoard => {
                    // Web: 'Untitled Board', then navigate to it.
                    let board = Board::new("Untitled Board");
                    self.edit_boards(|boards, active| {
                        boards.push(board);
                        *active = boards.len() - 1;
                    });
                    self.page = Page::Board;
                    self.expanded.clear();
                    self.card_windows.clear();
                    self.tag_filter.clear();
                }
                Act::Rename(i, name) => self.edit_boards(|boards, _| boards[i].name = name),
                Act::Delete(id) => self.confirm = Some(Confirm::Board(id)),
            }
        }
    }
}
