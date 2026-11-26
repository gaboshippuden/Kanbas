//! Lightweight rich text for descriptions and canvas text (the web uses a
//! contentEditable HTML editor). Text is stored with inline markers:
//! `**bold**`, `*italic*`, `__underline__`, `[label](https://url)`; bare
//! `http(s)://` URLs are linked automatically.
//!
//! Viewing hides the markers; editing shows them faint so the stored text
//! and the edit buffer stay identical. A small toolbar (and Ctrl+B/I/U/K)
//! wraps the selection.

use std::ops::Range;
use std::sync::Arc;

use eframe::egui::{
    self, Color32, Galley, Id, Key, KeyboardShortcut, Modifiers, Sense, Stroke, TextEdit,
    text::{CCursor, CCursorRange, LayoutJob, TextFormat},
};

use crate::theme::{Palette, TextFace, Weight, sans};
use crate::widgets::{self, icon};

#[derive(Clone, Copy)]
pub struct RichStyle {
    pub face: TextFace,
    pub size: f32,
    pub color: Color32,
    pub link: Color32,
    pub marker: Color32,
    /// Line height multiplier (canvas text uses 1.25).
    pub line_height: Option<f32>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Fmt {
    bold: bool,
    italic: bool,
    underline: bool,
}

/// A laid-out piece of rich text plus where its links are (char ranges in
/// the galley text).
pub struct Layout {
    pub job: LayoutJob,
    pub links: Vec<(Range<usize>, String)>,
}

fn format(style: &RichStyle, f: Fmt, color: Color32, link: bool) -> TextFormat {
    let mut tf = TextFormat {
        font_id: style.face.font(style.size, f.bold, f.italic),
        color,
        italics: f.italic && style.face.synthetic_italic(),
        line_height: style.line_height.map(|m| m * style.size),
        ..Default::default()
    };
    if f.underline || link {
        tf.underline = Stroke::new(1.0, color);
    }
    tf
}

fn find_url_end(s: &str) -> usize {
    s.find(|c: char| c.is_whitespace() || c == ')' || c == ']').unwrap_or(s.len())
}

/// Parse marked-up text into a layout job. With `show_markers` the markers
/// stay in the output (faint), so char positions match the source.
pub fn layout(text: &str, style: &RichStyle, show_markers: bool, wrap_width: f32) -> Layout {
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap_width;
    let mut links = Vec::new();
    let mut f = Fmt::default();
    let mut out_chars = 0usize;
    let mut i = 0usize;

    let push = |job: &mut LayoutJob, out_chars: &mut usize, s: &str, tf: TextFormat| {
        if !s.is_empty() {
            job.append(s, 0.0, tf);
            *out_chars += s.chars().count();
        }
    };
    let marker = |job: &mut LayoutJob, out_chars: &mut usize, s: &str, f: Fmt| {
        if show_markers {
            let tf = format(style, f, style.marker, false);
            job.append(s, 0.0, tf);
            *out_chars += s.chars().count();
        }
    };

    while i < text.len() {
        let rest = &text[i..];
        if rest.starts_with("**") {
            marker(&mut job, &mut out_chars, "**", f);
            f.bold = !f.bold;
            i += 2;
            continue;
        }
        if rest.starts_with("__") {
            marker(&mut job, &mut out_chars, "__", f);
            f.underline = !f.underline;
            i += 2;
            continue;
        }
        if rest.starts_with('*') {
            marker(&mut job, &mut out_chars, "*", f);
            f.italic = !f.italic;
            i += 1;
            continue;
        }
        if rest.starts_with('[')
            && let Some(close) = rest.find("](")
            && let Some(end) = rest[close + 2..].find(')')
            && !rest[1..close].contains('\n')
        {
            let label = &rest[1..close];
            let url = &rest[close + 2..close + 2 + end];
            marker(&mut job, &mut out_chars, "[", f);
            let start = out_chars;
            push(&mut job, &mut out_chars, label, format(style, f, style.link, true));
            links.push((start..out_chars, url.to_owned()));
            marker(&mut job, &mut out_chars, &format!("]({url})"), f);
            i += close + 2 + end + 1;
            continue;
        }
        if rest.starts_with("http://") || rest.starts_with("https://") {
            let end = find_url_end(rest);
            let url = &rest[..end];
            let start = out_chars;
            push(&mut job, &mut out_chars, url, format(style, f, style.link, true));
            links.push((start..out_chars, url.to_owned()));
            i += end;
            continue;
        }
        // Plain run up to the next special character.
        let mut end = rest.len();
        for (j, c) in rest.char_indices().skip(1) {
            if c == '*' || c == '[' || (c == '_' && rest[j..].starts_with("__")) || rest[j..].starts_with("http://") || rest[j..].starts_with("https://") {
                end = j;
                break;
            }
        }
        let run = &rest[..end];
        push(&mut job, &mut out_chars, run, format(style, f, style.color, false));
        i += end;
    }
    Layout { job, links }
}

/// Strip markers (for search, titles, exports).
pub fn plain(text: &str) -> String {
    let style = RichStyle {
        face: TextFace::Sans,
        size: 10.0,
        color: Color32::WHITE,
        link: Color32::WHITE,
        marker: Color32::WHITE,
        line_height: None,
    };
    layout(text, &style, false, f32::INFINITY).job.text
}

fn link_at(galley: &Galley, links: &[(Range<usize>, String)], local: egui::Vec2) -> Option<String> {
    let rect = galley.rect;
    if !rect.expand(2.0).contains(local.to_pos2()) {
        return None;
    }
    let c: usize = galley.cursor_from_pos(local).index.into();
    links.iter().find(|(r, _)| r.contains(&c)).map(|(_, u)| u.clone())
}

pub struct ViewOutput {
    pub response: egui::Response,
    /// The pointer is over a link (a click there opened it).
    pub on_link: bool,
}

/// Read-only rich text, `width` wide. Links are accent + underlined, show
/// their URL on hover and open in the browser when clicked.
pub fn view(ui: &mut egui::Ui, text: &str, style: &RichStyle, width: f32) -> ViewOutput {
    let l = layout(text, style, false, width);
    let galley = ui.fonts_mut(|f| f.layout_job(l.job));
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, galley.size().y), Sense::click());
    ui.painter().galley(rect.min, galley.clone(), style.color);
    let link = resp.hover_pos().and_then(|p| link_at(&galley, &l.links, p - rect.min));
    let on_link = link.is_some();
    let response = match link {
        Some(url) => {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            if resp.clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(&url));
            }
            resp.on_hover_text(url)
        }
        None => resp,
    };
    ViewOutput { response, on_link }
}

