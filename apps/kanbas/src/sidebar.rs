//! Left navigation (`Sidebar` / `GlobalSidebar`): brand, profile menu, quick
//! nav, the local "Personal" workspace with its boards (drag to reorder,
//! hover rename/delete, tag list that opens the board filtered).

use eframe::egui::{
    self, Color32, CornerRadius, DragAndDrop, Frame, Id, Key, Margin, Rect, Sense, Stroke, TextEdit,
};

use crate::app::{Confirm, KanbasApp, Page};
use crate::model::{BOARD_COLORS, Board};
use crate::theme::{Palette, R_SM, Weight, hex, meta, sans};
use crate::widgets::{self, IconButton, Tone, icon};

#[derive(Clone, Copy)]
struct BoardDrag(usize);

enum RowAction {
    Switch,
    Rename,
    Delete,
    ToggleTags,
    FilterTag(String),
}

fn local_user_name() -> String {
    std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "You".to_owned())
}

fn rows_id() -> Id {
    Id::unique("sidebar-rows")
}

impl KanbasApp {
    pub(crate) fn sidebar(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        ui.spacing_mut().item_spacing.y = 0.0;

        // Workspace row: brand (back to Home) and the profile avatar.
        ui.horizontal(|ui| {
            ui.set_min_height(28.0);
            ui.add_space(4.0);
            let brand = widgets::brand(ui, &pal, 18.0, 13.5);
            let br = ui.interact(brand.rect, Id::unique("brand"), Sense::click());
            if br.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if br.on_hover_text("Home").clicked() {
                self.page = Page::Home;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(4.0);
                self.user_button(ui);
            });
        });
        ui.add_space(12.0);

