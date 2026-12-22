//! Reusable widgets so every screen shares one look: soft corners, 1px
//! low-contrast borders, Inter in sentence case, indigo accent.

use eframe::egui::{
    self, Color32, FontId, Frame, Margin, Response, RichText, Sense, Stroke, StrokeKind, TextEdit,
};
use jiff::civil::Date;

use crate::model::{Board, Card, Tag};
use crate::theme::{self, Palette, R_LG, R_MD, R_SM, Weight, meta, parse_hex, sans};

/// Lucide icon codepoints (lucide-static 0.460.0).
pub mod icon {
    pub const PLUS: char = '\u{e141}';
    pub const TRASH: char = '\u{e18e}';
    pub const PENCIL: char = '\u{e1f9}';
    pub const GRIP: char = '\u{e0ee}';
    pub const CALENDAR: char = '\u{e067}';
    pub const FILTER: char = '\u{e465}';
    pub const X: char = '\u{e1b2}';
    pub const CHECK: char = '\u{e070}';
    pub const LIST_CHECKS: char = '\u{e1d0}';
    pub const SUN: char = '\u{e17c}';
    pub const MOON: char = '\u{e122}';
    pub const UNDO: char = '\u{e2a1}';
    pub const REDO: char = '\u{e2a0}';
    pub const TAG: char = '\u{e183}';
    pub const EXTERNAL: char = '\u{e0bd}';
    pub const ALIGN_LEFT: char = '\u{e041}';
    pub const FRAME: char = '\u{e291}';
    pub const ARROW_LEFT: char = '\u{e04c}';
    pub const FILE_TEXT: char = '\u{e0d0}';
    pub const CHEVRON_DOWN: char = '\u{e071}';
    pub const CHEVRON_UP: char = '\u{e074}';
    pub const CHEVRON_LEFT: char = '\u{e072}';
    pub const CHEVRON_RIGHT: char = '\u{e073}';
    pub const HOUSE: char = '\u{e0f8}';
    pub const LIST_TODO: char = '\u{e4c8}';
    pub const FOLDER_OPEN: char = '\u{e247}';
    pub const SEARCH: char = '\u{e155}';
    pub const PEN_LINE: char = '\u{e134}';
    pub const PIPETTE: char = '\u{e13f}';
    pub const BOLD: char = '\u{e061}';
    pub const ITALIC: char = '\u{e100}';
    pub const UNDERLINE: char = '\u{e19a}';
    pub const LINK: char = '\u{e108}';
}

// ── Text ─────────────────────────────────────────────────────────────────

pub fn txt(text: impl Into<String>, font: FontId, color: Color32) -> RichText {
    RichText::new(text).font(font).color(color)
}

/// Field label above a value (`Description`, `Tags`…): small, muted.
pub fn field_label(ui: &mut egui::Ui, pal: &Palette, text: &str) -> Response {
    ui.label(txt(text, sans(12.0, Weight::Medium), pal.fg_muted))
}

pub fn icon_text(ch: char, size: f32, color: Color32) -> RichText {
    RichText::new(ch.to_string()).font(theme::icons(size)).color(color)
}

// ── Brand ────────────────────────────────────────────────────────────────

/// Workspace mark: an accent rounded square with "K", then "Kanbas".
pub fn brand(ui: &mut egui::Ui, pal: &Palette, mark: f32, text_size: f32) -> Response {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let (rect, _) = ui.allocate_exact_size(egui::vec2(mark, mark), Sense::hover());
        ui.painter().rect_filled(rect, R_SM, pal.accent);
        let g = ui.painter().layout_no_wrap("K".into(), sans(mark * 0.6, Weight::Bold), pal.accent_fg);
        ui.painter().galley(rect.center() - g.size() / 2.0, g, pal.accent_fg);
        ui.label(txt("Kanbas", sans(text_size, Weight::Semibold), pal.fg));
    })
    .response
}

// ── Buttons ──────────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// `text-[var(--fg-muted)] hover:text-[var(--fg)]`
    Muted,
    /// `text-[var(--fg-mono)] hover:text-[var(--fg)]`
    Mono,
    /// `text-[var(--fg-mono)] hover:text-[var(--accent)]`
    Danger,
}

