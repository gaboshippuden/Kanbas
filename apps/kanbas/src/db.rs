//! SQLite persistence. Local only: one database file per user profile.
//!
//! Boards are saved as a unit: on save, a board's rows are rewritten inside a
//! single transaction. Data volumes for a personal Kanban are small, so this
//! keeps the write path simple and always consistent.
//!
//! Two processes can use the file at once: the app, and the MCP server (`kanbas-mcp`), which
//! changes boards through [`Db::transact`]. The app notices those changes with
//! [`Db::data_version`] and reloads.

use std::path::Path;

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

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
    // v5: local only. Drop the cloud sync bookkeeping and the stored sign-in (its tokens).
    r#"
    DROP TABLE IF EXISTS sync_state;
    DELETE FROM settings WHERE key IN ('sync_session', 'sync_user', 'device_id');
    "#,
    // v6: each board's own colour mark (NULL: picked from its id).
    r#"
    ALTER TABLE boards ADD COLUMN color TEXT;
    "#,
    // v7: a card ticked off, and taken off the My tasks list.
    r#"
    ALTER TABLE cards ADD COLUMN done INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE cards ADD COLUMN cleared INTEGER NOT NULL DEFAULT 0;
    "#,
];

pub struct Db {
    conn: Connection,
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
        // The app and the MCP server may write at the same time: wait for the other instead of failing.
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

    /// Changes whenever another connection (another process) commits to the database; this
    /// connection's own writes leave it as it was.
    pub fn data_version(&self) -> Result<i64> {
        Ok(self.conn.pragma_query_value(None, "data_version", |r| r.get(0))?)
    }

    /// Every board, in order, with each card's FigCraft document.
    pub fn load_boards(&self) -> Result<Vec<Board>> {
        load_boards(&self.conn, true)
    }

    /// Make the database match `boards` exactly: upsert every board (with its
    /// position) and drop boards that no longer exist. `dirty` limits which
    /// boards get their contents rewritten; `None` rewrites all of them.
    pub fn save_boards(&mut self, boards: &[Board], dirty: Option<&[String]>) -> Result<()> {
        let tx = self.conn.transaction()?;
        save_boards(&tx, boards, dirty)?;
        tx.commit()?;
        Ok(())
    }

