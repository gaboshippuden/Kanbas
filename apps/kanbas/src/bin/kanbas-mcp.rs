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
an optional due date (YYYY-MM-DD), a checklist and a done flag (ticked off in the user's My tasks list); it may also have a design canvas, which these tools don't edit. \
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
        "tools/list" => json!({"tools": ops::tools().iter().map(|t| json!({
            "name": t.name,
            "description": t.description,
            "inputSchema": (t.schema)(),
            "annotations": {"readOnlyHint": t.read_only, "destructiveHint": t.destructive, "idempotentHint": t.read_only, "openWorldHint": false},
        })).collect::<Vec<_>>()}),
        "tools/call" => {
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return Some(error(id, -32602, "tools/call needs a tool name"));
            };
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