impl Tone {
    fn colors(self, pal: &Palette) -> (Color32, Color32) {
        match self {
            Tone::Muted => (pal.fg_muted, pal.fg),
            Tone::Mono => (pal.fg_mono, pal.fg),
            Tone::Danger => (pal.fg_mono, pal.danger),
        }
    }
}

/// Icon button. `hover_fill` adds a rounded hover fill; `active` paints the
/// translucent accent "selected tool" fill.
pub struct IconButton {
    pub icon: char,
    pub glyph: f32,
    pub size: f32,
    pub tone: Tone,
    pub hover_fill: bool,
    pub active: bool,
    pub enabled: bool,
}

impl IconButton {
    pub fn new(icon: char, glyph: f32) -> Self {
        Self {
            icon,
            glyph,
            size: glyph + 4.0,
            tone: Tone::Muted,
            hover_fill: false,
            active: false,
            enabled: true,
        }
    }
    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }
    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }
    pub fn hover_fill(mut self) -> Self {
        self.hover_fill = true;
        self
    }
    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn show(self, ui: &mut egui::Ui, pal: &Palette) -> Response {
        let sense = if self.enabled { Sense::click() } else { Sense::hover() };
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(self.size, self.size), sense);
        let (rest, hot) = self.tone.colors(pal);
        let t = hover_t(ui, resp.id, self.enabled && resp.hovered());
        let color = if !self.enabled {
            pal.fg_faint
        } else if self.active {
            pal.fg
        } else {
            mix(rest, hot, t)
        };
        if self.active {
            ui.painter().rect_filled(rect, R_SM, pal.accent_soft);
        } else if self.hover_fill && t > 0.0 {
            ui.painter().rect_filled(rect, R_SM, pal.hover.gamma_multiply(t));
        }
        paint_icon(ui, rect.center(), self.icon, self.glyph, color);
        if !self.enabled && resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::NotAllowed);
        }
        resp
    }
}

pub fn paint_icon(ui: &egui::Ui, center: egui::Pos2, ch: char, size: f32, color: Color32) {
    let galley = ui.painter().layout_no_wrap(ch.to_string(), theme::icons(size), color);
    ui.painter().galley(center - galley.size() / 2.0, galley, color);
}

// ── Motion ───────────────────────────────────────────────────────────────

/// `transition-colors` (150ms): 0..1 as `on` eases in/out.
pub fn hover_t(ui: &egui::Ui, id: egui::Id, on: bool) -> f32 {
    ui.ctx().animate_bool_with_time(id.with("hover-t"), on, 0.15)
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    if t <= 0.0 {
        a
    } else if t >= 1.0 {
        b
    } else {
        a.lerp_to_gamma(b, t)
    }
}

/// Chevron drawn as two strokes, rotated by `angle` (0 = pointing down),
/// for the web's `rotate-180` transitions.
pub fn paint_chevron(ui: &egui::Ui, center: egui::Pos2, size: f32, angle: f32, color: Color32) {
    let h = size * 0.25;
    let w = size * 0.5;
    let rot = egui::emath::Rot2::from_angle(angle);
    let pts = [egui::vec2(-w / 2.0, -h / 2.0), egui::vec2(0.0, h / 2.0), egui::vec2(w / 2.0, -h / 2.0)]
        .map(|v| center + rot * v);
    let stroke = Stroke::new((size / 8.0).max(1.2), color);
    ui.painter().line_segment([pts[0], pts[1]], stroke);
    ui.painter().line_segment([pts[1], pts[2]], stroke);
    ui.painter().circle_filled(pts[1], stroke.width / 2.0, color);
}

/// `grid-rows 0fr→1fr` + opacity (200ms): reveals `add` by animating its
/// height. Content keeps rendering while it closes.
pub fn collapsible<R>(ui: &mut egui::Ui, id: egui::Id, open: bool, add: impl FnOnce(&mut egui::Ui) -> R) -> Option<R> {
    let t = ui.ctx().animate_bool_with_time(id.with("collapse-t"), open, 0.2);
    if t <= 0.0 {
        return None;
    }
    let full: f32 = ui.ctx().data(|d| d.get_temp(id.with("collapse-h"))).unwrap_or(0.0);
    let top = ui.cursor().min;
    let w = ui.available_width();
    let eased = egui::emath::easing::cubic_out(t);
    let shown = if t < 1.0 { full * eased } else { f32::INFINITY };
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(egui::Rect::from_min_size(top, egui::vec2(w, f32::INFINITY)))
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    let clip = child.clip_rect().intersect(egui::Rect::from_min_size(top, egui::vec2(w, shown)));
    child.set_clip_rect(clip);
    if t < 1.0 {
        child.set_opacity(t);
    }
    let r = add(&mut child);
    let measured = child.min_rect().height();
    ui.ctx().data_mut(|d| d.insert_temp(id.with("collapse-h"), measured));
    let h = if t < 1.0 { measured * eased } else { measured };
    ui.allocate_space(egui::vec2(w, h));
    Some(r)
}

