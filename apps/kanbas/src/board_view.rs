//! The Kanban board: columns, cards, and drag & drop between them.
//!
//! Drag & drop previews like dnd-kit's sortable lists: while dragging, the
//! item's ghost (40% opacity) moves to where it would land and the others
//! shift around it, and a lifted copy follows the pointer.

use eframe::egui::{
    self, DragAndDrop, Frame, Id, Key, LayerId, Margin, Order, Rect,
    RichText, Sense, Stroke, TextEdit, UiBuilder, emath::TSTransform,
};

use crate::app::{Confirm, KanbasApp};
use crate::card_details::{Edits, Fields, field};
use crate::model::{COLUMN_COLORS, Card, Column};
use crate::theme::{Palette, R_MD, R_SM, Weight, hex, sans};
use crate::widgets::{self, IconButton, TextButton, Tone, icon};

const COLUMN_WIDTH: f32 = 276.0;
/// `ColorPicker` presets.
const PRESET_COLORS: [&str; 6] = ["#E2E2E5", "#F2C94C", "#5E6AD2", "#4CB782", "#EB5757", "#8D8F97"];

#[derive(Clone, Debug)]
enum Drag {
    Card(String),
    Column(String),
}

enum Action {
    /// Header click: expand inline (Ctrl = multi).
    CardClick { card: String, multi: bool },
    /// Double-click: open the floating card window.
    OpenWindow(String),
    /// Chevron: toggle this card's expansion, keeping others open.
    ToggleExpand(String),
    Edits(String, Edits),
    OpenCanvas(String),
    AskDeleteCard(String),
    AddCard { column: String, title: String },
    MoveCard { card: String, column: String, before: Option<String> },
    MoveColumn { column: String, before: Option<String> },
    RenameColumn { column: String, title: String },
    RecolorColumn { column: String, color: String },
    /// Live recolour from the colour wheel: grouped into one undo step.
    RecolorLive { column: String, color: String },
    DeleteColumn(String),
    AddColumn(String),
}

/// Geometry from the previous frame, used to place drag previews.
#[derive(Clone, Default)]
struct Hits {
    columns: Vec<ColumnHit>,
}

#[derive(Clone)]
struct ColumnHit {
    id: String,
    rect: Rect,
    /// Cards in display order (excluding the dragged one) and their rects.
    cards: Vec<(String, Rect)>,
}

/// Where a dragged item would land.
#[derive(Clone)]
enum Target {
    /// Card into column at index (among the column's other visible cards).
    Card { column: String, index: usize },
    /// Column at index among the other columns.
    Column(usize),
}

fn hits_id() -> Id {
    Id::unique("board-hits")
}

fn grab_id() -> Id {
    Id::unique("drag-grab")
}

impl KanbasApp {
    fn card_visible(&self, card: &Card) -> bool {
        let q = self.search.trim().to_lowercase();
        let text_ok = q.is_empty()
            || card.title.to_lowercase().contains(&q)
            || crate::rich::plain(&card.description).to_lowercase().contains(&q);
        let tag_ok = self.tag_filter.is_empty()
            || card.tag_ids.iter().any(|t| self.tag_filter.contains(t));
        text_ok && tag_ok
    }

