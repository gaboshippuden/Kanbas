//! Card editor modal. Edits a draft copy; changes are committed as a single
//! undo step when the modal closes.

use eframe::egui::{self, Frame, Id, Key, Margin, Sense, Stroke, TextEdit};

use crate::app::{Confirm, KanbasApp};
use crate::model::{Card, ChecklistItem, TAG_COLORS, Tag, new_id};
use crate::theme::{Palette, Weight, hex, sans, meta};
use crate::widgets::{self, IconButton, Tone, icon};

pub(crate) struct CardDraft {
    original: Card,
    original_tags: Vec<Tag>,
    card: Card,
    /// Working copy of the board's tag list (tags can be created/deleted here).
    tags: Vec<Tag>,
    new_tag: String,
    new_tag_color: usize,
    new_item: String,
    show_tag_popover: bool,
    adding_item: bool,
    focus_item: bool,
}

impl CardDraft {
    pub(crate) fn new(card: Card, tags: Vec<Tag>) -> Self {
        Self {
            original: card.clone(),
            original_tags: tags.clone(),
            card,
            new_tag_color: 0,
            tags,
            new_tag: String::new(),
            new_item: String::new(),
            show_tag_popover: false,
            adding_item: false,
            focus_item: false,
        }
    }

    fn changed(&self) -> bool {
        self.card != self.original || self.tags != self.original_tags
    }
}

enum Outcome {
    Keep,
    Commit,
    Delete,
    OpenCanvas,
}

impl KanbasApp {
    pub(crate) fn card_editor(&mut self, ctx: &egui::Context) {
        if self.editor.is_none() {
            return;
        }
        let pal = self.pal;
        let columns = self.board().columns.clone();
        let draft = self.editor.as_mut().expect("checked above");
        let mut outcome = Outcome::Keep;

        let in_canvas = self.fig.is_open();
        let modal = egui::Modal::new(Id::unique("card-editor"))
            .frame(widgets::dialog_frame(&pal).inner_margin(Margin::same(24)))
            .backdrop_color(pal.scrim)
            .show(ctx, |ui| {
                ui.set_width(520.0);
                ui.spacing_mut().item_spacing.y = 4.0;

                // Column chip + title, like the web's notepad header.
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let col = columns.iter().find(|c| c.id == draft.card.column_id);
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), Sense::hover());
                    ui.painter().circle_stroke(rect.center(), 4.5, Stroke::new(1.5, col.map_or(pal.fg_faint, |c| hex(&c.color))));
                    egui::ComboBox::from_id_salt("card-column")
                        .selected_text(widgets::txt(col.map_or("", |c| c.title.as_str()), meta(10.0), pal.fg_mono))
                        .show_ui(ui, |ui| {
                            for c in &columns {
                                ui.selectable_value(&mut draft.card.column_id, c.id.clone(), &c.title);
                            }
                        });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if IconButton::new(icon::X, 16.0).size(28.0).hover_fill().show(ui, &pal).on_hover_text("Close (Esc)").clicked() {
                            outcome = Outcome::Commit;
                        }
                    });
                });
                ui.add_space(6.0);
                let title = ui.add(
                    TextEdit::singleline(&mut draft.card.title)
                        .font(sans(22.0, Weight::Bold))
                        .text_color(pal.fg)
                        .hint_text(widgets::hint("Card title", &pal))
                        .frame(Frame::NONE)
                        .desired_width(f32::INFINITY),
                );
                let c = if title.has_focus() { pal.line_focus } else { pal.line };
                ui.painter().hline(title.rect.x_range(), title.rect.bottom() + 4.0, Stroke::new(if title.has_focus() { 2.0 } else { 1.0 }, c));
                ui.add_space(18.0);

                ui.spacing_mut().item_spacing.y = 0.0;
                section(ui, &pal, "Description", |ui| {
                    let style = crate::rich::RichStyle {
                        face: crate::theme::TextFace::Sans,
                        size: 14.0,
                        color: pal.fg_secondary,
                        link: pal.blue,
                        marker: pal.fg_faint,
                        line_height: Some(1.625),
                    };
                    let frame = egui::Frame::new().fill(pal.inset).corner_radius(crate::theme::R_SM).inner_margin(egui::Margin::symmetric(10, 8));
                    crate::rich::editor(ui, &pal, Id::unique("modal-description"), &mut draft.card.description, &style, "Add a description…", frame, false);
                });

                checklist_ui(ui, &pal, draft);
                ui.add_space(16.0);

                section(ui, &pal, "Tags", |ui| tags_ui(ui, &pal, draft));

                section(ui, &pal, "Due date", |ui| {
                    if let Some(new) = widgets::date_field(ui, &pal, Id::unique("modal-due"), draft.card.due_date) {
                        draft.card.due_date = new;
                    }
                });

                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if !in_canvas && widgets::primary_button(ui, &pal, Some(icon::EXTERNAL), "Canvas").on_hover_text("Open this card's canvas").clicked() {
                        outcome = Outcome::OpenCanvas;
                    }
                    if widgets::secondary_button(ui, &pal, None, "Done", true).clicked() {
                        outcome = Outcome::Commit;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if widgets::link_button(ui, &pal, Some(icon::TRASH), "Delete", Tone::Danger).clicked() {
                            outcome = Outcome::Delete;
                        }
                    });
                });
            });

        if modal.should_close() && matches!(outcome, Outcome::Keep) {
            outcome = Outcome::Commit;
        }

        match outcome {
            Outcome::Keep => {}
            Outcome::Delete => {
                let id = draft.card.id.clone();
                // Commit pending edits first so undoing the delete restores them.
                self.commit_draft();
                self.confirm = Some(Confirm::Card(id));
            }
            Outcome::Commit => self.commit_draft(),
            Outcome::OpenCanvas => {
                let id = draft.card.id.clone();
                self.commit_draft();
                self.open_canvas(&id);
            }
        }
    }

    fn commit_draft(&mut self) {
        let Some(draft) = self.editor.take() else { return };
        if !draft.changed() {
            return;
        }
        let CardDraft { original, card, tags, .. } = draft;
        self.edit_board(|b| {
            // Tags removed in the editor disappear from every card.
            let removed: Vec<String> = b
                .tags
                .iter()
                .filter(|t| !tags.iter().any(|n| n.id == t.id))
                .map(|t| t.id.clone())
                .collect();
            for id in &removed {
                b.delete_tag(id);
            }
            b.tags = tags;

            if card.column_id != original.column_id {
                // Moved via the column picker: append to the new column.
                let mut card = card;
                if let Some(cur) = b.cards.iter().find(|c| c.id == card.id) {
                    card.canvas_data = cur.canvas_data.clone();
                    card.canvas_doc = cur.canvas_doc.clone();
                }
                b.cards.retain(|c| c.id != card.id);
                b.cards.push(card);
            } else if let Some(slot) = b.cards.iter_mut().find(|c| c.id == card.id) {
                let (canvas, doc) = (slot.canvas_data.take(), slot.canvas_doc.take());
                *slot = card;
                slot.canvas_data = canvas;
                slot.canvas_doc = doc;
            }
        });
    }
}