/// Select the whole text of the `TextEdit` with this id (`input.select()`).
pub fn select_all(ctx: &egui::Context, id: egui::Id, text: &str) {
    let mut state = TextEdit::load_state(ctx, id).unwrap_or_default();
    let n = text.chars().count();
    state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
        egui::text::CCursor::new(0),
        egui::text::CCursor::new(n),
    )));
    state.store(ctx, id);
}

// ── Text buttons ─────────────────────────────────────────────────────────

/// Text button. `fg` and `fill` are (rest, hover) pairs; `border` adds a
/// 1px keyline (secondary buttons).
pub struct TextButton<'a> {
    icon: Option<char>,
    label: &'a str,
    font: FontId,
    fg: (Color32, Color32),
    fill: Option<(Color32, Color32)>,
    border: Option<Color32>,
    pad: egui::Vec2,
    icon_size: Option<f32>,
    icon_gap: f32,
    enabled: bool,
    focused: bool,
}

impl<'a> TextButton<'a> {
    /// Accent fill, white text.
    pub fn primary(pal: &Palette, icon: Option<char>, label: &'a str) -> Self {
        Self {
            icon,
            label,
            font: sans(13.0, Weight::Medium),
            fg: (pal.accent_fg, pal.accent_fg),
            fill: Some((pal.accent, pal.accent_hover)),
            border: None,
            pad: egui::vec2(10.0, 5.0),
            icon_size: None,
            icon_gap: 6.0,
            enabled: true,
            focused: false,
        }
    }
    /// Grey fill with a subtle keyline.
    pub fn secondary(pal: &Palette, icon: Option<char>, label: &'a str) -> Self {
        Self {
            fg: (pal.fg_secondary, pal.fg),
            fill: Some((pal.secondary, pal.secondary_hover)),
            border: Some(pal.line_strong),
            ..Self::primary(pal, icon, label)
        }
    }
    /// Destructive confirm (`Delete`): red fill.
    pub fn danger(pal: &Palette, icon: Option<char>, label: &'a str) -> Self {
        Self {
            fill: Some((pal.danger, pal.danger.gamma_multiply(0.85))),
            ..Self::primary(pal, icon, label)
        }
    }
    /// Unfilled (`Cancel`): muted, hover fill.
    pub fn ghost(pal: &Palette, label: &'a str) -> Self {
        Self {
            fg: (pal.fg_muted, pal.fg),
            fill: Some((Color32::TRANSPARENT, pal.hover)),
            font: sans(13.0, Weight::Regular),
            ..Self::primary(pal, None, label)
        }
    }
    /// Inline text action with an icon (`Add tag`, `Set date`, `Delete`).
    pub fn link(pal: &Palette, icon: Option<char>, label: &'a str, tone: Tone) -> Self {
        Self {
            icon,
            label,
            font: sans(12.5, Weight::Regular),
            fg: tone.colors(pal),
            fill: None,
            border: None,
            pad: egui::vec2(0.0, 2.0),
            icon_size: Some(12.0),
            icon_gap: 6.0,
            enabled: true,
            focused: false,
        }
    }
    pub fn pad(mut self, x: f32, y: f32) -> Self {
        self.pad = egui::vec2(x, y);
        self
    }
    pub fn icon_size(mut self, s: f32) -> Self {
        self.icon_size = Some(s);
        self
    }
    pub fn icon_gap(mut self, g: f32) -> Self {
        self.icon_gap = g;
        self
    }
    pub fn enabled(mut self, e: bool) -> Self {
        self.enabled = e;
        self
    }
    /// Keyboard focus ring (Tab in dialogs).
    pub fn focused(mut self, f: bool) -> Self {
        self.focused = f;
        self
    }