    /// Change the boards in one atomic step (the MCP server's write path): load them (without
    /// their canvases), let `f` change the list, then write back only what changed (and any
    /// canvas `f` put on a card). Holds the
    /// write lock throughout, so a concurrent save from the app can't interleave.
    pub fn transact<T>(&mut self, f: impl FnOnce(&mut Vec<Board>) -> Result<T>) -> Result<T> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let before = load_boards(&tx, false)?;
        let mut boards = before.clone();
        let out = f(&mut boards)?;
        if boards != before {
            let dirty: Vec<String> = boards
                .iter()
                .filter(|b| before.iter().find(|o| o.id == b.id) != Some(*b))
                .map(|b| b.id.clone())
                .collect();
            save_boards(&tx, &boards, Some(&dirty))?;
            // Boards are loaded without canvases: any card holding one now got it from `f` (an import).
            for card in boards.iter().flat_map(|b| &b.cards) {
                if let Some(doc) = &card.canvas_doc {
                    tx.execute(
                        "INSERT INTO card_docs (card_id, doc) VALUES (?1, ?2)
                         ON CONFLICT(card_id) DO UPDATE SET doc = excluded.doc",
                        params![card.id, doc.as_slice()],
                    )?;
                }
            }
        }
        tx.commit()?;
        Ok(out)
    }

    /// Store a card's FigCraft document (outside the board rows; see migration v3).
    pub fn save_card_doc(&self, card_id: &str, doc: &[u8]) -> Result<()> {
        self.conn.execute(
            "INSERT INTO card_docs (card_id, doc) VALUES (?1, ?2)
             ON CONFLICT(card_id) DO UPDATE SET doc = excluded.doc",
            params![card_id, doc],
        )?;
        Ok(())
    }

    /// Delete a card's FigCraft document (Clear canvas).
    pub fn delete_card_doc(&self, card_id: &str) -> Result<()> {
        self.conn.execute("DELETE FROM card_docs WHERE card_id = ?1", [card_id])?;
        Ok(())
    }

    /// Drop the documents of cards that no longer exist. Run at startup only: during a session an
    /// undo can bring a deleted card (and its document) back.
    pub fn purge_orphan_docs(&self) -> Result<usize> {
        Ok(self
            .conn
            .execute("DELETE FROM card_docs WHERE card_id NOT IN (SELECT id FROM cards)", [])?)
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

fn load_boards(conn: &Connection, docs: bool) -> Result<Vec<Board>> {
    let mut boards = Vec::new();
    let mut stmt = conn.prepare("SELECT id, name, created_at, color FROM boards ORDER BY position")?;
    let rows = stmt.query_map([], |r| {
        Ok(Board {
            id: r.get(0)?,
            name: r.get(1)?,
            created_at: r.get(2)?,
            color: r.get(3)?,
            columns: Vec::new(),
            cards: Vec::new(),
            tags: Vec::new(),
        })
    })?;
    for board in rows {
        let mut board = board?;
        load_board_children(conn, &mut board, docs)?;
        boards.push(board);
    }
    Ok(boards)
}

fn load_board_children(conn: &Connection, board: &mut Board, docs: bool) -> Result<()> {
    let id = board.id.as_str();

    let mut stmt =
        conn.prepare("SELECT id, title, color FROM columns WHERE board_id = ?1 ORDER BY position")?;
    board.columns = stmt
        .query_map([id], |r| Ok(Column { id: r.get(0)?, title: r.get(1)?, color: r.get(2)? }))?
        .collect::<rusqlite::Result<_>>()?;

    let mut stmt =
        conn.prepare("SELECT id, label, color FROM tags WHERE board_id = ?1 ORDER BY position")?;
    board.tags = stmt
        .query_map([id], |r| Ok(Tag { id: r.get(0)?, label: r.get(1)?, color: r.get(2)? }))?
        .collect::<rusqlite::Result<_>>()?;

    let mut stmt = conn.prepare(
        "SELECT id, column_id, title, description, due_date, created_at, canvas_data, done, cleared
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
                done: r.get(7)?,
                cleared: r.get(8)?,
                created_at: r.get(5)?,
                canvas_data: r.get(6)?,
                canvas_doc: None,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;

    let mut tag_stmt =
        conn.prepare("SELECT tag_id FROM card_tags WHERE card_id = ?1 ORDER BY position")?;
    let mut item_stmt = conn
        .prepare("SELECT id, text, done FROM checklist_items WHERE card_id = ?1 ORDER BY position")?;
    let mut doc_stmt = conn.prepare("SELECT doc FROM card_docs WHERE card_id = ?1")?;
    board.cards = cards
        .into_iter()
        .map(|mut card| {
            if docs {
                card.canvas_doc = doc_stmt
                    .query_row([&card.id], |r| r.get::<_, Vec<u8>>(0))
                    .optional()?
                    .map(std::sync::Arc::new);
            }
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

fn save_boards(conn: &Connection, boards: &[Board], dirty: Option<&[String]>) -> Result<()> {
    let keep: Vec<&str> = boards.iter().map(|b| b.id.as_str()).collect();
    let existing: Vec<String> = {
        let mut stmt = conn.prepare("SELECT id FROM boards")?;
        stmt.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
    };
    for id in existing.iter().filter(|id| !keep.contains(&id.as_str())) {
        conn.execute("DELETE FROM boards WHERE id = ?1", [id])?;
    }
    for (pos, board) in boards.iter().enumerate() {
        conn.execute(
            "INSERT INTO boards (id, name, position, created_at, color) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name, position = excluded.position, color = excluded.color",
            params![board.id, board.name, pos as i64, board.created_at, board.color],
        )?;
        if dirty.is_none_or(|d| d.contains(&board.id)) {
            write_board_children(conn, board)?;
        }
    }
    Ok(())
}

fn write_board_children(tx: &Connection, board: &Board) -> Result<()> {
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
        "INSERT INTO cards (id, board_id, column_id, title, description, due_date, created_at, canvas_data, position, done, cleared)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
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
            card.done,
            card.cleared,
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

        db.save_boards(std::slice::from_ref(&board), None).unwrap();
        let loaded = db.load_boards().unwrap();
        assert_eq!(loaded, vec![board.clone()]);

        // Rewrite after a move and a delete, then drop the board entirely.
        let (second, first) = (board.cards[1].id.clone(), board.cards[0].id.clone());
        board.move_card_before(&second, &col, Some(&first));
        assert_eq!(board.cards[0].id, second);
        board.delete_tag("t1");
        db.save_boards(std::slice::from_ref(&board), Some(&[board.id.clone()])).unwrap();
        assert_eq!(db.load_boards().unwrap(), vec![board]);

        db.save_boards(&[], None).unwrap();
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
        db.save_boards(std::slice::from_ref(&board), None).unwrap();
        db.save_card_doc(&card, b"doc").unwrap();
        let loaded = db.load_boards().unwrap();
        assert_eq!(loaded[0].cards[0].canvas_doc.as_deref().map(Vec::as_slice), Some(&b"doc"[..]));
        db.delete_card_doc(&card).unwrap();
        assert!(db.load_boards().unwrap()[0].cards[0].canvas_doc.is_none());
        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn transact_writes_only_what_changed_and_keeps_canvases() {
        let dir = std::env::temp_dir().join(format!("kanbas-test-{}", crate::model::new_id()));
        let path = dir.join("test.db");
        let mut app = Db::open(&path).unwrap();
        let mut board = Board::new("B");
        let col = board.columns[0].id.clone();
        board.cards.push(Card::new(&col, "C"));
        let card = board.cards[0].id.clone();
        app.save_boards(std::slice::from_ref(&board), None).unwrap();
        app.save_card_doc(&card, b"doc").unwrap();
        let seen = app.data_version().unwrap();

        // Another process (the MCP server) renames the card and adds a board.
        let mut mcp = Db::open(&path).unwrap();
        mcp.transact(|boards| {
            boards[0].cards[0].title = "Renamed".into();
            boards.push(Board::new("New"));
            Ok(())
        })
        .unwrap();

        assert_ne!(app.data_version().unwrap(), seen, "the app sees the outside change");
        let loaded = app.load_boards().unwrap();
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].cards[0].title, "Renamed");
        assert_eq!(loaded[0].cards[0].canvas_doc.as_deref().map(Vec::as_slice), Some(&b"doc"[..]), "canvas kept");
        drop((app, mcp));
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
