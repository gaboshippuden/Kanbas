//! Cloud sync in the app: signing in, when cycles run, and bringing what they pulled into the
//! boards on screen. The network work happens on background threads ([`crate::sync`]).
//!
//! While a cycle runs, local saves wait (`KanbasApp::autosave`): a save rewrites the board list
//! and would otherwise drop a board the cycle just pulled. When the cycle ends, the app reloads
//! from the database, keeps its own unsaved edits on top, and the saves resume.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use eframe::egui::{self, Key, TextEdit};

use crate::app::KanbasApp;
use crate::sync::{self, Report, Session, SignUp};
use crate::theme::{Weight, sans};
use crate::widgets::{self, TextButton};

/// How often to sync while the app is open, and how soon after a local change.
const PERIOD: Duration = Duration::from_secs(180);
const AFTER_CHANGE: Duration = Duration::from_secs(8);
const RETRY: Duration = Duration::from_secs(60);

pub(crate) struct SyncClient {
    pub session: Option<Session>,
    device: String,
    db_path: PathBuf,
    data_dir: PathBuf,
    running: Option<Receiver<anyhow::Result<Report>>>,
    next_due: Instant,
    pub last_ok: Option<jiff::Timestamp>,
    pub last_error: Option<String>,
    pub dialog: Option<Dialog>,
}

#[derive(Default)]
pub(crate) struct Dialog {
    email: String,
    password: String,
    busy: Option<Receiver<anyhow::Result<AuthOutcome>>>,
    message: Option<(String, bool)>,
    focus: bool,
}

enum AuthOutcome {
    SignedIn(Session),
    ConfirmEmail,
}

impl SyncClient {
    pub fn new(db: &crate::db::Db, db_path: PathBuf, data_dir: PathBuf) -> Self {
        let session = db.setting(sync::SESSION_SETTING).ok().flatten().and_then(|s| serde_json::from_str(&s).ok());
        let device = match db.setting(sync::DEVICE_SETTING).ok().flatten() {
            Some(d) => d,
            None => {
                let d = crate::model::new_id();
                let _ = db.set_setting(sync::DEVICE_SETTING, &d);
                d
            }
        };
        Self {
            session,
            device,
            db_path,
            data_dir,
            running: None,
            // The first cycle shortly after startup.
            next_due: Instant::now() + Duration::from_secs(2),
            last_ok: None,
            last_error: None,
            dialog: None,
        }
    }

    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    /// A local change was saved: sync it soon.
    pub fn soon(&mut self) {
        self.next_due = self.next_due.min(Instant::now() + AFTER_CHANGE);
    }

    fn start(&mut self, ctx: &egui::Context) {
        let Some(session) = self.session.clone() else { return };
        let (tx, rx) = channel();
        let (db, dir, device, ctx) = (self.db_path.clone(), self.data_dir.clone(), self.device.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(sync::run_cycle(&db, &dir, session, &device));
            ctx.request_repaint();
        });
        self.running = Some(rx);
        self.next_due = Instant::now() + PERIOD;
    }

    /// The result of the cycle in flight, waiting at most `timeout`.
    pub fn wait_running(&mut self, timeout: Duration) -> Option<anyhow::Result<Report>> {
        self.running.take().and_then(|rx| rx.recv_timeout(timeout).ok())
    }

    /// One last cycle, waiting at most `timeout` (when the app closes).
    pub fn final_cycle(&mut self, timeout: Duration) {
        let Some(session) = self.session.clone() else { return };
        let (tx, rx) = channel();
        let (db, dir, device) = (self.db_path.clone(), self.data_dir.clone(), self.device.clone());
        std::thread::spawn(move || {
            let _ = tx.send(sync::run_cycle(&db, &dir, session, &device));
        });
        let _ = rx.recv_timeout(timeout);
    }

    pub fn status(&self) -> String {
        match (&self.session, self.running.is_some(), &self.last_error, &self.last_ok) {
            (None, ..) => "Not signed in".into(),
            (Some(_), true, ..) => "Syncing…".into(),
            (Some(_), false, Some(e), _) => format!("Sync failed: {e}"),
            (Some(_), false, None, Some(t)) => format!("Synced {}", ago(*t)),
            (Some(_), false, None, None) => "Waiting to sync".into(),
        }
    }
}

