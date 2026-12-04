//! Kanbas's JSON format, for export and import (from the app's menu, or through MCP).
//!
//! ```json
//! {
//!   "format": "kanbas", "version": 1, "exported_at": "2026-12-04T12:00:00Z",
//!   "boards": [{
//!     "id": "…", "name": "Launch", "color": "#4EA7FC", "created_at": "…",
//!     "tags": [{ "id": "…", "label": "Design", "color": "#BB87FC" }],
//!     "columns": [{
//!       "id": "…", "title": "To Do", "color": "#E2E2E5",
//!       "cards": [{
//!         "id": "…", "title": "Landing page", "description": "**Hero** and pricing",
//!         "tags": ["Design"], "due_date": "2026-12-20",
//!         "checklist": [{ "id": "…", "text": "Copy", "done": false }],
//!         "done": false, "created_at": "…", "has_canvas": true,
//!         "canvas": { "format": "figcraft", "base64": "…" }
//!       }]
//!     }]
//!   }]
//! }
//! ```
//!
//! Cards sit inside their column, in board order. `canvas` (the card's FigCraft document) is only
//! written when asked for; `has_canvas` says whether the card has one.
//!
//! Import is forgiving, so a hand-written (or assistant-written) file works: every `id`,
//! `created_at`, colour and `done` is optional; a column or a card may be just its title as a
//! string, a checklist item just its text; card tags are labels (or tag ids), and tags not listed
//! on the board are created. A document may also be a bare list of boards or a single board.
//!
//! Importing merges: a board whose `id` matches an existing one replaces it (cards that keep
//! their id keep their canvas when the file has none), any other board is added. Ids already in
//! use elsewhere are replaced with fresh ones, so an import never collides with existing data.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use anyhow::{Context as _, Result, anyhow, bail};
use base64::Engine as _;
use serde_json::{Map, Value, json};

use crate::model::{Board, COLUMN_COLORS, Card, ChecklistItem, Column, DEFAULT_COLUMNS, TAG_COLORS, Tag, new_id, normalize_color, now_rfc3339};

pub const FORMAT: &str = "kanbas";
pub const VERSION: u64 = 1;

const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

// ── Export ───────────────────────────────────────────────────────────────

/// A whole export document for `boards`; with `canvases`, each card's FigCraft document too.
pub fn export<'a>(boards: impl IntoIterator<Item = &'a Board>, canvases: bool) -> Value {
    json!({
        "format": FORMAT,
        "version": VERSION,
        "exported_at": now_rfc3339(),
        "boards": boards.into_iter().map(|b| board_json(b, canvases)).collect::<Vec<_>>(),
    })
}

pub fn board_json(board: &Board, canvases: bool) -> Value {
    json!({
        "id": board.id,
        "name": board.name,
        "color": board.color,
        "created_at": board.created_at,
        "tags": board.tags.iter().map(|t| json!({"id": t.id, "label": t.label, "color": t.color})).collect::<Vec<_>>(),
        "columns": board.columns.iter().map(|c| json!({
            "id": c.id,
            "title": c.title,
            "color": c.color,
            "cards": board.cards_in(&c.id).map(|card| card_json(board, card, canvases)).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    })
}

/// How a card names a tag: its label, or its id when another tag on the board has the same label.
fn tag_ref(board: &Board, id: &str) -> Option<String> {
    let tag = board.tag(id)?;
    let same = board.tags.iter().filter(|t| t.label.eq_ignore_ascii_case(&tag.label)).count();
    Some(if same > 1 { tag.id.clone() } else { tag.label.clone() })
}

pub fn card_json(board: &Board, card: &Card, canvases: bool) -> Value {
    let mut m = Map::new();
    m.insert("id".into(), json!(card.id));
    m.insert("title".into(), json!(card.title));
    m.insert("description".into(), json!(card.description));
    m.insert("tags".into(), json!(card.tag_ids.iter().filter_map(|t| tag_ref(board, t)).collect::<Vec<_>>()));
    m.insert("due_date".into(), json!(card.due_date.map(|d| d.to_string())));
    m.insert("checklist".into(), json!(card.checklist.iter().map(|i| json!({"id": i.id, "text": i.text, "done": i.done})).collect::<Vec<_>>()));
    m.insert("done".into(), json!(card.done));
    if card.cleared {
        m.insert("cleared".into(), json!(true));
    }
    m.insert("created_at".into(), json!(card.created_at));
    m.insert("has_canvas".into(), json!(card.canvas_doc.is_some()));
    if canvases && let Some(doc) = &card.canvas_doc {
        m.insert("canvas".into(), json!({"format": "figcraft", "base64": B64.encode(doc.as_slice())}));
    }
    Value::Object(m)
}

// ── Import ───────────────────────────────────────────────────────────────

/// What an import did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportSummary {
    pub boards_added: usize,
    pub boards_replaced: usize,
    pub cards: usize,
    /// Cards that came with a FigCraft document.
    pub canvases: usize,
}

impl std::fmt::Display for ImportSummary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let n = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
        write!(f, "{} added, {} replaced, {}", n(self.boards_added, "board", "boards"), self.boards_replaced, n(self.cards, "card", "cards"))?;
        if self.canvases > 0 {
            write!(f, " ({} with a canvas)", self.canvases)?;
        }
        Ok(())
    }
}

