//! My tasks: every card from every board, as a to-do list.
//!
//! Grouped by board (each under its name, large, with its colour and progress) or by when it is
//! due (overdue, today, this week, later, no date). A task's box ticks it off (struck through,
//! here and on its board); Clear takes it off this list without touching its board, and the
//! cleared ones can be shown and restored at the bottom. Clicking a task opens its card.

use std::collections::HashSet;

use eframe::egui::{self, Color32, CornerRadius, Id, Margin, Rect, Sense, Stroke, StrokeKind};
use jiff::civil::Date;

use crate::app::KanbasApp;
use crate::db::Db;
use crate::model::{Board, Card, Column, today};
use crate::theme::{Palette, R_MD, R_SM, Weight, hex, meta, sans};
use crate::widgets::{self, TextButton, Tone, icon};

const GROUP_SETTING: &str = "tasks_group";
const HIDE_DONE_SETTING: &str = "tasks_hide_done";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum TasksGroup {
    Board,
    Date,
}

/// How My tasks is shown (grouping and "hide done" are kept in the settings).
pub(crate) struct TasksView {
    group: TasksGroup,
    hide_done: bool,
    show_cleared: bool,
    query: String,
    /// Boards folded away (by id).
    collapsed: HashSet<String>,
    /// Ctrl+F: focus the search box.
    pub(crate) focus_search: bool,
}

impl TasksView {
    pub(crate) fn load(db: &Db) -> Self {
        let get = |k: &str| db.setting(k).ok().flatten();
        Self {
            group: if get(GROUP_SETTING).as_deref() == Some("date") { TasksGroup::Date } else { TasksGroup::Board },
            hide_done: get(HIDE_DONE_SETTING).as_deref() == Some("1"),
            show_cleared: false,
            query: String::new(),
            collapsed: HashSet::new(),
            focus_search: false,
        }
    }
}

/// When a task is due, as the date grouping sections it (in this order).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum When {
    Overdue,
    Today,
    Week,
    Later,
    NoDate,
    Done,
}

impl When {
    fn of(card: &Card, today: Date) -> Self {
        if card.done {
            return Self::Done;
        }
        match card.due_date {
            None => Self::NoDate,
            Some(d) if d < today => Self::Overdue,
            Some(d) if d == today => Self::Today,
            Some(d) if (d - today).get_days() <= 7 => Self::Week,
            Some(_) => Self::Later,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Overdue => "Overdue",
            Self::Today => "Today",
            Self::Week => "Next 7 days",
            Self::Later => "Later",
            Self::NoDate => "No due date",
            Self::Done => "Done",
        }
    }
}

/// A card on the list, with where it is.
struct Task<'a> {
    bi: usize,
    board: &'a Board,
    card: &'a Card,
    column: Option<&'a Column>,
    /// Column position, then place in the board (the board's own order).
    order: (usize, usize),
}

impl Task<'_> {
    /// Open first, soonest due first (no date last), then in board order; done last.
    fn sort_key(&self) -> (bool, bool, Option<Date>, usize, (usize, usize)) {
        (self.card.done, self.card.due_date.is_none(), self.card.due_date, self.bi, self.order)
    }
}

enum Act {
    Toggle(String),
    Clear(Vec<String>),
    Restore(String),
    Open(usize, String),
    OpenBoard(usize),
    Fold(String),
    Group(TasksGroup),
    HideDone(bool),
}

fn matches(task: &Task, q: &str) -> bool {
    if q.is_empty() {
        return true;
    }
    let c = task.card;
    c.title.to_lowercase().contains(q)
        || c.description.to_lowercase().contains(q)
        || task.board.name.to_lowercase().contains(q)
        || c.tag_ids.iter().filter_map(|t| task.board.tag(t)).any(|t| t.label.to_lowercase().contains(q))
}

impl KanbasApp {
    pub(crate) fn my_tasks_page(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let today = today();
        let mut acts = Vec::new();
        ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);