        // `New board` + search (jumps to Home with the search focused).
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let w = ui.available_width() - 28.0 - 6.0;
            let (r, resp) = ui.allocate_exact_size(egui::vec2(w, 28.0), Sense::click());
            let t = widgets::hover_t(ui, resp.id, resp.hovered());
            ui.painter().rect(r, R_SM, widgets::mix(pal.secondary, pal.secondary_hover, t), Stroke::new(1.0, pal.line_strong), egui::StrokeKind::Inside);
            widgets::paint_icon(ui, egui::pos2(r.left() + 16.0, r.center().y), icon::PEN_LINE, 13.0, pal.fg_secondary);
            let g = ui.painter().layout_no_wrap("New board".into(), sans(13.0, Weight::Medium), pal.fg);
            ui.painter().galley(egui::pos2(r.left() + 30.0, r.center().y - g.size().y / 2.0), g, pal.fg);
            if resp.clicked() {
                self.new_board();
            }
            let (sr, sresp) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), Sense::click());
            let st = widgets::hover_t(ui, sresp.id, sresp.hovered());
            ui.painter().rect(sr, R_SM, widgets::mix(pal.secondary, pal.secondary_hover, st), Stroke::new(1.0, pal.line_strong), egui::StrokeKind::Inside);
            widgets::paint_icon(ui, sr.center(), icon::SEARCH, 13.0, widgets::mix(pal.fg_secondary, pal.fg, st));
            if sresp.on_hover_text("Search boards & tasks  (Ctrl+F)").clicked() {
                self.page = Page::Home;
                self.focus_home_search = true;
            }
        });
        ui.add_space(12.0);

        for (page, ch, label) in [(Page::Home, icon::HOUSE, "Home"), (Page::MyTasks, icon::LIST_TODO, "My tasks")] {
            if nav_item(ui, &pal, ch, label, self.page == page).clicked() {
                self.page = page;
            }
            ui.add_space(1.0);
        }
        ui.add_space(18.0);

        self.workspace_group(ui);
    }

    /// New `Untitled Board`, opened right away (no rename).
    fn new_board(&mut self) {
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

    /// Round avatar; opens a small profile menu (data folder).
    fn user_button(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let name = local_user_name();
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), Sense::click());
        let t = widgets::hover_t(ui, resp.id, resp.hovered());
        if t > 0.0 {
            ui.painter().circle_stroke(rect.center(), 11.5, Stroke::new(1.5, pal.line_strong.gamma_multiply(t)));
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        avatar(ui, &pal, rect.shrink(1.5), &name);

        let mut open_folder = false;
        let mut toggle_theme = false;
        let mut export = false;
        let mut import = false;
        let dark = self.fig.dark(ui.ctx());
        egui::Popup::from_toggle_button_response(&resp.on_hover_text(&name))
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .align(egui::RectAlign::BOTTOM_END)
            .gap(6.0)
            .width(230.0)
            .frame(widgets::popover_frame(&pal).inner_margin(Margin::same(4)))
            .show(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                Frame::new().inner_margin(Margin::same(8)).show(ui, |ui| {
                    ui.set_width(206.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        let (r, _) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), Sense::hover());
                        avatar(ui, &pal, r, &name);
                        ui.vertical(|ui| {
                            ui.label(widgets::txt(&name, sans(13.0, Weight::Semibold), pal.fg));
                            ui.label(widgets::txt("Local profile · this computer", meta(10.0), pal.fg_mono));
                        });
                    });
                });
                let y = ui.cursor().top() + 2.0;
                ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1.0, pal.line));
                ui.add_space(5.0);
                if menu_row(ui, &pal, icon::FILE_TEXT, "Export JSON…").on_hover_text("Save boards and cards to a JSON file").clicked() {
                    export = true;
                }
                if menu_row(ui, &pal, icon::FOLDER_OPEN, "Import JSON…").on_hover_text("Add (or update) boards from a Kanbas JSON file").clicked() {
                    import = true;
                }
                let (ch, label) = if dark { (icon::SUN, "Light theme") } else { (icon::MOON, "Dark theme") };
                if menu_row(ui, &pal, ch, label).clicked() {
                    toggle_theme = true;
                }
                if menu_row(ui, &pal, icon::FOLDER_OPEN, "Open data folder").clicked() {
                    open_folder = true;
                }
            });
        if export {
            self.open_export();
        }
        if import {
            self.import_from_file();
        }
        if toggle_theme {
            // FigCraft's theme preference: the board and the canvas switch together.
            self.fig.set_theme(if dark { "light" } else { "dark" });
        }
        if open_folder {
            let dir = self.data_dir();
            #[cfg(target_os = "windows")]
            let r = std::process::Command::new("explorer").arg(&dir).spawn();
            #[cfg(target_os = "macos")]
            let r = std::process::Command::new("open").arg(&dir).spawn();
            #[cfg(not(any(target_os = "windows", target_os = "macos")))]
            let r = std::process::Command::new("xdg-open").arg(&dir).spawn();
            if let Err(e) = r {
                self.error = Some(format!("Couldn't open {}: {e}", dir.display()));
            }
        }
    }

    /// The local workspace group and its boards.
    fn workspace_group(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let mut add_board = false;

        // Group header: user icon + name (click pencil to rename) + new board.
        let head_rect = Rect::from_min_size(ui.cursor().min, egui::vec2(ui.available_width(), 24.0));
        let head_hover = ui.rect_contains_pointer(head_rect);
        let reveal = ui.ctx().animate_bool_with_time(Id::unique("ws-reveal"), head_hover, 0.15);
        ui.horizontal(|ui| {
            ui.set_min_height(24.0);
            ui.add_space(8.0);
            ui.spacing_mut().item_spacing.x = 6.0;
            let input_id = Id::unique("ws-rename");
            if let Some(buf) = &mut self.rename_workspace {
                let r = ui.add(
                    TextEdit::singleline(buf)
                        .id(input_id)
                        .font(sans(12.0, Weight::Medium))
                        .text_color(pal.fg)
                        .frame(Frame::NONE)
                        .desired_width(ui.available_width() - 10.0),
                );
                ui.painter().hline(r.rect.x_range(), r.rect.bottom(), Stroke::new(1.0, pal.line_focus));
                if std::mem::take(&mut self.focus_request) {
                    r.request_focus();
                    widgets::select_all(ui.ctx(), input_id, buf);
                }
                if r.lost_focus() {
                    let esc = ui.input(|i| i.key_pressed(Key::Escape));
                    let name = buf.trim().to_owned();
                    self.rename_workspace = None;
                    if !esc && !name.is_empty() {
                        self.set_workspace_name(name);
                    }
                }
            } else {
                ui.label(widgets::txt(&self.workspace_name, sans(12.0, Weight::Medium), pal.fg_muted));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(6.0);
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if reveal > 0.0 {
                        ui.scope(|ui| {
                            ui.set_opacity(reveal);
                            if IconButton::new(icon::PLUS, 13.0).tone(Tone::Mono).show(ui, &pal).on_hover_text("New board").clicked() {
                                add_board = true;
                            }
                            if IconButton::new(icon::PENCIL, 11.0).tone(Tone::Mono).show(ui, &pal).on_hover_text("Rename workspace").clicked() {
                                self.rename_workspace = Some(self.workspace_name.clone());
                                self.focus_request = true;
                            }
                        });
                    }
                });
            }
        });
        ui.add_space(2.0);

        // Order with a dragged board previewed at its drop slot.
        let prev_rows: Vec<Rect> = ui.ctx().data(|d| d.get_temp(rows_id())).unwrap_or_default();
        let drag = DragAndDrop::payload::<BoardDrag>(ui.ctx()).map(|p| p.0);
        let mut order: Vec<usize> = (0..self.boards.len()).collect();
        let mut drop_to = None;
        if let (Some(from), Some(p)) = (drag, ui.ctx().pointer_interact_pos())
            && from < order.len()
        {
            let others: Vec<&Rect> = prev_rows.iter().enumerate().filter(|(i, _)| *i != from).map(|(_, r)| r).collect();
            let to = others.iter().filter(|r| r.center().y < p.y).count().min(order.len() - 1);
            order.remove(from);
            order.insert(to, from);
            drop_to = Some(to);
        }

        let mut rename_commit = None;
        let mut start_rename = None;
        let mut ask_delete = None;
        let mut switch_to = None;
        let mut toggle_tags = None;
        let mut filter = None;
        let mut move_board: Option<(usize, usize)> = None;
        let mut recolor: Option<(String, ColorChange)> = None;
        let mut end_color_session = false;
        let mut rows: Vec<Rect> = vec![Rect::NOTHING; self.boards.len()];
        let count = self.boards.len();
        let focus_request = &mut self.focus_request;

        for &i in &order {
            let board = &self.boards[i];
            if let Some((id, buf)) = &mut self.rename_board
                && *id == board.id
            {
                // `px-2.5 py-1.5 bg-raised`; caps bold input, green check, x.
                let r = Frame::new().fill(pal.selected).corner_radius(R_SM).inner_margin(Margin::symmetric(6, 3)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        let input_id = Id::unique(("rename-board", &board.id));
                        let w = ui.available_width() - 44.0;
                        let r = widgets::input_pad(
                            ui,
                            &pal,
                            TextEdit::singleline(buf).id(input_id).font(sans(13.0, Weight::Regular)).desired_width(w - 8.0),
                            Color32::TRANSPARENT,
                            egui::vec2(4.0, 2.0),
                        );
                        if std::mem::take(focus_request) {
                            r.request_focus();
                            widgets::select_all(ui.ctx(), input_id, buf);
                        }
                        let (okr, ok) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), Sense::click());
                        widgets::paint_icon(ui, okr.center(), icon::CHECK, 13.0, pal.success);
                        let cancel = IconButton::new(icon::X, 13.0).tone(Tone::Mono).show(ui, &pal);
                        let esc = ui.input(|i| i.key_pressed(Key::Escape));
                        // Focus is lost on mouse-down, before the click lands,
                        // so decide by what the pointer is over.
                        if r.lost_focus() || ok.clicked() || cancel.clicked() {
                            let keep = !esc && !cancel.hovered();
                            rename_commit = Some((id.clone(), keep.then(|| buf.trim().to_owned())));
                        }
                    });
                });
                rows[i] = r.response.rect;
                ui.add_space(1.0);
                continue;
            }

            let selected = self.page == Page::Board && i == self.active;
            let mark = hex(board.mark_color());
            let tags_open = self.sidebar_tags_open.contains(&board.id);
            let dragging = drag == Some(i);
            let (rect, actions, resp, mark_resp) = board_row(ui, &pal, board, i, mark, selected, tags_open, count > 1, dragging);
            let (change, picker_open) = board_color_picker(ui, &pal, board, &mark_resp);
            if let Some(change) = change {
                recolor = Some((board.id.clone(), change));
            }
            if !picker_open && self.color_session.as_deref() == Some(format!("board:{}", board.id).as_str()) {
                end_color_session = true;
            }
            rows[i] = rect;
            for a in actions {
                match a {
                    RowAction::Switch => switch_to = Some(i),
                    RowAction::Rename => start_rename = Some((board.id.clone(), board.name.clone())),
                    RowAction::Delete => ask_delete = Some(board.id.clone()),
                    RowAction::ToggleTags => toggle_tags = Some(board.id.clone()),
                    RowAction::FilterTag(t) => filter = Some((i, t)),
                }
            }
            resp.context_menu(|ui| {
                if ui.button("Rename").clicked() {
                    start_rename = Some((board.id.clone(), board.name.clone()));
                }
                if ui.add_enabled(i > 0, egui::Button::new("Move up")).clicked() {
                    move_board = Some((i, i - 1));
                }
                if ui.add_enabled(i + 1 < count, egui::Button::new("Move down")).clicked() {
                    move_board = Some((i, i + 1));
                }
                ui.separator();
                if ui.add_enabled(count > 1, egui::Button::new(widgets::txt("Delete board", sans(13.0, Weight::Regular), pal.danger))).clicked() {
                    ask_delete = Some(board.id.clone());
                }
            });
            ui.add_space(1.0);
        }
        // Store rows in board order (not preview order) for next frame.
        ui.ctx().data_mut(|d| d.insert_temp(rows_id(), rows));

        if let (Some(from), Some(to)) = (drag, drop_to)
            && ui.input(|i| i.pointer.primary_released())
            && from != to
        {
            move_board = Some((from, to));
        }

        if add_board {
            self.new_board();
        }
        if let Some(i) = switch_to {
            self.switch_board(i);
        }
        if let Some((i, tag)) = filter {
            self.switch_board(i);
            self.tag_filter.clear();
            self.tag_filter.insert(tag);
        }
        if let Some(id) = toggle_tags
            && !self.sidebar_tags_open.remove(&id)
        {
            self.sidebar_tags_open.insert(id);
        }
        if let Some(r) = start_rename {
            self.rename_board = Some(r);
            self.focus_request = true;
        }
        if let Some((id, name)) = rename_commit {
            self.rename_board = None;
            if let Some(name) = name.filter(|n| !n.is_empty())
                && let Some(i) = self.boards.iter().position(|b| b.id == id)
                && self.boards[i].name != name
            {
                self.edit_boards(|boards, _| boards[i].name = name);
            }
        }
        if let Some((from, to)) = move_board {
            self.edit_boards(|boards, active| {
                let active_id = boards[*active].id.clone();
                let b = boards.remove(from);
                boards.insert(to.min(boards.len()), b);
                *active = boards.iter().position(|b| b.id == active_id).unwrap_or(0);
            });
        }
        if let Some(id) = ask_delete
            && count > 1
        {
            self.confirm = Some(Confirm::Board(id));
        }
        if end_color_session {
            self.color_session = None;
        }
        if let Some((id, change)) = recolor {
            self.recolor_board(&id, change);
        }
    }

    /// Set a board's colour mark. Dragging in the colour wheel is one undo step.
    fn recolor_board(&mut self, id: &str, change: ColorChange) {
        let (color, live) = match change {
            ColorChange::Set(c) => (c, false),
            ColorChange::Live(c) => (Some(c), true),
        };
        let session = format!("board:{id}");
        if !live || self.color_session.as_deref() != Some(session.as_str()) {
            self.checkpoint();
        }
        self.color_session = live.then_some(session);
        if let Some(b) = self.boards.iter_mut().find(|b| b.id == id) {
            b.color = color;
            self.dirty.insert(b.id.clone());
            self.last_change = Some(std::time::Instant::now());
        }
    }
}