/// "just now", "3 min ago", "2 h ago".
fn ago(t: jiff::Timestamp) -> String {
    let secs = (jiff::Timestamp::now().as_second() - t.as_second()).max(0);
    match secs {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", secs / 60),
        _ => format!("{} h ago", secs / 3600),
    }
}

impl KanbasApp {
    /// Each frame: start a due cycle, take a finished one, and show the sign-in dialog.
    pub(crate) fn sync_tick(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.sync.running {
            match rx.try_recv() {
                Ok(result) => {
                    self.sync.running = None;
                    self.finish_sync(result);
                }
                Err(TryRecvError::Disconnected) => {
                    self.sync.running = None;
                    self.sync.last_error = Some("the sync stopped unexpectedly".into());
                }
                Err(TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(250)),
            }
        } else if self.sync.session.is_some() {
            // Only with no unsaved local edits: what is in the database is what syncs.
            let now = Instant::now();
            if self.last_change.is_none() && now >= self.sync.next_due {
                self.sync.start(ctx);
            } else {
                ctx.request_repaint_after(self.sync.next_due.saturating_duration_since(now).max(Duration::from_millis(500)));
            }
        }
        self.sync_dialog(ctx);
    }

    pub(crate) fn finish_sync(&mut self, result: anyhow::Result<Report>) {
        match result {
            Ok(report) => {
                if let Some(session) = report.session.clone()
                    && Some(&session) != self.sync.session.as_ref()
                {
                    self.save_session(Some(session));
                }
                self.sync.last_ok = Some(jiff::Timestamp::now());
                self.sync.last_error = None;
                if !report.boards_changed.is_empty() || !report.docs_changed.is_empty() {
                    self.reload_after_sync(&report);
                }
                if report.conflicts > 0 {
                    self.error = Some(format!(
                        "Sync found {} change(s) made on two devices; the older version was kept as a copy.",
                        report.conflicts
                    ));
                }
            }
            Err(e) => {
                self.sync.last_error = Some(format!("{e:#}"));
                self.sync.next_due = Instant::now() + RETRY;
            }
        }
    }