    pub fn show(self, ui: &mut egui::Ui) -> Response {
        let text = RichText::new(self.label).font(self.font.clone()).color(Color32::PLACEHOLDER);
        let galley = egui::WidgetText::from(text).into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            f32::INFINITY,
            self.font.clone(),
        );
        let isz = self.icon_size.unwrap_or(self.font.size);
        let has_label = !self.label.is_empty();
        let icon_w = match (self.icon.is_some(), has_label) {
            (true, true) => isz + self.icon_gap,
            (true, false) => isz,
            _ => 0.0,
        };
        let label_w = if has_label { galley.size().x } else { 0.0 };
        let size = egui::vec2(label_w + icon_w, galley.size().y) + self.pad * 2.0;
        let sense = if self.enabled { Sense::click() } else { Sense::hover() };
        let (rect, resp) = ui.allocate_exact_size(size, sense);
        let t = hover_t(ui, resp.id, self.enabled && resp.hovered());
        let alpha = if self.enabled { 1.0 } else { 0.4 };
        if let Some((rest, hot)) = self.fill {
            let stroke = self.border.map_or(Stroke::NONE, |c| Stroke::new(1.0, c.gamma_multiply(alpha)));
            ui.painter().rect(rect, R_SM, mix(rest, hot, t).gamma_multiply(alpha), stroke, StrokeKind::Inside);
        }
        let fg = mix(self.fg.0, self.fg.1, t).gamma_multiply(alpha);
        let mut x = rect.left() + self.pad.x;
        if let Some(ch) = self.icon {
            paint_icon(ui, egui::pos2(x + isz / 2.0, rect.center().y), ch, isz, fg);
            x += icon_w;
        }
        if has_label {
            let pos = egui::pos2(x, rect.center().y - galley.size().y / 2.0);
            ui.painter().galley(pos, galley, fg);
        }
        if self.focused {
            let ring = ui.visuals().selection.stroke.color;
            ui.painter().rect_stroke(rect.expand(2.0), R_MD, Stroke::new(2.0, ring), StrokeKind::Outside);
        }
        if !self.enabled && resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::NotAllowed);
        }
        resp
    }
}

pub fn primary_button(ui: &mut egui::Ui, pal: &Palette, icon: Option<char>, label: &str) -> Response {
    TextButton::primary(pal, icon, label).show(ui)
}

pub fn secondary_button(ui: &mut egui::Ui, pal: &Palette, icon: Option<char>, label: &str, enabled: bool) -> Response {
    TextButton::secondary(pal, icon, label).enabled(enabled).show(ui)
}

pub fn ghost_button(ui: &mut egui::Ui, pal: &Palette, label: &str) -> Response {
    TextButton::ghost(pal, label).show(ui)
}

pub fn link_button(ui: &mut egui::Ui, pal: &Palette, icon: Option<char>, label: &str, tone: Tone) -> Response {
    TextButton::link(pal, icon, label, tone).show(ui)
}

// ── Inputs ───────────────────────────────────────────────────────────────

/// Boxed text field: fill, 1px border that turns accent on focus.
pub fn input(ui: &mut egui::Ui, pal: &Palette, edit: TextEdit<'_>, fill: Color32) -> Response {
    input_pad(ui, pal, edit, fill, egui::vec2(8.0, 5.0))
}

/// Boxed text field with explicit padding.
pub fn input_pad(ui: &mut egui::Ui, pal: &Palette, edit: TextEdit<'_>, fill: Color32, pad: egui::Vec2) -> Response {
    let m = Margin::symmetric(pad.x as i8, pad.y as i8);
    let r = ui.add(edit.frame(Frame::new().fill(fill).corner_radius(R_SM).inner_margin(m)).text_color(pal.fg));
    let t = ui.ctx().animate_bool_with_time(r.id.with("focus-t"), r.has_focus(), 0.15);
    let color = mix(pal.line_strong, pal.line_focus, t);
    ui.painter().rect_stroke(r.rect, R_SM, Stroke::new(1.0, color), StrokeKind::Inside);
    r
}

