//! Project operations on the board list: what an assistant can do through MCP (`kanbas-mcp`).
//! Each [`Tool`] takes JSON arguments and returns JSON; [`call`] runs one by name. They work on a
//! plain `Vec<Board>`, so the server runs them inside [`crate::db::Db::transact`].
//!
//! Boards, columns and cards are named by id or by name/title (case-insensitive); an ambiguous
//! name is an error that lists the candidates' ids. Positions count from 0.

use std::collections::{HashMap, HashSet};

use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};

use crate::model::{Board, COLOR_NAMES, COLUMN_COLORS, Card, ChecklistItem, Column, TAG_COLORS, Tag, new_id, normalize_color};
use crate::transfer::{self, parse_date};

/// One operation, as MCP lists it.
pub struct Tool {
    pub name: &'static str,
    pub description: &'static str,
    /// Its arguments, as a JSON Schema object.
    pub schema: fn() -> Value,
    pub read_only: bool,
    /// Deletes or replaces data.
    pub destructive: bool,
    pub run: fn(&mut Vec<Board>, &Value) -> Result<Value>,
}

/// Run the tool `name` on `boards`.
pub fn call(boards: &mut Vec<Board>, name: &str, args: &Value) -> Result<Value> {
    let tool = tools().into_iter().find(|t| t.name == name).ok_or_else(|| anyhow!("no tool named \"{name}\""))?;
    let empty = json!({});
    let args = if args.is_null() { &empty } else { args };
    if !args.is_object() {
        bail!("arguments must be a JSON object");
    }
    (tool.run)(boards, args)
}

// ── Arguments ────────────────────────────────────────────────────────────

fn opt<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

fn req<'a>(args: &'a Value, key: &str) -> Result<&'a str> {
    opt(args, key).ok_or_else(|| anyhow!("\"{key}\" is required"))
}

fn strings(args: &Value, key: &str) -> Result<Vec<String>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::String(s)) => Ok(vec![s.clone()]),
        Some(Value::Array(a)) => a.iter().map(|v| v.as_str().map(str::to_owned).ok_or_else(|| anyhow!("\"{key}\" must be a list of text"))).collect(),
        Some(_) => bail!("\"{key}\" must be a list of text"),
    }
}

fn position(args: &Value) -> Result<Option<usize>> {
    match args.get("position") {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_u64().map(|n| Some(n as usize)).ok_or_else(|| anyhow!("\"position\" must be a whole number from 0")),
    }
}

fn color(args: &Value) -> Result<Option<String>> {
    match opt(args, "color") {
        None => Ok(None),
        Some(c) => normalize_color(c).map(Some).ok_or_else(|| {
            let names: Vec<&str> = COLOR_NAMES.iter().map(|(n, _)| *n).collect();
            anyhow!("\"{c}\" is not a colour: use #RRGGBB or one of {}", names.join(", "))
        }),
    }
}

// ── Finding things ───────────────────────────────────────────────────────

/// One match among `items` for `r`: by id, else by name (case-insensitive).
fn find<T>(items: &[T], r: &str, what: &str, id: impl Fn(&T) -> &str, name: impl Fn(&T) -> &str) -> Result<usize> {
    let r = r.trim();
    if let Some(i) = items.iter().position(|x| id(x) == r) {
        return Ok(i);
    }
    let hits: Vec<usize> = (0..items.len()).filter(|&i| name(&items[i]).trim().eq_ignore_ascii_case(r)).collect();
    match hits.as_slice() {
        [i] => Ok(*i),
        [] => {
            let names: Vec<String> = items.iter().map(|x| format!("\"{}\"", name(x))).collect();
            bail!("no {what} \"{r}\" (there are: {})", if names.is_empty() { "none".to_owned() } else { names.join(", ") })
        }
        many => {
            let ids: Vec<&str> = many.iter().map(|&i| id(&items[i])).collect();
            bail!("{} {what}s are called \"{r}\": use an id ({})", many.len(), ids.join(", "))
        }
    }
}

fn find_board(boards: &[Board], r: &str) -> Result<usize> {
    find(boards, r, "board", |b| &b.id, |b| &b.name)
}

fn find_column(board: &Board, r: &str) -> Result<usize> {
    find(&board.columns, r, "column", |c| &c.id, |c| &c.title).map_err(|e| anyhow!("{e} on board \"{}\"", board.name))
}

/// A card by id anywhere, or by title (on `board` when given). Returns (board, card) indices.
fn find_card(boards: &[Board], r: &str, board: Option<usize>) -> Result<(usize, usize)> {
    let r = r.trim();
    for (bi, b) in boards.iter().enumerate() {
        if let Some(ci) = b.cards.iter().position(|c| c.id == r) {
            return Ok((bi, ci));
        }
    }
    let hits: Vec<(usize, usize)> = boards
        .iter()
        .enumerate()
        .filter(|(bi, _)| board.is_none_or(|b| b == *bi))
        .flat_map(|(bi, b)| b.cards.iter().enumerate().filter(|(_, c)| c.title.trim().eq_ignore_ascii_case(r)).map(move |(ci, _)| (bi, ci)))
        .collect();
    match hits.as_slice() {
        [hit] => Ok(*hit),
        [] => bail!("no card \"{r}\" (use search_cards or get_board to find its id)"),
        many => {
            let ids: Vec<String> = many.iter().map(|&(bi, ci)| format!("{} on \"{}\"", boards[bi].cards[ci].id, boards[bi].name)).collect();
            bail!("{} cards are called \"{r}\": use an id ({})", many.len(), ids.join("; "))
        }
    }
}

