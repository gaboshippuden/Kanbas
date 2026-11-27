# Kanbas

Kanban boards where every card opens its own canvas. The canvas is
[FigCraft](https://github.com/storytold/figcraft)'s full editor (design files and whiteboards),
embedded. Native Rust ([egui/eframe](https://github.com/emilk/egui)), local-first on SQLite.

This repository is FigCraft's workspace (its history up to the fork point, plus embedding hooks in
`crates/ui-egui`) with the Kanbas app in [`apps/kanbas`](apps/kanbas). FigCraft's own README is
in [`docs/FIGCRAFT-README.md`](docs/FIGCRAFT-README.md).

## Features

**Kanban**

- Multiple boards (sidebar): create, rename, reorder by dragging, delete
- Columns: add, rename, recolor (status ring), delete, drag to reorder
- Cards: add, drag between/within columns, expand inline, open in floating windows (double-click;
  several at once), edit title, due date, tags, rich description and checklist
- Search (Ctrl+F) and tag filter; Home with recent canvases and My tasks
- Undo/redo (Ctrl+Z / Ctrl+Shift+Z / Ctrl+Y), 100 steps; autosave to SQLite

**Per-card canvas (FigCraft)**

- Open a card's canvas from its details or right-click menu. An empty card asks what it is:
  **Design** (frames, auto layout, components and variants, vector networks, styles, variables,
  prototypes, Developer Mode) or **Board** (whiteboard: stickies, shapes, connectors, templates)
- The document (a `.figcraft` archive) is saved into the card while you work, on Ctrl+S and when
  you leave; Home shows its thumbnail
- **Clear canvas** empties it so the card can start again as the other kind
- Board undo never rolls canvas content back (the canvas has its own history)

**Cloud sync (Supabase)**

- Sign in from the avatar menu (Cloud sync…) to keep boards and canvases in sync across your
  devices: on start, a few seconds after a change, every 3 minutes and on close; works offline
- Each board and each canvas syncs on its own; when both sides changed, the newer wins and the
  other is kept (a "(conflict)" board, or a canvas file in `conflicts/`)
- Project setup: run `apps/kanbas/supabase/schema.sql` once in the project's SQL Editor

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
(Lienzo) is copied over; the old folder is kept as a backup.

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
