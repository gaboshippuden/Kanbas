//! Cloud sync with Supabase, for one person's devices.
//!
//! What syncs are *units*: each board (columns, cards, tags; as JSON in the `kanbas_units` table)
//! and each card's canvas (a row there for its timestamp, the `.figcraft` file in the
//! `kanbas-docs` bucket). The local database records, per unit, when it last changed here and
//! which version was last synced (`sync_state`), so a cycle knows what to push, what to pull and
//! what changed on both sides:
//!
//! - changed here only: push; changed in the cloud only: pull;
//! - changed on both: the newer wins; a board that loses is kept as a copy named "(conflict)",
//!   a canvas that loses is kept as a file in `conflicts/`;
//! - deletions travel as tombstones.
//!
//! A cycle runs on its own thread with its own database connection and reports what it changed,
//! so the app reloads those boards. The schema to create in the project is `supabase/schema.sql`.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::db::{Db, SyncState};
use crate::model::{Board, Card, ChecklistItem, Column, Tag};

/// The Supabase project (the publishable key is meant to ship in the app; row level security
/// keeps each account's data to itself).
pub const SUPABASE_URL: &str = "https://nlytfbbrytgpkmcytzcy.supabase.co";
pub const SUPABASE_KEY: &str = "sb_publishable_OvBU_KSohzzNtKUpJ1AKog_uxmc1xLL";
const BUCKET: &str = "kanbas-docs";
const TABLE: &str = "kanbas_units";

/// Settings keys in the local database.
pub const SESSION_SETTING: &str = "sync_session";
pub const DEVICE_SETTING: &str = "device_id";

pub fn now_ms() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}

// ── Auth ─────────────────────────────────────────────────────────────────

/// A signed-in account (kept in the local settings so the app stays signed in).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Session {
    pub access_token: String,
    pub refresh_token: String,
    /// When the access token expires (ms since the epoch).
    pub expires_at: i64,
    pub user_id: String,
    pub email: String,
}

impl Session {
    fn from_token_response(v: &Value) -> Result<Self> {
        let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
        let user = v.get("user").ok_or_else(|| anyhow!("no user in the response"))?;
        Ok(Self {
            access_token: s("access_token").ok_or_else(|| anyhow!("no access token in the response"))?,
            refresh_token: s("refresh_token").ok_or_else(|| anyhow!("no refresh token in the response"))?,
            expires_at: now_ms() + v.get("expires_in").and_then(Value::as_i64).unwrap_or(3600) * 1000,
            user_id: user.get("id").and_then(Value::as_str).unwrap_or_default().to_owned(),
            email: user.get("email").and_then(Value::as_str).unwrap_or_default().to_owned(),
        })
    }

    fn expiring(&self) -> bool {
        self.expires_at - now_ms() < 120_000
    }
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(60)))
        .http_status_as_error(false)
        .build()
        .into()
}

/// Read a response: its body as JSON on success, a readable error otherwise.
fn json_of(mut resp: ureq::http::Response<ureq::Body>) -> Result<Value> {
    let status = resp.status();
    let text = resp.body_mut().with_config().limit(64 * 1024 * 1024).read_to_string().unwrap_or_default();
    if !status.is_success() {
        bail!("{}", api_error(status.as_u16(), &text));
    }
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&text).context("reading the server's answer")
}

/// The message in a Supabase error body, made readable.
fn api_error(status: u16, body: &str) -> String {
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let msg = ["msg", "message", "error_description", "error"]
        .iter()
        .find_map(|k| v.get(*k).and_then(Value::as_str))
        .unwrap_or(body)
        .trim()
        .to_owned();
    match status {
        400 if msg.to_lowercase().contains("invalid login") => "Wrong email or password.".into(),
        401 | 403 => format!("Not allowed ({status}): {msg}"),
        _ => format!("Server error {status}: {msg}"),
    }
}

/// What signing up gave: a session, or a confirmation email to click first.
pub enum SignUp {
    SignedIn(Session),
    ConfirmEmail,
}

pub fn sign_in(email: &str, password: &str) -> Result<Session> {
    let resp = agent()
        .post(format!("{SUPABASE_URL}/auth/v1/token?grant_type=password"))
        .header("apikey", SUPABASE_KEY)
        .send_json(json!({ "email": email.trim(), "password": password }))?;
    Session::from_token_response(&json_of(resp)?)
}

pub fn sign_up(email: &str, password: &str) -> Result<SignUp> {
    let resp = agent()
        .post(format!("{SUPABASE_URL}/auth/v1/signup"))
        .header("apikey", SUPABASE_KEY)
        .send_json(json!({ "email": email.trim(), "password": password }))?;
    let v = json_of(resp)?;
    if v.get("access_token").is_some() { Ok(SignUp::SignedIn(Session::from_token_response(&v)?)) } else { Ok(SignUp::ConfirmEmail) }
}

