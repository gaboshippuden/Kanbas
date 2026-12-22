//! Card detail fields shared by the expanded card (`CardItem`) and the
//! floating card window. Fields edit the board directly; each change is
//! one undo step, and typing in a text field is grouped into a single step.

use eframe::egui::{self, Frame, Id, Key, Margin, Sense, Stroke, TextEdit};
use jiff::civil::Date;

use crate::app::{Confirm, KanbasApp};
use crate::model::{Card, ChecklistItem, TAG_COLORS, Tag, new_id};
use crate::rich::{self, RichStyle};
use crate::theme::{Palette, TextFace, Weight, hex, sans, meta};
use crate::widgets::{self, IconButton, TextButton, Tone, icon};

pub(crate) enum CardEdit {
    Title(String),
    Description(String),
    ItemText(String, String),
    ToggleItem(String),
    RemoveItem(String),
    AddItem(String),
    ClearChecklist,
    AddTag(String),
    RemoveTag(String),
    CreateTag(Tag),
    DeleteBoardTag(String),
    Due(Option<Date>),
    /// Tick the card off, or back on.
    ToggleDone,
    OpenCanvas,
    Delete,
    /// The window's Delete closes it right away.
    CloseWindow,
}

/// An edit plus the text widget it came from (typing in the same widget is
/// grouped into one undo step).
pub(crate) struct Edit {
    pub kind: CardEdit,
    pub session: Option<Id>,
}

pub(crate) type Edits = Vec<Edit>;

fn push(edits: &mut Edits, kind: CardEdit) {
    edits.push(Edit { kind, session: None });
}

/// Per-widget UI state kept in egui memory.
#[derive(Clone, Default)]
struct State {
    title: Option<String>,
    focus_title: bool,
    editing_desc: bool,
    focus_desc: bool,
    new_tag: String,
    focus_tag: bool,
    tag_color: usize,
    adding_item: bool,
    focus_item: bool,
    new_item: String,
    editing_item: Option<(String, String)>,
    focus_edit_item: bool,
    confirm_clear: bool,
}

pub(crate) struct Fields<'a> {
    pub card: &'a Card,
    pub tags: &'a [Tag],
    pub pal: &'a Palette,
    /// Distinguishes the inline card ("inline") from the card window ("window").
    pub scope: &'static str,
}