        // Every card, with where it is.
        let all: Vec<Task> = self
            .boards
            .iter()
            .enumerate()
            .flat_map(|(bi, board)| {
                board.cards.iter().enumerate().map(move |(ci, card)| {
                    let col = board.columns.iter().position(|c| c.id == card.column_id);
                    Task { bi, board, card, column: col.map(|i| &board.columns[i]), order: (col.unwrap_or(usize::MAX), ci) }
                })
            })
            .collect();
        let q = self.tasks.query.trim().to_lowercase();
        let listed: Vec<&Task> = all.iter().filter(|t| !t.card.cleared && matches(t, &q)).collect();
        let cleared: Vec<&Task> = all.iter().filter(|t| t.card.cleared && matches(t, &q)).collect();
        let open = listed.iter().filter(|t| !t.card.done).count();
        let overdue = listed.iter().filter(|t| When::of(t.card, today) == When::Overdue).count();
        let done_ids: Vec<String> = listed.iter().filter(|t| t.card.done).map(|t| t.card.id.clone()).collect();

        // Top bar: title and counts; search, grouping, hide done, clear done.
        let (bar, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 52.0), Sense::hover());
        ui.painter().rect_filled(bar, CornerRadius::ZERO, pal.header);
        ui.painter().hline(bar.x_range(), bar.bottom() - 0.5, Stroke::new(1.0, pal.line));
        let inner = Rect::from_min_max(bar.min + egui::vec2(16.0, 10.0), bar.max - egui::vec2(16.0, 10.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.label(widgets::txt("My tasks", sans(14.0, Weight::Semibold), pal.fg));
            let mut summary = format!("{open} open");
            if overdue > 0 {
                summary.push_str(&format!(" · {overdue} overdue"));
            }
            summary.push_str(&format!(" · {} done", done_ids.len()));
            ui.label(widgets::txt(summary, sans(12.5, Weight::Regular), if overdue > 0 { pal.fg_secondary } else { pal.fg_muted }));

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let n = done_ids.len();
                let label = if n > 0 { format!("Clear done ({n})") } else { "Clear done".to_owned() };
                if TextButton::secondary(&pal, Some(icon::X), &label)
                    .icon_size(11.0)
                    .pad(9.0, 4.0)
                    .enabled(n > 0)
                    .show(ui)
                    .on_hover_text("Take the ticked-off tasks off this list (they stay on their boards)")
                    .clicked()
                {
                    acts.push(Act::Clear(done_ids.clone()));
                }
                if check_label(ui, &pal, self.tasks.hide_done, "Hide done").clicked() {
                    acts.push(Act::HideDone(!self.tasks.hide_done));
                }
                if let Some(g) = segmented(ui, &pal, self.tasks.group, &[(TasksGroup::Date, "By date"), (TasksGroup::Board, "By board")]) {
                    acts.push(Act::Group(g));
                }
                let search_id = Id::unique("tasks-search");
                let r = widgets::search_field(ui, &pal, search_id, &mut self.tasks.query, "Filter tasks…", 190.0);
                if std::mem::take(&mut self.tasks.focus_search) {
                    r.request_focus();
                }
            });
        });

        let view = &self.tasks;
        egui::ScrollArea::vertical().id_salt("my-tasks").auto_shrink(false).show(ui, |ui| {
            column(ui, 860.0, |ui| {
                if all.is_empty() {
                    empty(ui, &pal, "Nothing here yet.", "Cards from all your boards show up here as a to-do list.");
                    return;
                }
                if listed.is_empty() && cleared.is_empty() {
                    empty(ui, &pal, "No tasks match.", "Try another word, or clear the filter.");
                    return;
                }
                let shown = |t: &&&Task| !(view.hide_done && t.card.done);
                match view.group {
                    TasksGroup::Board => {
                        let mut first = true;
                        for (bi, board) in self.boards.iter().enumerate() {
                            let mut tasks: Vec<&&Task> = listed.iter().filter(|t| t.bi == bi).collect();
                            if tasks.is_empty() {
                                continue;
                            }
                            tasks.sort_by_key(|t| t.sort_key());
                            let done = tasks.iter().filter(|t| t.card.done).count();
                            let folded = view.collapsed.contains(&board.id);
                            if !first {
                                ui.add_space(28.0);
                            }
                            first = false;
                            board_header(ui, &pal, board, bi, (done, tasks.len()), folded, &mut acts);
                            if folded {
                                continue;
                            }
                            ui.add_space(10.0);
                            let visible: Vec<&&Task> = tasks.into_iter().filter(shown).collect();
                            if visible.is_empty() {
                                ui.label(widgets::txt("All done here.", sans(12.5, Weight::Regular), pal.fg_muted));
                            }
                            for t in visible {
                                task_row(ui, &pal, t, false, today, false, &mut acts);
                                ui.add_space(6.0);
                            }
                        }
                    }
                    TasksGroup::Date => {
                        let mut first = true;
                        for when in [When::Overdue, When::Today, When::Week, When::Later, When::NoDate, When::Done] {
                            if when == When::Done && view.hide_done {
                                continue;
                            }
                            let mut tasks: Vec<&&Task> = listed.iter().filter(|t| When::of(t.card, today) == when).collect();
                            if tasks.is_empty() {
                                continue;
                            }
                            tasks.sort_by_key(|t| t.sort_key());
                            if !first {
                                ui.add_space(24.0);
                            }
                            first = false;
                            let color = if when == When::Overdue { pal.danger } else { pal.fg };
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                ui.label(widgets::txt(when.title(), sans(17.0, Weight::Semibold), color));
                                ui.label(widgets::txt(tasks.len().to_string(), sans(13.0, Weight::Regular), pal.fg_muted));
                            });
                            ui.add_space(10.0);
                            for t in tasks {
                                task_row(ui, &pal, t, true, today, false, &mut acts);
                                ui.add_space(6.0);
                            }
                        }
                        if listed.iter().all(|t| t.card.done) && view.hide_done && !listed.is_empty() {
                            empty(ui, &pal, "Nothing left to do.", "Every task on the list is ticked off.");
                        }
                    }
                }

                // Taken off the list: shown on demand, each can come back.
                if !cleared.is_empty() {
                    ui.add_space(28.0);
                    let y = ui.cursor().top();
                    ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1.0, pal.line));
                    ui.add_space(12.0);
                    let n = cleared.len();
                    let label = format!("{n} cleared task{} · {}", if n == 1 { "" } else { "s" }, if view.show_cleared { "Hide" } else { "Show" });
                    if TextButton::link(&pal, None, &label, Tone::Muted).show(ui).clicked() {
                        // Toggled after the frame (the view is borrowed here).
                        ui.ctx().data_mut(|d| d.insert_temp(Id::unique("tasks-toggle-cleared"), true));
                    }
                    if view.show_cleared {
                        ui.add_space(10.0);
                        let mut cleared = cleared.clone();
                        cleared.sort_by_key(|t| t.sort_key());
                        for t in cleared {
                            task_row(ui, &pal, t, true, today, true, &mut acts);
                            ui.add_space(6.0);
                        }
                    }
                }
            });
        });
        if ui.ctx().data_mut(|d| d.remove_temp::<bool>(Id::unique("tasks-toggle-cleared"))).unwrap_or(false) {
            self.tasks.show_cleared = !self.tasks.show_cleared;
        }
        self.apply_task_acts(acts);
    }

    fn apply_task_acts(&mut self, acts: Vec<Act>) {
        for a in acts {
            match a {
                Act::Toggle(id) => self.edit_cards(&[id], |c| c.done = !c.done),
                Act::Clear(ids) => {
                    let n = ids.len();
                    self.edit_cards(&ids, |c| c.cleared = true);
                    self.notify(format!("Cleared {n} task{} from My tasks (Ctrl+Z to undo)", if n == 1 { "" } else { "s" }));
                }
                Act::Restore(id) => self.edit_cards(&[id], |c| c.cleared = false),
                Act::Open(bi, id) => {
                    self.switch_board(bi);
                    self.open_card_window(id);
                }
                Act::OpenBoard(bi) => self.switch_board(bi),
                Act::Fold(id) => {
                    if !self.tasks.collapsed.remove(&id) {
                        self.tasks.collapsed.insert(id);
                    }
                }
                Act::Group(g) => {
                    self.tasks.group = g;
                    let v = if g == TasksGroup::Date { "date" } else { "board" };
                    if let Err(e) = self.db.set_setting(GROUP_SETTING, v) {
                        self.error = Some(format!("Couldn't save the setting: {e:#}"));
                    }
                }
                Act::HideDone(h) => {
                    self.tasks.hide_done = h;
                    if let Err(e) = self.db.set_setting(HIDE_DONE_SETTING, if h { "1" } else { "0" }) {
                        self.error = Some(format!("Couldn't save the setting: {e:#}"));
                    }
                }
            }
        }
    }
}

