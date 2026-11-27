//! SQLite persistence. Local-first: one database file per user profile.
//!
//! Boards are saved as a unit: on save, a board's rows are rewritten inside a
//! single transaction. Data volumes for a personal Kanban are small, so this
//! keeps the write path simple and always consistent.

use std::path::Path;

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::model::{Board, Card, ChecklistItem, Column, Tag};

const MIGRATIONS: &[&str] = &[
    // v1
    r#"
    CREATE TABLE boards (
        id          TEXT PRIMARY KEY,
        name        TEXT NOT NULL,
        position    INTEGER NOT NULL,
        created_at  TEXT NOT NULL
    );
    CREATE TABLE columns (
        id          TEXT PRIMARY KEY,
        board_id    TEXT NOT NULL REFERENCES boards(id) ON DELETE CASCADE,
        title       TEXT NOT NULL,
        color       TEXT NOT NULL,
        position    INTEGER NOT NULL
    );
    CREATE TABLE tags (
        id          TEXT PRIMARY KEY,
        board_id    TEXT NOT NULL REFERENCES boards(id) ON DELETE CASCADE,
        label       TEXT NOT NULL,
        color       TEXT NOT NULL,
        position    INTEGER NOT NULL
    );
    CREATE TABLE cards (
        id          TEXT PRIMARY KEY,
        board_id    TEXT NOT NULL REFERENCES boards(id) ON DELETE CASCADE,
        column_id   TEXT NOT NULL,
        title       TEXT NOT NULL,
        description TEXT NOT NULL DEFAULT '',
        due_date    TEXT,
        created_at  TEXT NOT NULL,
        canvas_data TEXT,
        position    INTEGER NOT NULL
    );
    CREATE TABLE card_tags (
        card_id     TEXT NOT NULL REFERENCES cards(id) ON DELETE CASCADE,
        tag_id      TEXT NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
        position    INTEGER NOT NULL,
        PRIMARY KEY (card_id, tag_id)
    );
    CREATE TABLE checklist_items (
        id          TEXT PRIMARY KEY,
        card_id     TEXT NOT NULL REFERENCES cards(id) ON DELETE CASCADE,
        text        TEXT NOT NULL,
        done        INTEGER NOT NULL,
        position    INTEGER NOT NULL
    );
    CREATE TABLE settings (
        key         TEXT PRIMARY KEY,
        value       TEXT NOT NULL
    );
    CREATE INDEX idx_columns_board ON columns(board_id);
    CREATE INDEX idx_tags_board ON tags(board_id);
    CREATE INDEX idx_cards_board ON cards(board_id);
    CREATE INDEX idx_checklist_card ON checklist_items(card_id);
    "#,
    // v2: move column and tag colours from the old Bauhaus palette to the
    // dark theme's (custom colours are left alone).
    r#"
    UPDATE columns SET color = CASE UPPER(color)
        WHEN '#1A1A1A' THEN '#5E6068'
        WHEN '#6E6A60' THEN '#8D8F97'
        WHEN '#A79C8D' THEN '#8D8F97'
        WHEN '#9A8F80' THEN '#8D8F97'
        WHEN '#EFE9DB' THEN '#E2E2E5'
        WHEN '#D8402E' THEN '#EB5757'
        WHEN '#D6552F' THEN '#F2994A'
        WHEN '#E8734C' THEN '#F2994A'
        WHEN '#F2B417' THEN '#F2C94C'
        WHEN '#EBA23C' THEN '#F2C94C'
        WHEN '#8FA87A' THEN '#4CB782'
        WHEN '#2454A6' THEN '#4EA7FC'
        ELSE color END;
    UPDATE tags SET color = CASE UPPER(color)
        WHEN '#2454A6' THEN '#4EA7FC'
        WHEN '#D8402E' THEN '#EB5757'
        WHEN '#F2B417' THEN '#F2C94C'
        WHEN '#8FA87A' THEN '#4CB782'
        WHEN '#1A1A1A' THEN '#8D8F97'
        WHEN '#EFE9DB' THEN '#BB87FC'
        ELSE color END;
    "#,
    // v3: each card's FigCraft document, apart from the board rows so a board save never
    // rewrites them.
    r#"
    CREATE TABLE card_docs (
        card_id     TEXT PRIMARY KEY,
        doc         BLOB NOT NULL
    );
    "#,
    // v4: cloud sync. Per unit ("board:<id>", "doc:<card id>"): when it last changed here, which
    // version was last synced, and whether it is a deletion. Existing data counts as changed.
    r#"
    CREATE TABLE sync_state (
        id              TEXT PRIMARY KEY,
        local_updated   INTEGER NOT NULL,
        synced_updated  INTEGER NOT NULL DEFAULT 0,
        deleted         INTEGER NOT NULL DEFAULT 0
    );
    INSERT INTO sync_state (id, local_updated)
        SELECT 'board:' || id, CAST(strftime('%s', 'now') AS INTEGER) * 1000 FROM boards;
    INSERT INTO sync_state (id, local_updated)
        SELECT 'doc:' || card_id, CAST(strftime('%s', 'now') AS INTEGER) * 1000 FROM card_docs;
    "#,
];