// ── Editing ──────────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Bold,
    Italic,
    Underline,
}

impl Mark {
    fn token(self) -> &'static str {
        match self {
            Mark::Bold => "**",
            Mark::Italic => "*",
            Mark::Underline => "__",
        }
    }
}

fn byte_of(text: &str, ch: usize) -> usize {
    text.char_indices().nth(ch).map_or(text.len(), |(b, _)| b)
}

/// Wrap (or unwrap) the char range with a marker. Returns the new selection.
pub fn toggle_mark(text: &mut String, sel: Range<usize>, mark: Mark) -> Range<usize> {
    let t = mark.token();
    let n = t.chars().count();
    let (a, b) = (byte_of(text, sel.start), byte_of(text, sel.end));
    let before = &text[..a];
    let after = &text[b..];
    // Bold `**` would also match italic `*`: only unwrap exact tokens.
    let wrapped = before.ends_with(t) && after.starts_with(t) && !(mark == Mark::Italic && before.ends_with("**") && after.starts_with("**"));
    if wrapped {
        text.replace_range(b..b + t.len(), "");
        text.replace_range(a - t.len()..a, "");
        sel.start - n..sel.end - n
    } else {
        text.insert_str(b, t);
        text.insert_str(a, t);
        sel.start + n..sel.end + n
    }
}