    pub(crate) fn board_view(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let today = crate::model::today();
        let mut actions = Vec::new();
        let ctx = ui.ctx().clone();

        let payload = DragAndDrop::payload::<Drag>(&ctx).map(|p| (*p).clone());
        let prev: Hits = ctx.data(|d| d.get_temp(hits_id())).unwrap_or_default();
        let pointer = ctx.pointer_interact_pos();
        let target = match (&payload, pointer) {
            (Some(Drag::Card(_)), Some(p)) => prev
                .columns
                .iter()
                .find(|h| h.rect.x_range().contains(p.x))
                .map(|h| Target::Card {
                    column: h.id.clone(),
                    index: h.cards.iter().filter(|(_, r)| r.center().y < p.y).count(),
                }),
            (Some(Drag::Column(id)), Some(p)) => {
                Some(Target::Column(prev.columns.iter().filter(|h| &h.id != id && h.rect.center().x < p.x).count()))
            }
            _ => None,
        };
        // Off any column: the item previews in its original slot.
        let target = target.or_else(|| match &payload {
            Some(Drag::Card(id)) => {
                let b = self.board();
                let card = b.card(id)?;
                let index = b
                    .cards_in(&card.column_id)
                    .filter(|c| self.card_visible(c) && &c.id != id)
                    .take_while(|c| b.cards.iter().position(|x| x.id == c.id) < b.cards.iter().position(|x| &x.id == id))
                    .count();
                Some(Target::Card { column: card.column_id.clone(), index })
            }
            Some(Drag::Column(id)) => self.board().columns.iter().position(|c| &c.id == id).map(Target::Column),
            None => None,
        });

        // Column order, with a dragged column previewed at its target.
        let mut columns = self.board().columns.clone();
        if let (Some(Drag::Column(id)), Some(Target::Column(index))) = (&payload, &target)
            && let Some(from) = columns.iter().position(|c| &c.id == id)
        {
            let col = columns.remove(from);
            columns.insert((*index).min(columns.len()), col);
        }

        let mut hits = Hits::default();
        egui::ScrollArea::horizontal()
            .id_salt("board-scroll")
            .auto_shrink(false)
            .show(ui, |ui| {
                let full_height = ui.available_height();
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    for column in &columns {
                        let hit = self.column_ui(ui, &pal, column, full_height, today, &payload, &target, &mut actions);
                        hits.columns.push(hit);
                    }
                    self.add_column_ui(ui, &pal, &mut actions);
                });
            });

        self.drag_overlay(ui, &pal, &payload, today);
        // Drop on release.
        if ctx.input(|i| i.pointer.primary_released())
            && let (Some(payload), Some(target)) = (&payload, &target)
        {
            match (payload, target) {
                (Drag::Card(card), Target::Card { column, index }) => {
                    let before = prev
                        .columns
                        .iter()
                        .find(|h| &h.id == column)
                        .and_then(|h| h.cards.get(*index))
                        .map(|(id, _)| id.clone());
                    actions.push(Action::MoveCard { card: card.clone(), column: column.clone(), before });
                }
                (Drag::Column(col), Target::Column(index)) => {
                    let others: Vec<&ColumnHit> = prev.columns.iter().filter(|h| &h.id != col).collect();
                    let before = others.get(*index).map(|h| h.id.clone());
                    actions.push(Action::MoveColumn { column: col.clone(), before });
                }
                _ => {}
            }
        }
        ctx.data_mut(|d| d.insert_temp(hits_id(), hits));
        self.apply(actions);
    }

    /// Lifted copy following the pointer (`DragOverlay`).
    fn drag_overlay(&self, ui: &egui::Ui, pal: &Palette, payload: &Option<Drag>, today: jiff::civil::Date) {
        let ctx = ui.ctx();
        let Some(payload) = payload else { return };
        let Some(p) = ctx.pointer_interact_pos() else { return };
        let grab: egui::Vec2 = ctx.data(|d| d.get_temp(grab_id())).unwrap_or(egui::vec2(20.0, 20.0));
        let layer = LayerId::new(Order::Tooltip, Id::unique("drag-overlay"));
        let shadow_slot = ctx.layer_painter(layer).add(egui::Shape::Noop);
        let board = self.board();
        let rect = match payload {
            Drag::Card(id) => {
                let Some(card) = board.card(id) else { return };
                let w = ctx.data(|d| d.get_temp::<f32>(Id::unique("drag-width"))).unwrap_or(COLUMN_WIDTH - 18.0);
                let area = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, 400.0));
                let mut child = egui::Ui::new(ctx.clone(), Id::unique("drag-card-ui"), UiBuilder::new().layer_id(layer).max_rect(area));
                widgets::card_face(&mut child, pal, board, card, today).rect
            }
            Drag::Column(id) => {
                let Some(col) = board.columns.iter().find(|c| &c.id == id) else { return };
                let area = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(COLUMN_WIDTH, 60.0));
                let mut child = egui::Ui::new(ctx.clone(), Id::unique("drag-col-ui"), UiBuilder::new().layer_id(layer).max_rect(area));
                // Compact header card: inset, swatch + bold title.
                Frame::new()
                    .fill(pal.raised)
                    .stroke(Stroke::new(1.0, pal.line_strong))
                    .corner_radius(R_MD)
                    .inner_margin(Margin::symmetric(12, 9))
                    .show(&mut child, |ui| {
                        ui.set_width(COLUMN_WIDTH - 24.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), Sense::hover());
                            ui.painter().circle_stroke(r.center(), 6.0, Stroke::new(1.6, hex(&col.color)));
                            ui.label(widgets::txt(&col.title, sans(13.0, Weight::Medium), pal.fg));
                        });
                    })
                    .response
                    .rect
            }
        };
        ctx.layer_painter(layer).set(shadow_slot, pal.popover_shadow().as_shape(rect, R_MD));
        ctx.transform_layer_shapes(layer, TSTransform::from_translation((p - grab) - rect.min));
        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
    }

    #[allow(clippy::too_many_arguments)]
    fn column_ui(
        &mut self,
        ui: &mut egui::Ui,
        pal: &Palette,
        column: &Column,
        full_height: f32,
        today: jiff::civil::Date,
        payload: &Option<Drag>,
        target: &Option<Target>,
        actions: &mut Vec<Action>,
    ) -> ColumnHit {
        let col_drag_id = Id::unique(("column", &column.id));
        let being_dragged = matches!(payload, Some(Drag::Column(id)) if *id == column.id);
        let mut card_rects = Vec::new();
        let adding_here = self.adding_card.as_ref().is_some_and(|(c, _)| *c == column.id);
        let dragged_card = match payload {
            Some(Drag::Card(id)) => Some(id.clone()),
            _ => None,
        };
        let ghost_at = match target {
            Some(Target::Card { column: c, index }) if *c == column.id => Some(*index),
            _ => None,
        };
        // A card hovering this column tints it, 150ms.
        let over = ui.ctx().animate_bool_with_time(col_drag_id.with("over"), ghost_at.is_some(), 0.15);

        let resp = ui.scope(|ui| {
            if being_dragged {
                ui.set_opacity(0.5);
            }
            Frame::new()
                .fill(pal.hover.gamma_multiply(0.45 * over))
                .corner_radius(R_MD)
                .show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.set_width(COLUMN_WIDTH);
                        ui.set_max_height(full_height - 2.0);
                        ui.spacing_mut().item_spacing.y = 0.0;

                        // Header: status ring, title, count, actions.
                        let header = Frame::new()
                            .inner_margin(Margin { left: 4, right: 2, top: 4, bottom: 8 })
                            .show(ui, |ui| {
                                ui.set_width(COLUMN_WIDTH - 6.0);
                                self.column_header(ui, pal, column, col_drag_id, actions);
                            })
                            .response;
                        ui.ctx().data_mut(|d| d.insert_temp(header_rect_id(&column.id), header.rect));

                        // Cards (`p-2 gap-2`).
                        let footer_h = if adding_here { 0.0 } else { 36.0 };
                        let list_h = (ui.available_height() - footer_h).max(60.0);
                        egui::ScrollArea::vertical()
                            .id_salt(("cards", &column.id))
                            .max_height(list_h)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                Frame::new().inner_margin(Margin::ZERO).show(ui, |ui| {
                                    ui.set_min_height(44.0);
                                    ui.spacing_mut().item_spacing.y = 8.0;
                                    let board = &self.boards[self.active];
                                    let cards: Vec<&Card> = board
                                        .cards_in(&column.id)
                                        .filter(|c| self.card_visible(c) && Some(&c.id) != dragged_card.as_ref())
                                        .collect();
                                    let ghost = dragged_card.as_ref().and_then(|id| board.card(id));
                                    for (i, card) in cards.iter().enumerate() {
                                        if ghost_at == Some(i)
                                            && let Some(g) = ghost
                                        {
                                            ghost_card(ui, pal, board, g, today);
                                        }
                                        let expanded = self.expanded.contains(&card.id);
                                        let rect = card_widget(ui, pal, board, card, expanded, today, actions);
                                        card_rects.push((card.id.clone(), rect));
                                    }
                                    if let (Some(i), Some(g)) = (ghost_at, ghost)
                                        && i >= cards.len()
                                    {
                                        ghost_card(ui, pal, board, g, today);
                                    }
                                    if adding_here {
                                        self.add_card_form(ui, pal, column, actions);
                                    }
                                });
                            });

                        // Footer: subtle `+ Add card` row.
                        if !adding_here {
                            ui.add_space(6.0);
                            let (rect, r) = ui.allocate_exact_size(egui::vec2(COLUMN_WIDTH, 30.0), Sense::click());
                            let t = widgets::hover_t(ui, r.id, r.hovered());
                            if t > 0.0 {
                                ui.painter().rect_filled(rect, R_SM, pal.hover.gamma_multiply(t));
                            }
                            let c = widgets::mix(pal.fg_faint, pal.fg_secondary, t);
                            widgets::paint_icon(ui, egui::pos2(rect.left() + 16.0, rect.center().y), icon::PLUS, 13.0, c);
                            let label = egui::WidgetText::from(widgets::txt("Add card", sans(12.5, Weight::Regular), c))
                                .into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, sans(12.5, Weight::Regular));
                            ui.painter().galley(egui::pos2(rect.left() + 30.0, rect.center().y - label.size().y / 2.0), label, c);
                            if r.clicked() {
                                self.adding_card = Some((column.id.clone(), String::new()));
                                self.focus_request = true;
                            }
                        }
                    });
                })
        });

        ColumnHit { id: column.id.clone(), rect: resp.response.rect, cards: card_rects }
    }

    fn column_header(&mut self, ui: &mut egui::Ui, pal: &Palette, column: &Column, drag_id: Id, actions: &mut Vec<Action>) {
        let board = self.board();
        let count = board.cards_in(&column.id).filter(|c| self.card_visible(c)).count();
        let can_delete = board.columns.len() > 1;
        // `group-hover/header`: pencil + trash fade in over the header strip.
        let hovered = ui
            .ctx()
            .data(|d| d.get_temp::<Rect>(header_rect_id(&column.id)))
            .is_some_and(|r| ui.rect_contains_pointer(r));
        let reveal = ui.ctx().animate_bool_with_time(drag_id.with("reveal"), hovered, 0.15);

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            // Grip: the drag handle, revealed on header hover.
            let (gr, _) = ui.allocate_exact_size(egui::vec2(12.0, 18.0), Sense::hover());
            let grip = ui.interact(gr, drag_id, Sense::drag());
            let t = widgets::hover_t(ui, grip.id, grip.hovered() || grip.dragged());
            let ga = reveal.max(if grip.dragged() { 1.0 } else { 0.0 });
            widgets::paint_icon(ui, gr.center(), icon::GRIP, 12.0, widgets::mix(pal.fg_faint, pal.fg, t).gamma_multiply(ga));
            if grip.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            }
            if grip.drag_started()
                && let Some(p) = ui.input(|i| i.pointer.press_origin())
            {
                let r = ui.ctx().data(|d| d.get_temp::<Rect>(header_rect_id(&column.id))).unwrap_or(gr);
                ui.ctx().data_mut(|d| d.insert_temp(grab_id(), p - r.min + egui::vec2(-1.0, -1.0)));
            }
            if grip.dragged() {
                DragAndDrop::set_payload(ui.ctx(), Drag::Column(column.id.clone()));
            }
            ui.add_space(-4.0);

            // Status ring opens the `ColorPicker` popover.
            let sw = widgets::status_ring(ui, hex(&column.color), 14.0);
            self.color_picker(ui, pal, column, &sw, actions);

            if let Some((id, buf)) = &mut self.rename_column
                && *id == column.id
            {
                let input_id = Id::unique(("rename-col", &column.id));
                let r = widgets::input_pad(
                    ui,
                    pal,
                    TextEdit::singleline(buf).id(input_id).font(sans(13.0, Weight::Medium)).desired_width(ui.available_width() - 16.0),
                    pal.inset,
                    egui::vec2(8.0, 2.0),
                );
                if std::mem::take(&mut self.focus_request) {
                    r.request_focus();
                    widgets::select_all(ui.ctx(), input_id, buf);
                }
                if r.lost_focus() {
                    let title = buf.trim().to_owned();
                    if !ui.input(|i| i.key_pressed(Key::Escape)) && !title.is_empty() && title != column.title {
                        actions.push(Action::RenameColumn { column: column.id.clone(), title });
                    }
                    self.rename_column = None;
                }
                return;
            }

            let title = ui.add(
                egui::Label::new(widgets::txt(&column.title, sans(13.0, Weight::Medium), pal.fg))
                    .truncate()
                    .sense(Sense::click()),
            );
            if title.double_clicked() {
                self.rename_column = Some((column.id.clone(), column.title.clone()));
                self.focus_request = true;
            }
            ui.label(widgets::txt(count.to_string(), sans(13.0, Weight::Regular), pal.fg_muted));

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                if IconButton::new(icon::PLUS, 14.0).size(22.0).hover_fill().show(ui, pal).on_hover_text("Add card").clicked() {
                    self.adding_card = Some((column.id.clone(), String::new()));
                    self.focus_request = true;
                }
                if reveal > 0.0 {
                    ui.scope(|ui| {
                        ui.set_opacity(reveal);
                        if can_delete && IconButton::new(icon::TRASH, 13.0).size(22.0).hover_fill().tone(Tone::Danger).show(ui, pal).on_hover_text("Delete column").clicked() {
                            actions.push(Action::DeleteColumn(column.id.clone()));
                        }
                        if IconButton::new(icon::PENCIL, 13.0).size(22.0).hover_fill().tone(Tone::Mono).show(ui, pal).on_hover_text("Rename column").clicked() {
                            self.rename_column = Some((column.id.clone(), column.title.clone()));
                            self.focus_request = true;
                        }
                    });
                }
            });
        });
    }

    /// `ColorPicker`: 5 round presets + pipette; the pipette opens an HSV
    /// picker with a hex input and `Done`. A preset applies and closes.
    fn color_picker(&mut self, ui: &mut egui::Ui, pal: &Palette, column: &Column, anchor: &egui::Response, actions: &mut Vec<Action>) {
        let popup_id = Id::unique(("color-popup", &column.id));
        let wheel_id = popup_id.with("wheel");
        let hex_id = popup_id.with("hex");
        let mut close = false;
        let shown = egui::Popup::from_toggle_button_response(anchor)
            .id(popup_id)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .gap(6.0)
            .frame(widgets::popover_frame(pal).inner_margin(Margin::same(8)))
            .show(|ui| {
                let mut wheel = ui.ctx().data(|d| d.get_temp::<bool>(wheel_id)).unwrap_or(false);
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 8.0);
                ui.horizontal(|ui| {
                    for c in PRESET_COLORS {
                        let selected = column.color.eq_ignore_ascii_case(c);
                        if widgets::swatch(ui, pal, hex(c), 20.0, selected, true).clicked() {
                            if !selected {
                                actions.push(Action::RecolorColumn { column: column.id.clone(), color: c.to_owned() });
                            }
                            close = true;
                        }
                    }
                    // Pipette: custom colour.
                    let (r, pr) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), Sense::click());
                    let t = widgets::hover_t(ui, pr.id, pr.hovered());
                    let (fill, fg) = if wheel {
                        (pal.accent_soft, pal.fg)
                    } else {
                        (pal.inset, widgets::mix(pal.fg_muted, pal.fg, t))
                    };
                    ui.painter().circle_filled(r.center(), 10.0, fill);
                    widgets::paint_icon(ui, r.center(), icon::PIPETTE, 10.0, fg);
                    if pr.on_hover_text("Custom color").clicked() {
                        wheel = !wheel;
                        let mut h = column.color.trim_start_matches('#').to_uppercase();
                        h.truncate(6);
                        ui.ctx().data_mut(|d| d.insert_temp(hex_id, h));
                    }
                });
                if wheel {
                    let mut color = hex(&column.color);
                    ui.spacing_mut().slider_width = 160.0;
                    if egui::color_picker::color_picker_color32(ui, &mut color, egui::color_picker::Alpha::Opaque) {
                        let s = format!("#{:02X}{:02X}{:02X}", color.r(), color.g(), color.b());
                        ui.ctx().data_mut(|d| d.insert_temp(hex_id, s[1..].to_owned()));
                        actions.push(Action::RecolorLive { column: column.id.clone(), color: s });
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
                                actions.push(Action::RecolorLive { column: column.id.clone(), color: format!("#{h}") });
                            }
                        }
                        ui.ctx().data_mut(|d| d.insert_temp(hex_id, h));
                        if TextButton::primary(pal, None, "Done").pad(10.0, 4.0).show(ui).clicked() {
                            close = true;
                        }
                    });
                }
                ui.ctx().data_mut(|d| d.insert_temp(wheel_id, wheel));
            });
        if close {
            egui::Popup::close_id(ui.ctx(), popup_id);
        }
        if shown.is_none() || close {
            ui.ctx().data_mut(|d| d.insert_temp(wheel_id, false));
            if self.color_session == Some(column.id.clone()) {
                self.color_session = None;
            }
        }
    }

    /// Inline new-card form: raised box, textarea, `Add` + `Cancel`.
    /// Enter adds and closes; Shift+Enter is a newline; Esc cancels.
    fn add_card_form(&mut self, ui: &mut egui::Ui, pal: &Palette, column: &Column, actions: &mut Vec<Action>) {
        let Some((_, buf)) = &mut self.adding_card else { return };
        let mut close = false;
        let mut submit = false;
        Frame::new()
            .fill(pal.raised)
            .stroke(Stroke::new(1.0, pal.line_focus.gamma_multiply(0.8)))
            .corner_radius(R_MD)
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let r = ui.add(
                    TextEdit::multiline(buf)
                        .hint_text(widgets::hint("Card title…", pal))
                        .font(sans(13.0, Weight::Medium))
                        .frame(Frame::NONE)
                        .desired_rows(2)
                        .desired_width(f32::INFINITY)
                        .return_key(egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, Key::Enter)),
                );
                widgets::focus_once(&r, &mut self.focus_request);
                if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    submit = true;
                }
                if ui.input(|i| i.key_pressed(Key::Escape)) {
                    close = true;
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if widgets::primary_button(ui, pal, None, "Add").clicked() {
                        submit = true;
                    }
                    if widgets::ghost_button(ui, pal, "Cancel").clicked() {
                        close = true;
                    }
                });
            });
        if submit {
            let title = buf.trim().to_owned();
            if !title.is_empty() {
                actions.push(Action::AddCard { column: column.id.clone(), title });
            }
            close = true;
        }
        if close {
            self.adding_card = None;
        }
    }

    fn add_column_ui(&mut self, ui: &mut egui::Ui, pal: &Palette, actions: &mut Vec<Action>) {
        ui.vertical(|ui| {
            ui.set_width(COLUMN_WIDTH);
            if let Some(buf) = &mut self.adding_column {
                let mut close = false;
                Frame::new()
                    .fill(pal.raised)
                    .stroke(Stroke::new(1.0, pal.line))
                    .corner_radius(R_MD)
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                    ui.set_width(COLUMN_WIDTH - 20.0);
                    let r = widgets::input(
                        ui,
                        pal,
                        TextEdit::singleline(buf)
                            .hint_text(widgets::hint("Column name…", pal))
                            .font(sans(13.0, Weight::Regular))
                            .desired_width(f32::INFINITY),
                        pal.inset,
                    );
                    widgets::focus_once(&r, &mut self.focus_request);
                    let mut submit = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    if ui.input(|i| i.key_pressed(Key::Escape)) {
                        close = true;
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if widgets::primary_button(ui, pal, None, "Add").clicked() {
                            submit = true;
                        }
                        if widgets::ghost_button(ui, pal, "Cancel").clicked() {
                            close = true;
                        }
                    });
                    if submit {
                        let title = buf.trim().to_owned();
                        if !title.is_empty() {
                            actions.push(Action::AddColumn(title));
                        }
                        close = true;
                    }
                });
                if close {
                    self.adding_column = None;
                }
                return;
            }

            // Ghost "+ Add column" row, level with the column headers.
            let (rect, r) = ui.allocate_exact_size(egui::vec2(COLUMN_WIDTH * 0.6, 30.0), Sense::click());
            let t = widgets::hover_t(ui, r.id, r.hovered());
            if t > 0.0 {
                ui.painter().rect_filled(rect, R_SM, pal.hover.gamma_multiply(t));
            }
            let c = widgets::mix(pal.fg_faint, pal.fg_secondary, t);
            widgets::paint_icon(ui, egui::pos2(rect.left() + 14.0, rect.center().y), icon::PLUS, 13.0, c);
            let label = egui::WidgetText::from(widgets::txt("Add column", sans(13.0, Weight::Medium), c))
                .into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, sans(13.0, Weight::Medium));
            ui.painter().galley(egui::pos2(rect.left() + 28.0, rect.center().y - label.size().y / 2.0), label, c);
            if r.clicked() {
                self.adding_column = Some(String::new());
                self.focus_request = true;
            }
        });
    }

    fn apply(&mut self, actions: Vec<Action>) {
        for action in actions {
            match action {
                Action::CardClick { card, multi } => self.toggle_expand(&card, multi),
                Action::OpenWindow(card) => self.open_card_window(card),
                Action::ToggleExpand(card) => self.toggle_expand(&card, true),
                Action::Edits(card, edits) => self.apply_card_edits(&card, edits),
                Action::OpenCanvas(id) => self.open_canvas(&id),
                Action::AskDeleteCard(id) => self.confirm = Some(Confirm::Card(id)),
                Action::AddCard { column, title } => {
                    self.edit_board(|b| b.cards.push(Card::new(&column, &title)));
                }
                Action::MoveCard { card, column, before } => {
                    let unchanged = {
                        let b = self.board();
                        let cards: Vec<&str> = b.cards_in(&column).map(|c| c.id.as_str()).collect();
                        let pos = cards.iter().position(|c| *c == card);
                        match (pos, before.as_deref()) {
                            (Some(p), Some(next)) => cards.get(p + 1) == Some(&next),
                            (Some(p), None) => p + 1 == cards.len(),
                            (None, _) => false,
                        }
                    };
                    if !unchanged {
                        self.edit_board(|b| b.move_card_before(&card, &column, before.as_deref()));
                    }
                }
                Action::MoveColumn { column, before } => {
                    let cols: Vec<&str> = self.board().columns.iter().map(|c| c.id.as_str()).collect();
                    let p = cols.iter().position(|c| *c == column);
                    let unchanged = match (p, before.as_deref()) {
                        (Some(p), Some(next)) => cols.get(p + 1) == Some(&next),
                        (Some(p), None) => p + 1 == cols.len(),
                        (None, _) => true,
                    };
                    if !unchanged {
                        self.edit_board(|b| b.move_column_before(&column, before.as_deref()));
                    }
                }
                Action::RenameColumn { column, title } => self.edit_board(|b| {
                    if let Some(c) = b.columns.iter_mut().find(|c| c.id == column) {
                        c.title = title;
                    }
                }),
                Action::RecolorColumn { column, color } => self.edit_board(|b| {
                    if let Some(c) = b.columns.iter_mut().find(|c| c.id == column) {
                        c.color = color;
                    }
                }),
                Action::RecolorLive { column, color } => {
                    let first = self.color_session.as_ref() != Some(&column);
                    self.color_session = Some(column.clone());
                    self.edit_board_live(first, |b| {
                        if let Some(c) = b.columns.iter_mut().find(|c| c.id == column) {
                            c.color = color;
                        }
                    });
                }
                // Always confirm (`Delete "X"?`, with a sub-line when it has cards).
                Action::DeleteColumn(id) => self.confirm = Some(Confirm::Column(id)),
                Action::AddColumn(title) => self.edit_board(|b| {
                    let color = COLUMN_COLORS[b.columns.len() % COLUMN_COLORS.len()];
                    b.columns.push(Column {
                        id: crate::model::new_id(),
                        title,
                        color: color.to_owned(),
                    });
                }),
            }
        }
    }

    /// `onExpandCard`: multi toggles one card; otherwise only this one.
    fn toggle_expand(&mut self, card: &str, multi: bool) {
        let open = self.expanded.iter().any(|c| c == card);
        if multi {
            if open {
                self.expanded.retain(|c| c != card);
            } else {
                self.expanded.push(card.to_owned());
            }
        } else if open && self.expanded.len() == 1 {
            self.expanded.clear();
        } else {
            self.expanded = vec![card.to_owned()];
        }
    }
}

