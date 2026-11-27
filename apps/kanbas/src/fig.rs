//! FigCraft as Kanbas's per-card canvas. One [`FigHost`] lives for the whole app: when a card's
//! canvas opens, its document (a `.figcraft` archive kept in the card's `canvas_doc` blob) is
//! loaded into FigCraft's session; FigCraft's whole editor then draws in the canvas view, embedded
//! (no tab strip, Home screen or Ctrl+Q). Changes are written back to the card while you work and
//! when you leave.
//!
//! The services are adapted from FigCraft's desktop app (`apps/figcraft/src/services.rs`,
//! MIT OR Apache-2.0): native file dialogs, the clipboard and links. Saving (Ctrl+S) hands the
//! file's bytes to Kanbas instead of writing a file.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow};
use eframe::egui;
use figcraft_engine::{DocState, Prefs, Session};
use figcraft_ui_egui::{DialogFuture, FigApp, Services};

/// Wait this long after the last change before writing the card's document.
const SAVE_DELAY: Duration = Duration::from_millis(1500);

/// What a card's canvas is: a design file or a whiteboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Design,
    Board,
}

/// Bytes and preferences FigCraft handed over through its services this frame.
#[derive(Default)]
struct Mailbox {
    /// A save (Ctrl+S, Save as): the document's bytes.
    saved: Option<Vec<u8>>,
    /// Preferences to keep (theme, panel widths…).
    prefs: Option<Prefs>,
}

pub struct FigHost {
    pub fig: FigApp,
    mailbox: Rc<RefCell<Mailbox>>,
    /// The card whose document is open.
    pub card_id: Option<String>,
    /// When the open document first changed since it was last written.
    dirty_since: Option<Instant>,
    thumbs: Thumbnails,
}