/// A colour picked for a board: a preset or Automatic (`None`), or a live change from the wheel.
enum ColorChange {
    Set(Option<String>),
    Live(String),
}

/// The board colour popover, opened from a row's colour mark: the palette, a custom colour
/// (wheel + hex) and Automatic (the colour picked from the board's id). Also says whether it is open.
fn board_color_picker(ui: &mut egui::Ui, pal: &Palette, board: &Board, anchor: &egui::Response) -> (Option<ColorChange>, bool) {
    let popup_id = Id::unique(("board-color", &board.id));
    let wheel_id = popup_id.with("wheel");
    let hex_id = popup_id.with("hex");
    let mut out = None;
    let mut close = false;
    let shown = egui::Popup::from_toggle_button_response(anchor)
        .id(popup_id)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .align(egui::RectAlign::BOTTOM_START)
        .gap(6.0)
        .frame(widgets::popover_frame(pal).inner_margin(Margin::same(10)))
        .show(|ui| {
            let mut wheel = ui.ctx().data(|d| d.get_temp::<bool>(wheel_id)).unwrap_or(false);
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 8.0);
            ui.label(widgets::txt("Board color", sans(12.0, Weight::Medium), pal.fg_muted));
            ui.horizontal(|ui| {
                for c in BOARD_COLORS {
                    let selected = board.color.as_deref().is_some_and(|x| x.eq_ignore_ascii_case(c));
                    if widgets::swatch(ui, pal, hex(c), 18.0, selected, false).clicked() {
                        if !selected {
                            out = Some(ColorChange::Set(Some(c.to_owned())));
                        }
                        close = true;
                    }
                }
                // Pipette: a custom colour.
                let (r, pr) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), Sense::click());
                let t = widgets::hover_t(ui, pr.id, pr.hovered());
                let (fill, fg) = if wheel { (pal.accent_soft, pal.fg) } else { (pal.inset, widgets::mix(pal.fg_muted, pal.fg, t)) };
                ui.painter().rect_filled(r, R_SM, fill);
                widgets::paint_icon(ui, r.center(), icon::PIPETTE, 10.0, fg);
                if pr.on_hover_text("Custom color").clicked() {
                    wheel = !wheel;
                    ui.ctx().data_mut(|d| d.insert_temp(hex_id, board.mark_color().trim_start_matches('#').to_uppercase()));
                }
            });
            if wheel {
                let mut color = hex(board.mark_color());
                ui.spacing_mut().slider_width = 160.0;
                if egui::color_picker::color_picker_color32(ui, &mut color, egui::color_picker::Alpha::Opaque) {
                    let s = format!("#{:02X}{:02X}{:02X}", color.r(), color.g(), color.b());
                    ui.ctx().data_mut(|d| d.insert_temp(hex_id, s[1..].to_owned()));
                    out = Some(ColorChange::Live(s));
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(widgets::txt("#", sans(12.0, Weight::Regular), pal.fg_mono));
                    let mut h: String = ui.ctx().data(|d| d.get_temp(hex_id)).unwrap_or_default();
                    let r = widgets::input_pad(
                        ui,
                        pal,
                        TextEdit::singleline(&mut h).font(sans(12.5, Weight::Regular)).char_limit(6).desired_width(70.0),
                        pal.inset,
                        egui::vec2(6.0, 4.0),
                    );
                    if r.changed() {
                        h = h.to_uppercase();
                        if h.len() == 6 && u32::from_str_radix(&h, 16).is_ok() {
                            out = Some(ColorChange::Live(format!("#{h}")));
                        }
                    }
                    ui.ctx().data_mut(|d| d.insert_temp(hex_id, h));
                    if widgets::TextButton::primary(pal, None, "Done").pad(10.0, 4.0).show(ui).clicked() {
                        close = true;
                    }
                });
            }
            let auto = board.color.is_none();
            let label = if auto { "Automatic (current)" } else { "Automatic" };
            if widgets::TextButton::link(pal, auto.then_some(icon::CHECK), label, Tone::Muted)
                .icon_gap(4.0)
                .show(ui)
                .on_hover_text("A colour picked from the board itself")
                .clicked()
            {
                if !auto {
                    out = Some(ColorChange::Set(None));
                }
                close = true;
            }
            ui.ctx().data_mut(|d| d.insert_temp(wheel_id, wheel));
        });
    if close {
        egui::Popup::close_id(ui.ctx(), popup_id);
    }
    let open = shown.is_some() && !close;
    if !open {
        ui.ctx().data_mut(|d| d.insert_temp(wheel_id, false));
    }
    (out, open)
}