/// A labelled block (`label` in mono caps, then content, then a gap).
fn section(ui: &mut egui::Ui, pal: &Palette, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    widgets::field_label(ui, pal, label);
    ui.add_space(6.0);
    add(ui);
    ui.add_space(16.0);
}

/// Card tags with remove "x", an `Add tag` link, and the tag popover
/// (board tags to add or delete, colour swatches, new tag input).
fn tags_ui(ui: &mut egui::Ui, pal: &Palette, draft: &mut CardDraft) {
    let mut remove = None;
    if !draft.card.tag_ids.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
            for id in &draft.card.tag_ids {
                if let Some(tag) = draft.tags.iter().find(|t| &t.id == id)
                    && widgets::tag_pill_x(ui, tag, Sense::hover(), widgets::PILL_REMOVE).1
                {
                    remove = Some(id.clone());
                }
            }
        });
        ui.add_space(6.0);
    }
    if let Some(id) = remove {
        draft.card.tag_ids.retain(|t| *t != id);
    }

    if widgets::link_button(ui, pal, Some(icon::TAG), "Add tag", Tone::Mono).clicked() {
        draft.show_tag_popover = !draft.show_tag_popover;
    }
    if !draft.show_tag_popover {
        return;
    }

    ui.add_space(6.0);
    widgets::popover_frame(pal).show(ui, |ui| {
        ui.set_width(260.0);
        ui.spacing_mut().item_spacing.y = 6.0;
        let available: Vec<Tag> =
            draft.tags.iter().filter(|t| !draft.card.tag_ids.contains(&t.id)).cloned().collect();
        let mut add = None;
        let mut delete = None;
        if !available.is_empty() {
            widgets::field_label(ui, pal, "Board tags");
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                for tag in &available {
                    let (r, x) = widgets::tag_pill_x(ui, tag, Sense::click(), widgets::PILL_DELETE);
                    if x {
                        delete = Some(tag.id.clone());
                    } else if r.on_hover_text("Click to add, x deletes it from the board").clicked() {
                        add = Some(tag.id.clone());
                    }
                }
            });
            let r = ui.min_rect();
            ui.add_space(2.0);
            ui.painter().hline(r.x_range(), ui.cursor().top(), Stroke::new(1.0, pal.line));
            ui.add_space(6.0);
        }
        if let Some(id) = add {
            draft.card.tag_ids.push(id);
            draft.show_tag_popover = false;
        }
        if let Some(id) = delete {
            draft.tags.retain(|t| t.id != id);
            draft.card.tag_ids.retain(|t| *t != id);
        }

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for (i, c) in TAG_COLORS.iter().enumerate() {
                if widgets::swatch(ui, pal, hex(c), 18.0, draft.new_tag_color == i, false).clicked() {
                    draft.new_tag_color = i;
                }
            }
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let r = widgets::input(
                ui,
                pal,
                TextEdit::singleline(&mut draft.new_tag)
                    .hint_text(widgets::hint("New tag…", pal))
                    .font(sans(12.0, Weight::Regular))
                    .desired_width(170.0),
                pal.inset,
            );
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            let label = draft.new_tag.trim().to_owned();
            if (widgets::primary_button(ui, pal, None, "Add").clicked() || enter) && !label.is_empty() {
                let tag = Tag { id: new_id(), label, color: TAG_COLORS[draft.new_tag_color].to_owned() };
                draft.card.tag_ids.push(tag.id.clone());
                draft.tags.push(tag);
                draft.new_tag.clear();
                draft.new_tag_color = 0;
                draft.show_tag_popover = false;
            }
        });
    });
}