impl Fields<'_> {
    fn id(&self, what: &str) -> Id {
        Id::unique((self.scope, what, &self.card.id))
    }

    fn state(&self, ui: &egui::Ui) -> State {
        ui.ctx().data(|d| d.get_temp::<State>(self.id("state"))).unwrap_or_default()
    }

    fn set_state(&self, ui: &egui::Ui, s: State) {
        ui.ctx().data_mut(|d| d.insert_temp(self.id("state"), s));
    }

    fn panel(&self) -> bool {
        self.scope == "window"
    }

    /// Click-to-edit title (`font-medium cursor-pointer hover:text-accent`);
    /// the input opens with its text selected.
    pub fn title(&self, ui: &mut egui::Ui, size: f32, weight: Weight, edits: &mut Edits) {
        let pal = self.pal;
        let mut st = self.state(ui);
        let input_id = self.id("title-input");
        if let Some(buf) = &mut st.title {
            // Inline: `px-2.5 py-1.5`; panel: `px-2 py-1`.
            let pad = if self.panel() { egui::vec2(8.0, 4.0) } else { egui::vec2(10.0, 6.0) };
            let r = widgets::input_pad(
                ui,
                pal,
                TextEdit::singleline(buf).id(input_id).font(sans(size, Weight::Regular)).desired_width(f32::INFINITY),
                pal.inset,
                pad,
            );
            if std::mem::take(&mut st.focus_title) {
                r.request_focus();
                widgets::select_all(ui.ctx(), input_id, buf);
            }
            let esc = ui.input(|i| i.key_pressed(Key::Escape));
            if r.lost_focus() {
                let t = buf.trim().to_owned();
                if !esc && !t.is_empty() && t != self.card.title {
                    push(edits, CardEdit::Title(t));
                }
                st.title = None;
            }
        } else {
            let id = self.id("title-label");
            let hovered = ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
            let t = widgets::hover_t(ui, id, hovered);
            let color = widgets::mix(pal.fg, pal.accent_hover, t);
            let r = ui.add(egui::Label::new(widgets::txt(&self.card.title, sans(size, weight), color)).wrap().sense(Sense::click()));
            ui.ctx().data_mut(|d| d.insert_temp(id, r.hovered()));
            if r.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if r.clicked() {
                st.title = Some(self.card.title.clone());
                st.focus_title = true;
            }
        }
        self.set_state(ui, st);
    }

    /// Rich description (`RichTextEditor`): formatted when idle, click to
    /// edit with the B/I/U/link toolbar.
    pub fn description(&self, ui: &mut egui::Ui, size: f32, color: egui::Color32, edits: &mut Edits) {
        let pal = self.pal;
        let mut st = self.state(ui);
        let id = self.id("description");
        let style = RichStyle {
            face: TextFace::Sans,
            size,
            color,
            link: pal.blue,
            marker: pal.fg_faint,
            line_height: Some(if self.panel() { 1.625 } else { 1.4 }),
        };
        let editing = st.editing_desc || ui.memory(|m| m.has_focus(id));
        if editing || self.card.description.trim().is_empty() {
            let mut text = self.card.description.clone();
            let out = rich::editor(ui, pal, id, &mut text, &style, "Add a description…", Frame::NONE, false);
            if std::mem::take(&mut st.focus_desc) {
                out.response.request_focus();
            }
            if out.changed || text != self.card.description {
                edits.push(Edit { kind: CardEdit::Description(text), session: Some(id) });
            }
            if out.response.lost_focus() {
                st.editing_desc = false;
            }
        } else {
            let w = ui.available_width();
            let v = rich::view(ui, &self.card.description, &style, w);
            if v.response.hovered() && !v.on_link {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
            }
            if v.response.clicked() && !v.on_link {
                st.editing_desc = true;
                st.focus_desc = true;
            }
        }
        self.set_state(ui, st);
    }

    /// `Checklist`: count, accent progress bar, ticks, edit, remove, add.
    pub fn checklist(&self, ui: &mut egui::Ui, edits: &mut Edits) {
        let pal = self.pal;
        let items = &self.card.checklist;
        let mut st = self.state(ui);
        let done = items.iter().filter(|i| i.done).count();

        let head = ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            widgets::field_label(ui, pal, "Checklist");
            if !items.is_empty() {
                ui.label(widgets::txt(format!("{done}/{}", items.len()), meta(10.0), pal.fg_mono));
            }
        });
        if !items.is_empty() {
            let r = head.response.rect;
            let full = r.with_max_x(ui.max_rect().right());
            let over = ui.rect_contains_pointer(full);
            let right = egui::Rect::from_min_max(egui::pos2(ui.max_rect().right() - 140.0, r.top()), egui::pos2(ui.max_rect().right(), r.bottom()));
            ui.scope_builder(egui::UiBuilder::new().max_rect(right).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if st.confirm_clear {
                    if IconButton::new(icon::X, 12.0).tone(Tone::Mono).show(ui, pal).on_hover_text("Cancel").clicked() {
                        st.confirm_clear = false;
                    }
                    // `text-[var(--accent)] hover:opacity-80`
                    let (cr, c) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), Sense::click());
                    let t = widgets::hover_t(ui, c.id, c.hovered());
                    widgets::paint_icon(ui, cr.center(), icon::CHECK, 12.0, pal.danger.gamma_multiply(1.0 - 0.2 * t));
                    if c.on_hover_text("Confirm delete checklist").clicked() {
                        push(edits, CardEdit::ClearChecklist);
                        st.confirm_clear = false;
                    }
                    ui.label(widgets::txt("Delete all?", meta(10.0), pal.fg_mono));
                } else {
                    // Hover-revealed trash (`opacity-0 group-hover:opacity-100`).
                    let a = ui.ctx().animate_bool_with_time(self.id("trash-vis"), over, 0.15);
                    let (tr, tresp) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), Sense::click());
                    if a > 0.0 {
                        let t = widgets::hover_t(ui, tresp.id, tresp.hovered());
                        let c = widgets::mix(pal.fg_faint, pal.danger, t).gamma_multiply(a);
                        widgets::paint_icon(ui, tr.center(), icon::TRASH, 12.0, c);
                        if tresp.on_hover_text("Delete checklist").clicked() {
                            st.confirm_clear = true;
                        }
                    }
                }
            });
        }
        ui.add_space(8.0);

        if !items.is_empty() {
            // Progress bar, width animated (`transition-[width] 200ms`).
            let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 4.0), Sense::hover());
            ui.painter().rect_filled(rect, 2.0, pal.inset);
            let target = done as f32 / items.len() as f32;
            let frac = ui.ctx().animate_value_with_time(self.id("progress"), target, 0.2);
            let mut fill = rect;
            fill.set_width(rect.width() * frac);
            ui.painter().rect_filled(fill, 2.0, pal.accent);
            ui.add_space(10.0);
        }

        for item in items {
            let row = ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.add_space(0.0);
                let cb = ui.vertical(|ui| {
                    ui.add_space(2.0);
                    widgets::checklist_box(ui, pal, item.done)
                });
                if cb.inner.clicked() {
                    push(edits, CardEdit::ToggleItem(item.id.clone()));
                }
                let w = ui.available_width() - 18.0;
                let edit_id = self.id(&format!("item-{}", item.id));
                match &mut st.editing_item {
                    Some((id, buf)) if *id == item.id => {
                        // Wraps like the text it replaces; Enter ends the edit (no new line).
                        let enter = ui.memory(|m| m.has_focus(edit_id)) && ui.input(|i| i.key_pressed(Key::Enter));
                        if enter {
                            ui.memory_mut(|m| m.surrender_focus(edit_id));
                        }
                        let r = widgets::input_pad(
                            ui,
                            pal,
                            TextEdit::multiline(buf)
                                .id(edit_id)
                                .font(sans(12.0, Weight::Regular))
                                .desired_width(w - 12.0)
                                .desired_rows(1)
                                .return_key(None),
                            pal.inset,
                            egui::vec2(6.0, 2.0),
                        );
                        if std::mem::take(&mut st.focus_edit_item) {
                            r.request_focus();
                        }
                        // Make the underline the focused colour (`border-[var(--line-focus)]`).
                        if enter || r.lost_focus() {
                            let esc = ui.input(|i| i.key_pressed(Key::Escape));
                            let t = widgets::one_line(buf);
                            if !esc {
                                if t.is_empty() {
                                    push(edits, CardEdit::RemoveItem(item.id.clone()));
                                } else if t != item.text {
                                    push(edits, CardEdit::ItemText(item.id.clone(), t));
                                }
                            }
                            st.editing_item = None;
                        }
                    }
                    _ => {
                        let base = if item.done { pal.fg_mono } else { pal.fg_secondary };
                        let hid = edit_id.with("label");
                        let hovered = ui.ctx().data(|d| d.get_temp::<bool>(hid)).unwrap_or(false);
                        let color = widgets::mix(base, pal.fg, widgets::hover_t(ui, hid, hovered));
                        let mut text = egui::RichText::new(&item.text).font(sans(12.0, Weight::Regular)).color(color).line_height(Some(17.0));
                        if item.done {
                            text = text.strikethrough();
                        }
                        // Left-aligned and wrapped within the row: long items read as a paragraph.
                        let r = ui
                            .allocate_ui_with_layout(egui::vec2(w, 18.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                                ui.set_width(w);
                                ui.add(egui::Label::new(text).wrap().sense(Sense::click()))
                            })
                            .inner;
                        ui.ctx().data_mut(|d| d.insert_temp(hid, r.hovered()));
                        if r.clicked() {
                            st.editing_item = Some((item.id.clone(), item.text.clone()));
                            st.focus_edit_item = true;
                        }
                    }
                }
            });
            // Hover-revealed remove "x".
            let rr = row.response.rect;
            let over = ui.rect_contains_pointer(rr.expand(2.0));
            let a = ui.ctx().animate_bool_with_time(self.id(&format!("rmv-{}", item.id)), over, 0.15);
            if a > 0.0 {
                let x = egui::Rect::from_center_size(egui::pos2(rr.right() - 6.0, rr.top() + 10.0), egui::vec2(14.0, 14.0));
                let xr = ui.interact(x, self.id(&format!("rm-{}", item.id)), Sense::click());
                let t = widgets::hover_t(ui, xr.id, xr.hovered());
                widgets::paint_icon(ui, x.center(), icon::X, 11.0, widgets::mix(pal.fg_faint, pal.danger, t).gamma_multiply(a));
                if xr.on_hover_text("Remove item").clicked() {
                    push(edits, CardEdit::RemoveItem(item.id.clone()));
                }
            }
            ui.add_space(4.0);
        }

        ui.add_space(2.0);
        if st.adding_item {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let hint = if items.is_empty() { "Add an item…" } else { "Add another item…" };
                let r = widgets::input(
                    ui,
                    pal,
                    TextEdit::singleline(&mut st.new_item)
                        .hint_text(widgets::hint(hint, pal))
                        .font(sans(12.0, Weight::Regular))
                        .desired_width(ui.available_width() - 56.0),
                    pal.inset,
                );
                widgets::focus_once(&r, &mut st.focus_item);
                // `bg-secondary hover:bg-secondary-hover disabled:opacity-40`
                let can = !st.new_item.trim().is_empty();
                let plus = TextButton::secondary(pal, Some(icon::PLUS), "")
                    .icon_size(13.0)
                    .icon_gap(0.0)
                    .pad(10.0, 7.0)
                    .enabled(can)
                    .show(ui)
                    .on_hover_text("Add item");
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                let esc = ui.input(|i| i.key_pressed(Key::Escape));
                let text = st.new_item.trim().to_owned();
                if (enter || plus.clicked()) && !text.is_empty() {
                    push(edits, CardEdit::AddItem(text));
                    st.new_item.clear();
                    r.request_focus(); // keep typing items in a row
                } else if esc {
                    st.adding_item = false;
                    st.new_item.clear();
                } else if r.lost_focus() && text.is_empty() && !plus.hovered() {
                    // An unused bar collapses back to the trigger.
                    st.adding_item = false;
                }
            });
        } else {
            let label = if items.is_empty() { "Add a checklist" } else { "Add item" };
            if TextButton::link(pal, Some(icon::PLUS), label, Tone::Mono).show(ui).clicked() {
                st.adding_item = true;
                st.focus_item = true;
            }
        }
        self.set_state(ui, st);
    }

    /// Card tags with "x", plus `Add tag` and its popover.
    pub fn tags(&self, ui: &mut egui::Ui, edits: &mut Edits) {
        let pal = self.pal;
        let card_tags: Vec<&Tag> = self.card.tag_ids.iter().filter_map(|id| self.tags.iter().find(|t| &t.id == id)).collect();
        if !card_tags.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                for tag in card_tags {
                    if widgets::tag_pill_x(ui, tag, Sense::hover(), widgets::PILL_REMOVE).1 {
                        push(edits, CardEdit::RemoveTag(tag.id.clone()));
                    }
                }
            });
            ui.add_space(if self.panel() { 8.0 } else { 6.0 });
        }

        let gap = if self.panel() { 6.0 } else { 4.0 };
        let button = TextButton::link(pal, Some(icon::TAG), "Add tag", Tone::Mono).icon_gap(gap).show(ui);
        let mut st = self.state(ui);
        if button.clicked() {
            st.focus_tag = true;
        }
        let mut close = false;
        let popup_id = self.id("tag-popup");
        egui::Popup::from_toggle_button_response(&button)
            .id(popup_id)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .gap(4.0)
            .frame(widgets::popover_frame(pal))
            .show(|ui| {
                ui.set_width(if self.panel() { 200.0 } else { 180.0 });
                ui.spacing_mut().item_spacing.y = 8.0;
                let available: Vec<&Tag> = self.tags.iter().filter(|t| !self.card.tag_ids.contains(&t.id)).collect();
                if !available.is_empty() {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    widgets::field_label(ui, pal, "Board tags");
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                        for tag in available {
                            let mut x = widgets::PILL_DELETE;
                            if self.panel() {
                                x.tip = Some("Delete tag from board");
                            }
                            let (r, del) = widgets::tag_pill_x(ui, tag, Sense::click(), x);
                            if del {
                                push(edits, CardEdit::DeleteBoardTag(tag.id.clone()));
                            } else if r.clicked() {
                                push(edits, CardEdit::AddTag(tag.id.clone()));
                                close = true;
                            }
                        }
                    });
                    ui.add_space(4.0);
                    let y = ui.cursor().top();
                    ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1.0, pal.line));
                    ui.add_space(4.0);
                    ui.spacing_mut().item_spacing.y = 6.0;
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for (i, c) in TAG_COLORS.iter().enumerate() {
                        if widgets::swatch(ui, pal, hex(c), 20.0, st.tag_color == i, false).clicked() {
                            st.tag_color = i;
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let add_w = 44.0;
                    let r = widgets::input_pad(
                        ui,
                        pal,
                        TextEdit::singleline(&mut st.new_tag)
                            .hint_text(widgets::hint("New tag…", pal))
                            .font(sans(12.0, Weight::Regular))
                            .desired_width(ui.available_width() - add_w - 20.0),
                        pal.inset,
                        egui::vec2(8.0, 4.0),
                    );
                    widgets::focus_once(&r, &mut st.focus_tag);
                    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    let label = st.new_tag.trim().to_owned();
                    // `px-2.5 py-1`
                    let add = TextButton::primary(pal, None, "Add").pad(10.0, 4.0).show(ui);
                    if (add.clicked() || enter) && !label.is_empty() {
                        push(edits, CardEdit::CreateTag(Tag { id: new_id(), label, color: TAG_COLORS[st.tag_color].to_owned() }));
                        st.new_tag.clear();
                        st.tag_color = 0;
                        close = true;
                    }
                });
                if ui.input(|i| i.key_pressed(Key::Escape)) {
                    st.new_tag.clear();
                    close = true;
                }
            });
        if close {
            egui::Popup::close_id(ui.ctx(), popup_id);
        }
        self.set_state(ui, st);
    }

    /// Due date: `Calendar + date` link (or `Set date`) opening a calendar.
    pub fn due(&self, ui: &mut egui::Ui, edits: &mut Edits) {
        if let Some(new) = widgets::date_field(ui, self.pal, self.id("due"), self.card.due_date) {
            push(edits, CardEdit::Due(new));
        }
    }

    /// `Kanbas` / `Open Kanbas` (open canvas) + `Delete`.
    pub fn actions(&self, ui: &mut egui::Ui, open_label: &str, edits: &mut Edits) {
        let pal = self.pal;
        let (isz, gap) = if self.panel() { (12.0, 6.0) } else { (11.0, 4.0) };
        ui.horizontal(|ui| {
            if TextButton::primary(pal, Some(icon::EXTERNAL), open_label).icon_size(isz).icon_gap(gap).show(ui).clicked() {
                push(edits, CardEdit::OpenCanvas);
            }
            let (ch, label) = if self.card.done { (icon::UNDO, "Mark not done") } else { (icon::CHECK, "Mark done") };
            if TextButton::secondary(pal, Some(ch), label).icon_size(isz).icon_gap(gap).show(ui).clicked() {
                push(edits, CardEdit::ToggleDone);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let del = TextButton::link(pal, Some(icon::TRASH), "Delete", Tone::Danger).icon_size(isz).icon_gap(4.0).show(ui);
                if del.clicked() {
                    push(edits, CardEdit::Delete);
                    if self.panel() {
                        push(edits, CardEdit::CloseWindow);
                    }
                }
            });
        });
    }
}