/// Centred column of at most `max_w`.
fn column(ui: &mut egui::Ui, max_w: f32, add: impl FnOnce(&mut egui::Ui)) {
    let avail = ui.available_width();
    let w = (avail - 48.0).min(max_w);
    ui.horizontal(|ui| {
        ui.add_space((avail - w) / 2.0);
        ui.vertical(|ui| {
            ui.set_width(w);
            ui.add_space(28.0);
            add(ui);
            ui.add_space(40.0);
        });
    });
}

fn empty(ui: &mut egui::Ui, pal: &Palette, title: &str, sub: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space(80.0);
        ui.label(widgets::icon_text(icon::LIST_TODO, 26.0, pal.fg_faint));
        ui.add_space(12.0);
        ui.label(widgets::txt(title, sans(16.0, Weight::Regular), pal.fg_muted));
        ui.add_space(10.0);
        ui.label(widgets::txt(sub, meta(11.0), pal.fg_mono));
        ui.add_space(80.0);
    });
}

/// A board's section header: fold chevron, colour mark, name (large), "3 of 7 done", a progress
/// bar in the board's colour, and Open board.
fn board_header(ui: &mut egui::Ui, pal: &Palette, board: &Board, bi: usize, (done, total): (usize, usize), folded: bool, acts: &mut Vec<Act>) {
    let color = hex(board.mark_color());
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), Sense::click());
    let t = widgets::hover_t(ui, resp.id, resp.hovered());
    let cy = rect.center().y;
    let turn = ui.ctx().animate_bool_with_time(resp.id.with("fold"), folded, 0.15);
    widgets::paint_chevron(ui, egui::pos2(rect.left() + 7.0, cy), 13.0, -turn * std::f32::consts::FRAC_PI_2, widgets::mix(pal.fg_mono, pal.fg, t));
    let mark = Rect::from_center_size(egui::pos2(rect.left() + 27.0, cy), egui::vec2(14.0, 14.0));
    ui.painter().rect_filled(mark, CornerRadius::same(4), color);
    let name = ui.painter().layout_no_wrap(board.name.clone(), sans(20.0, Weight::Semibold), pal.fg);
    let name_w = name.size().x;
    let name_h = name.size().y;
    ui.painter().galley(egui::pos2(mark.right() + 10.0, cy - name_h / 2.0), name, pal.fg);
    let count = ui.painter().layout_no_wrap(format!("{done} of {total} done"), sans(12.5, Weight::Regular), pal.fg_muted);
    let ch = count.size().y;
    ui.painter().galley(egui::pos2(mark.right() + 10.0 + name_w + 12.0, cy - ch / 2.0 + 1.0), count, pal.fg_muted);

    // Open board: on the right, brighter on hover.
    let open_r = Rect::from_min_size(egui::pos2(rect.right() - 96.0, cy - 12.0), egui::vec2(96.0, 24.0));
    let open = ui.interact(open_r, resp.id.with("open"), Sense::click());
    let ot = widgets::hover_t(ui, open.id, open.hovered());
    let oc = widgets::mix(pal.fg_mono, pal.fg, ot.max(t * 0.5));
    let og = ui.painter().layout_no_wrap("Open board".to_owned(), sans(12.0, Weight::Medium), oc);
    let gx = open_r.right() - og.size().x;
    let gy = cy - og.size().y / 2.0;
    widgets::paint_icon(ui, egui::pos2(gx - 10.0, cy), icon::EXTERNAL, 11.0, oc);
    ui.painter().galley(egui::pos2(gx, gy), og, oc);
    if open.hovered() || resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if open.clicked() {
        acts.push(Act::OpenBoard(bi));
    } else if resp.clicked() {
        acts.push(Act::Fold(board.id.clone()));
    }
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{}, {done} of {total} done", board.name)));

    // Progress.
    ui.add_space(6.0);
    let (bar, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 4.0), Sense::hover());
    ui.painter().rect_filled(bar, CornerRadius::same(2), pal.inset);
    if total > 0 && done > 0 {
        let w = bar.width() * done as f32 / total as f32;
        ui.painter().rect_filled(Rect::from_min_size(bar.min, egui::vec2(w, bar.height())), CornerRadius::same(2), color);
    }
}