/// Search box: search icon, borderless text, rounded keyline that turns
/// accent on focus. Esc clears and blurs.
pub fn search_field(ui: &mut egui::Ui, pal: &Palette, id: egui::Id, buf: &mut String, hint_text: &str, width: f32) -> Response {
    let (r, _) = ui.allocate_exact_size(egui::vec2(width, 28.0), Sense::hover());
    ui.painter().rect_filled(r, R_SM, pal.inset);
    paint_icon(ui, egui::pos2(r.left() + 15.0, r.center().y), icon::SEARCH, 13.0, pal.fg_mono);
    let inner = egui::Rect::from_min_max(egui::pos2(r.left() + 28.0, r.top()), egui::pos2(r.right() - 8.0, r.bottom()));
    let resp = ui
        .scope_builder(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
            ui.add(
                TextEdit::singleline(buf)
                    .id(id)
                    .hint_text(hint(hint_text, pal))
                    .font(sans(13.0, Weight::Regular))
                    .text_color(pal.fg)
                    .frame(Frame::NONE)
                    .desired_width(inner.width()),
            )
        })
        .inner;
    let t = ui.ctx().animate_bool_with_time(id.with("focus-t"), resp.has_focus(), 0.15);
    ui.painter().rect_stroke(r, R_SM, Stroke::new(1.0, mix(pal.line_strong, pal.line_focus, t)), StrokeKind::Inside);
    if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        buf.clear();
    }
    resp
}

/// Request focus once (React `autoFocus`): pass a flag that is set when
/// the field opens; it is cleared here.
pub fn focus_once(resp: &Response, flag: &mut bool) {
    if std::mem::take(flag) {
        resp.request_focus();
    }
}

pub fn hint(text: &str, pal: &Palette) -> RichText {
    RichText::new(text).color(pal.fg_faint)
}

// ── Frames ───────────────────────────────────────────────────────────────

/// Modal dialog: raised panel, subtle border, soft drop shadow.
pub fn dialog_frame(pal: &Palette) -> Frame {
    let shadow = egui::Shadow { offset: [0, 16], blur: 48, spread: 0, color: pal.shadow };
    Frame::new()
        .fill(pal.raised)
        .stroke(Stroke::new(1.0, pal.line_strong))
        .corner_radius(R_LG)
        .shadow(shadow)
        .inner_margin(Margin::same(20))
}

/// Popovers and floating toolbars: raised, border, shadow.
pub fn popover_frame(pal: &Palette) -> Frame {
    Frame::new()
        .fill(pal.raised)
        .stroke(Stroke::new(1.0, pal.line_strong))
        .corner_radius(R_MD)
        .shadow(pal.popover_shadow())
        .inner_margin(Margin::same(8))
}

// ── Tags ─────────────────────────────────────────────────────────────────

/// Tag pill: dark rounded chip with a 1px border, a coloured dot and the
/// label in sentence case, 20px tall.
pub fn tag_pill(ui: &mut egui::Ui, tag: &Tag, sense: Sense) -> Response {
    tag_pill_with(ui, &tag.label, &tag.color, sense, None).0
}

/// Remove "x" inside a pill: glyph size, rest opacity, tooltip.
#[derive(Clone, Copy)]
pub struct PillX {
    pub size: f32,
    pub rest: f32,
    pub tip: Option<&'static str>,
}

/// Card tag (`X size 9`, 70% → 100%).
pub const PILL_REMOVE: PillX = PillX { size: 10.0, rest: 0.6, tip: None };
/// Board tag in the popover (60% → 100%, "Delete tag").
pub const PILL_DELETE: PillX = PillX { size: 9.0, rest: 0.5, tip: Some("Delete tag") };

/// Tag pill with an inline "x". Returns (pill response, x clicked).
pub fn tag_pill_x(ui: &mut egui::Ui, tag: &Tag, sense: Sense, x: PillX) -> (Response, bool) {
    tag_pill_with(ui, &tag.label, &tag.color, sense, Some(x))
}

/// A tag's dot colour; invalid values fall back to the first swatch.
fn tag_color(color: &str) -> Color32 {
    parse_hex(color).unwrap_or_else(|| theme::hex(crate::model::TAG_COLORS[0]))
}