/// A labelled field block (`label mb-{gap_label}`, content, then `gap`).
pub(crate) fn field(ui: &mut egui::Ui, pal: &Palette, label: &str, label_gap: f32, gap: f32, add: impl FnOnce(&mut egui::Ui)) {
    widgets::field_label(ui, pal, label);
    ui.add_space(label_gap);
    add(ui);
    ui.add_space(gap);
}

impl KanbasApp {
    pub(crate) fn apply_card_edits(&mut self, card_id: &str, edits: Edits) {
        for Edit { kind, session } in edits {
            match kind {
                CardEdit::OpenCanvas => {
                    self.open_canvas(card_id);
                    continue;
                }
                CardEdit::Delete => {
                    self.confirm = Some(Confirm::Card(card_id.to_owned()));
                    continue;
                }
                CardEdit::CloseWindow => {
                    self.card_windows.retain(|c| c != card_id);
                    continue;
                }
                _ => {}
            }
            let id = card_id.to_owned();
            self.edit_board_grouped(session, move |b| {
                if let CardEdit::DeleteBoardTag(tag) = &kind {
                    b.delete_tag(tag);
                    return;
                }
                if let CardEdit::CreateTag(tag) = &kind {
                    b.tags.push(tag.clone());
                }
                let Some(card) = b.cards.iter_mut().find(|c| c.id == id) else { return };
                match kind {
                    CardEdit::Title(t) => card.title = t,
                    CardEdit::Description(t) => card.description = t,
                    CardEdit::ItemText(item, t) => {
                        if let Some(i) = card.checklist.iter_mut().find(|i| i.id == item) {
                            i.text = t;
                        }
                    }
                    CardEdit::ToggleItem(item) => {
                        if let Some(i) = card.checklist.iter_mut().find(|i| i.id == item) {
                            i.done = !i.done;
                        }
                    }
                    CardEdit::RemoveItem(item) => card.checklist.retain(|i| i.id != item),
                    CardEdit::AddItem(text) => card.checklist.push(ChecklistItem { id: new_id(), text, done: false }),
                    CardEdit::ClearChecklist => card.checklist.clear(),
                    CardEdit::AddTag(tag) => {
                        if !card.tag_ids.contains(&tag) {
                            card.tag_ids.push(tag);
                        }
                    }
                    CardEdit::RemoveTag(tag) => card.tag_ids.retain(|t| *t != tag),
                    CardEdit::CreateTag(tag) => card.tag_ids.push(tag.id),
                    CardEdit::Due(d) => card.due_date = d,
                    CardEdit::ToggleDone => card.done = !card.done,
                    CardEdit::DeleteBoardTag(_) | CardEdit::OpenCanvas | CardEdit::Delete | CardEdit::CloseWindow => {}
                }
            });
        }
    }