/// The card named by `card` (and optional `board`) in `args`: (card id, card title, board name).
pub fn locate_card(boards: &[Board], args: &Value) -> Result<(String, String, String)> {
    let (bi, ci) = card_arg(boards, args)?;
    let card = &boards[bi].cards[ci];
    Ok((card.id.clone(), card.title.clone(), boards[bi].name.clone()))
}

fn card_arg(boards: &[Board], args: &Value) -> Result<(usize, usize)> {
    let hint = opt(args, "board").map(|b| find_board(boards, b)).transpose()?;
    find_card(boards, req(args, "card")?, hint)
}

fn all_ids(boards: &[Board]) -> HashSet<String> {
    boards
        .iter()
        .flat_map(|b| {
            std::iter::once(b.id.clone())
                .chain(b.columns.iter().map(|c| c.id.clone()))
                .chain(b.tags.iter().map(|t| t.id.clone()))
                .chain(b.cards.iter().map(|c| c.id.clone()))
        })
        .collect()
}

/// Tag ids on `board` for these labels (or ids), creating tags that don't exist.
fn tag_ids(board: &mut Board, labels: &[String]) -> Vec<String> {
    let mut taken = HashSet::new();
    let mut out = Vec::new();
    for l in labels.iter().filter(|l| !l.trim().is_empty()) {
        let id = transfer::resolve_tag(&mut board.tags, &HashMap::new(), l, &mut taken);
        if !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

/// Put `card_id` (already on the board) in `column_id` at `position` among that column's cards.
fn place(board: &mut Board, card_id: &str, column_id: &str, position: Option<usize>) {
    let before = position.and_then(|p| board.cards_in(column_id).filter(|c| c.id != card_id).nth(p).map(|c| c.id.clone()));
    board.move_card_before(card_id, column_id, before.as_deref());
}

// ── Views ────────────────────────────────────────────────────────────────

/// A card with where it is.
fn card_view(board: &Board, card: &Card) -> Value {
    let mut v = transfer::card_json(board, card, false);
    let column = board.columns.iter().find(|c| c.id == card.column_id);
    v["board"] = json!({"id": board.id, "name": board.name});
    v["column"] = json!({"id": card.column_id, "title": column.map(|c| c.title.as_str())});
    v
}

fn board_summary(b: &Board) -> Value {
    json!({
        "id": b.id,
        "name": b.name,
        "color": b.mark_color(),
        "cards": b.cards.len(),
        "columns": b.columns.iter().map(|c| json!({"id": c.id, "title": c.title, "cards": b.cards_in(&c.id).count()})).collect::<Vec<_>>(),
        "tags": b.tags.iter().map(|t| t.label.clone()).collect::<Vec<_>>(),
    })
}

// ── Operations ───────────────────────────────────────────────────────────

fn list_boards(boards: &mut [Board], _: &Value) -> Result<Value> {
    Ok(json!(boards.iter().map(board_summary).collect::<Vec<_>>()))
}

fn get_board(boards: &mut [Board], args: &Value) -> Result<Value> {
    let b = &boards[find_board(boards, req(args, "board")?)?];
    Ok(transfer::board_json(b, false))
}

fn search_cards(boards: &mut [Board], args: &Value) -> Result<Value> {
    let board = opt(args, "board").map(|b| find_board(boards, b)).transpose()?;
    let column = match (board, opt(args, "column")) {
        (Some(bi), Some(c)) => Some(boards[bi].columns[find_column(&boards[bi], c)?].id.clone()),
        (None, Some(_)) => bail!("\"column\" needs \"board\""),
        _ => None,
    };
    let query = opt(args, "query").map(str::to_lowercase);
    let tag = opt(args, "tag").map(str::to_lowercase);
    let due_before = opt(args, "due_before").map(parse_date).transpose()?;
    let due_after = opt(args, "due_after").map(parse_date).transpose()?;
    let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(100) as usize;
    let done = args.get("done").and_then(Value::as_bool);

    let mut out = Vec::new();
    let mut total = 0;
    for (bi, b) in boards.iter().enumerate() {
        if board.is_some_and(|x| x != bi) {
            continue;
        }
        for card in &b.cards {
            if column.as_ref().is_some_and(|c| *c != card.column_id) || done.is_some_and(|d| d != card.done) {
                continue;
            }
            if let Some(q) = &query {
                let hay = format!(
                    "{}\n{}\n{}",
                    card.title,
                    card.description,
                    card.checklist.iter().map(|i| i.text.as_str()).collect::<Vec<_>>().join("\n")
                )
                .to_lowercase();
                if !hay.contains(q.as_str()) {
                    continue;
                }
            }
            if let Some(t) = &tag
                && !card.tag_ids.iter().filter_map(|id| b.tag(id)).any(|x| x.label.to_lowercase() == *t || x.id == *t)
            {
                continue;
            }
            if due_before.is_some() || due_after.is_some() {
                let Some(d) = card.due_date else { continue };
                if due_before.is_some_and(|x| d > x) || due_after.is_some_and(|x| d < x) {
                    continue;
                }
            }
            total += 1;
            if out.len() < limit {
                out.push(card_view(b, card));
            }
        }
    }
    Ok(json!({"total": total, "cards": out}))
}

fn create_board(boards: &mut Vec<Board>, args: &Value) -> Result<Value> {
    let mut board = Board::new(req(args, "name")?);
    board.color = color(args)?;
    let columns = strings(args, "columns")?;
    if !columns.is_empty() {
        board.columns = columns
            .iter()
            .filter(|t| !t.trim().is_empty())
            .enumerate()
            .map(|(i, t)| Column { id: new_id(), title: t.trim().to_owned(), color: COLUMN_COLORS[(i + 1) % COLUMN_COLORS.len()].to_owned() })
            .collect();
    }
    let at = position(args)?.unwrap_or(boards.len()).min(boards.len());
    let v = transfer::board_json(&board, false);
    boards.insert(at, board);
    Ok(v)
}

fn update_board(boards: &mut Vec<Board>, args: &Value) -> Result<Value> {
    let mut bi = find_board(boards, req(args, "board")?)?;
    if let Some(name) = opt(args, "name") {
        boards[bi].name = name.to_owned();
    }
    // "auto" or null: back to the colour picked from the board's id.
    match args.get("color") {
        None => {}
        Some(Value::Null) => boards[bi].color = None,
        Some(Value::String(c)) if c.trim().eq_ignore_ascii_case("auto") => boards[bi].color = None,
        Some(_) => boards[bi].color = color(args)?,
    }
    if let Some(p) = position(args)? {
        let b = boards.remove(bi);
        bi = p.min(boards.len());
        boards.insert(bi, b);
    }
    Ok(board_summary(&boards[bi]))
}

fn delete_board(boards: &mut Vec<Board>, args: &Value) -> Result<Value> {
    let bi = find_board(boards, req(args, "board")?)?;
    let b = boards.remove(bi);
    Ok(json!({"deleted": {"id": b.id, "name": b.name, "cards": b.cards.len()}}))
}

fn create_column(boards: &mut [Board], args: &Value) -> Result<Value> {
    let bi = find_board(boards, req(args, "board")?)?;
    let b = &mut boards[bi];
    let col = Column {
        id: new_id(),
        title: req(args, "title")?.to_owned(),
        color: color(args)?.unwrap_or_else(|| COLUMN_COLORS[(b.columns.len() + 1) % COLUMN_COLORS.len()].to_owned()),
    };
    let v = json!({"id": col.id, "title": col.title, "color": col.color});
    let at = position(args)?.unwrap_or(b.columns.len()).min(b.columns.len());
    b.columns.insert(at, col);
    Ok(v)
}

fn update_column(boards: &mut [Board], args: &Value) -> Result<Value> {
    let bi = find_board(boards, req(args, "board")?)?;
    let b = &mut boards[bi];
    let mut ci = find_column(b, req(args, "column")?)?;
    if let Some(t) = opt(args, "title") {
        b.columns[ci].title = t.to_owned();
    }
    if let Some(c) = color(args)? {
        b.columns[ci].color = c;
    }
    if let Some(p) = position(args)? {
        let col = b.columns.remove(ci);
        ci = p.min(b.columns.len());
        b.columns.insert(ci, col);
    }
    let c = &b.columns[ci];
    Ok(json!({"id": c.id, "title": c.title, "color": c.color, "position": ci}))
}

fn delete_column(boards: &mut [Board], args: &Value) -> Result<Value> {
    let bi = find_board(boards, req(args, "board")?)?;
    let b = &mut boards[bi];
    let ci = find_column(b, req(args, "column")?)?;
    let id = b.columns[ci].id.clone();
    let n = b.cards_in(&id).count();
    if n > 0 && !args.get("force").and_then(Value::as_bool).unwrap_or(false) {
        bail!("column \"{}\" has {n} card(s): move them first, or pass force: true to delete them too", b.columns[ci].title);
    }
    let title = b.columns[ci].title.clone();
    b.delete_column(&id);
    Ok(json!({"deleted": {"id": id, "title": title, "cards": n}}))
}

/// Fill a card's fields from `args` (title is set by the caller).
fn apply_card_fields(board: &mut Board, card_id: &str, args: &Value, creating: bool) -> Result<()> {
    let due = match args.get("due_date") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(Value::String(s)) if s.trim().is_empty() => Some(None),
        Some(Value::String(s)) => Some(Some(parse_date(s)?)),
        Some(_) => bail!("\"due_date\" must be YYYY-MM-DD, or null to clear it"),
    };
    let set_tags = args.get("tags").filter(|v| !v.is_null()).map(|_| strings(args, "tags")).transpose()?;
    let add_tags = strings(args, "add_tags")?;
    let remove_tags = strings(args, "remove_tags")?;
    let set_ids = set_tags.map(|t| tag_ids(board, &t));
    let add_ids = tag_ids(board, &add_tags);
    let remove: Vec<String> = remove_tags
        .iter()
        .filter_map(|r| board.tags.iter().find(|t| t.id == *r || t.label.eq_ignore_ascii_case(r.trim())).map(|t| t.id.clone()))
        .collect();
    let checklist = if creating { strings(args, "checklist")? } else { Vec::new() };

    let card = board.cards.iter_mut().find(|c| c.id == card_id).ok_or_else(|| anyhow!("card vanished"))?;
    if let Some(t) = opt(args, "title") {
        card.title = t.to_owned();
    }
    if let Some(d) = args.get("description").and_then(Value::as_str) {
        card.description = d.to_owned();
    }
    if let Some(more) = args.get("append_description").and_then(Value::as_str) {
        if !card.description.is_empty() && !card.description.ends_with('\n') {
            card.description.push('\n');
        }
        card.description.push_str(more);
    }
    if let Some(d) = due {
        card.due_date = d;
    }
    if let Some(d) = args.get("done").and_then(Value::as_bool) {
        card.done = d;
    }
    if let Some(c) = args.get("cleared").and_then(Value::as_bool) {
        card.cleared = c;
    }
    if let Some(ids) = set_ids {
        card.tag_ids = ids;
    }
    for id in add_ids {
        if !card.tag_ids.contains(&id) {
            card.tag_ids.push(id);
        }
    }
    card.tag_ids.retain(|id| !remove.contains(id));
    for text in checklist.into_iter().filter(|t| !t.trim().is_empty()) {
        card.checklist.push(ChecklistItem { id: new_id(), text, done: false });
    }
    Ok(())
}

fn new_card(board: &mut Board, args: &Value) -> Result<String> {
    let ci = find_column(board, req(args, "column")?)?;
    let column_id = board.columns[ci].id.clone();
    let card = Card::new(&column_id, req(args, "title")?);
    let id = card.id.clone();
    board.cards.push(card);
    apply_card_fields(board, &id, args, true)?;
    place(board, &id, &column_id, position(args)?);
    Ok(id)
}

fn create_card(boards: &mut [Board], args: &Value) -> Result<Value> {
    let bi = find_board(boards, req(args, "board")?)?;
    let id = new_card(&mut boards[bi], args)?;
    let b = &boards[bi];
    Ok(card_view(b, b.card(&id).ok_or_else(|| anyhow!("card vanished"))?))
}

fn create_cards(boards: &mut [Board], args: &Value) -> Result<Value> {
    let bi = find_board(boards, req(args, "board")?)?;
    let list = args.get("cards").and_then(Value::as_array).ok_or_else(|| anyhow!("\"cards\" must be a list"))?;
    // All or nothing: work on a copy.
    let mut board = boards[bi].clone();
    let mut ids = Vec::new();
    for (i, c) in list.iter().enumerate() {
        ids.push(new_card(&mut board, c).map_err(|e| anyhow!("card #{}: {e}", i + 1))?);
    }
    boards[bi] = board;
    let b = &boards[bi];
    Ok(json!(ids.iter().filter_map(|id| b.card(id)).map(|c| json!({"id": c.id, "title": c.title, "column": c.column_id})).collect::<Vec<_>>()))
}

fn update_card(boards: &mut [Board], args: &Value) -> Result<Value> {
    let (bi, ci) = card_arg(boards, args)?;
    let id = boards[bi].cards[ci].id.clone();
    apply_card_fields(&mut boards[bi], &id, args, false)?;
    let b = &boards[bi];
    Ok(card_view(b, b.card(&id).ok_or_else(|| anyhow!("card vanished"))?))
}

fn move_card(boards: &mut [Board], args: &Value) -> Result<Value> {
    let (from, ci) = card_arg(boards, args)?;
    let to = opt(args, "to_board").map(|b| find_board(boards, b)).transpose()?.unwrap_or(from);
    let column = req(args, "column")?;
    let col_i = find_column(&boards[to], column)?;
    let column_id = boards[to].columns[col_i].id.clone();
    let id = boards[from].cards[ci].id.clone();
    if to != from {
        // Another board: its tags are matched (or created) there by label.
        let mut card = boards[from].cards.remove(ci);
        let labels: Vec<String> = card.tag_ids.iter().filter_map(|t| boards[from].tag(t)).map(|t| t.label.clone()).collect();
        card.tag_ids = tag_ids(&mut boards[to], &labels);
        card.column_id = column_id.clone();
        boards[to].cards.push(card);
    }
    place(&mut boards[to], &id, &column_id, position(args)?);
    let b = &boards[to];
    Ok(card_view(b, b.card(&id).ok_or_else(|| anyhow!("card vanished"))?))
}

fn delete_card(boards: &mut [Board], args: &Value) -> Result<Value> {
    let (bi, ci) = card_arg(boards, args)?;
    let card = boards[bi].cards.remove(ci);
    Ok(json!({"deleted": {"id": card.id, "title": card.title, "board": boards[bi].name}}))
}

fn update_checklist(boards: &mut [Board], args: &Value) -> Result<Value> {
    let (bi, ci) = card_arg(boards, args)?;
    let (add, check, uncheck, remove) = (strings(args, "add")?, strings(args, "check")?, strings(args, "uncheck")?, strings(args, "remove")?);
    let card = &mut boards[bi].cards[ci];
    let find_item = |items: &[ChecklistItem], r: &str| -> Result<usize> {
        find(items, r, "checklist item", |i| &i.id, |i| &i.text).map_err(|e| anyhow!("{e} on card \"{}\"", card.title))
    };
    let mut items = card.checklist.clone();
    for r in &check {
        let i = find_item(&items, r)?;
        items[i].done = true;
    }
    for r in &uncheck {
        let i = find_item(&items, r)?;
        items[i].done = false;
    }
    for r in &remove {
        let i = find_item(&items, r)?;
        items.remove(i);
    }
    for text in add.into_iter().filter(|t| !t.trim().is_empty()) {
        items.push(ChecklistItem { id: new_id(), text, done: false });
    }
    card.checklist = items;
    let b = &boards[bi];
    Ok(card_view(b, &b.cards[ci]))
}

fn create_tag(boards: &mut [Board], args: &Value) -> Result<Value> {
    let bi = find_board(boards, req(args, "board")?)?;
    let b = &mut boards[bi];
    let label = req(args, "label")?;
    if b.tags.iter().any(|t| t.label.eq_ignore_ascii_case(label)) {
        bail!("board \"{}\" already has a tag \"{label}\"", b.name);
    }
    let tag =
        Tag { id: new_id(), label: label.to_owned(), color: color(args)?.unwrap_or_else(|| TAG_COLORS[b.tags.len() % TAG_COLORS.len()].to_owned()) };
    let v = json!({"id": tag.id, "label": tag.label, "color": tag.color});
    b.tags.push(tag);
    Ok(v)
}

fn delete_tag(boards: &mut [Board], args: &Value) -> Result<Value> {
    let bi = find_board(boards, req(args, "board")?)?;
    let b = &mut boards[bi];
    let ti = find(&b.tags, req(args, "tag")?, "tag", |t| &t.id, |t| &t.label)?;
    let tag = b.tags[ti].clone();
    let n = b.cards.iter().filter(|c| c.tag_ids.contains(&tag.id)).count();
    b.delete_tag(&tag.id);
    Ok(json!({"deleted": {"id": tag.id, "label": tag.label, "cards_untagged": n}}))
}

fn export_json(boards: &mut [Board], args: &Value) -> Result<Value> {
    match opt(args, "board") {
        Some(r) => Ok(transfer::export([&boards[find_board(boards, r)?]], false)),
        None => Ok(transfer::export(boards.iter(), false)),
    }
}

fn import_json(boards: &mut Vec<Board>, args: &Value) -> Result<Value> {
    let doc = match args.get("json") {
        Some(Value::String(s)) => transfer::parse(s)?,
        Some(v @ (Value::Object(_) | Value::Array(_))) => v.clone(),
        _ => bail!("\"json\" is required: the Kanbas JSON (as text or as an object)"),
    };
    let before = all_ids(boards);
    let summary = transfer::import(boards, &doc)?;
    let added: Vec<Value> = boards.iter().filter(|b| !before.contains(&b.id)).map(|b| json!({"id": b.id, "name": b.name})).collect();
    Ok(json!({
        "boards_added": summary.boards_added,
        "boards_replaced": summary.boards_replaced,
        "cards": summary.cards,
        "canvases": summary.canvases,
        "new_boards": added,
    }))
}

// ── The list ─────────────────────────────────────────────────────────────

fn schema(props: Value, required: &[&str]) -> Value {
    json!({"type": "object", "properties": props, "required": required, "additionalProperties": false})
}

const BOARD: &str = "Board id or name";
const CARD: &str = "Card id (or its exact title when unique)";

fn card_fields(mut props: Value) -> Value {
    let o = props.as_object_mut().expect("object");
    o.insert("description".into(), json!({"type": "string", "description": "Card description. Markup: **bold**, *italic*, __underline__, [label](https://url); new lines are kept"}));
    o.insert("due_date".into(), json!({"type": ["string", "null"], "description": "YYYY-MM-DD; null or \"\" clears it"}));
    o.insert("position".into(), json!({"type": "integer", "minimum": 0, "description": "Place among the column's cards, from 0 (default: last)"}));
    props
}

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "list_boards",
            description: "List every board with its columns (and card counts) and tag labels. Start here.",
            schema: || schema(json!({}), &[]),
            read_only: true,
            destructive: false,
            run: |b, a| list_boards(b, a),
        },
        Tool {
            name: "get_board",
            description: "A board in full: tags, and each column with its cards in order (id, title, description, tags, due date, checklist, whether it has a canvas).",
            schema: || schema(json!({"board": {"type": "string", "description": BOARD}}), &["board"]),
            read_only: true,
            destructive: false,
            run: |b, a| get_board(b, a),
        },
        Tool {
            name: "search_cards",
            description: "Find cards across boards. Every filter is optional and they combine: text in title/description/checklist, board, column, tag, due date range. Each result says its board and column.",
            schema: || {
                schema(
                    json!({
                        "query": {"type": "string", "description": "Text to find (case-insensitive)"},
                        "board": {"type": "string", "description": BOARD},
                        "column": {"type": "string", "description": "Column id or title (needs board)"},
                        "tag": {"type": "string", "description": "Tag label or id"},
                        "due_before": {"type": "string", "description": "Due on or before YYYY-MM-DD"},
                        "due_after": {"type": "string", "description": "Due on or after YYYY-MM-DD"},
                        "done": {"type": "boolean", "description": "Only cards ticked off (true) or still open (false)"},
                        "limit": {"type": "integer", "minimum": 1, "description": "Most cards to return (default 100)"}
                    }),
                    &[],
                )
            },
            read_only: true,
            destructive: false,
            run: |b, a| search_cards(b, a),
        },
        Tool {
            name: "create_board",
            description: "Create a board. Without columns it gets the defaults (To Do, In Progress, Completed, Blocked).",
            schema: || {
                schema(
                    json!({
                        "name": {"type": "string"},
                        "color": {"type": "string", "description": "Colour mark in the sidebar: #RRGGBB or a colour name (default: picked from the id)"},
                        "columns": {"type": "array", "items": {"type": "string"}, "description": "Column titles, in order"},
                        "position": {"type": "integer", "minimum": 0, "description": "Place in the board list (default: last)"}
                    }),
                    &["name"],
                )
            },
            read_only: false,
            destructive: false,
            run: create_board,
        },
        Tool {
            name: "update_board",
            description: "Rename a board, change its colour mark and/or move it in the board list.",
            schema: || {
                schema(
                    json!({
                        "board": {"type": "string", "description": BOARD},
                        "name": {"type": "string"},
                        "color": {"type": ["string", "null"], "description": "#RRGGBB, a colour name (blue, green, red…), or \"auto\"/null for the automatic one"},
                        "position": {"type": "integer", "minimum": 0}
                    }),
                    &["board"],
                )
            },
            read_only: false,
            destructive: false,
            run: update_board,
        },
        Tool {
            name: "delete_board",
            description: "Delete a board with all its columns and cards. The user can undo it in the app (Ctrl+Z) while it is open.",
            schema: || schema(json!({"board": {"type": "string", "description": BOARD}}), &["board"]),
            read_only: false,
            destructive: true,
            run: delete_board,
        },
        Tool {
            name: "create_column",
            description: "Add a column to a board.",
            schema: || {
                schema(
                    json!({
                        "board": {"type": "string", "description": BOARD},
                        "title": {"type": "string"},
                        "color": {"type": "string", "description": "#RRGGBB or gray, white, yellow, orange, red, purple, indigo, blue, green, dark"},
                        "position": {"type": "integer", "minimum": 0, "description": "Place among the columns (default: last)"}
                    }),
                    &["board", "title"],
                )
            },
            read_only: false,
            destructive: false,
            run: |b, a| create_column(b, a),
        },
        Tool {
            name: "update_column",
            description: "Rename, recolour and/or move a column.",
            schema: || {
                schema(
                    json!({
                        "board": {"type": "string", "description": BOARD},
                        "column": {"type": "string", "description": "Column id or title"},
                        "title": {"type": "string"},
                        "color": {"type": "string", "description": "#RRGGBB or a colour name"},
                        "position": {"type": "integer", "minimum": 0}
                    }),
                    &["board", "column"],
                )
            },
            read_only: false,
            destructive: false,
            run: |b, a| update_column(b, a),
        },
        Tool {
            name: "delete_column",
            description: "Delete a column. Refuses when it still has cards unless force is true (then they are deleted too).",
            schema: || {
                schema(
                    json!({"board": {"type": "string", "description": BOARD}, "column": {"type": "string", "description": "Column id or title"}, "force": {"type": "boolean"}}),
                    &["board", "column"],
                )
            },
            read_only: false,
            destructive: true,
            run: |b, a| delete_column(b, a),
        },
        Tool {
            name: "create_card",
            description: "Create a card in a column. Tags are labels; missing tags are created on the board.",
            schema: || {
                schema(
                    card_fields(json!({
                        "board": {"type": "string", "description": BOARD},
                        "column": {"type": "string", "description": "Column id or title"},
                        "title": {"type": "string"},
                        "tags": {"type": "array", "items": {"type": "string"}},
                        "checklist": {"type": "array", "items": {"type": "string"}, "description": "Checklist items (unchecked)"}
                    })),
                    &["board", "column", "title"],
                )
            },
            read_only: false,
            destructive: false,
            run: |b, a| create_card(b, a),
        },
        Tool {
            name: "create_cards",
            description: "Create several cards on one board at once (all or none). Each card takes the same fields as create_card except board.",
            schema: || {
                schema(
                    json!({
                        "board": {"type": "string", "description": BOARD},
                        "cards": {"type": "array", "items": schema(card_fields(json!({
                            "column": {"type": "string", "description": "Column id or title"},
                            "title": {"type": "string"},
                            "tags": {"type": "array", "items": {"type": "string"}},
                            "checklist": {"type": "array", "items": {"type": "string"}}
                        })), &["column", "title"])}
                    }),
                    &["board", "cards"],
                )
            },
            read_only: false,
            destructive: false,
            run: |b, a| create_cards(b, a),
        },
        Tool {
            name: "update_card",
            description: "Change a card's title, description (replace or append), due date, tags (replace all, add or remove), or tick it off (done). Only the fields given change.",
            schema: || {
                let mut props = card_fields(json!({
                    "card": {"type": "string", "description": CARD},
                    "board": {"type": "string", "description": "Board to look for the card in (helps when titles repeat)"},
                    "title": {"type": "string"},
                    "append_description": {"type": "string", "description": "Text added at the end of the description, on a new line"},
                    "tags": {"type": "array", "items": {"type": "string"}, "description": "Replace all tags"},
                    "add_tags": {"type": "array", "items": {"type": "string"}},
                    "remove_tags": {"type": "array", "items": {"type": "string"}},
                    "done": {"type": "boolean", "description": "Ticked off: struck through in the app"},
                    "cleared": {"type": "boolean", "description": "Taken off the user's My tasks list (stays on its board)"}
                }));
                props.as_object_mut().expect("object").remove("position");
                schema(props, &["card"])
            },
            read_only: false,
            destructive: false,
            run: |b, a| update_card(b, a),
        },
        Tool {
            name: "move_card",
            description: "Move a card to a column (and position), on its board or on another board (to_board; its tags follow by label).",
            schema: || {
                schema(
                    json!({
                        "card": {"type": "string", "description": CARD},
                        "board": {"type": "string", "description": "Board the card is on (optional; helps when titles repeat)"},
                        "column": {"type": "string", "description": "Destination column id or title"},
                        "to_board": {"type": "string", "description": "Destination board (default: the card's board)"},
                        "position": {"type": "integer", "minimum": 0, "description": "Place among the destination column's cards (default: last)"}
                    }),
                    &["card", "column"],
                )
            },
            read_only: false,
            destructive: false,
            run: |b, a| move_card(b, a),
        },
        Tool {
            name: "delete_card",
            description: "Delete a card (and, when the app next starts, its canvas). The user can undo it in the app while it is open.",
            schema: || schema(json!({"card": {"type": "string", "description": CARD}, "board": {"type": "string", "description": BOARD}}), &["card"]),
            read_only: false,
            destructive: true,
            run: |b, a| delete_card(b, a),
        },
        Tool {
            name: "update_checklist",
            description: "Edit a card's checklist: add items, check/uncheck or remove items (by item id or text).",
            schema: || {
                schema(
                    json!({
                        "card": {"type": "string", "description": CARD},
                        "board": {"type": "string", "description": BOARD},
                        "add": {"type": "array", "items": {"type": "string"}},
                        "check": {"type": "array", "items": {"type": "string"}},
                        "uncheck": {"type": "array", "items": {"type": "string"}},
                        "remove": {"type": "array", "items": {"type": "string"}}
                    }),
                    &["card"],
                )
            },
            read_only: false,
            destructive: false,
            run: |b, a| update_checklist(b, a),
        },
        Tool {
            name: "create_tag",
            description: "Add a tag to a board's tag list.",
            schema: || {
                schema(
                    json!({"board": {"type": "string", "description": BOARD}, "label": {"type": "string"}, "color": {"type": "string", "description": "#RRGGBB or a colour name"}}),
                    &["board", "label"],
                )
            },
            read_only: false,
            destructive: false,
            run: |b, a| create_tag(b, a),
        },
        Tool {
            name: "delete_tag",
            description: "Delete a tag from a board (it is removed from every card).",
            schema: || {
                schema(
                    json!({"board": {"type": "string", "description": BOARD}, "tag": {"type": "string", "description": "Tag id or label"}}),
                    &["board", "tag"],
                )
            },
            read_only: false,
            destructive: true,
            run: |b, a| delete_tag(b, a),
        },
        Tool {
            name: "export_json",
            description: "Export one board or all boards as Kanbas JSON (without canvases). The same format import_json and the app's Import read.",
            schema: || schema(json!({"board": {"type": "string", "description": "Board id or name (default: all boards)"}}), &[]),
            read_only: true,
            destructive: false,
            run: |b, a| export_json(b, a),
        },
        Tool {
            name: "import_json",
            description: "Import Kanbas JSON: a board whose id matches an existing one replaces it (its cards keep their canvases), others are added. Ids, colours and dates are optional, columns and cards may be plain titles. Example: {\"boards\":[{\"name\":\"Sprint 3\",\"columns\":[{\"title\":\"To Do\",\"cards\":[{\"title\":\"Login\",\"tags\":[\"Auth\"],\"due_date\":\"2027-01-10\",\"checklist\":[\"Form\",\"API\"]}]},\"Done\"]}]}",
            schema: || {
                schema(
                    json!({"json": {"type": ["string", "object", "array"], "description": "The Kanbas JSON document, as text or as JSON"}}),
                    &["json"],
                )
            },
            read_only: false,
            destructive: true,
            run: import_json,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(boards: &mut Vec<Board>, name: &str, args: Value) -> Value {
        call(boards, name, &args).unwrap_or_else(|e| panic!("{name}: {e:#}"))
    }

    #[test]
    fn a_project_manager_session() {
        let mut boards = Vec::new();
        run(&mut boards, "create_board", json!({"name": "Launch", "columns": ["Backlog", "Doing", "Done"]}));
        let auto = boards[0].mark_color().to_owned();
        assert_eq!(run(&mut boards, "update_board", json!({"board": "Launch", "color": "green"}))["color"], "#4CB782");
        assert_eq!(run(&mut boards, "update_board", json!({"board": "Launch", "color": "auto"}))["color"], auto.as_str(), "auto is stable");
        let made = run(
            &mut boards,
            "create_cards",
            json!({"board": "launch", "cards": [
                {"column": "Backlog", "title": "Landing page", "tags": ["Web"], "due_date": "2027-01-10", "checklist": ["Copy", "Hero"]},
                {"column": "Backlog", "title": "Pricing", "position": 0}
            ]}),
        );
        assert_eq!(made.as_array().map(Vec::len), Some(2));
        let b = &boards[0];
        let backlog: Vec<&str> = b.cards_in(&b.columns[0].id).map(|c| c.title.as_str()).collect();
        assert_eq!(backlog, ["Pricing", "Landing page"], "position 0 puts it first");

        let moved = run(&mut boards, "move_card", json!({"card": "landing page", "column": "Doing"}));
        assert_eq!(moved["column"]["title"], "Doing");
        run(&mut boards, "update_checklist", json!({"card": "Landing page", "check": ["copy"], "add": ["Deploy"]}));
        let card = run(
            &mut boards,
            "update_card",
            json!({"card": "Landing page", "add_tags": ["Urgent"], "append_description": "Ship it", "due_date": null}),
        );
        assert_eq!(card["tags"], json!(["Web", "Urgent"]));
        assert_eq!(card["due_date"], Value::Null);
        assert_eq!(card["done"], false);
        run(&mut boards, "update_card", json!({"card": "Pricing", "done": true}));
        assert_eq!(run(&mut boards, "search_cards", json!({"done": true}))["total"], 1);
        assert_eq!(card["checklist"].as_array().map(|a| a.iter().filter(|i| i["done"] == true).count()), Some(1));

        let found = run(&mut boards, "search_cards", json!({"tag": "urgent"}));
        assert_eq!(found["total"], 1);
        assert!(call(&mut boards, "delete_column", &json!({"board": "Launch", "column": "Doing"})).is_err(), "a column with cards needs force");

        // Across boards: the tag follows by label.
        run(&mut boards, "create_board", json!({"name": "Later"}));
        let moved = run(&mut boards, "move_card", json!({"card": "Landing page", "to_board": "Later", "column": "To Do"}));
        assert_eq!(moved["board"]["name"], "Later");
        assert_eq!(moved["tags"], json!(["Web", "Urgent"]));
        assert_eq!(boards[0].cards.len(), 1);
    }

    #[test]
    fn errors_name_the_problem_and_change_nothing() {
        let mut boards = vec![Board::new("A"), Board::new("A")];
        let before = boards.clone();
        let err = call(&mut boards, "get_board", &json!({"board": "a"})).unwrap_err().to_string();
        assert!(err.contains("use an id"), "{err}");
        let err = call(&mut boards, "create_card", &json!({"board": before[0].id, "column": "Nope", "title": "x"})).unwrap_err().to_string();
        assert!(err.contains("To Do"), "lists the columns: {err}");
        let err = call(
            &mut boards,
            "create_cards",
            &json!({"board": before[0].id, "cards": [{"column": "To Do", "title": "ok"}, {"column": "To Do", "title": "bad", "due_date": "soon"}]}),
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("card #2"), "{err}");
        assert_eq!(boards, before, "create_cards is all or nothing");
    }

    #[test]
    fn every_tool_has_an_object_schema() {
        /// Every schema, nested ones too, has a type, and its required fields are described.
        /// (A properties map passed where a schema belongs makes a client reject the tool.)
        fn check(name: &str, path: &str, s: &Value) {
            assert!(s.get("type").is_some(), "{name}: {path} has no type: {s}");
            for r in s["required"].as_array().into_iter().flatten() {
                assert!(s["properties"].get(r.as_str().unwrap_or_default()).is_some(), "{name}: {path}.{r} is required but not described");
            }
            for (k, p) in s["properties"].as_object().into_iter().flatten() {
                check(name, &format!("{path}.{k}"), p);
            }
            if let Some(items) = s.get("items") {
                check(name, &format!("{path}[]"), items);
            }
        }
        let tools = tools();
        let names: HashSet<&str> = tools.iter().map(|t| t.name).collect();
        assert_eq!(names.len(), tools.len(), "names are unique");
        for t in &tools {
            let s = (t.schema)();
            assert_eq!(s["type"], "object", "{}", t.name);
            check(t.name, "args", &s);
        }
    }
}