/// The boards in an import document: `{"boards": [...]}`, a bare list, or a single board.
fn board_values(doc: &Value) -> Result<Vec<&Value>> {
    if let Some(obj) = doc.as_object() {
        if let Some(format) = obj.get("format").and_then(Value::as_str)
            && format != FORMAT
        {
            bail!("this is a \"{format}\" file, not a Kanbas export");
        }
        if let Some(v) = obj.get("version").and_then(Value::as_u64)
            && v > VERSION
        {
            bail!("this file is format version {v}; this Kanbas reads up to {VERSION}");
        }
        if let Some(boards) = obj.get("boards") {
            return boards.as_array().map(|a| a.iter().collect()).ok_or_else(|| anyhow!("\"boards\" must be a list"));
        }
        if obj.contains_key("columns") || obj.contains_key("name") {
            return Ok(vec![doc]);
        }
        bail!("no boards in this file (expected a \"boards\" list)");
    }
    doc.as_array().map(|a| a.iter().collect()).ok_or_else(|| anyhow!("expected a JSON object or list"))
}

/// Parse an import document from text.
pub fn parse(text: &str) -> Result<Value> {
    serde_json::from_str(text.trim_start_matches('\u{feff}')).context("reading the JSON")
}

/// Merge the boards in `doc` into `boards` (see the module docs). Nothing changes on error.
pub fn import(boards: &mut Vec<Board>, doc: &Value) -> Result<ImportSummary> {
    let values = board_values(doc)?;
    let mut taken: HashSet<String> = boards.iter().flat_map(ids_of).collect();
    let mut replaced = HashSet::new();
    let mut built = Vec::new();
    for (i, bv) in values.into_iter().enumerate() {
        let given = str_of(bv, "id");
        let target = given.and_then(|id| boards.iter().position(|b| b.id == id)).filter(|i| replaced.insert(*i));
        if let Some(t) = target {
            for id in ids_of(&boards[t]) {
                taken.remove(&id);
            }
        }
        let board = build_board(bv, target.map(|t| &boards[t]), &mut taken)
            .with_context(|| format!("board {}", str_of(bv, "name").map_or_else(|| format!("#{}", i + 1), |n| format!("\"{n}\""))))?;
        built.push((target, board));
    }

    let mut summary = ImportSummary::default();
    for (target, board) in built {
        summary.cards += board.cards.len();
        summary.canvases += board.cards.iter().filter(|c| c.canvas_doc.is_some()).count();
        match target {
            Some(t) => {
                // Canvases carried over from the old board aren't new.
                let old = &boards[t];
                summary.canvases -= board
                    .cards
                    .iter()
                    .filter(|c| c.canvas_doc.is_some() && old.card(&c.id).and_then(|o| o.canvas_doc.as_ref()) == c.canvas_doc.as_ref())
                    .count();
                boards[t] = board;
                summary.boards_replaced += 1;
            }
            None => {
                boards.push(board);
                summary.boards_added += 1;
            }
        }
    }
    Ok(summary)
}