/// `Checklist`: count, 4px accent progress bar, square ticks, inline edit,
/// hover remove, `Add item` that expands into an input.
fn checklist_ui(ui: &mut egui::Ui, pal: &Palette, draft: &mut CardDraft) {
    let progress = draft.card.checklist_progress();
    ui.horizontal(|ui| {
        widgets::field_label(ui, pal, "Checklist");
        if let Some((done, total)) = progress {
            ui.label(widgets::txt(format!("{done}/{total}"), meta(10.0), pal.fg_mono));
        }
    });
    ui.add_space(8.0);
    if let Some((done, total)) = progress {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 4.0), Sense::hover());
        ui.painter().rect_filled(rect, 2.0, pal.inset);
        let mut fill = rect;
        fill.set_width(rect.width() * done as f32 / total as f32);
        ui.painter().rect_filled(fill, 2.0, pal.accent);
        ui.add_space(10.0);
    }

    let mut remove = None;
    for (i, item) in draft.card.checklist.iter_mut().enumerate() {
        let row = ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let cb = ui.vertical(|ui| {
                ui.add_space(1.0);
                widgets::checklist_box(ui, pal, item.done)
            });
            if cb.inner.clicked() {
                item.done = !item.done;
            }
            let color = if item.done { pal.fg_mono } else { pal.fg_secondary };
            let id = Id::unique(("draft-item", &item.id));
            // Wraps onto as many lines as it needs, left-aligned; Enter ends the edit.
            let focused = ui.memory(|m| m.has_focus(id));
            if focused && ui.input(|i| i.key_pressed(Key::Enter)) {
                ui.memory_mut(|m| m.surrender_focus(id));
            }
            let strike = item.done && !focused;
            let mut layouter = |ui: &egui::Ui, text: &dyn egui::TextBuffer, wrap: f32| {
                let mut job = egui::text::LayoutJob::simple(text.as_str().to_owned(), sans(13.0, Weight::Regular), color, wrap);
                for s in &mut job.sections {
                    s.format.line_height = Some(18.0);
                    if strike {
                        s.format.strikethrough = Stroke::new(1.0, color);
                    }
                }
                ui.fonts_mut(|f| f.layout_job(job))
            };
            let r = ui.add(
                TextEdit::multiline(&mut item.text)
                    .id(id)
                    .layouter(&mut layouter)
                    .frame(Frame::NONE)
                    .desired_rows(1)
                    .return_key(None)
                    .desired_width(ui.available_width() - 24.0),
            );
            if r.lost_focus() {
                item.text = widgets::one_line(&item.text);
            }
            r
        });
        if ui.rect_contains_pointer(row.response.rect)
            && IconButton::new(icon::X, 11.0).tone(Tone::Danger).show(ui, pal).on_hover_text("Remove item").clicked()
        {
            remove = Some(i);
        }
        ui.add_space(4.0);
    }
    if let Some(i) = remove {
        draft.card.checklist.remove(i);
    }

    ui.add_space(4.0);
    if draft.adding_item {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let hint = if draft.card.checklist.is_empty() { "Add an item…" } else { "Add another item…" };
            let r = widgets::input(
                ui,
                pal,
                TextEdit::singleline(&mut draft.new_item)
                    .hint_text(widgets::hint(hint, pal))
                    .font(sans(12.0, Weight::Regular))
                    .desired_width(ui.available_width() - 44.0),
                pal.inset,
            );
            if std::mem::take(&mut draft.focus_item) {
                r.request_focus();
            }
            let plus = IconButton::new(icon::PLUS, 13.0).size(30.0).tone(Tone::Muted).hover_fill().show(ui, pal);
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            let esc = ui.input(|i| i.key_pressed(Key::Escape));
            let text = draft.new_item.trim().to_owned();
            if (enter || plus.clicked()) && !text.is_empty() {
                draft.card.checklist.push(ChecklistItem { id: new_id(), text, done: false });
                draft.new_item.clear();
                r.request_focus(); // keep typing items in a row
            } else if esc || (r.lost_focus() && text.is_empty() && !plus.hovered()) {
                draft.adding_item = false;
                draft.new_item.clear();
            }
        });
    } else {
        let label = if draft.card.checklist.is_empty() { "Add a checklist" } else { "Add item" };
        if widgets::link_button(ui, pal, Some(icon::PLUS), label, Tone::Mono).clicked() {
            draft.adding_item = true;
            draft.focus_item = true;
        }
    }
}