fn refresh(session: &Session) -> Result<Session> {
    let resp = agent()
        .post(format!("{SUPABASE_URL}/auth/v1/token?grant_type=refresh_token"))
        .header("apikey", SUPABASE_KEY)
        .send_json(json!({ "refresh_token": session.refresh_token }))?;
    Session::from_token_response(&json_of(resp)?)
}

// ── Remote ───────────────────────────────────────────────────────────────

/// A unit as the cloud has it.
#[derive(Clone, Debug, Deserialize)]
struct RemoteUnit {
    id: String,
    updated_at: i64,
    #[serde(default)]
    deleted: bool,
    #[serde(default)]
    data: Option<Value>,
}

struct Remote {
    agent: ureq::Agent,
    session: Session,
}

impl Remote {
    fn auth(&self) -> String {
        format!("Bearer {}", self.session.access_token)
    }

    fn units(&self) -> Result<Vec<RemoteUnit>> {
        let resp = self
            .agent
            .get(format!("{SUPABASE_URL}/rest/v1/{TABLE}?select=id,updated_at,deleted,data"))
            .header("apikey", SUPABASE_KEY)
            .header("Authorization", &self.auth())
            .call()?;
        Ok(serde_json::from_value(json_of(resp)?)?)
    }

    fn put_unit(&self, id: &str, kind: &str, updated_at: i64, device: &str, deleted: bool, data: Option<Value>) -> Result<()> {
        let row = json!({
            "user_id": self.session.user_id, "id": id, "kind": kind, "updated_at": updated_at,
            "device": device, "deleted": deleted, "data": data,
        });
        let resp = self
            .agent
            .post(format!("{SUPABASE_URL}/rest/v1/{TABLE}?on_conflict=user_id,id"))
            .header("apikey", SUPABASE_KEY)
            .header("Authorization", &self.auth())
            .header("Prefer", "resolution=merge-duplicates,return=minimal")
            .send_json(json!([row]))?;
        json_of(resp).map(drop)
    }

    fn doc_url(&self, card_id: &str) -> String {
        format!("{SUPABASE_URL}/storage/v1/object/{BUCKET}/{}/{card_id}.figcraft", self.session.user_id)
    }

    fn upload_doc(&self, card_id: &str, bytes: &[u8]) -> Result<()> {
        let resp = self
            .agent
            .post(self.doc_url(card_id))
            .header("apikey", SUPABASE_KEY)
            .header("Authorization", &self.auth())
            .header("x-upsert", "true")
            .header("Content-Type", "application/octet-stream")
            .send(bytes)?;
        json_of(resp).map(drop)
    }

    fn download_doc(&self, card_id: &str) -> Result<Vec<u8>> {
        let mut resp = self.agent.get(self.doc_url(card_id)).header("apikey", SUPABASE_KEY).header("Authorization", &self.auth()).call()?;
        let status = resp.status();
        let bytes = resp.body_mut().with_config().limit(1024 * 1024 * 1024).read_to_vec()?;
        if !status.is_success() {
            bail!("{}", api_error(status.as_u16(), &String::from_utf8_lossy(&bytes)));
        }
        Ok(bytes)
    }

    fn delete_doc(&self, card_id: &str) -> Result<()> {
        let resp = self.agent.delete(self.doc_url(card_id)).header("apikey", SUPABASE_KEY).header("Authorization", &self.auth()).call()?;
        // Already gone is fine.
        if resp.status().as_u16() == 404 || resp.status().as_u16() == 400 {
            return Ok(());
        }
        json_of(resp).map(drop)
    }
}

// ── Boards as JSON ───────────────────────────────────────────────────────