fn tag_pill_with(ui: &mut egui::Ui, label: &str, color: &str, sense: Sense, x: Option<PillX>) -> (Response, bool) {
    let pal = crate::theme::Palette::dark();
    let dot = tag_color(color);
    let font = sans(12.0, Weight::Medium);
    let galley = egui::WidgetText::from(RichText::new(label).font(font.clone()).color(Color32::PLACEHOLDER))
        .into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, font);
    let x_w = if x.is_some() { 14.0 } else { 0.0 };
    // 7px pad, 6px dot, 5px gap, label, 7px pad.
    let size = egui::vec2(7.0 + 6.0 + 5.0 + galley.size().x + 7.0 + x_w, 20.0);
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    let t = hover_t(ui, resp.id, sense.senses_click() && resp.hovered());
    let painter = ui.painter();
    painter.rect(rect, R_SM, mix(pal.raised, pal.hover, t), Stroke::new(1.0, pal.line_strong), StrokeKind::Inside);
    painter.circle_filled(egui::pos2(rect.left() + 10.0, rect.center().y), 3.0, dot);
    painter.galley(
        egui::pos2(rect.left() + 18.0, rect.center().y - galley.size().y / 2.0),
        galley,
        mix(pal.fg_secondary, pal.fg, t),
    );
    let mut removed = false;
    if let Some(x) = x {
        let xr = egui::Rect::from_center_size(egui::pos2(rect.right() - 10.0, rect.center().y), egui::vec2(14.0, 16.0));
        let xresp = ui.interact(xr, resp.id.with("x"), Sense::click());
        let xt = hover_t(ui, xresp.id, xresp.hovered());
        let c = mix(pal.fg_muted, pal.fg, xt).gamma_multiply(x.rest + (1.0 - x.rest) * xt);
        paint_icon(ui, xr.center(), icon::X, x.size, c);
        removed = match x.tip {
            Some(tip) => xresp.on_hover_text(tip).clicked(),
            None => xresp.clicked(),
        };
    }
    (resp, removed)
}

/// Colour swatch (`hover:scale-110`) with a selection ring.
pub fn swatch(ui: &mut egui::Ui, pal: &Palette, color: Color32, size: f32, selected: bool, round: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), Sense::click());
    let t = hover_t(ui, resp.id, resp.hovered());
    let r = egui::Rect::from_center_size(rect.center(), egui::vec2(size, size) * (1.0 + 0.1 * t));
    let p = ui.painter();
    if round {
        if selected {
            p.circle_stroke(r.center(), size / 2.0 + 3.0, Stroke::new(1.5, pal.fg));
        }
        p.circle(r.center(), r.width() / 2.0, color, Stroke::new(1.0, pal.line_strong));
    } else {
        if selected {
            p.rect_stroke(r.expand(2.0), R_SM, Stroke::new(1.5, pal.fg), StrokeKind::Outside);
        }
        p.rect_filled(r, R_SM, color);
    }
    resp
}

/// Column status mark: a ring in the column colour (the board's "status
/// icon"). Clickable; the caller opens the colour picker.
pub fn status_ring(ui: &mut egui::Ui, color: Color32, size: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), Sense::click());
    let t = hover_t(ui, resp.id, resp.hovered());
    let r = size / 2.0 - 1.0 + t;
    ui.painter().circle_stroke(rect.center(), r, Stroke::new(1.6, color));
    ui.painter().circle_filled(rect.center(), r * 0.38, color.gamma_multiply(0.9));
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.on_hover_text("Change color")
}

// ── Date picker ──────────────────────────────────────────────────────────