    /// Bring boards and canvases the cycle wrote into what is on screen, keeping unsaved edits.
    fn reload_after_sync(&mut self, report: &Report) {
        let fresh = match self.db.load_boards() {
            Ok(b) => b,
            Err(e) => {
                self.error = Some(format!("Couldn't load synced boards: {e:#}"));
                return;
            }
        };
        let active_id = self.boards[self.active].id.clone();
        let fresh_ids: HashSet<String> = fresh.iter().map(|b| b.id.clone()).collect();
        let mine: HashMap<String, crate::model::Board> = self.boards.iter().map(|b| (b.id.clone(), b.clone())).collect();
        let pending = self.last_change.is_some();
        let mut boards = Vec::new();
        for b in fresh {
            // A board edited here and not saved yet keeps the local version (it syncs next).
            let keep_mine = pending && (self.full_sync || self.dirty.contains(&b.id)) && !report.boards_changed.contains(&b.id);
            match mine.get(&b.id) {
                Some(local) if keep_mine => boards.push(local.clone()),
                // Gone here but still in the database: deleted locally, not saved yet.
                None if pending && self.full_sync && !report.boards_changed.contains(&b.id) => {}
                _ => boards.push(b),
            }
        }
        // Boards created here and not saved yet.
        for b in &self.boards {
            if !fresh_ids.contains(&b.id) {
                boards.push(b.clone());
            }
        }
        if boards.is_empty() {
            boards.push(crate::model::Board::new("My Board"));
        }
        // Canvases come from the database (they are written there directly).
        let docs: HashMap<String, std::sync::Arc<Vec<u8>>> = match self.db.load_boards() {
            Ok(all) => all.into_iter().flat_map(|b| b.cards).filter_map(|c| c.canvas_doc.map(|d| (c.id, d))).collect(),
            Err(_) => HashMap::new(),
        };
        for card in boards.iter_mut().flat_map(|b| b.cards.iter_mut()) {
            card.canvas_doc = docs.get(&card.id).cloned();
        }
        self.boards = boards;
        self.active = self.boards.iter().position(|b| b.id == active_id).unwrap_or(0);
        // Snapshots from before the sync would bring stale boards back.
        self.undo.clear();
        self.redo.clear();
        // An open canvas whose card changed elsewhere: reopen it, unless it has unsaved edits.
        if let Some(card_id) = self.fig.card_id.clone()
            && report.docs_changed.contains(&card_id)
            && !self.fig.has_unsaved()
        {
            let doc = self.boards.iter().flat_map(|b| &b.cards).find(|c| c.id == card_id).and_then(|c| c.canvas_doc.clone());
            if let Err(e) = self.fig.open(&card_id, doc.as_deref().map(Vec::as_slice)) {
                self.error = Some(format!("{e:#}"));
            }
        }
    }

    fn save_session(&mut self, session: Option<Session>) {
        let res = match &session {
            Some(s) => self.db.set_setting(sync::SESSION_SETTING, &serde_json::to_string(s).unwrap_or_default()),
            None => self.db.set_setting(sync::SESSION_SETTING, ""),
        };
        if let Err(e) = res {
            self.error = Some(format!("Couldn't keep the sign-in: {e:#}"));
        }
        self.sync.session = session;
    }

    fn signed_in(&mut self, session: Session) {
        // Another account than last time: everything here is new to it.
        let last_user = self.db.setting("sync_user").ok().flatten();
        if last_user.as_deref() != Some(session.user_id.as_str()) {
            let _ = self.db.reset_sync();
            let _ = self.db.set_setting("sync_user", &session.user_id);
        }
        self.save_session(Some(session));
        self.sync.last_error = None;
        self.sync.next_due = Instant::now();
    }

    pub(crate) fn open_sync_dialog(&mut self) {
        self.sync.dialog = Some(Dialog { focus: true, ..Default::default() });
    }

    fn sync_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.sync.dialog.take() else { return };
        let pal = self.pal;

        // A sign-in or sign-up that finished.
        if let Some(rx) = &dialog.busy {
            match rx.try_recv() {
                Ok(Ok(AuthOutcome::SignedIn(session))) => {
                    dialog.busy = None;
                    dialog.password.clear();
                    dialog.message = Some(("Signed in. Your boards will sync now.".into(), false));
                    self.signed_in(session);
                }
                Ok(Ok(AuthOutcome::ConfirmEmail)) => {
                    dialog.busy = None;
                    dialog.message = Some(("Account created. Open the confirmation email, then sign in here.".into(), false));
                }
                Ok(Err(e)) => {
                    dialog.busy = None;
                    dialog.message = Some((format!("{e:#}"), true));
                }
                Err(TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(150)),
                Err(TryRecvError::Disconnected) => dialog.busy = None,
            }
        }