/// Turn the selection into `[label](url)`.
pub fn make_link(text: &mut String, sel: Range<usize>, url: &str) -> Range<usize> {
    let (a, b) = (byte_of(text, sel.start), byte_of(text, sel.end));
    let label = if a == b { url.to_owned() } else { text[a..b].to_owned() };
    let s = format!("[{label}]({url})");
    text.replace_range(a..b, &s);
    let start = sel.start + 1;
    start..start + label.chars().count()
}

/// Per-editor state kept in egui memory.
#[derive(Clone, Default)]
struct EditState {
    link_open: bool,
    link_url: String,
    link_sel: Option<(usize, usize)>,
    focus_link: bool,
}

pub struct EditorOutput {
    pub response: egui::Response,
    pub changed: bool,
}

/// Multiline rich editor: markers shown faint, toolbar above the field
/// while text is selected, Ctrl+B/I/U/K, and a link prompt.
#[allow(clippy::too_many_arguments)]
pub fn editor(
    ui: &mut egui::Ui,
    pal: &Palette,
    id: Id,
    text: &mut String,
    style: &RichStyle,
    hint: &str,
    frame: egui::Frame,
    return_commits: bool,
) -> EditorOutput {
    let mut st: EditState = ui.ctx().data(|d| d.get_temp(id.with("rich"))).unwrap_or_default();
    let st_style = *style;
    let mut layouter = move |ui: &egui::Ui, buf: &dyn egui::TextBuffer, wrap: f32| -> Arc<Galley> {
        let l = layout(buf.as_str(), &st_style, true, wrap);
        ui.fonts_mut(|f| f.layout_job(l.job))
    };
    let mut edit = TextEdit::multiline(text)
        .id(id)
        .hint_text(widgets::hint(hint, pal))
        .font(style.face.font(style.size, false, false))
        .text_color(style.color)
        .frame(frame)
        .desired_rows(1)
        .desired_width(f32::INFINITY)
        .layouter(&mut layouter);
    if return_commits {
        edit = edit.return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter));
    }
    let out = edit.show(ui);
    let response = out.response.response.clone();
    let mut changed = response.changed();
    let sel = out.cursor_range.map(|r| {
        let (p, s): (usize, usize) = (r.primary.index.into(), r.secondary.index.into());
        let (a, b) = (p.min(s), p.max(s));
        a..b
    });

    let mut apply: Option<Mark> = None;
    let mut want_link = false;
    if response.has_focus() {
        ui.input_mut(|i| {
            if i.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::B)) {
                apply = Some(Mark::Bold);
            }
            if i.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::I)) {
                apply = Some(Mark::Italic);
            }
            if i.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::U)) {
                apply = Some(Mark::Underline);
            }
            if i.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::K)) {
                want_link = true;
            }
        });
    }

    // Floating format toolbar while there is a selection (or the link
    // prompt is open).
    let has_sel = sel.as_ref().is_some_and(|r| r.end > r.start);
    if (response.has_focus() && has_sel) || st.link_open {
        let at = egui::pos2(out.galley_pos.x, response.rect.top() - 6.0);
        egui::Area::new(id.with("rich-toolbar"))
            .pivot(egui::Align2::LEFT_BOTTOM)
            .fixed_pos(at)
            .order(egui::Order::Foreground)
            .show(ui.ctx(), |ui| {
                widgets::popover_frame(pal).inner_margin(egui::Margin::same(4)).show(ui, |ui| {
                    if st.link_open {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            let r = widgets::input(
                                ui,
                                pal,
                                TextEdit::singleline(&mut st.link_url)
                                    .hint_text(widgets::hint("Paste or type a link…", pal))
                                    .font(sans(12.0, Weight::Regular))
                                    .desired_width(200.0),
                                pal.inset,
                            );
                            if std::mem::take(&mut st.focus_link) {
                                r.request_focus();
                            }
                            let ok = widgets::IconButton::new(icon::CHECK, 14.0).size(28.0).hover_fill().show(ui, pal);
                            let cancel = widgets::IconButton::new(icon::X, 14.0).size(28.0).hover_fill().show(ui, pal);
                            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                            let esc = ui.input(|i| i.key_pressed(Key::Escape));
                            if ok.clicked() || enter {
                                let url = st.link_url.trim().to_owned();
                                if let (false, Some((a, b))) = (url.is_empty(), st.link_sel) {
                                    let url = if url.contains("://") { url } else { format!("https://{url}") };
                                    let new = make_link(text, a..b, &url);
                                    set_selection(ui.ctx(), id, new);
                                    changed = true;
                                }
                                st.link_open = false;
                                ui.memory_mut(|m| m.request_focus(id));
                            } else if cancel.clicked() || esc {
                                st.link_open = false;
                                ui.memory_mut(|m| m.request_focus(id));
                            }
                        });
                    } else {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            for (ch, mark, tip) in [
                                (icon::BOLD, Mark::Bold, "Bold (Ctrl+B)"),
                                (icon::ITALIC, Mark::Italic, "Italic (Ctrl+I)"),
                                (icon::UNDERLINE, Mark::Underline, "Underline (Ctrl+U)"),
                            ] {
                                let on = sel.as_ref().is_some_and(|r| is_marked(text, r.clone(), mark));
                                if widgets::IconButton::new(ch, 14.0).size(28.0).hover_fill().active(on).show(ui, pal).on_hover_text(tip).clicked() {
                                    apply = Some(mark);
                                }
                            }
                            if widgets::IconButton::new(icon::LINK, 14.0).size(28.0).hover_fill().show(ui, pal).on_hover_text("Link (Ctrl+K)").clicked() {
                                want_link = true;
                            }
                        });
                    }
                });
            });
    }

    if let (Some(mark), Some(r)) = (apply, sel.clone()) {
        let new = toggle_mark(text, r, mark);
        set_selection(ui.ctx(), id, new);
        ui.memory_mut(|m| m.request_focus(id));
        changed = true;
    }
    if want_link && let Some(r) = sel {
        st.link_open = true;
        st.focus_link = true;
        st.link_url.clear();
        st.link_sel = Some((r.start, r.end));
    }
    ui.ctx().data_mut(|d| d.insert_temp(id.with("rich"), st));
    EditorOutput { response, changed }
}