fn header_rect_id(column_id: &str) -> Id {
    Id::unique(("column-header-rect", column_id))
}

/// The dragged card's slot (`opacity-40`), at the position it would land.
/// It keeps the drag alive by interacting with the card's id.
fn ghost_card(ui: &mut egui::Ui, pal: &Palette, board: &crate::model::Board, card: &Card, today: jiff::civil::Date) {
    let r = ui
        .scope(|ui| {
            ui.set_opacity(0.4);
            widgets::card_face(ui, pal, board, card, today)
        })
        .inner;
    ui.interact(r.rect, Id::unique(("card", &card.id)), Sense::click_and_drag());
}

/// Draw one card and handle click/drag on it. Returns its on-screen rect.
fn card_widget(
    ui: &mut egui::Ui,
    pal: &Palette,
    board: &crate::model::Board,
    card: &Card,
    expanded: bool,
    today: jiff::civil::Date,
    actions: &mut Vec<Action>,
) -> Rect {
    let id = Id::unique(("card", &card.id));
    let ctx = ui.ctx().clone();

    // `CardItem`: header (click to expand, drag to move) + chevron, then the
    // expandable detail section (`grid-rows` + opacity, 200ms).
    let mut edits = Edits::new();
    let hover_id = id.with("border");
    let was_hovered = ctx.data(|d| d.get_temp::<bool>(hover_id)).unwrap_or(false);
    let ht = widgets::hover_t(ui, hover_id, was_hovered && !expanded);
    let frame = Frame::new()
        .fill(widgets::mix(pal.raised, pal.secondary, ht))
        .stroke(Stroke::new(1.0, widgets::mix(pal.line, pal.line_strong, ht.max(if expanded { 1.0 } else { 0.0 }))))
        .corner_radius(R_MD)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            let header = Frame::new()
                .inner_margin(Margin { left: 12, right: 30, top: 10, bottom: 10 })
                .show(ui, |ui| widgets::card_face_contents(ui, pal, board, card, today))
                .response
                .rect;
            widgets::collapsible(ui, id.with("details"), expanded, |ui| {
                let y = ui.cursor().top();
                ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1.0, pal.line));
                Frame::new().inner_margin(Margin { left: 12, right: 12, top: 10, bottom: 12 }).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let f = Fields { card, tags: &board.tags, pal, scope: "inline" };
                    field(ui, pal, "Title", 4.0, 12.0, |ui| f.title(ui, 13.0, Weight::Medium, &mut edits));
                    field(ui, pal, "Description", 4.0, 12.0, |ui| f.description(ui, 12.5, pal.fg_secondary, &mut edits));
                    f.checklist(ui, &mut edits);
                    ui.add_space(12.0);
                    field(ui, pal, "Tags", 6.0, 12.0, |ui| f.tags(ui, &mut edits));
                    field(ui, pal, "Due date", 4.0, 12.0, |ui| f.due(ui, &mut edits));
                    ui.add_space(4.0);
                    f.actions(ui, "Canvas", &mut edits);
                });
            });
            header
        });
    let rect = frame.response.rect;
    let header = frame.inner.with_min_x(rect.left()).with_max_x(rect.right());
    let over = ui.rect_contains_pointer(rect);
    ctx.data_mut(|d| d.insert_temp(hover_id, over));
    if !edits.is_empty() {
        actions.push(Action::Edits(card.id.clone(), edits));
    }

    let resp = ui.interact(header, id, Sense::click_and_drag());
    if resp.hovered() {
        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    // Chevron (`ChevronDown`/`ChevronUp`), on top of the header.
    let chev = Rect::from_center_size(egui::pos2(header.right() - 16.0, header.top() + 19.0), egui::vec2(20.0, 20.0));
    let cr = ui.interact(chev, id.with("chevron"), Sense::click());
    let ct = widgets::hover_t(ui, cr.id, cr.hovered());
    let glyph = if expanded { icon::CHEVRON_UP } else { icon::CHEVRON_DOWN };
    let reveal = ht.max(if expanded { 1.0 } else { 0.0 });
    widgets::paint_icon(ui, chev.center(), glyph, 14.0, widgets::mix(pal.fg_faint, pal.fg, ct).gamma_multiply(reveal));
    if cr.clicked() {
        actions.push(Action::ToggleExpand(card.id.clone()));
    }

    if resp.drag_started() {
        if let Some(p) = ctx.input(|i| i.pointer.press_origin()) {
            ctx.data_mut(|d| {
                d.insert_temp(grab_id(), p - rect.min);
                d.insert_temp(Id::unique("drag-width"), rect.width());
            });
        }
        DragAndDrop::set_payload(&ctx, Drag::Card(card.id.clone()));
    }
    if resp.clicked() {
        let multi = ui.input(|i| i.modifiers.command);
        actions.push(Action::CardClick { card: card.id.clone(), multi });
    }
    if resp.double_clicked() {
        actions.push(Action::OpenWindow(card.id.clone()));
    }
    resp.context_menu(|ui| {
        if ui.button("Open card").clicked() {
            actions.push(Action::OpenWindow(card.id.clone()));
        }
        if ui.button("Open canvas").clicked() {
            actions.push(Action::OpenCanvas(card.id.clone()));
        }
        ui.separator();
        if ui.button(RichText::new("Delete card").color(pal.danger)).clicked() {
            actions.push(Action::AskDeleteCard(card.id.clone()));
        }
    });
    rect
}
