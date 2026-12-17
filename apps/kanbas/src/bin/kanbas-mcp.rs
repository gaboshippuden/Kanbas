//! `kanbas-mcp`: a Model Context Protocol server (stdio, JSON-RPC 2.0, one message per line) that
//! lets an assistant manage Kanbas boards: list and search cards, create, edit and move them, and
//! import or export JSON. It edits the same database as the app, one atomic transaction per tool
//! call; an open Kanbas window picks the change up within a second (and can undo it).
//!
//! Usage: `kanbas-mcp [--db PATH]` (default: the app's database). It reads and writes nothing
//! but that database.

use std::io::{BufRead, Write};
use std::path::PathBuf;

use anyhow::{Result, bail};
use kanbas::db::Db;
use kanbas::ops;
use serde_json::{Value, json};

const PROTOCOL: &str = "2025-06-18";

const INSTRUCTIONS: &str = "Kanbas is the user's local Kanban app: boards hold ordered columns, columns hold ordered cards. \
A card has a title, a description (markup: **bold**, *italic*, __underline__, [label](url)), tags (labels, per board), \
an optional due date (YYYY-MM-DD), a checklist and a done flag (ticked off in the user's My tasks list); it may also have a design canvas (often reference images): get_card_canvas shows its images and texts; these tools don't edit it. \
Start with list_boards, then get_board or search_cards. Name boards, columns and cards by id or by name; positions count from 0. \
Changes appear in the open app within a second, and the user can undo them there (Ctrl+Z). \
Before deleting anything or replacing boards with import_json, make sure the user asked for it.";

fn main() {
    if let Err(e) = run() {
        eprintln!("kanbas-mcp: {e:#}");
        std::process::exit(1);
    }
}

fn db_path() -> Result<PathBuf> {
    let mut args = std::env::args().skip(1);
    let mut path = None;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--db" => match args.next() {
                Some(p) => path = Some(PathBuf::from(p)),
                None => bail!("--db needs a path"),
            },
            "-h" | "--help" => {
                eprintln!("kanbas-mcp [--db PATH]\n\nMCP server (stdio) for Kanbas boards. Default database: {}", kanbas::db_path().display());
                std::process::exit(0);
            }
            other => bail!("unknown argument {other} (try --help)"),
        }
    }
    Ok(path.unwrap_or_else(kanbas::db_path))
}

fn run() -> Result<()> {
    let path = db_path()?;
    let mut db = Db::open(&path)?;
    eprintln!("kanbas-mcp: using {}", path.display());
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(Value::Array(batch)) => {
                let replies: Vec<Value> = batch.iter().filter_map(|m| handle(&mut db, m)).collect();
                (!replies.is_empty()).then_some(Value::Array(replies))
            }
            Ok(msg) => handle(&mut db, &msg),
            Err(e) => Some(error(Value::Null, -32700, &format!("parse error: {e}"))),
        };
        if let Some(reply) = reply {
            serde_json::to_writer(&mut stdout, &reply)?;
            stdout.write_all(b"\n")?;
            stdout.flush()?;
        }
    }
    Ok(())
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