fn is_marked(text: &str, sel: Range<usize>, mark: Mark) -> bool {
    let t = mark.token();
    let (a, b) = (byte_of(text, sel.start), byte_of(text, sel.end));
    let wrapped = text[..a].ends_with(t) && text[b..].starts_with(t);
    if mark == Mark::Italic {
        return wrapped && !(text[..a].ends_with("**") && text[b..].starts_with("**")) || text[..a].ends_with("***");
    }
    wrapped
}

pub fn set_selection(ctx: &egui::Context, id: Id, r: Range<usize>) {
    if let Some(mut state) = TextEdit::load_state(ctx, id) {
        state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(r.start), CCursor::new(r.end))));
        state.store(ctx, id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_strips_markers() {
        assert_eq!(plain("a **b** *c* __d__ [e](https://x.y) https://z"), "a b c d e https://z");
    }

    #[test]
    fn toggle_wraps_and_unwraps() {
        let mut s = "hello world".to_owned();
        let r = toggle_mark(&mut s, 6..11, Mark::Bold);
        assert_eq!(s, "hello **world**");
        let r = toggle_mark(&mut s, r, Mark::Bold);
        assert_eq!(s, "hello world");
        assert_eq!(r, 6..11);
    }

    #[test]
    fn link_wraps_selection() {
        let mut s = "see docs".to_owned();
        make_link(&mut s, 4..8, "https://a.b");
        assert_eq!(s, "see [docs](https://a.b)");
    }
}