/// Due-date control: shows `Calendar + "Nov 16, 2026"` (or `Set date`) as a
/// link; clicking opens a month calendar popover. Returns `Some(new)` when
/// the date was picked or cleared.
pub fn date_field(ui: &mut egui::Ui, pal: &Palette, id: egui::Id, date: Option<Date>) -> Option<Option<Date>> {
    let label = date.map_or("Set date".to_owned(), |d| d.strftime("%b %-d, %Y").to_string());
    let tone = if date.is_some() { Tone::Muted } else { Tone::Mono };
    let link = TextButton::link(pal, Some(icon::CALENDAR), &label, tone).show(ui);
    let mut out = None;
    let month_id = id.with("month");
    if link.clicked() {
        let d = date.unwrap_or_else(crate::model::today);
        ui.ctx().data_mut(|m| m.insert_temp(month_id, (d.year(), d.month())));
    }
    egui::Popup::from_toggle_button_response(&link)
        .id(id.with("popup"))
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .gap(4.0)
        .frame(popover_frame(pal).inner_margin(Margin::same(10)))
        .show(|ui| {
            let today = crate::model::today();
            let (mut y, mut m) = ui
                .ctx()
                .data(|d| d.get_temp::<(i16, i8)>(month_id))
                .unwrap_or((today.year(), today.month()));
            ui.set_width(7.0 * 30.0);
            ui.spacing_mut().item_spacing = egui::vec2(0.0, 6.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                if IconButton::new(icon::CHEVRON_LEFT, 14.0).size(26.0).hover_fill().show(ui, pal).clicked() {
                    (y, m) = if m == 1 { (y - 1, 12) } else { (y, m - 1) };
                }
                let first = Date::new(y, m, 1).unwrap_or(today);
                let title = first.strftime("%B %Y").to_string();
                ui.allocate_ui_with_layout(egui::vec2(7.0 * 30.0 - 52.0, 26.0), egui::Layout::centered_and_justified(egui::Direction::LeftToRight), |ui| {
                    ui.label(txt(title, sans(13.0, Weight::Semibold), pal.fg));
                });
                if IconButton::new(icon::CHEVRON_RIGHT, 14.0).size(26.0).hover_fill().show(ui, pal).clicked() {
                    (y, m) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
                }
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                for d in ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"] {
                    ui.allocate_ui_with_layout(egui::vec2(30.0, 16.0), egui::Layout::centered_and_justified(egui::Direction::LeftToRight), |ui| {
                        ui.label(txt(d, sans(11.0, Weight::Medium), pal.fg_faint));
                    });
                }
            });
            let first = Date::new(y, m, 1).unwrap_or(today);
            let lead = first.weekday().to_monday_zero_offset() as i32;
            let days = first.days_in_month() as i32;
            let cells = ((lead + days + 6) / 7) * 7;
            for row in 0..cells / 7 {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    for col in 0..7 {
                        let n = row * 7 + col - lead + 1;
                        let (r, resp) = ui.allocate_exact_size(egui::vec2(30.0, 28.0), Sense::click());
                        if n < 1 || n > days {
                            continue;
                        }
                        let day = Date::new(y, m, n as i8).unwrap_or(today);
                        let selected = date == Some(day);
                        let t = hover_t(ui, resp.id, resp.hovered());
                        let cell = r.shrink(2.0);
                        if selected {
                            ui.painter().rect_filled(cell, R_SM, pal.accent);
                        } else if t > 0.0 {
                            ui.painter().rect_filled(cell, R_SM, pal.hover.gamma_multiply(t));
                        }
                        if day == today && !selected {
                            ui.painter().rect_stroke(cell, R_SM, Stroke::new(1.0, pal.line_focus), StrokeKind::Inside);
                        }
                        let c = if selected { pal.accent_fg } else { pal.fg_secondary };
                        let g = ui.painter().layout_no_wrap(n.to_string(), sans(12.0, Weight::Regular), c);
                        ui.painter().galley(cell.center() - g.size() / 2.0, g, c);
                        if resp.clicked() {
                            out = Some(Some(day));
                            ui.close();
                        }
                    }
                });
            }
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                if TextButton::link(pal, None, "Today", Tone::Mono).show(ui).clicked() {
                    out = Some(Some(today));
                    ui.close();
                }
                if date.is_some() {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if TextButton::link(pal, Some(icon::X), "Clear", Tone::Danger).show(ui).clicked() {
                            out = Some(None);
                            ui.close();
                        }
                    });
                }
            });
            ui.ctx().data_mut(|d| d.insert_temp(month_id, (y, m)));
        });
    out
}

// ── Checkboxes ───────────────────────────────────────────────────────────

/// Checklist tick: 16px rounded box, accent fill + check when done.
pub fn checklist_box(ui: &mut egui::Ui, pal: &Palette, done: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), Sense::click());
    let d = ui.ctx().animate_bool_with_time(resp.id.with("done-t"), done, 0.15);
    let h = hover_t(ui, resp.id, resp.hovered());
    let p = ui.painter();
    let r = rect.shrink(1.0);
    let border = mix(mix(pal.fg_faint, pal.fg_muted, h), pal.accent, d);
    if d > 0.0 {
        p.rect_filled(r, R_SM, pal.accent.gamma_multiply(d));
    }
    p.rect_stroke(r, R_SM, Stroke::new(1.5, border), StrokeKind::Inside);
    if done {
        paint_icon(ui, rect.center(), icon::CHECK, 11.0, pal.accent_fg.gamma_multiply(d));
    }
    resp
}

