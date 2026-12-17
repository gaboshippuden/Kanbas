# Kanbas

Kanban boards where every card opens its own canvas. The canvas is
[FigCraft](https://github.com/storytold/figcraft)'s full editor (design files and whiteboards),
embedded. Native Rust ([egui/eframe](https://github.com/emilk/egui)), local only, on SQLite.

This repository is FigCraft's workspace (its history up to the fork point, plus embedding hooks in
`crates/ui-egui`) with the Kanbas app in [`apps/kanbas`](apps/kanbas). FigCraft's own README is
in [`docs/FIGCRAFT-README.md`](docs/FIGCRAFT-README.md).

## Features

**Kanban**

- Multiple boards (sidebar): create, rename, reorder by dragging, delete
- Columns: add, rename, recolor (status ring), delete, drag to reorder
- Cards: add, drag between/within columns, expand inline, open in floating windows (double-click;
  several at once), edit title, due date, tags, rich description and checklist
- Search (Ctrl+F) and tag filter; Home with recent canvases
- Board colours: click the mark beside a board in the sidebar
- **My tasks**: every card from every board as a to-do list, grouped by board (with progress) or
  by due date; tick tasks off, clear them off the list (they stay on their boards), filter
- Undo/redo (Ctrl+Z / Ctrl+Shift+Z / Ctrl+Y), 100 steps; autosave to SQLite

**Per-card canvas (FigCraft)**

- Open a card's canvas from its details or right-click menu. An empty card asks what it is:
  **Design** (frames, auto layout, components and variants, vector networks, styles, variables,
  prototypes, Developer Mode) or **Board** (whiteboard: stickies, shapes, connectors, templates)
- The document (a `.figcraft` archive) is saved into the card while you work, on Ctrl+S and when
  you leave; Home shows its thumbnail
- **Clear canvas** empties it so the card can start again as the other kind
- Board undo never rolls canvas content back (the canvas has its own history)

**JSON import and export** (avatar menu)

- **Export JSON…**: all boards or only the open one, with or without canvases (base64)
- **Import JSON…**: a board whose `id` matches an existing one replaces it (its cards keep their
  canvases if the file has none); any other board is added. One undo step
- Hand-written files work: ids, colours, dates and `done` are optional, a column or card can be
  just its title, card tags are labels. The format is documented in
  [`apps/kanbas/src/transfer.rs`](apps/kanbas/src/transfer.rs). Example:

```json
{"boards": [{"name": "Sprint 3", "columns": [
  {"title": "To Do", "cards": [
    {"title": "Login", "tags": ["Auth"], "due_date": "2027-01-10", "checklist": ["Form", "API"]},
    "Password reset"
  ]},
  "Doing", "Done"
]}]}
```

**MCP server (Claude as project manager)**

`kanbas-mcp` is an MCP server (stdio) that edits the same database as the app, so an assistant can
list, search, create, edit and move boards, columns, cards, tags and checklists, and import or
export JSON. An open Kanbas window shows each change within a second, and **Ctrl+Z undoes it**.
Canvases aren't edited through MCP, but `get_card_canvas` reads one: its images, layers and texts,
and its comments with the image each is pinned on.

It is a local server, so it works with any MCP client that runs on your machine (Claude Code,
Claude Desktop, Codex CLI, Cursor, VS Code, …), each on that machine's own Kanbas data. Web-only
assistants, which reach only remote servers, can't use it. The Windows installer puts it in
`%LOCALAPPDATA%\Programs\Kanbas\kanbas-mcp.exe`; or build it yourself:

```bash
cargo build --release -p kanbas            # builds kanbas and kanbas-mcp
```

Claude Code:

```bash
claude mcp add --scope user kanbas -- "C:\path\to\kanbas-mcp.exe"   # or ~/.local/bin/kanbas-mcp
```

Codex CLI (`~/.codex/config.toml`):

```toml
[mcp_servers.kanbas]
command = 'C:\path\to\kanbas-mcp.exe'
```

Copy `kanbas-mcp.exe` somewhere stable before registering it (the installer puts it in
`%LOCALAPPDATA%\Programs\Kanbas`): Windows locks a running exe, so registering the one in
`target\release` makes `cargo build` fail while a Claude session is open. `--db PATH` points it at
another database. Tools: `list_boards`, `get_board`, `search_cards`, `create_board`,
`update_board`, `delete_board`, `create_column`, `update_column`, `delete_column`, `create_card`,
`create_cards`, `update_card`, `move_card`, `delete_card`, `update_checklist`, `create_tag`,
`delete_tag`, `get_card_canvas`, `export_json`, `import_json`.

**Look**: one system for the board and the editor: cool neutral greys with an indigo accent,
dark and light (avatar menu), Inter at 400/500/600/700.

## Build and run

```bash
cargo run --release -p kanbas
cargo test --release -p kanbas
```

Windows installer: see `apps/kanbas/packaging/kanbas.iss` (Inno Setup; build with the C runtime
linked in, as described there).

The FigCraft apps still build as before (`cargo build --release -p figcraft`). FigCraft updates can
be merged from the `upstream` remote (github.com/storytold/figcraft, fetch only).

Data lives in `%APPDATA%\Kanbas\data\kanbas.db` (Windows), `~/Library/Application Support/Kanbas/kanbas.db`
(macOS), or `~/.local/share/kanbas/kanbas.db` (Linux). On first start, data from the app's old name
(Lienzo) is copied over; the old folder is kept as a backup. Opening a database from the cloud-sync
versions (0.3.0) removes the sync bookkeeping and the stored sign-in; boards and canvases stay.

## Embedding hooks (crates/ui-egui)

- `UiState::embedded` + `FigApp::wants_exit()`: no tab strip, Home or Ctrl+Q; the host leaves the
  editor when the last file closes
- `framework::host_frame()`: the host's own frames get the window's keys as egui input
- `theme::set_host_fonts()` / `theme::set_host_tokens()`: the host's fonts and palette
- brand colours set to Kanbas' indigo

## Licenses and credits

- FigCraft: MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`, `NOTICE`, `ATTRIBUTION.md`). The
  ArtCraft name and logos in `docs/brand/` are trademarks of the ArtCraft Team and are not used by
  Kanbas.
- Inter (variable, 400/500/600/700): SIL Open Font License (`apps/kanbas/assets/fonts/OFL-Inter.txt`).
- Lucide icons: ISC License (`apps/kanbas/assets/fonts/LICENSE-lucide.txt`).