impl FigHost {
    /// Once at startup, on the app's context: FigCraft's UI runtime, fonts (with Kanbas's icon
    /// font added) and theme, and the editor with no document open.
    pub fn new(ctx: &egui::Context, prefs: Option<Prefs>) -> Self {
        figcraft_ui_egui::framework::install_headless(ctx);
        // Detached tabs and new windows need FigCraft's own window shell: keep everything in one.
        ctx.set_embed_viewports(true);
        figcraft_ui_egui::theme::set_host_fonts(crate::theme::add_host_fonts);
        figcraft_ui_egui::theme::set_host_tokens(crate::theme::fig_tokens);
        figcraft_ui_egui::theme::install_fonts(ctx, false, 0);
        // The font list and text tool want the system's fonts: index them off the UI thread.
        {
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                figcraft_text::scan_system_fonts();
                ctx.request_repaint();
            });
        }

        let mailbox = Rc::new(RefCell::new(Mailbox::default()));
        let mut session = Session::empty();
        match prefs {
            Some(p) => session.prefs = p,
            // First run: Kanbas's dark theme (FigCraft would follow the system).
            None => session.prefs.theme = "dark".into(),
        }
        // Kanbas writes the document itself; FigCraft's own auto-save is for files on disk.
        session.prefs.auto_save = false;
        session.prefs.start_on_home = false;
        let services = KanbasServices { mailbox: mailbox.clone(), clipboard: arboard::Clipboard::new().ok(), egui_ctx: Some(ctx.clone()) };
        let mut fig = FigApp::new(session, Box::new(services));
        fig.disable_updates();
        fig.ui.embedded = true;
        fig.ui.home = false;
        Self { fig, mailbox, card_id: None, dirty_since: None, thumbs: Thumbnails::default() }
    }

    pub fn is_open(&self) -> bool {
        self.card_id.is_some()
    }

    /// Whether the open card still needs its kind chosen (it has no document yet).
    pub fn needs_kind(&self) -> bool {
        self.is_open() && self.fig.session.docs.is_empty()
    }

    /// Open `card_id`'s canvas: its saved document, or nothing yet (the view asks Design or Board).
    pub fn open(&mut self, card_id: &str, doc: Option<&[u8]>) -> Result<()> {
        self.fig.session.docs.clear();
        self.fig.ui.home = false;
        self.dirty_since = None;
        self.card_id = Some(card_id.to_owned());
        if let Some(bytes) = doc {
            let loaded = figcraft_format::load_bytes_with_versions(bytes).map_err(|e| anyhow!("{e}")).context("opening the card's canvas")?;
            let ds = DocState::new(loaded.doc, None).with_versions(loaded.versions).with_branches(loaded.branches);
            self.fig.session.docs.push(ds);
            self.fig.session.active = 0;
        }
        Ok(())
    }

    /// Give the open card a new, empty document of `kind`; returns its bytes to store at once.
    pub fn create(&mut self, kind: Kind, title: &str) -> Result<Vec<u8>> {
        let cmd = match kind {
            Kind::Design => "file.new",
            Kind::Board => "file.newBoard",
        };
        self.fig.session.docs.clear();
        self.fig.session.execute(cmd, &serde_json::json!({ "name": title })).map_err(|e| anyhow!("{e}"))?;
        self.fig.ui.home = false;
        self.encode_and_mark()
    }

    /// The open document's bytes when it is due to be written (changed and settled, or `now`),
    /// or bytes FigCraft handed over from a Save. The document is marked saved.
    pub fn take_save(&mut self, now: bool) -> Option<Result<Vec<u8>>> {
        if let Some(bytes) = self.mailbox.borrow_mut().saved.take() {
            self.dirty_since = None;
            return Some(Ok(bytes));
        }
        let dirty = self.fig.session.docs.first().is_some_and(DocState::is_dirty);
        if !dirty {
            self.dirty_since = None;
            return None;
        }
        let since = *self.dirty_since.get_or_insert_with(Instant::now);
        if now || since.elapsed() >= SAVE_DELAY {
            self.dirty_since = None;
            return Some(self.encode_and_mark());
        }
        None
    }

    /// Whether the open canvas has edits not written to the card yet.
    pub fn has_unsaved(&self) -> bool {
        self.dirty_since.is_some() || self.fig.session.docs.first().is_some_and(DocState::is_dirty)
    }

    /// How long until the pending write is due (to schedule a repaint).
    pub fn save_due_in(&self) -> Option<Duration> {
        self.dirty_since.map(|t| SAVE_DELAY.saturating_sub(t.elapsed()))
    }

    fn encode_and_mark(&mut self) -> Result<Vec<u8>> {
        let ds = self.fig.session.docs.first_mut().ok_or_else(|| anyhow!("no document open"))?;
        let bytes = figcraft_engine::cmd::file::file_bytes(ds).map_err(|e| anyhow!("{e}"))?;
        ds.mark_saved();
        Ok(bytes)
    }

    /// Drop the open document and keep the card open: the view asks Design or Board again.
    pub fn clear(&mut self) {
        self.fig.session.docs.clear();
        self.fig.ui.home = false;
        self.dirty_since = None;
        self.mailbox.borrow_mut().saved = None;
    }

    /// Close the canvas (after the caller took its last save).
    pub fn close(&mut self) {
        self.fig.session.docs.clear();
        self.fig.ui.home = false;
        self.card_id = None;
        self.dirty_since = None;
    }

    /// Preferences FigCraft asked to keep since the last call.
    pub fn take_prefs(&mut self) -> Option<Prefs> {
        self.mailbox.borrow_mut().prefs.take()
    }

    /// Whether the UI is dark, by FigCraft's theme preference and the same rule FigCraft applies
    /// (so the board and the editor always agree): "system" follows the OS, light when unknown.
    pub fn dark(&self, ctx: &egui::Context) -> bool {
        match self.fig.session.prefs.theme.as_str() {
            "dark" => true,
            "system" => ctx.system_theme().is_some_and(|t| t == egui::Theme::Dark),
            _ => false,
        }
    }

    pub fn set_theme(&mut self, theme: &str) {
        self.fig.session.prefs.theme = theme.to_owned();
        self.mailbox.borrow_mut().prefs = Some(self.fig.session.prefs.clone());
    }

    /// The card thumbnail stored in a document, as a texture (cached per document bytes).
    pub fn thumbnail(&mut self, ctx: &egui::Context, card_id: &str, doc: &Arc<Vec<u8>>) -> Option<egui::TextureHandle> {
        self.thumbs.get(ctx, card_id, doc)
    }
}