/// One task: tick box, title (struck through when done), where it is, tags and checklist, due
/// date; on hover, Clear (or Restore for a cleared one). Clicking the rest opens the card.
fn task_row(ui: &mut egui::Ui, pal: &Palette, task: &Task, show_board: bool, today: Date, cleared: bool, acts: &mut Vec<Act>) {
    let card = task.card;
    let id = Id::unique(("task", &card.id));
    let was_hovered = ui.ctx().data(|d| d.get_temp::<bool>(id.with("hover"))).unwrap_or(false);
    let ht = widgets::hover_t(ui, id, was_hovered);
    let fade = if cleared { 0.55 } else { 1.0 };
    let mut tick_r = Rect::NOTHING;
    let mut side_r = Rect::NOTHING;

    let frame = egui::Frame::new()
        .fill(widgets::mix(pal.raised, pal.secondary, ht * 0.6))
        .corner_radius(R_MD)
        .inner_margin(Margin { left: 12, right: 12, top: 10, bottom: 10 })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                // Tick box.
                let (r, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), Sense::hover());
                tick_r = r.expand(5.0);
                let over = ui.rect_contains_pointer(tick_r);
                if over && !card.done {
                    ui.painter().rect_filled(r.shrink(1.0), CornerRadius::same(4), pal.hover);
                }
                widgets::filter_box(ui, pal, r, card.done);

                // Right side: due date and Clear/Restore.
                let side_w = 112.0;
                ui.vertical(|ui| {
                    ui.set_width((ui.available_width() - side_w).max(60.0));
                    ui.spacing_mut().item_spacing.y = 5.0;
                    let title =
                        widgets::txt(&card.title, sans(13.5, Weight::Medium), if card.done { pal.fg_muted } else { pal.fg }.gamma_multiply(fade));
                    let title = if card.done { title.strikethrough() } else { title };
                    ui.add(egui::Label::new(title).truncate());
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                        if show_board {
                            let (m, _) = ui.allocate_exact_size(egui::vec2(9.0, 9.0), Sense::hover());
                            ui.painter().rect_filled(m, CornerRadius::same(2), hex(task.board.mark_color()).gamma_multiply(fade));
                            ui.label(widgets::txt(&task.board.name, meta(10.5), pal.fg_secondary.gamma_multiply(fade)));
                            ui.label(widgets::txt("·", meta(10.5), pal.fg_mono));
                        }
                        let (m, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), Sense::hover());
                        let col_color = task.column.map_or(pal.fg_muted, |c| hex(&c.color));
                        ui.painter().circle_stroke(m.center(), 4.0, Stroke::new(1.4, col_color.gamma_multiply(fade)));
                        ui.label(widgets::txt(task.column.map_or("No column", |c| c.title.as_str()), meta(10.5), pal.fg_mono));
                        if let Some((d, n)) = card.checklist_progress() {
                            let c = if d == n { pal.success } else { pal.fg_muted };
                            widgets::meta_chip(ui, pal, icon::LIST_CHECKS, &format!("{d}/{n}"), c.gamma_multiply(fade));
                        }
                        if card.canvas_doc.is_some() {
                            ui.label(widgets::icon_text(icon::FRAME, 11.0, pal.fg_faint)).on_hover_text("Has a canvas");
                        }
                        for tag in card.tag_ids.iter().filter_map(|t| task.board.tag(t)).take(4) {
                            widgets::tag_pill(ui, tag, Sense::hover());
                        }
                    });
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    // Clear / Restore: a fixed slot, shown on hover (always for cleared ones).
                    let (r, _) = ui.allocate_exact_size(egui::vec2(if cleared { 54.0 } else { 20.0 }, 20.0), Sense::hover());
                    side_r = r.expand(3.0);
                    let over = ui.rect_contains_pointer(side_r);
                    let alpha = if cleared { 1.0 } else { ht };
                    if alpha > 0.0 {
                        let c = widgets::mix(pal.fg_mono, pal.fg, if over { 1.0 } else { 0.0 }).gamma_multiply(alpha);
                        if over {
                            ui.painter().rect_filled(side_r, R_SM, pal.hover.gamma_multiply(alpha));
                        }
                        if cleared {
                            let g = ui.painter().layout_no_wrap("Restore".to_owned(), sans(12.0, Weight::Medium), c);
                            let p = r.center() - g.size() / 2.0;
                            ui.painter().galley(p, g, c);
                        } else {
                            widgets::paint_icon(ui, r.center(), icon::X, 13.0, c);
                        }
                    }
                    if let Some(due) = card.due_date {
                        let c = if card.done { pal.fg_mono } else { widgets::due_color(pal, due, today) };
                        let text = if due == today && !card.done { "Today".to_owned() } else { due.strftime("%b %-d").to_string() };
                        ui.label(widgets::txt(text, meta(10.5), c.gamma_multiply(fade)));
                        ui.label(widgets::icon_text(icon::CALENDAR, 11.0, c.gamma_multiply(fade)));
                    }
                });
            });
        });

    let rect = frame.response.rect;
    let resp = ui.interact(rect, id.with("row"), Sense::click());
    let over = ui.rect_contains_pointer(rect);
    ui.ctx().data_mut(|d| d.insert_temp(id.with("hover"), over));
    ui.painter().rect_stroke(rect, R_MD, Stroke::new(1.0, widgets::mix(pal.line, pal.line_strong, ht)), StrokeKind::Inside);
    let pointer = ui.input(|i| i.pointer.interact_pos());
    let on = |r: Rect| pointer.is_some_and(|p| r.contains(p));
    if over {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        if on(tick_r) {
            resp.clone().on_hover_text(if card.done { "Mark not done" } else { "Mark done" });
        } else if on(side_r) && (cleared || ht > 0.5) {
            resp.clone().on_hover_text(if cleared { "Back on My tasks" } else { "Clear from My tasks (stays on its board)" });
        }
    }
    if resp.clicked() {
        if on(tick_r) {
            acts.push(Act::Toggle(card.id.clone()));
        } else if on(side_r) && cleared {
            acts.push(Act::Restore(card.id.clone()));
        } else if on(side_r) {
            acts.push(Act::Clear(vec![card.id.clone()]));
        } else {
            acts.push(Act::Open(task.bi, card.id.clone()));
        }
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, card.done, &card.title));
}