fn avatar(ui: &egui::Ui, pal: &Palette, rect: Rect, name: &str) {
    ui.painter().circle_filled(rect.center(), rect.width() / 2.0, pal.yellow);
    let initial = name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "U".into());
    let ink = hex("#141518");
    let g = ui.painter().layout_no_wrap(initial, sans(rect.height() * 0.5, Weight::Semibold), ink);
    ui.painter().galley(rect.center() - g.size() / 2.0, g, ink);
}

/// `Home`, `My tasks`: 28px row, icon + label, hover and selected fills.
fn nav_item(ui: &mut egui::Ui, pal: &Palette, ch: char, label: &str, selected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 28.0), Sense::click());
    let t = widgets::hover_t(ui, resp.id, resp.hovered() && !selected);
    if selected {
        ui.painter().rect_filled(rect, R_SM, pal.selected);
    } else if t > 0.0 {
        ui.painter().rect_filled(rect, R_SM, pal.hover.gamma_multiply(t));
    }
    let color = if selected { pal.fg } else { widgets::mix(pal.fg_secondary, pal.fg, t) };
    let icon_color = if selected { pal.fg } else { pal.fg_muted };
    widgets::paint_icon(ui, egui::pos2(rect.left() + 16.0, rect.center().y), ch, 14.0, icon_color);
    let g = ui.painter().layout_no_wrap(label.to_owned(), sans(13.0, Weight::Medium), color);
    ui.painter().galley(egui::pos2(rect.left() + 32.0, rect.center().y - g.size().y / 2.0), g, color);
    resp
}