/// Decoded document thumbnails, keyed by card and kept while the card's bytes are the same.
#[derive(Default)]
struct Thumbnails {
    by_card: HashMap<String, (usize, Option<egui::TextureHandle>)>,
}

impl Thumbnails {
    fn get(&mut self, ctx: &egui::Context, card_id: &str, doc: &Arc<Vec<u8>>) -> Option<egui::TextureHandle> {
        let key = Arc::as_ptr(doc) as usize;
        if let Some((k, tex)) = self.by_card.get(card_id)
            && *k == key
        {
            return tex.clone();
        }
        let tex = figcraft_format::thumbnail::thumbnail_png(std::io::Cursor::new(doc.as_slice()))
            .and_then(|png| image::load_from_memory_with_format(&png, image::ImageFormat::Png).ok())
            .map(|img| {
                let rgba = img.into_rgba8();
                let size = [rgba.width() as usize, rgba.height() as usize];
                let color = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                ctx.load_texture(format!("thumb-{card_id}"), color, egui::TextureOptions::LINEAR)
            });
        self.by_card.insert(card_id.to_owned(), (key, tex.clone()));
        tex
    }
}

/// FigCraft's platform services, as Kanbas provides them.
struct KanbasServices {
    mailbox: Rc<RefCell<Mailbox>>,
    clipboard: Option<arboard::Clipboard>,
    egui_ctx: Option<egui::Context>,
}

/// A native dialog's future: the path picked.
fn picked(pick: impl std::future::Future<Output = Option<rfd::FileHandle>> + 'static) -> DialogFuture {
    Box::pin(async move { pick.await.map(|f| f.path().to_path_buf()) })
}

impl Services for KanbasServices {
    fn pick_open(&mut self, title: &str, exts: &[&str]) -> DialogFuture {
        picked(rfd::AsyncFileDialog::new().set_title(title).add_filter("Supported files", exts).pick_file())
    }
    fn pick_save(&mut self, title: &str, name: &str, exts: &[&str]) -> DialogFuture {
        picked(rfd::AsyncFileDialog::new().set_title(title).set_file_name(name).add_filter("File", exts).save_file())
    }
    fn pick_folder(&mut self, title: &str) -> DialogFuture {
        picked(rfd::AsyncFileDialog::new().set_title(title).pick_folder())
    }
    /// Saving the card's file goes to Kanbas, not to a file on disk.
    fn downloads(&self) -> bool {
        true
    }
    fn download(&mut self, _name: &str, bytes: &[u8]) -> bool {
        self.mailbox.borrow_mut().saved = Some(bytes.to_vec());
        true
    }
    fn host_file(&self) -> Option<String> {
        Some("card.figcraft".into())
    }
    fn clipboard_set_text(&mut self, s: &str) {
        if let Some(ctx) = &self.egui_ctx {
            ctx.copy_text(s.to_owned());
        }
    }
    fn set_egui_context(&mut self, ctx: &egui::Context) {
        self.egui_ctx = Some(ctx.clone());
    }
    fn clipboard_get_text(&mut self) -> Option<String> {
        self.clipboard.as_mut()?.get_text().ok()
    }
    fn clipboard_get_html(&mut self) -> Option<String> {
        self.clipboard.as_mut()?.get().html().ok()
    }
    fn clipboard_set_png(&mut self, w: u32, h: u32, rgba: &[u8]) {
        if let Some(c) = self.clipboard.as_mut() {
            let _ = c.set_image(arboard::ImageData { width: w as usize, height: h as usize, bytes: std::borrow::Cow::Borrowed(rgba) });
        }
    }
    fn clipboard_get_image(&mut self) -> Option<(u32, u32, Vec<u8>)> {
        let img = self.clipboard.as_mut()?.get_image().ok()?;
        let (w, h) = (u32::try_from(img.width).ok()?, u32::try_from(img.height).ok()?);
        if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 100_000_000 || img.bytes.len() != (w as usize) * (h as usize) * 4 {
            return None;
        }
        Some((w, h, img.bytes.into_owned()))
    }
    fn open_url(&mut self, url: &str) {
        if let Some(ctx) = &self.egui_ctx {
            ctx.open_url(egui::OpenUrl::new_tab(url));
        }
    }
    fn reveal_path(&mut self, path: &std::path::Path) {
        #[cfg(target_os = "windows")]
        let _ = std::process::Command::new("explorer").arg("/select,").arg(path).spawn();
        #[cfg(not(target_os = "windows"))]
        let _ = path;
    }
    fn save_prefs(&mut self, prefs: &Prefs) {
        self.mailbox.borrow_mut().prefs = Some(prefs.clone());
    }
}

