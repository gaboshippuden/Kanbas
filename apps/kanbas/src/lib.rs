//! Kanbas's data layer, shared by the desktop app (`kanbas`) and the MCP server (`kanbas-mcp`):
//! the board model, its SQLite store, the JSON import/export format and the project operations
//! an assistant runs through MCP. Nothing here depends on the UI.

use std::path::PathBuf;

pub mod db;
pub mod model;
pub mod ops;
pub mod transfer;

/// The folder Kanbas keeps its data in (the database, and nothing else needed to restore it).
pub fn data_dir() -> PathBuf {
    directories::ProjectDirs::from("", "", "Kanbas")
        .map(|d| d.data_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

/// The database the app and the MCP server share.
pub fn db_path() -> PathBuf {
    data_dir().join("kanbas.db")
}