/// Every id a board holds (all ids are unique across the database).
fn ids_of(b: &Board) -> Vec<String> {
    std::iter::once(b.id.clone())
        .chain(b.columns.iter().map(|c| c.id.clone()))
        .chain(b.tags.iter().map(|t| t.id.clone()))
        .chain(b.cards.iter().map(|c| c.id.clone()))
        .chain(b.cards.iter().flat_map(|c| c.checklist.iter().map(|i| i.id.clone())))
        .collect()
}

fn str_of<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

/// The given id if it is free, else a fresh one; either way it is taken now.
fn claim(given: Option<&str>, taken: &mut HashSet<String>) -> String {
    match given {
        Some(id) if !taken.contains(id) => {
            taken.insert(id.to_owned());
            id.to_owned()
        }
        _ => {
            let id = new_id();
            taken.insert(id.clone());
            id
        }
    }
}

fn list<'a>(v: &'a Value, key: &str) -> Result<&'a [Value]> {
    match v.get(key) {
        None | Some(Value::Null) => Ok(&[]),
        Some(Value::Array(a)) => Ok(a),
        Some(_) => bail!("\"{key}\" must be a list"),
    }
}

fn build_board(v: &Value, old: Option<&Board>, taken: &mut HashSet<String>) -> Result<Board> {
    if !v.is_object() {
        bail!("a board must be a JSON object");
    }
    let mut board = Board {
        id: claim(str_of(v, "id"), taken),
        name: str_of(v, "name").or_else(|| str_of(v, "title")).unwrap_or("Imported board").to_owned(),
        // No colour in the file: a replaced board keeps its own.
        color: str_of(v, "color").and_then(normalize_color).or_else(|| old.and_then(|o| o.color.clone())),
        created_at: str_of(v, "created_at").map(str::to_owned).or_else(|| old.map(|o| o.created_at.clone())).unwrap_or_else(now_rfc3339),
        columns: Vec::new(),
        cards: Vec::new(),
        tags: Vec::new(),
    };

    // Tags: the file's own ids map to the ids they get here.
    let mut tag_ids: HashMap<String, String> = HashMap::new();
    for (i, tv) in list(v, "tags")?.iter().enumerate() {
        let label = tv.as_str().map(str::trim).filter(|s| !s.is_empty()).or_else(|| str_of(tv, "label")).or_else(|| str_of(tv, "name"));
        let Some(label) = label else { bail!("tag #{} has no label", i + 1) };
        let color = str_of(tv, "color").and_then(normalize_color).unwrap_or_else(|| TAG_COLORS[i % TAG_COLORS.len()].to_owned());
        let id = claim(str_of(tv, "id"), taken);
        if let Some(given) = str_of(tv, "id") {
            tag_ids.insert(given.to_owned(), id.clone());
        }
        board.tags.push(Tag { id, label: label.to_owned(), color });
    }

    for (ci, cv) in list(v, "columns")?.iter().enumerate() {
        let title = cv.as_str().map(str::trim).filter(|s| !s.is_empty()).or_else(|| str_of(cv, "title")).or_else(|| str_of(cv, "name"));
        let Some(title) = title else { bail!("column #{} has no title", ci + 1) };
        let default_color = DEFAULT_COLUMNS.get(ci).map_or(COLUMN_COLORS[ci % COLUMN_COLORS.len()], |(_, c)| c);
        let column = Column {
            id: claim(str_of(cv, "id"), taken),
            title: title.to_owned(),
            color: str_of(cv, "color").and_then(normalize_color).unwrap_or_else(|| default_color.to_owned()),
        };
        for (i, card_v) in list(cv, "cards")?.iter().enumerate() {
            let card = build_card(card_v, &column.id, &mut board.tags, &tag_ids, old, taken)
                .with_context(|| format!("column \"{title}\", card #{}", i + 1))?;
            board.cards.push(card);
        }
        board.columns.push(column);
    }
    Ok(board)
}