    /// Contents of the floating card window for `card_id`: header (title,
    /// column, close), scrolling fields, pinned footer actions.
    pub(crate) fn card_window_contents(&mut self, ui: &mut egui::Ui, card_id: &str) {
        let pal = self.pal;
        let board = self.board();
        let Some(card) = board.card(card_id).cloned() else { return };
        let tags = board.tags.clone();
        let column = board.columns.iter().find(|c| c.id == card.column_id).cloned();
        let mut edits = Edits::new();
        let mut close = false;
        let f = Fields { card: &card, tags: &tags, pal: &pal, scope: "window" };

        ui.spacing_mut().item_spacing.y = 0.0;
        // Header (`px-5 py-4 border-b`): title + column chip, close.
        let header = Frame::new().inner_margin(Margin::symmetric(20, 16)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width() - 30.0);
                    f.title(ui, 15.0, Weight::Semibold, &mut edits);
                    if let Some(col) = &column {
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), Sense::hover());
                            ui.painter().circle_stroke(r.center(), 4.5, Stroke::new(1.5, hex(&col.color)));
                            ui.label(widgets::txt(&col.title, meta(11.0), pal.fg_muted));
                        });
                    }
                });
                if IconButton::new(icon::X, 15.0).size(26.0).hover_fill().tone(Tone::Mono).show(ui, &pal).on_hover_text("Close (Esc)").clicked() {
                    close = true;
                }
            });
        });
        let hr = header.response.rect;
        ui.painter().hline(hr.x_range(), hr.bottom(), Stroke::new(1.0, pal.line));

        // Footer pinned to the bottom.
        let footer_h = 56.0;
        let body_h = (ui.available_height() - footer_h).max(80.0);
        egui::ScrollArea::vertical().id_salt("window-body").max_height(body_h).auto_shrink([false, false]).show(ui, |ui| {
            Frame::new().inner_margin(Margin::symmetric(20, 16)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                field(ui, &pal, "Tags", 8.0, 20.0, |ui| f.tags(ui, &mut edits));
                field(ui, &pal, "Due date", 8.0, 20.0, |ui| f.due(ui, &mut edits));
                field(ui, &pal, "Description", 8.0, 20.0, |ui| f.description(ui, 14.0, pal.fg_secondary, &mut edits));
                f.checklist(ui, &mut edits);
            });
        });
        let top = ui.cursor().top();
        ui.painter().hline(ui.max_rect().x_range(), top, Stroke::new(1.0, pal.line));
        Frame::new().inner_margin(Margin::symmetric(20, 12)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            f.actions(ui, "Open canvas", &mut edits);
        });

        self.apply_card_edits(card_id, edits);
        if close {
            self.card_windows.retain(|c| c != card_id);
        }
    }
}