/// The reply to one message (none for notifications and replies).
fn handle(db: &mut Db, msg: &Value) -> Option<Value> {
    let method = msg.get("method").and_then(Value::as_str)?;
    let id = msg.get("id").cloned()?;
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    let result = match method {
        "initialize" => {
            let version = params.get("protocolVersion").and_then(Value::as_str).unwrap_or(PROTOCOL);
            json!({
                "protocolVersion": version,
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {"name": "kanbas", "title": "Kanbas", "version": env!("CARGO_PKG_VERSION")},
                "instructions": INSTRUCTIONS,
            })
        }
        "ping" => json!({}),
        "tools/list" => {
            let mut tools: Vec<Value> = ops::tools().iter().map(|t| json!({
                "name": t.name,
                "description": t.description,
                "inputSchema": (t.schema)(),
                "annotations": {"readOnlyHint": t.read_only, "destructiveHint": t.destructive, "idempotentHint": t.read_only, "openWorldHint": false},
            })).collect();
            tools.push(canvas::tool());
            json!({"tools": tools})
        }
        "tools/call" => {
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return Some(error(id, -32602, "tools/call needs a tool name"));
            };
            if name == canvas::NAME {
                let args = params.get("arguments").cloned().unwrap_or(Value::Null);
                let result = match canvas::read(db, &args) {
                    Ok(content) => json!({"content": content, "isError": false}),
                    Err(e) => json!({"content": [{"type": "text", "text": format!("{e:#}")}], "isError": true}),
                };
                return Some(json!({"jsonrpc": "2.0", "id": id, "result": result}));
            }
            if !ops::tools().iter().any(|t| t.name == name) {
                return Some(error(id, -32602, &format!("unknown tool: {name}")));
            }
            let args = params.get("arguments").cloned().unwrap_or(Value::Null);
            match db.transact(|boards| ops::call(boards, name, &args)) {
                Ok(v) => json!({
                    "content": [{"type": "text", "text": serde_json::to_string_pretty(&v).unwrap_or_default()}],
                    "isError": false,
                }),
                Err(e) => json!({"content": [{"type": "text", "text": format!("{e:#}")}], "isError": true}),
            }
        }
        _ => return Some(error(id, -32601, &format!("method not found: {method}"))),
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

/// `get_card_canvas`: read a card's FigCraft canvas (a `.figcraft` zip of `document.json` and
/// `images/<hash>`) and hand back its images, scaled down, plus a summary of its layers and texts.
mod canvas {
    use std::collections::BTreeMap;
    use std::io::{Cursor, Read};

    use anyhow::{Context, Result};
    use base64::Engine as _;
    use kanbas::db::Db;
    use kanbas::ops;
    use serde_json::{Value, json};

    pub const NAME: &str = "get_card_canvas";

    pub fn tool() -> Value {
        json!({
            "name": NAME,
            "description": "Show what is on a card's canvas: its images (reference pictures, moodboards…), scaled down so they are cheap to look at, \
and a list of its layers with their texts and positions. Read-only.",
            "inputSchema": {
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "card": {"type": "string", "description": "Card id (or its exact title when unique)"},
                    "board": {"type": "string", "description": "Board to look for the card in (helps when titles repeat)"},
                    "images": {"type": "boolean", "description": "Include the images (default true); false gives only the layer list"},
                    "max_size": {"type": "integer", "minimum": 128, "maximum": 2048, "description": "Longest side of each returned image in pixels (default 768)"},
                    "max_images": {"type": "integer", "minimum": 1, "maximum": 40, "description": "Most images to return (default 16), in layer order"}
                },
                "required": ["card"]
            },
            "annotations": {"readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false}
        })
    }

    fn text(s: impl Into<String>) -> Value {
        json!({"type": "text", "text": s.into()})
    }

    /// The first `characters` string anywhere inside a node (a text layer's content).
    fn characters(v: &Value) -> Option<&str> {
        match v {
            Value::Object(m) => m.get("characters").and_then(Value::as_str).or_else(|| m.values().find_map(characters)),
            Value::Array(a) => a.iter().find_map(characters),
            _ => None,
        }
    }

    pub fn read(db: &Db, args: &Value) -> Result<Vec<Value>> {
        let boards = db.load_boards()?;
        let (id, title, board) = ops::locate_card(&boards, args)?;
        let want_images = args.get("images").and_then(Value::as_bool).unwrap_or(true);
        let max_size = args.get("max_size").and_then(Value::as_u64).unwrap_or(768).clamp(128, 2048) as u32;
        let max_images = args.get("max_images").and_then(Value::as_u64).unwrap_or(16).clamp(1, 40) as usize;

        let Some(doc) = db.card_doc(&id)? else {
            return Ok(vec![text(format!("Card \"{title}\" on \"{board}\" has no canvas."))]);
        };
        let mut zip = zip::ZipArchive::new(Cursor::new(doc)).context("the canvas is not a .figcraft archive")?;
        let mut src = String::new();
        zip.by_name("document.json").context("the canvas has no document.json")?.read_to_string(&mut src)?;
        let d: Value = serde_json::from_str(&src).context("reading document.json")?;

        // Layers in id order, and the images they show in that order.
        let nodes: BTreeMap<u64, &Value> = d
            .get("nodes")
            .and_then(Value::as_object)
            .map(|m| m.iter().filter_map(|(k, v)| Some((k.parse().ok()?, v))).collect())
            .unwrap_or_default();
        let mut image_order: Vec<String> = Vec::new();
        let mut lines = vec![format!("Canvas of \"{title}\" on \"{board}\": {} layers.", nodes.len())];
        // Each placed layer's bounds and what it is, to tell what a comment points at.
        struct Placed {
            id: u64,
            rect: (f64, f64, f64, f64),
            label: String,
        }
        let mut placed: Vec<Placed> = Vec::new();
        for (&nid, n) in &nodes {
            let kind = n.get("type").and_then(Value::as_str).unwrap_or("?");
            let name = n.get("name").and_then(Value::as_str).unwrap_or("");
            let mut line = format!("- {kind} \"{name}\"");
            let mut rect = None;
            if let Some(t) = n.get("transform").and_then(Value::as_array)
                && t.len() == 6
            {
                let (x, y) = (t[4].as_f64().unwrap_or(0.0), t[5].as_f64().unwrap_or(0.0));
                let (w, h) = (n.get("width").and_then(Value::as_f64).unwrap_or(0.0), n.get("height").and_then(Value::as_f64).unwrap_or(0.0));
                line.push_str(&format!(" at ({x:.0}, {y:.0}) {w:.0}×{h:.0}"));
                rect = Some((x, y, w, h));
            }
            let mut label = format!("{kind} \"{name}\"");
            for f in n.get("fills").and_then(Value::as_array).into_iter().flatten() {
                if let Some(hash) = f.get("image").and_then(Value::as_str) {
                    let idx = match image_order.iter().position(|h| h == hash) {
                        Some(i) => i,
                        None => {
                            image_order.push(hash.to_owned());
                            image_order.len() - 1
                        }
                    };
                    line.push_str(&format!(" [image #{}]", idx + 1));
                    label = format!("image #{}", idx + 1);
                }
            }
            if let Some(chars) = characters(n) {
                line.push_str(&format!(": \"{chars}\""));
                label = format!("text \"{chars}\"");
            }
            if let Some(rect) = rect
                && kind != "page"
            {
                placed.push(Placed { id: nid, rect, label });
            }
            lines.push(line);
        }

        // Comments (pinned notes): what each says and which layer it sits on.
        let comments = d.get("comments").and_then(Value::as_array).cloned().unwrap_or_default();
        if !comments.is_empty() {
            lines.push(String::new());
            lines.push(format!("{} comments:", comments.len()));
            let target = |c: &Value| -> String {
                if let Some(a) = c.get("anchor").and_then(Value::as_u64)
                    && let Some(p) = placed.iter().find(|p| p.id == a)
                {
                    return p.label.clone();
                }
                let (Some(x), Some(y)) = (c.get("x").and_then(Value::as_f64), c.get("y").and_then(Value::as_f64)) else {
                    return "the canvas".into();
                };
                // The smallest layer under the pin; else the nearest one.
                let inside = placed
                    .iter()
                    .filter(|p| x >= p.rect.0 && x <= p.rect.0 + p.rect.2 && y >= p.rect.1 && y <= p.rect.1 + p.rect.3)
                    .min_by(|a, b| (a.rect.2 * a.rect.3).total_cmp(&(b.rect.2 * b.rect.3)));
                if let Some(p) = inside {
                    return p.label.clone();
                }
                let dist = |p: &Placed| {
                    let dx = (p.rect.0 - x).max(0.0).max(x - (p.rect.0 + p.rect.2));
                    let dy = (p.rect.1 - y).max(0.0).max(y - (p.rect.1 + p.rect.3));
                    dx * dx + dy * dy
                };
                placed.iter().min_by(|a, b| dist(a).total_cmp(&dist(b))).map_or("the canvas".into(), |p| format!("near {}", p.label))
            };
            for c in &comments {
                let author = c.get("author").and_then(Value::as_str).unwrap_or("?");
                let body = c.get("text").and_then(Value::as_str).unwrap_or("");
                let resolved = if c.get("resolved").and_then(Value::as_bool).unwrap_or(false) { " (resolved)" } else { "" };
                lines.push(format!("- on {}{resolved}, {author}: \"{body}\"", target(c)));
                for r in c.get("replies").and_then(Value::as_array).into_iter().flatten() {
                    let ra = r.get("author").and_then(Value::as_str).unwrap_or("?");
                    let rt = r.get("text").and_then(Value::as_str).unwrap_or("");
                    lines.push(format!("    ↳ {ra}: \"{rt}\""));
                }
            }
        }
        // Images in the archive no layer points at (still worth seeing).
        let stored: Vec<String> = zip.file_names().filter_map(|f| f.strip_prefix("images/")).map(str::to_owned).collect();
        for h in stored {
            if !image_order.contains(&h) {
                image_order.push(h);
            }
        }

        let mut out = vec![];
        let mut pictures = vec![];
        if want_images {
            for (i, hash) in image_order.iter().take(max_images).enumerate() {
                let mut bytes = Vec::new();
                let Ok(mut f) = zip.by_name(&format!("images/{hash}")) else { continue };
                f.read_to_end(&mut bytes)?;
                drop(f);
                match image::load_from_memory(&bytes) {
                    Ok(img) => {
                        let (w, h) = (img.width(), img.height());
                        let small = if w.max(h) > max_size { img.thumbnail(max_size, max_size) } else { img };
                        let mut jpg = Vec::new();
                        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg, 82).encode_image(&small.to_rgb8())?;
                        pictures.push(text(format!("Image #{} ({w}×{h} original):", i + 1)));
                        pictures.push(json!({"type": "image", "data": base64::engine::general_purpose::STANDARD.encode(&jpg), "mimeType": "image/jpeg"}));
                    }
                    Err(e) => pictures.push(text(format!("Image #{}: could not be decoded ({e})", i + 1))),
                }
            }
            if image_order.len() > max_images {
                lines.push(format!("({} more images not shown: raise max_images)", image_order.len() - max_images));
            }
        } else if !image_order.is_empty() {
            lines.push(format!("{} images (call again with images: true to see them).", image_order.len()));
        }
        out.push(text(lines.join("\n")));
        out.extend(pictures);
        Ok(out)
    }
}