fn menu_row(ui: &mut egui::Ui, pal: &Palette, ch: char, label: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(222.0, 30.0), Sense::click());
    let t = widgets::hover_t(ui, resp.id, resp.hovered());
    if t > 0.0 {
        ui.painter().rect_filled(rect, R_SM, pal.hover.gamma_multiply(t));
    }
    let c = widgets::mix(pal.fg_secondary, pal.fg, t);
    widgets::paint_icon(ui, egui::pos2(rect.left() + 16.0, rect.center().y), ch, 14.0, c);
    let g = ui.painter().layout_no_wrap(label.to_owned(), sans(13.0, Weight::Regular), c);
    ui.painter().galley(egui::pos2(rect.left() + 32.0, rect.center().y - g.size().y / 2.0), g, c);
    resp
}

/// `BoardRow` (`px-2.5 py-2.5`, 40px): grip (fades in), colour mark,
/// uppercase name, tag chevron (rotates), pencil/trash (fade in, space
/// always reserved); below it the animated tag list.
#[allow(clippy::too_many_arguments)]
fn board_row(
    ui: &mut egui::Ui,
    pal: &Palette,
    board: &Board,
    index: usize,
    mark: Color32,
    selected: bool,
    tags_open: bool,
    can_delete: bool,
    dragging: bool,
) -> (Rect, Vec<RowAction>, egui::Response, egui::Response) {
    let mut out = Vec::new();
    let height = 28.0;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), Sense::click());
    let hovered = ui.rect_contains_pointer(rect);
    let reveal = ui.ctx().animate_bool_with_time(resp.id.with("reveal"), hovered, 0.15);
    let ht = widgets::hover_t(ui, resp.id, hovered && !selected);
    let opacity = if dragging { 0.5 } else { 1.0 };
    if selected {
        ui.painter().rect_filled(rect, R_SM, pal.selected.gamma_multiply(opacity));
    } else if ht > 0.0 {
        ui.painter().rect_filled(rect, R_SM, pal.hover.gamma_multiply(ht * opacity));
    }

    // Grip (drag handle): `-ml-1`, 13px, fades in.
    let grip = Rect::from_center_size(egui::pos2(rect.left() + 9.0, rect.center().y), egui::vec2(12.0, 20.0));
    let gr = ui.interact(grip, Id::unique(("board-grip", &board.id)), Sense::drag());
    let gt = widgets::hover_t(ui, gr.id, gr.hovered() || gr.dragged());
    let ga = reveal.max(if gr.dragged() { 1.0 } else { 0.0 });
    if ga > 0.0 {
        widgets::paint_icon(ui, grip.center(), icon::GRIP, 11.0, widgets::mix(pal.fg_faint, pal.fg, gt).gamma_multiply(ga * opacity));
    }
    if gr.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
    if gr.dragged() {
        DragAndDrop::set_payload(ui.ctx(), BoardDrag(index));
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }

    let m = Rect::from_min_size(egui::pos2(rect.left() + 20.0, rect.center().y - 5.0), egui::vec2(10.0, 10.0));
    // The mark opens the board's colour picker (it grows a little on hover).
    let mark_resp = ui.interact(m.expand(4.0), resp.id.with("mark"), Sense::click());
    let mt = widgets::hover_t(ui, mark_resp.id, mark_resp.hovered());
    ui.painter().rect_filled(m.expand(mt), CornerRadius::same(3), mark.gamma_multiply(opacity));
    if mt > 0.0 {
        ui.painter().rect_stroke(m.expand(mt + 2.0), CornerRadius::same(4), Stroke::new(1.0, pal.line_strong.gamma_multiply(mt)), egui::StrokeKind::Outside);
    }
    let mark_resp = mark_resp.on_hover_text("Board color");

    let has_tags = !board.tags.is_empty();
    // Right side, always laid out: [chevron?][pencil][trash?].
    let icons_w = 18.0 * if can_delete { 2.0 } else { 1.0 } + 2.0;
    let chev_w = if has_tags { 20.0 } else { 0.0 };
    let font = sans(13.0, Weight::Regular);
    let color = if selected { pal.fg } else { widgets::mix(pal.fg_secondary, pal.fg, ht) };
    let text_rect = Rect::from_min_max(egui::pos2(m.right() + 9.0, rect.top()), egui::pos2(rect.right() - 8.0 - icons_w - chev_w, rect.bottom()));
    let mut job = egui::text::LayoutJob::default();
    widgets::txt(&board.name, font, color.gamma_multiply(opacity)).append_to(&mut job, ui.style(), egui::FontSelection::Default, egui::Align::Center);
    job.wrap = egui::text::TextWrapping::truncate_at_width(text_rect.width().max(10.0));
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    ui.painter().galley(egui::pos2(text_rect.left(), rect.center().y - galley.size().y / 2.0), galley, color);

    let mut x = rect.right() - 10.0 - 9.0;
    let mut tiny = |ui: &mut egui::Ui, ch: char, danger: bool, tip: &str, alpha: f32| -> bool {
        let r = Rect::from_center_size(egui::pos2(x, rect.center().y), egui::vec2(18.0, 18.0));
        x -= 20.0;
        if alpha <= 0.0 {
            return false;
        }
        let ir = ui.interact(r, resp.id.with(ch), Sense::click());
        let t = widgets::hover_t(ui, ir.id, ir.hovered());
        let c = widgets::mix(pal.fg_mono, if danger { pal.danger } else { pal.fg }, t).gamma_multiply(alpha);
        widgets::paint_icon(ui, r.center(), ch, 12.0, c);
        ir.on_hover_text(tip).clicked()
    };
    if can_delete && tiny(ui, icon::TRASH, true, "Delete board", reveal) {
        out.push(RowAction::Delete);
    }
    if tiny(ui, icon::PENCIL, false, "Rename board", reveal) {
        out.push(RowAction::Rename);
    }
    if has_tags {
        // ChevronDown 13, `rotate-180` over 200ms.
        let r = Rect::from_center_size(egui::pos2(x, rect.center().y), egui::vec2(18.0, 18.0));
        let ir = ui.interact(r, resp.id.with("chev"), Sense::click());
        let t = widgets::hover_t(ui, ir.id, ir.hovered());
        let turn = ui.ctx().animate_bool_with_time(resp.id.with("chev-rot"), tags_open, 0.2);
        widgets::paint_chevron(ui, r.center(), 13.0, turn * std::f32::consts::PI, widgets::mix(pal.fg_mono, pal.fg, t));
        if ir.on_hover_text(if tags_open { "Hide tags" } else { "Show tags" }).clicked() {
            out.push(RowAction::ToggleTags);
        }
    }

    if resp.hovered() && !dragging {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if resp.clicked() {
        out.push(RowAction::Switch);
    }
    if resp.double_clicked() {
        out.push(RowAction::Rename);
    }

    let mut full = rect;
    if has_tags {
        // Tag dropdown (`grid-rows` 200ms): click a tag to open the board filtered.
        let shown = widgets::collapsible(ui, resp.id.with("tags"), tags_open, |ui| {
            Frame::new()
                .inner_margin(Margin { left: 20, right: 8, top: 4, bottom: 6 })
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                        for tag in &board.tags {
                            if widgets::tag_pill(ui, tag, Sense::click()).on_hover_text(format!("Filter by {}", tag.label)).clicked() {
                                out.push(RowAction::FilterTag(tag.id.clone()));
                            }
                        }
                    });
                })
                .response
                .rect
        });
        if let Some(r) = shown {
            full = full.union(r);
        }
    }
    (full, out, resp, mark_resp)
}