/// A tick box and its label, as one control.
fn check_label(ui: &mut egui::Ui, pal: &Palette, on: bool, label: &str) -> egui::Response {
    let g = ui.painter().layout_no_wrap(label.to_owned(), sans(12.5, Weight::Regular), pal.fg_secondary);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(16.0 + 8.0 + g.size().x, 24.0), Sense::click());
    let t = widgets::hover_t(ui, resp.id, resp.hovered());
    let tick = Rect::from_min_size(egui::pos2(rect.left(), rect.center().y - 8.0), egui::vec2(16.0, 16.0));
    widgets::filter_box(ui, pal, tick, on);
    let c = widgets::mix(pal.fg_secondary, pal.fg, t);
    ui.painter().galley(egui::pos2(tick.right() + 8.0, rect.center().y - g.size().y / 2.0), g, c);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, label));
    resp
}

/// A two-way switch (laid out right to left, so `options` are given last first).
fn segmented<T: Copy + PartialEq>(ui: &mut egui::Ui, pal: &Palette, current: T, options: &[(T, &str)]) -> Option<T> {
    let mut picked = None;
    let font = sans(12.0, Weight::Medium);
    let widths: Vec<f32> = options.iter().map(|(_, l)| ui.painter().layout_no_wrap((*l).to_owned(), font.clone(), pal.fg).size().x + 20.0).collect();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(widths.iter().sum::<f32>() + 4.0, 28.0), Sense::hover());
    ui.painter().rect_filled(rect, R_SM, pal.inset);
    // Options left to right in display order (the slice is right to left).
    let mut x = rect.left() + 2.0;
    for (i, (value, label)) in options.iter().enumerate().rev() {
        let r = Rect::from_min_size(egui::pos2(x, rect.top() + 2.0), egui::vec2(widths[i], rect.height() - 4.0));
        x += widths[i];
        let resp = ui.interact(r, Id::unique(("segmented", *label)), Sense::click());
        let selected = *value == current;
        let t = widgets::hover_t(ui, resp.id, resp.hovered());
        if selected {
            ui.painter().rect(r, CornerRadius::same(5), pal.raised, Stroke::new(1.0, pal.line_strong), StrokeKind::Inside);
        } else if t > 0.0 {
            ui.painter().rect_filled(r, CornerRadius::same(5), pal.hover.gamma_multiply(t));
        }
        let c: Color32 = if selected { pal.fg } else { widgets::mix(pal.fg_muted, pal.fg, t) };
        let g = ui.painter().layout_no_wrap((*label).to_owned(), font.clone(), c);
        ui.painter().galley(r.center() - g.size() / 2.0, g, c);
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if resp.clicked() && !selected {
            picked = Some(*value);
        }
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, *label));
    }
    picked
}