pub struct Db {
    conn: Connection,
}

/// A unit's sync bookkeeping (see migration v4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SyncState {
    /// When it last changed here (ms since the epoch).
    pub local_updated: i64,
    /// The version last pushed or pulled (its `updated_at`); 0 when never synced.
    pub synced_updated: i64,
    pub deleted: bool,
}

/// Mark unit `id` as changed here now (or deleted), always later than its previous change.
fn mark_changed(conn: &Connection, id: &str, deleted: bool) -> Result<()> {
    let now = crate::sync::now_ms();
    conn.execute(
        "INSERT INTO sync_state (id, local_updated, synced_updated, deleted) VALUES (?1, ?2, 0, ?3)
         ON CONFLICT(id) DO UPDATE SET
             local_updated = MAX(excluded.local_updated, sync_state.local_updated + 1),
             deleted = excluded.deleted",
        params![id, now, deleted],
    )?;
    Ok(())
}

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .with_context(|| format!("creating data dir {}", dir.display()))?;
        }
        let conn = Connection::open(path)
            .with_context(|| format!("opening database {}", path.display()))?;
        conn.pragma_update(None, "foreign_keys", true)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        // The sync thread has its own connection: wait for the other's writes instead of failing.
        conn.busy_timeout(std::time::Duration::from_secs(10))?;
        let mut db = Self { conn };
        db.migrate()?;
        Ok(db)
    }

    fn migrate(&mut self) -> Result<()> {
        let version: i64 = self
            .conn
            .pragma_query_value(None, "user_version", |r| r.get(0))?;
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
            let tx = self.conn.transaction()?;
            tx.execute_batch(sql)
                .with_context(|| format!("running migration v{}", i + 1))?;
            tx.pragma_update(None, "user_version", (i + 1) as i64)?;
            tx.commit()?;
        }
        Ok(())
    }

    pub fn load_boards(&self) -> Result<Vec<Board>> {
        let mut boards = Vec::new();
        let mut stmt = self
            .conn
            .prepare("SELECT id, name, created_at FROM boards ORDER BY position")?;
        let rows = stmt.query_map([], |r| {
            Ok(Board {
                id: r.get(0)?,
                name: r.get(1)?,
                created_at: r.get(2)?,
                columns: Vec::new(),
                cards: Vec::new(),
                tags: Vec::new(),
            })
        })?;
        for board in rows {
            let mut board = board?;
            self.load_board_children(&mut board)?;
            boards.push(board);
        }
        Ok(boards)
    }

    fn load_board_children(&self, board: &mut Board) -> Result<()> {
        let id = board.id.as_str();

        let mut stmt = self.conn.prepare(
            "SELECT id, title, color FROM columns WHERE board_id = ?1 ORDER BY position",
        )?;
        board.columns = stmt
            .query_map([id], |r| {
                Ok(Column { id: r.get(0)?, title: r.get(1)?, color: r.get(2)? })
            })?
            .collect::<rusqlite::Result<_>>()?;

        let mut stmt = self
            .conn
            .prepare("SELECT id, label, color FROM tags WHERE board_id = ?1 ORDER BY position")?;
        board.tags = stmt
            .query_map([id], |r| Ok(Tag { id: r.get(0)?, label: r.get(1)?, color: r.get(2)? }))?
            .collect::<rusqlite::Result<_>>()?;

        let mut stmt = self.conn.prepare(
            "SELECT id, column_id, title, description, due_date, created_at, canvas_data
             FROM cards WHERE board_id = ?1 ORDER BY position",
        )?;
        let cards: Vec<Card> = stmt
            .query_map([id], |r| {
                let due: Option<String> = r.get(4)?;
                Ok(Card {
                    id: r.get(0)?,
                    column_id: r.get(1)?,
                    title: r.get(2)?,
                    description: r.get(3)?,
                    tag_ids: Vec::new(),
                    due_date: due.and_then(|d| d.parse().ok()),
                    checklist: Vec::new(),
                    created_at: r.get(5)?,
                    canvas_data: r.get(6)?,
                    canvas_doc: None,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;

        let mut tag_stmt = self
            .conn
            .prepare("SELECT tag_id FROM card_tags WHERE card_id = ?1 ORDER BY position")?;
        let mut item_stmt = self.conn.prepare(
            "SELECT id, text, done FROM checklist_items WHERE card_id = ?1 ORDER BY position",
        )?;
        let mut doc_stmt = self.conn.prepare("SELECT doc FROM card_docs WHERE card_id = ?1")?;
        board.cards = cards
            .into_iter()
            .map(|mut card| {
                card.canvas_doc = doc_stmt
                    .query_row([&card.id], |r| r.get::<_, Vec<u8>>(0))
                    .optional()?
                    .map(std::sync::Arc::new);
                card.tag_ids = tag_stmt
                    .query_map([&card.id], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()?;
                card.checklist = item_stmt
                    .query_map([&card.id], |r| {
                        Ok(ChecklistItem { id: r.get(0)?, text: r.get(1)?, done: r.get(2)? })
                    })?
                    .collect::<rusqlite::Result<_>>()?;
                Ok(card)
            })
            .collect::<rusqlite::Result<_>>()?;
        Ok(())
    }

    /// Make the database match `boards` exactly: upsert every board (with its
    /// position) and drop boards that no longer exist. `dirty` limits which
    /// boards get their contents rewritten; `None` rewrites all of them.
    pub fn sync(&mut self, boards: &[Board], dirty: Option<&[String]>) -> Result<()> {
        let tx = self.conn.transaction()?;

        let keep: Vec<&str> = boards.iter().map(|b| b.id.as_str()).collect();
        let existing: Vec<String> = {
            let mut stmt = tx.prepare("SELECT id FROM boards")?;
            stmt.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        for id in existing.iter().filter(|id| !keep.contains(&id.as_str())) {
            tx.execute("DELETE FROM boards WHERE id = ?1", [id])?;
            mark_changed(&tx, &format!("board:{id}"), true)?;
        }

        for (pos, board) in boards.iter().enumerate() {
            tx.execute(
                "INSERT INTO boards (id, name, position, created_at) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(id) DO UPDATE SET name = excluded.name, position = excluded.position",
                params![board.id, board.name, pos as i64, board.created_at],
            )?;
            let rewrite = dirty.is_none_or(|d| d.contains(&board.id));
            if rewrite {
                write_board_children(&tx, board)?;
                mark_changed(&tx, &format!("board:{}", board.id), false)?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Store a card's FigCraft document (outside the board rows; see migration v3).
    pub fn save_card_doc(&self, card_id: &str, doc: &[u8]) -> Result<()> {
        self.conn.execute(
            "INSERT INTO card_docs (card_id, doc) VALUES (?1, ?2)
             ON CONFLICT(card_id) DO UPDATE SET doc = excluded.doc",
            params![card_id, doc],
        )?;
        mark_changed(&self.conn, &format!("doc:{card_id}"), false)?;
        Ok(())
    }

    /// Delete a card's FigCraft document (Clear canvas).
    pub fn delete_card_doc(&self, card_id: &str) -> Result<()> {
        self.conn.execute("DELETE FROM card_docs WHERE card_id = ?1", [card_id])?;
        mark_changed(&self.conn, &format!("doc:{card_id}"), true)?;
        Ok(())
    }

    /// Drop the documents of cards that no longer exist. Run at startup only: during a session an
    /// undo can bring a deleted card (and its document) back.
    pub fn purge_orphan_docs(&self) -> Result<usize> {
        let orphans: Vec<String> = {
            let mut stmt = self.conn.prepare("SELECT card_id FROM card_docs WHERE card_id NOT IN (SELECT id FROM cards)")?;
            stmt.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        for id in &orphans {
            self.delete_card_doc(id)?;
        }
        Ok(orphans.len())
    }

    // ── Sync (see `crate::sync`) ─────────────────────────────────────────

    pub fn sync_states(&self) -> Result<std::collections::HashMap<String, SyncState>> {
        let mut stmt = self.conn.prepare("SELECT id, local_updated, synced_updated, deleted FROM sync_state")?;
        let rows = stmt.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, SyncState { local_updated: r.get(1)?, synced_updated: r.get(2)?, deleted: r.get(3)? }))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn set_sync_state(&self, id: &str, local_updated: i64, synced_updated: i64, deleted: bool) -> Result<()> {
        self.conn.execute(
            "INSERT INTO sync_state (id, local_updated, synced_updated, deleted) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET local_updated = excluded.local_updated,
                 synced_updated = excluded.synced_updated, deleted = excluded.deleted",
            params![id, local_updated, synced_updated, deleted],
        )?;
        Ok(())
    }

    /// Mark unit `id` as changed here (it syncs on the next cycle).
    pub fn bump(&self, id: &str) -> Result<()> {
        mark_changed(&self.conn, id, false)
    }

    /// Forget all sync bookkeeping except what changed here (signing in to another account).
    pub fn reset_sync(&self) -> Result<()> {
        self.conn.execute("UPDATE sync_state SET synced_updated = 0", [])?;
        Ok(())
    }

    /// One board and its position in the board list.
    pub fn board_with_position(&self, id: &str) -> Result<Option<(Board, usize)>> {
        let row = self
            .conn
            .query_row("SELECT name, created_at, position FROM boards WHERE id = ?1", [id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?))
            })
            .optional()?;
        let Some((name, created_at, position)) = row else { return Ok(None) };
        let mut board = Board { id: id.to_owned(), name, created_at, columns: Vec::new(), cards: Vec::new(), tags: Vec::new() };
        self.load_board_children(&mut board)?;
        Ok(Some((board, position.max(0) as usize)))
    }

    /// Write a board from the cloud at `position` (not a local change). Its cards keep the old
    /// canvas JSON they had here; their FigCraft documents are separate units.
    pub fn put_board(&mut self, board: &Board, position: usize) -> Result<()> {
        let mut board = board.clone();
        if let Some((local, _)) = self.board_with_position(&board.id)? {
            for card in &mut board.cards {
                if let Some(old) = local.cards.iter().find(|c| c.id == card.id) {
                    card.canvas_data = old.canvas_data.clone();
                }
            }
        }
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO boards (id, name, position, created_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name, position = excluded.position",
            params![board.id, board.name, position.min(i64::MAX as usize) as i64, board.created_at],
        )?;
        write_board_children(&tx, &board)?;
        tx.commit()?;
        Ok(())
    }

    /// Remove a board the cloud deleted (not a local change).
    pub fn remove_board(&self, id: &str) -> Result<()> {
        self.conn.execute("DELETE FROM boards WHERE id = ?1", [id])?;
        Ok(())
    }

    pub fn card_doc(&self, card_id: &str) -> Result<Option<Vec<u8>>> {
        Ok(self.conn.query_row("SELECT doc FROM card_docs WHERE card_id = ?1", [card_id], |r| r.get(0)).optional()?)
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0))
            .optional()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [key, value],
        )?;
        Ok(())
    }
}

fn write_board_children(tx: &Transaction, board: &Board) -> Result<()> {
    let id = board.id.as_str();
    // Cards first: cascades card_tags and checklist items.
    tx.execute("DELETE FROM cards WHERE board_id = ?1", [id])?;
    tx.execute("DELETE FROM tags WHERE board_id = ?1", [id])?;
    tx.execute("DELETE FROM columns WHERE board_id = ?1", [id])?;

    let mut stmt = tx.prepare(
        "INSERT INTO columns (id, board_id, title, color, position) VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for (pos, c) in board.columns.iter().enumerate() {
        stmt.execute(params![c.id, id, c.title, c.color, pos as i64])?;
    }

    let mut stmt = tx.prepare(
        "INSERT INTO tags (id, board_id, label, color, position) VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for (pos, t) in board.tags.iter().enumerate() {
        stmt.execute(params![t.id, id, t.label, t.color, pos as i64])?;
    }

    let mut card_stmt = tx.prepare(
        "INSERT INTO cards (id, board_id, column_id, title, description, due_date, created_at, canvas_data, position)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
    )?;
    let mut tag_stmt =
        tx.prepare("INSERT INTO card_tags (card_id, tag_id, position) VALUES (?1, ?2, ?3)")?;
    let mut item_stmt = tx.prepare(
        "INSERT INTO checklist_items (id, card_id, text, done, position) VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for (pos, card) in board.cards.iter().enumerate() {
        card_stmt.execute(params![
            card.id,
            id,
            card.column_id,
            card.title,
            card.description,
            card.due_date.map(|d| d.to_string()),
            card.created_at,
            card.canvas_data,
            pos as i64,
        ])?;
        for (i, tag_id) in card.tag_ids.iter().enumerate() {
            // Skip dangling references rather than failing the whole save.
            if board.tag(tag_id).is_some() {
                tag_stmt.execute(params![card.id, tag_id, i as i64])?;
            }
        }
        for (i, item) in card.checklist.iter().enumerate() {
            item_stmt.execute(params![item.id, card.id, item.text, item.done, i as i64])?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Card;

    #[test]
    fn roundtrip_board() {
        let dir = std::env::temp_dir().join(format!("kanbas-test-{}", crate::model::new_id()));
        let path = dir.join("test.db");
        let mut db = Db::open(&path).unwrap();

        let mut board = Board::new("Test");
        let col = board.columns[1].id.clone();
        board.tags.push(Tag { id: "t1".into(), label: "Design".into(), color: "#2454A6".into() });
        let mut card = Card::new(&col, "Hello");
        card.tag_ids.push("t1".into());
        card.due_date = Some("2026-12-01".parse().unwrap());
        card.checklist.push(ChecklistItem { id: "i1".into(), text: "step".into(), done: true });
        board.cards.push(card);
        board.cards.push(Card::new(&col, "Second"));

        db.sync(std::slice::from_ref(&board), None).unwrap();
        let loaded = db.load_boards().unwrap();
        assert_eq!(loaded, vec![board.clone()]);

        // Rewrite after a move and a delete, then drop the board entirely.
        let (second, first) = (board.cards[1].id.clone(), board.cards[0].id.clone());
        board.move_card_before(&second, &col, Some(&first));
        assert_eq!(board.cards[0].id, second);
        board.delete_tag("t1");
        db.sync(std::slice::from_ref(&board), Some(&[board.id.clone()])).unwrap();
        assert_eq!(db.load_boards().unwrap(), vec![board]);

        db.sync(&[], None).unwrap();
        assert!(db.load_boards().unwrap().is_empty());
        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn card_docs_save_load_and_delete() {
        let dir = std::env::temp_dir().join(format!("kanbas-test-{}", crate::model::new_id()));
        let mut db = Db::open(&dir.join("test.db")).unwrap();
        let mut board = Board::new("B");
        let col = board.columns[0].id.clone();
        board.cards.push(Card::new(&col, "C"));
        let card = board.cards[0].id.clone();
        db.sync(std::slice::from_ref(&board), None).unwrap();
        db.save_card_doc(&card, b"doc").unwrap();
        let loaded = db.load_boards().unwrap();
        assert_eq!(loaded[0].cards[0].canvas_doc.as_deref().map(Vec::as_slice), Some(&b"doc"[..]));
        db.delete_card_doc(&card).unwrap();
        assert!(db.load_boards().unwrap()[0].cards[0].canvas_doc.is_none());
        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn local_saves_mark_units_and_cloud_writes_do_not() {
        let dir = std::env::temp_dir().join(format!("kanbas-test-{}", crate::model::new_id()));
        let mut db = Db::open(&dir.join("test.db")).unwrap();
        let mut a = Board::new("A");
        let col = a.columns[0].id.clone();
        a.cards.push(Card::new(&col, "C"));
        let card = a.cards[0].id.clone();
        db.sync(std::slice::from_ref(&a), None).unwrap();
        db.save_card_doc(&card, b"doc").unwrap();
        let st = db.sync_states().unwrap();
        let board_key = format!("board:{}", a.id);
        assert!(st[&board_key].local_updated > st[&board_key].synced_updated, "a saved board is due to sync");
        assert!(!st[&format!("doc:{card}")].deleted);

        // Synced: then a board written from the cloud is not a local change.
        let at = st[&board_key].local_updated;
        db.set_sync_state(&board_key, at, at, false).unwrap();
        let mut b = Board::new("From the cloud");
        b.cards.clear();
        db.put_board(&b, 1).unwrap();
        let st = db.sync_states().unwrap();
        assert_eq!(st[&board_key].local_updated, st[&board_key].synced_updated);
        assert!(!st.contains_key(&format!("board:{}", b.id)), "cloud writes are not marked");

        // Deleting a board here leaves a tombstone, later than before.
        db.sync(std::slice::from_ref(&b), None).unwrap();
        let st = db.sync_states().unwrap();
        assert!(st[&board_key].deleted && st[&board_key].local_updated > at);
        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn v2_recolors_old_palette() {
        let dir = std::env::temp_dir().join(format!("kanbas-test-{}", crate::model::new_id()));
        let path = dir.join("test.db");
        // A v1 database with Bauhaus colours (and one custom colour).
        {
            let conn = Connection::open(&path).or_else(|_| {
                std::fs::create_dir_all(&dir).unwrap();
                Connection::open(&path)
            })
            .unwrap();
            conn.execute_batch(MIGRATIONS[0]).unwrap();
            conn.pragma_update(None, "user_version", 1).unwrap();
            conn.execute_batch(
                "INSERT INTO boards VALUES ('b', 'B', 0, '2026-01-01');
                 INSERT INTO columns VALUES ('c1', 'b', 'Doing', '#2454a6', 0);
                 INSERT INTO columns VALUES ('c2', 'b', 'Mine', '#123456', 1);
                 INSERT INTO tags VALUES ('t1', 'b', 'Bug', '#D8402E', 0);
                 INSERT INTO tags VALUES ('t2', 'b', 'Note', '#EFE9DB', 1);",
            )
            .unwrap();
        }
        let db = Db::open(&path).unwrap();
        let board = &db.load_boards().unwrap()[0];
        let cols: Vec<&str> = board.columns.iter().map(|c| c.color.as_str()).collect();
        let tags: Vec<&str> = board.tags.iter().map(|t| t.color.as_str()).collect();
        assert_eq!(cols, ["#4EA7FC", "#123456"]);
        assert_eq!(tags, ["#EB5757", "#BB87FC"]);
        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }
}