/// A board's synced content (canvases travel separately).
pub fn board_to_json(board: &Board, position: usize) -> Value {
    json!({
        "id": board.id, "name": board.name, "created_at": board.created_at, "position": position,
        "columns": board.columns.iter().map(|c| json!({"id": c.id, "title": c.title, "color": c.color})).collect::<Vec<_>>(),
        "tags": board.tags.iter().map(|t| json!({"id": t.id, "label": t.label, "color": t.color})).collect::<Vec<_>>(),
        "cards": board.cards.iter().map(|c| json!({
            "id": c.id, "column_id": c.column_id, "title": c.title, "description": c.description,
            "tag_ids": c.tag_ids, "due_date": c.due_date.map(|d| d.to_string()), "created_at": c.created_at,
            "checklist": c.checklist.iter().map(|i| json!({"id": i.id, "text": i.text, "done": i.done})).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    })
}

/// A board from its synced JSON, and its position in the board list.
pub fn board_from_json(v: &Value) -> Result<(Board, usize)> {
    let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_owned();
    let arr = |k: &str| v.get(k).and_then(Value::as_array).cloned().unwrap_or_default();
    let id = s(v, "id");
    if id.is_empty() {
        bail!("a synced board has no id");
    }
    let board = Board {
        id,
        name: s(v, "name"),
        created_at: s(v, "created_at"),
        columns: arr("columns").iter().map(|c| Column { id: s(c, "id"), title: s(c, "title"), color: s(c, "color") }).collect(),
        tags: arr("tags").iter().map(|t| Tag { id: s(t, "id"), label: s(t, "label"), color: s(t, "color") }).collect(),
        cards: arr("cards")
            .iter()
            .map(|c| Card {
                id: s(c, "id"),
                column_id: s(c, "column_id"),
                title: s(c, "title"),
                description: s(c, "description"),
                tag_ids: c.get("tag_ids").and_then(Value::as_array).map(|a| a.iter().filter_map(|t| t.as_str().map(str::to_owned)).collect()).unwrap_or_default(),
                due_date: c.get("due_date").and_then(Value::as_str).and_then(|d| d.parse().ok()),
                checklist: c
                    .get("checklist")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().map(|i| ChecklistItem { id: s(i, "id"), text: s(i, "text"), done: i.get("done").and_then(Value::as_bool).unwrap_or(false) }).collect())
                    .unwrap_or_default(),
                created_at: s(c, "created_at"),
                canvas_data: None,
                canvas_doc: None,
            })
            .collect(),
    };
    let position = v.get("position").and_then(Value::as_u64).unwrap_or(u64::MAX) as usize;
    Ok((board, position))
}

// ── A cycle ──────────────────────────────────────────────────────────────

/// What a cycle did, for the app to reload and show.
#[derive(Debug, Default)]
pub struct Report {
    /// The session after the cycle (refreshed when it was about to expire).
    pub session: Option<Session>,
    /// Boards written from the cloud (added, changed or removed here).
    pub boards_changed: BTreeSet<String>,
    /// Cards whose canvas was written from the cloud (or removed).
    pub docs_changed: BTreeSet<String>,
    pub pushed: usize,
    pub pulled: usize,
    pub conflicts: usize,
}

/// Unit ids: `board:<id>` and `doc:<card id>`.
fn split(id: &str) -> Option<(&str, &str)> {
    id.split_once(':')
}

/// One sync cycle against the cloud, on the database at `db_path` (its own connection).
pub fn run_cycle(db_path: &Path, data_dir: &Path, session: Session, device: &str) -> Result<Report> {
    let session = if session.expiring() { refresh(&session).context("renewing the sign-in")? } else { session };
    let remote = Remote { agent: agent(), session: session.clone() };
    let mut db = Db::open(db_path)?;
    let mut report = Report { session: Some(session), ..Default::default() };

    let remote_units: HashMap<String, RemoteUnit> = remote.units().context("reading the cloud")?.into_iter().map(|u| (u.id.clone(), u)).collect();
    let local: HashMap<String, SyncState> = db.sync_states()?;
    let ids: BTreeSet<&String> = remote_units.keys().chain(local.keys()).collect();

    for id in ids {
        let Some((kind, key)) = split(id) else { continue };
        let st = local.get(id).cloned().unwrap_or_default();
        let r = remote_units.get(id);
        let remote_at = r.map(|u| u.updated_at);
        let local_changed = st.local_updated > st.synced_updated;
        let remote_changed = remote_at.is_some_and(|at| at != st.synced_updated);
        if !local_changed && !remote_changed {
            continue;
        }
        // Both changed since the last sync: the newer wins, the other is kept aside.
        let both = local_changed && remote_changed;
        let local_wins = !remote_changed || (both && st.local_updated >= remote_at.unwrap_or(0));
        if both {
            report.conflicts += 1;
        }

        if local_wins {
            if both && let Some(r) = r {
                keep_remote_copy(&mut db, &remote, data_dir, kind, key, r, &mut report)?;
            }
            push(&mut db, &remote, kind, key, &st, device)?;
            db.set_sync_state(id, st.local_updated, st.local_updated, st.deleted)?;
            report.pushed += 1;
        } else if let Some(r) = r {
            if both {
                keep_local_copy(&mut db, data_dir, kind, key, &mut report)?;
            }
            pull(&mut db, &remote, kind, key, r, &mut report)?;
            db.set_sync_state(id, r.updated_at, r.updated_at, r.deleted)?;
            report.pulled += 1;
        }
    }
    Ok(report)
}

fn push(db: &mut Db, remote: &Remote, kind: &str, key: &str, st: &SyncState, device: &str) -> Result<()> {
    let id = format!("{kind}:{key}");
    match kind {
        "board" => {
            let board = if st.deleted { None } else { db.board_with_position(key)? };
            match board {
                Some((board, pos)) => remote.put_unit(&id, kind, st.local_updated, device, false, Some(board_to_json(&board, pos)))?,
                None => remote.put_unit(&id, kind, st.local_updated, device, true, None)?,
            }
        }
        "doc" => {
            let bytes = if st.deleted { None } else { db.card_doc(key)? };
            match bytes {
                Some(bytes) => {
                    remote.upload_doc(key, &bytes)?;
                    remote.put_unit(&id, kind, st.local_updated, device, false, None)?;
                }
                None => {
                    remote.delete_doc(key)?;
                    remote.put_unit(&id, kind, st.local_updated, device, true, None)?;
                }
            }
        }
        _ => {}
    }
    Ok(())
}

fn pull(db: &mut Db, remote: &Remote, kind: &str, key: &str, r: &RemoteUnit, report: &mut Report) -> Result<()> {
    match kind {
        "board" => {
            if r.deleted {
                db.remove_board(key)?;
            } else if let Some(data) = &r.data {
                let (board, pos) = board_from_json(data)?;
                db.put_board(&board, pos)?;
            }
            report.boards_changed.insert(key.to_owned());
        }
        "doc" => {
            if r.deleted {
                db.delete_card_doc(key)?;
            } else {
                let bytes = remote.download_doc(key).with_context(|| format!("downloading the canvas of card {key}"))?;
                db.save_card_doc(key, &bytes)?;
            }
            report.docs_changed.insert(key.to_owned());
        }
        _ => {}
    }
    Ok(())
}

/// The cloud's version lost: keep it here, so nothing is lost.
fn keep_remote_copy(db: &mut Db, remote: &Remote, data_dir: &Path, kind: &str, key: &str, r: &RemoteUnit, report: &mut Report) -> Result<()> {
    match kind {
        "board" if !r.deleted => {
            if let Some(data) = &r.data {
                let (board, pos) = board_from_json(data)?;
                let copy = conflict_copy(&board);
                db.put_board(&copy, pos.saturating_add(1))?;
                // A new board: it syncs as such on the next cycle.
                db.bump(&format!("board:{}", copy.id))?;
                report.boards_changed.insert(copy.id);
            }
        }
        "doc" if !r.deleted => {
            if let Ok(bytes) = remote.download_doc(key) {
                save_conflict_file(data_dir, key, "cloud", &bytes)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// The local version lost: keep it here before the cloud's replaces it.
fn keep_local_copy(db: &mut Db, data_dir: &Path, kind: &str, key: &str, report: &mut Report) -> Result<()> {
    match kind {
        "board" => {
            if let Some((board, pos)) = db.board_with_position(key)? {
                let copy = conflict_copy(&board);
                db.put_board(&copy, pos.saturating_add(1))?;
                db.bump(&format!("board:{}", copy.id))?;
                report.boards_changed.insert(copy.id);
            }
        }
        "doc" => {
            if let Some(bytes) = db.card_doc(key)? {
                save_conflict_file(data_dir, key, "local", &bytes)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// A copy of `board` with fresh ids, named "(conflict)". Its cards keep no canvas.
fn conflict_copy(board: &Board) -> Board {
    let mut copy = board.clone();
    copy.id = crate::model::new_id();
    copy.name = format!("{} (conflict)", board.name);
    for card in &mut copy.cards {
        card.id = crate::model::new_id();
        card.canvas_doc = None;
        card.canvas_data = None;
    }
    copy
}

fn save_conflict_file(data_dir: &Path, card_id: &str, which: &str, bytes: &[u8]) -> Result<PathBuf> {
    let dir = data_dir.join("conflicts");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{card_id}-{which}-{}.figcraft", now_ms()));
    std::fs::write(&path, bytes)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boards_round_trip_through_json() {
        let mut board = Board::new("Plan");
        let col = board.columns[1].id.clone();
        board.tags.push(Tag { id: "t".into(), label: "Bug".into(), color: "#EB5757".into() });
        let mut card = Card::new(&col, "Ship");
        card.tag_ids.push("t".into());
        card.due_date = Some("2026-12-24".parse().unwrap());
        card.checklist.push(ChecklistItem { id: "i".into(), text: "test".into(), done: true });
        card.description = "**bold**".into();
        board.cards.push(card);
        let (back, pos) = board_from_json(&board_to_json(&board, 3)).unwrap();
        assert_eq!(back, board);
        assert_eq!(pos, 3);
    }
}