/// A card's tag reference (a tag id from the file, a tag id here, or a label) as a tag id on the
/// board, creating the tag when there is none by that label.
pub(crate) fn resolve_tag(tags: &mut Vec<Tag>, file_ids: &HashMap<String, String>, r: &str, taken: &mut HashSet<String>) -> String {
    let r = r.trim();
    if let Some(id) = file_ids.get(r) {
        return id.clone();
    }
    if let Some(t) = tags.iter().find(|t| t.id == r).or_else(|| tags.iter().find(|t| t.label.eq_ignore_ascii_case(r))) {
        return t.id.clone();
    }
    let id = claim(None, taken);
    let color = TAG_COLORS[tags.len() % TAG_COLORS.len()].to_owned();
    tags.push(Tag { id: id.clone(), label: r.to_owned(), color });
    id
}

pub(crate) fn parse_date(s: &str) -> Result<jiff::civil::Date> {
    s.trim().parse().map_err(|_| anyhow!("\"{s}\" is not a date (expected YYYY-MM-DD)"))
}

fn build_card(
    v: &Value,
    column_id: &str,
    tags: &mut Vec<Tag>,
    file_tag_ids: &HashMap<String, String>,
    old: Option<&Board>,
    taken: &mut HashSet<String>,
) -> Result<Card> {
    let title = v.as_str().map(str::trim).filter(|s| !s.is_empty()).or_else(|| str_of(v, "title"));
    let Some(title) = title else { bail!("a card has no title") };
    let given = str_of(v, "id");
    let id = claim(given, taken);

    let mut tag_ids = Vec::new();
    for t in list(v, "tags")? {
        let Some(r) = t.as_str().filter(|s| !s.trim().is_empty()) else { bail!("tags must be labels (text)") };
        let tid = resolve_tag(tags, file_tag_ids, r, taken);
        if !tag_ids.contains(&tid) {
            tag_ids.push(tid);
        }
    }

    let due_date = match v.get("due_date") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if s.trim().is_empty() => None,
        Some(Value::String(s)) => Some(parse_date(s)?),
        Some(_) => bail!("due_date must be text (YYYY-MM-DD) or null"),
    };

    let mut checklist = Vec::new();
    for (i, iv) in list(v, "checklist")?.iter().enumerate() {
        let text = iv.as_str().or_else(|| iv.get("text").and_then(Value::as_str));
        let Some(text) = text else { bail!("checklist item #{} has no text", i + 1) };
        checklist.push(ChecklistItem {
            id: claim(str_of(iv, "id"), taken),
            text: text.to_owned(),
            done: iv.get("done").and_then(Value::as_bool).unwrap_or(false),
        });
    }

    let canvas_doc = match v.get("canvas") {
        None | Some(Value::Null) => None,
        Some(c) => {
            let b64 = c.as_str().or_else(|| c.get("base64").and_then(Value::as_str)).ok_or_else(|| anyhow!("canvas must hold \"base64\""))?;
            Some(Arc::new(B64.decode(b64.trim()).context("decoding the canvas")?))
        }
    };
    // A card that keeps its id keeps what the file doesn't carry: its canvas.
    let previous = old.filter(|_| given == Some(id.as_str())).and_then(|o| o.card(&id));

    Ok(Card {
        canvas_doc: canvas_doc.or_else(|| previous.and_then(|p| p.canvas_doc.clone())),
        canvas_data: previous.and_then(|p| p.canvas_data.clone()),
        id,
        column_id: column_id.to_owned(),
        title: title.to_owned(),
        description: v.get("description").and_then(Value::as_str).unwrap_or_default().to_owned(),
        tag_ids,
        due_date,
        checklist,
        done: v.get("done").and_then(Value::as_bool).unwrap_or(false),
        cleared: v.get("cleared").and_then(Value::as_bool).unwrap_or(false),
        created_at: str_of(v, "created_at").map_or_else(now_rfc3339, str::to_owned),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Board {
        let mut board = Board::new("Plan");
        board.color = Some("#4CB782".into());
        let col = board.columns[1].id.clone();
        board.tags.push(Tag { id: "t".into(), label: "Bug".into(), color: "#EB5757".into() });
        let mut card = Card::new(&col, "Ship");
        card.tag_ids.push("t".into());
        card.due_date = Some("2026-12-24".parse().unwrap());
        card.checklist.push(ChecklistItem { id: "i".into(), text: "test".into(), done: true });
        card.description = "**bold**".into();
        card.done = true;
        card.cleared = true;
        card.canvas_doc = Some(Arc::new(b"figcraft bytes".to_vec()));
        board.cards.push(card);
        board.cards.push(Card::new(&board.columns[0].id.clone(), "Plan it"));
        board
    }

    #[test]
    fn export_then_import_into_an_empty_list_rebuilds_the_board() {
        let board = sample();
        let doc = parse(&export([&board], true).to_string()).unwrap();
        let mut boards = Vec::new();
        let summary = import(&mut boards, &doc).unwrap();
        assert_eq!(summary, ImportSummary { boards_added: 1, boards_replaced: 0, cards: 2, canvases: 1 });
        // Cards come back grouped by column (board order within each column).
        let mut expected = board.clone();
        expected.cards.sort_by_key(|c| expected.columns.iter().position(|col| col.id == c.column_id));
        assert_eq!(boards, vec![expected]);
    }

    #[test]
    fn reimporting_without_canvases_replaces_the_board_and_keeps_its_canvases() {
        let board = sample();
        let mut doc = export([&board], false);
        doc["boards"][0]["columns"][1]["cards"][0]["title"] = json!("Shipped");
        let mut boards = vec![board.clone()];
        let summary = import(&mut boards, &doc).unwrap();
        assert_eq!((summary.boards_added, summary.boards_replaced, summary.canvases), (0, 1, 0));
        let card = boards[0].card(&board.cards[0].id).unwrap();
        assert_eq!(card.title, "Shipped");
        assert_eq!(card.canvas_doc, board.cards[0].canvas_doc, "the canvas stays with the card");
    }

    #[test]
    fn hand_written_boards_get_ids_tags_and_defaults() {
        let doc = parse(
            r#"{"name": "Sprint", "columns": [
                "Backlog",
                {"title": "Doing", "color": "orange", "cards": [
                    "Bare title",
                    {"title": "Login", "tags": ["Auth", "auth"], "due_date": "2027-01-05", "checklist": ["a", {"text": "b", "done": true}]}
                ]}
            ]}"#,
        )
        .unwrap();
        let mut boards = Vec::new();
        import(&mut boards, &doc).unwrap();
        let b = &boards[0];
        assert_eq!(b.columns.len(), 2);
        assert_eq!(b.columns[1].color, "#F2994A");
        assert_eq!(b.tags.len(), 1, "tag labels match regardless of case");
        let login = b.cards.iter().find(|c| c.title == "Login").unwrap();
        assert_eq!(login.column_id, b.columns[1].id);
        assert_eq!(login.checklist_progress(), Some((1, 2)));
        assert!(b.cards.iter().all(|c| !c.id.is_empty()));
    }

    #[test]
    fn ids_in_use_elsewhere_are_replaced_and_bad_files_change_nothing() {
        let board = sample();
        // The same board under another id: every inner id collides with `board`'s.
        let mut doc = export([&board], false);
        doc["boards"][0]["id"] = json!("other");
        let mut boards = vec![board.clone()];
        import(&mut boards, &doc).unwrap();
        let all: Vec<String> = boards.iter().flat_map(ids_of).collect();
        let unique: HashSet<&String> = all.iter().collect();
        assert_eq!(all.len(), unique.len(), "no id is used twice");
        assert_eq!(boards[0], board, "the existing board is untouched");

        let before = boards.clone();
        let bad = json!({"boards": [{"name": "X", "columns": [{"title": "A", "cards": [{"title": "c", "due_date": "soon"}]}]}]});
        let err = import(&mut boards, &bad).unwrap_err();
        assert!(format!("{err:#}").contains("not a date"), "{err:#}");
        assert_eq!(boards, before);
        assert!(import(&mut boards, &json!({"format": "other", "boards": []})).is_err());
    }
}