        let mut close = false;
        let mut action: Option<(&'static str, String, String)> = None;
        let mut sign_out = false;
        let mut sync_now = false;
        let busy = dialog.busy.is_some();
        let modal = egui::Modal::new(egui::Id::unique("sync-dialog"))
            .frame(widgets::dialog_frame(&pal))
            .backdrop_color(pal.scrim)
            .show(ctx, |ui| {
                ui.set_width(340.0);
                ui.spacing_mut().item_spacing.y = 8.0;
                ui.label(widgets::txt("Cloud sync", sans(15.0, Weight::Semibold), pal.fg));
                match &self.sync.session {
                    Some(s) => {
                        ui.label(widgets::txt(format!("Signed in as {}", s.email), sans(13.0, Weight::Regular), pal.fg_secondary));
                        let color = if self.sync.last_error.is_some() { pal.danger } else { pal.fg_muted };
                        ui.add(egui::Label::new(widgets::txt(self.sync.status(), sans(12.5, Weight::Regular), color)).wrap());
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if TextButton::primary(&pal, None, "Sync now").enabled(!self.sync.is_running()).show(ui).clicked() {
                                sync_now = true;
                            }
                            if TextButton::secondary(&pal, None, "Sign out").show(ui).clicked() {
                                sign_out = true;
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if TextButton::ghost(&pal, "Close").show(ui).clicked() {
                                    close = true;
                                }
                            });
                        });
                    }
                    None => {
                        ui.add(
                            egui::Label::new(widgets::txt(
                                "Sign in to keep your boards and canvases in sync across your devices.",
                                sans(13.0, Weight::Regular),
                                pal.fg_muted,
                            ))
                            .wrap(),
                        );
                        let email = widgets::input(
                            ui,
                            &pal,
                            TextEdit::singleline(&mut dialog.email).hint_text(widgets::hint("Email", &pal)).desired_width(f32::INFINITY),
                            pal.secondary,
                        );
                        widgets::focus_once(&email, &mut dialog.focus);
                        let pw = widgets::input(
                            ui,
                            &pal,
                            TextEdit::singleline(&mut dialog.password).password(true).hint_text(widgets::hint("Password", &pal)).desired_width(f32::INFINITY),
                            pal.secondary,
                        );
                        let enter = pw.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                        if let Some((msg, err)) = &dialog.message {
                            ui.add(egui::Label::new(widgets::txt(msg, sans(12.5, Weight::Regular), if *err { pal.danger } else { pal.success })).wrap());
                        }
                        ui.add_space(4.0);
                        let ready = !busy && dialog.email.contains('@') && dialog.password.len() >= 6;
                        ui.horizontal(|ui| {
                            if TextButton::primary(&pal, None, if busy { "Signing in…" } else { "Sign in" }).enabled(ready).show(ui).clicked() || (enter && ready) {
                                action = Some(("in", dialog.email.clone(), dialog.password.clone()));
                            }
                            if TextButton::secondary(&pal, None, "Create account").enabled(ready).show(ui).clicked() {
                                action = Some(("up", dialog.email.clone(), dialog.password.clone()));
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if TextButton::ghost(&pal, "Close").show(ui).clicked() {
                                    close = true;
                                }
                            });
                        });
                        ui.label(widgets::txt("At least 6 characters.", sans(11.5, Weight::Regular), pal.fg_faint));
                    }
                }
            });
        if modal.should_close() && !busy {
            close = true;
        }

        if let Some((kind, email, password)) = action {
            let (tx, rx) = channel();
            let ctx2 = ctx.clone();
            std::thread::spawn(move || {
                let result = if kind == "in" {
                    sync::sign_in(&email, &password).map(AuthOutcome::SignedIn)
                } else {
                    sync::sign_up(&email, &password).map(|r| match r {
                        SignUp::SignedIn(s) => AuthOutcome::SignedIn(s),
                        SignUp::ConfirmEmail => AuthOutcome::ConfirmEmail,
                    })
                };
                let _ = tx.send(result);
                ctx2.request_repaint();
            });
            dialog.busy = Some(rx);
            dialog.message = None;
        }
        if sync_now {
            self.sync.next_due = Instant::now();
        }
        if sign_out {
            self.save_session(None);
            self.sync.last_ok = None;
            self.sync.last_error = None;
        }
        if !close {
            self.sync.dialog = Some(dialog);
        }
    }
}