/// Where a FigCraft preference blob is kept in Kanbas's settings.
pub const PREFS_SETTING: &str = "figcraft_prefs";

/// Serialized preferences (Kanbas keeps them in its own settings table).
pub fn prefs_to_json(p: &Prefs) -> Option<String> {
    serde_json::to_string(p).ok()
}

pub fn prefs_from_json(s: &str) -> Option<Prefs> {
    serde_json::from_str(s).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One frame of FigCraft's embedded editor, filling a 1280x800 window.
    fn frame(ctx: &egui::Context, host: &mut FigHost, t: f64, events: Vec<egui::Event>) {
        host.fig.before_input(ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0));
        let input = egui::RawInput { screen_rect: Some(screen), time: Some(t), events, ..Default::default() };
        let _ = ctx.run_ui(input, |ui| {
            let c = ui.ctx().clone();
            figcraft_ui_egui::windows::guard(&mut host.fig, &c, |f| f.ui(ui));
        });
    }

    #[test]
    fn card_documents_round_trip_and_save_when_changed() {
        let ctx = egui::Context::default();
        let mut host = FigHost::new(&ctx, None);
        assert!(host.fig.ui.embedded);

        // A card with no document asks for its kind, then gets a board.
        host.open("card-1", None).unwrap();
        assert!(host.needs_kind());
        let bytes = host.create(Kind::Board, "Retro").unwrap();
        assert!(!host.needs_kind());
        assert!(!bytes.is_empty());

        // The editor draws embedded: no Home, no exit request, no panic.
        for i in 0..4 {
            frame(&ctx, &mut host, f64::from(i) * 0.05, vec![]);
        }
        assert!(!host.fig.wants_exit());
        assert!(host.take_save(false).is_none(), "an untouched document has nothing to save");
        // FigCraft installed its fonts with Kanbas's in front: Inter at Kanbas's weights, and icons.
        let families = ctx.fonts(|f| f.definitions().families.clone());
        for name in ["inter-500", "inter-700", "icons"] {
            assert!(families.contains_key(&egui::FontFamily::Name(name.into())), "{name} missing");
        }
        assert_eq!(families[&egui::FontFamily::Proportional][0], "kanbas-inter-400");
        assert_eq!(families[&egui::FontFamily::Name("semibold".into())][0], "kanbas-inter-600");
        // FigCraft's editor drew with Kanbas's palette: the indigo accent and the redesign's panels.
        let t = figcraft_ui_egui::theme::Tokens::get(&ctx);
        assert_eq!(t.accent, crate::theme::hex("#5E6AD2"));
        assert_eq!(t.panel, crate::theme::Palette::dark().inset);
        assert_eq!(figcraft_ui_egui::theme::BRAND, crate::theme::hex("#5E6AD2"));

        // An edit makes it due; `now` writes it at once and marks it saved.
        host.fig.session.execute("shape.rectangle", &serde_json::json!({"x": 10, "y": 10, "width": 60, "height": 40})).unwrap();
        let saved = host.take_save(true).expect("changed").unwrap();
        assert!(host.take_save(true).is_none(), "saved documents are clean");
        host.close();
        assert!(!host.is_open());

        // Reopening the saved bytes gives back a board with the rectangle.
        host.open("card-1", Some(&saved)).unwrap();
        let ds = &host.fig.session.docs[0];
        assert_eq!(format!("{:?}", ds.doc.kind), "Board");
        assert!(!ds.is_dirty());
        let found = host.fig.session.execute("node.find", &serde_json::json!({"type": "RECTANGLE"})).unwrap();
        assert_eq!(found["total"], 1, "{found}");
    }

    #[test]
    fn clearing_lets_a_board_become_a_design() {
        let ctx = egui::Context::default();
        let mut host = FigHost::new(&ctx, None);
        host.open("card-3", None).unwrap();
        host.create(Kind::Board, "Plan").unwrap();
        host.clear();
        assert!(host.is_open() && host.needs_kind(), "the card stays open, asking for a kind");
        assert!(host.take_save(true).is_none(), "nothing left to save");
        let bytes = host.create(Kind::Design, "Plan").unwrap();
        host.open("card-3", Some(&bytes)).unwrap();
        assert_eq!(format!("{:?}", host.fig.session.docs[0].doc.kind), "Design");
    }

    #[test]
    fn closing_the_last_file_asks_the_host_to_leave() {
        let ctx = egui::Context::default();
        let mut host = FigHost::new(&ctx, None);
        host.open("card-2", None).unwrap();
        host.create(Kind::Design, "Landing").unwrap();
        frame(&ctx, &mut host, 0.0, vec![]);
        host.fig.session.execute("file.close", &serde_json::json!({"index": 0, "force": true})).unwrap();
        frame(&ctx, &mut host, 0.05, vec![]);
        assert!(host.fig.wants_exit());
    }

    /// Kanbas's own UI (drawn while FigCraft's isn't) still gets Escape and the edit chords.
    #[test]
    fn board_frames_keep_the_window_keys() {
        let ctx = egui::Context::default();
        let mut host = FigHost::new(&ctx, None);
        let key = |key, modifiers| egui::Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers };
        let mut seen = Vec::new();
        for (i, events) in [vec![], vec![key(egui::Key::Escape, egui::Modifiers::NONE)], vec![key(egui::Key::Z, egui::Modifiers::COMMAND)], vec![egui::Event::Text("a".into())]].into_iter().enumerate() {
            host.fig.before_input(&ctx);
            let input = egui::RawInput { time: Some(i as f64 * 0.05), events, ..Default::default() };
            let _ = ctx.run_ui(input, |ui| {
                figcraft_ui_egui::framework::host_frame(ui.ctx(), egui::Id::unique("kanbas-board"));
                ui.input(|i| {
                    if i.key_pressed(egui::Key::Escape) {
                        seen.push("esc");
                    }
                    // Kanbas's undo uses `consume_shortcut`, which matches the key event's modifiers.
                    if i.events.iter().any(|e| matches!(e, egui::Event::Key { key: egui::Key::Z, pressed: true, modifiers, .. } if modifiers.command)) {
                        seen.push("undo");
                    }
                    if i.events.iter().any(|e| matches!(e, egui::Event::Text(t) if t == "a")) {
                        seen.push("text");
                    }
                });
            });
        }
        assert_eq!(seen, ["esc", "undo", "text"]);
    }
}