/// Filter menu tick: same look as the checklist box.
pub fn filter_box(ui: &mut egui::Ui, pal: &Palette, rect: egui::Rect, on: bool) {
    let p = ui.painter();
    let r = rect.shrink(1.0);
    if on {
        p.rect_filled(r, R_SM, pal.accent);
        paint_icon(ui, rect.center(), icon::CHECK, 11.0, pal.accent_fg);
    } else {
        p.rect_stroke(r, R_SM, Stroke::new(1.5, pal.fg_faint), StrokeKind::Inside);
    }
}

// ── Card face ────────────────────────────────────────────────────────────

/// Due-date colour: overdue red, within 2 days orange, else muted.
pub fn due_color(pal: &Palette, due: Date, today: Date) -> Color32 {
    let days = (due - today).get_days();
    if due < today {
        pal.danger
    } else if days <= 2 {
        pal.warning
    } else {
        pal.fg_muted
    }
}

/// Small bordered chip with an icon and text (due date, checklist count).
pub fn meta_chip(ui: &mut egui::Ui, pal: &Palette, ch: char, text: &str, color: Color32) {
    let font = sans(11.5, Weight::Medium);
    let g = ui.painter().layout_no_wrap(text.to_owned(), font, color);
    let size = egui::vec2(6.0 + 11.0 + 4.0 + g.size().x + 6.0, 20.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_stroke(rect, R_SM, Stroke::new(1.0, pal.line_strong), StrokeKind::Inside);
    paint_icon(ui, egui::pos2(rect.left() + 6.0 + 5.5, rect.center().y), ch, 11.0, color);
    ui.painter().galley(egui::pos2(rect.left() + 21.0, rect.center().y - g.size().y / 2.0), g, color);
}

/// The face of a card as shown in a column. Purely visual; the caller
/// handles interaction and the hover border.
pub fn card_face(ui: &mut egui::Ui, pal: &Palette, board: &Board, card: &Card, today: Date) -> Response {
    Frame::new()
        .fill(pal.raised)
        .stroke(Stroke::new(1.0, pal.line))
        .corner_radius(R_MD)
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| card_face_contents(ui, pal, board, card, today))
        .response
}

/// Title, then one wrapped row of tags and indicators (no frame).
pub fn card_face_contents(ui: &mut egui::Ui, pal: &Palette, board: &Board, card: &Card, today: Date) {
    ui.set_width(ui.available_width());
    ui.spacing_mut().item_spacing.y = 0.0;
    if card.done {
        // Ticked off (My tasks, "Mark done"): a check and the title struck through.
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.label(icon_text(icon::CHECK, 12.0, pal.success)).on_hover_text("Done");
            ui.add(egui::Label::new(txt(card.title.as_str(), sans(13.0, Weight::Medium), pal.fg_muted).strikethrough()).truncate());
        });
    } else {
        ui.add(egui::Label::new(txt(card.title.as_str(), sans(13.0, Weight::Medium), pal.fg)).truncate());
    }

    let tags: Vec<&Tag> = card.tag_ids.iter().filter_map(|id| board.tag(id)).collect();
    let has_desc = !card.description.trim().is_empty();
    let has_canvas = card.canvas_doc.is_some();
    let progress = card.checklist_progress();
    if tags.is_empty() && card.due_date.is_none() && progress.is_none() && !has_desc && !has_canvas {
        return;
    }
    ui.add_space(8.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
        if let Some(due) = card.due_date {
            meta_chip(ui, pal, icon::CALENDAR, &due.strftime("%b %-d").to_string(), due_color(pal, due, today));
        }
        if let Some((done, total)) = progress {
            let c = if done == total { pal.success } else { pal.fg_muted };
            meta_chip(ui, pal, icon::LIST_CHECKS, &format!("{done}/{total}"), c);
        }
        for tag in tags.iter().take(3) {
            tag_pill(ui, tag, Sense::hover());
        }
        if tags.len() > 3 {
            ui.label(txt(format!("+{}", tags.len() - 3), meta(10.0), pal.fg_mono));
        }
        if has_desc {
            ui.label(icon_text(icon::ALIGN_LEFT, 12.0, pal.fg_faint)).on_hover_text("Has a description");
        }
        if has_canvas {
            ui.label(icon_text(icon::FRAME, 12.0, pal.fg_faint)).on_hover_text("Has a canvas");
        }
    });
}

/// Text typed or pasted into a one-paragraph field (a checklist item): its lines joined with
/// spaces, trimmed.
pub fn one_line(s: &str) -> String {
    s.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ")
}
