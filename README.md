# Drift

Drift is a fast, keyboard-first terminal UI (TUI) for fragmented notes written completely in Rust with [Ratatui](https://ratatui.rs/) and [Crossterm](https://docs.rs/crossterm).

- **Instant capture & inline editing** with live word/character metrics and Unicode-safe multi-line editing
- **Automatic `#tag` extraction** (ignoring fenced and inline code spans) with interactive tag filtering
- **Live incremental search**, pinning, single-step undo delete, and clipboard copy
- **Terminal Markdown rendering** for fenced code blocks, inline code, bold, italic, links/URLs, bullet lists, and `#tags`
- **Local JSON persistence** (`notes.json`) plus Markdown export and JSON backup export/import
- **Dark & Light themes** toggleable on the fly

---

## Quick Start

```bash
# Run with default ./notes.json
cargo run

# Run with a custom notes file
cargo run -- --file ~/notes/drift.json

# View CLI options
cargo run -- --help
```

On first launch, if the target JSON file does not exist, Drift seeds three starter notes and creates the file automatically.

---

## Architecture

Drift is organized as a single synchronous Rust binary following an Elm / TEA-inspired unidirectional data flow:

```text
                    ┌───────────────────────────┐
                    │         main.rs           │
                    │  CLI args, raw terminal,  │
                    │  panic hook, 250ms loop   │
                    └──────┬─────────────┬──────┘
                           │ KeyEvent    │ draw(frame, &mut app)
                           ▼             ▼
                  ┌────────────────┐   ┌────────────────────┐
                  │     app.rs     │   │       ui.rs        │
                  │  App state,    │◄──┤  Layout, virtual   │
                  │  AppMode FSM,  │   │  card scroller,    │
                  │  key dispatch  │   │  modals & toasts   │
                  └───┬────┬───┬───┘   └───┬────────────┬───┘
                      │    │   │           │            │
          ┌───────────┘    │   └───────┐   │            │
          ▼                ▼           ▼   ▼            ▼
  ┌──────────────┐ ┌──────────────┐ ┌────────────┐ ┌──────────────┐
  │  storage.rs  │ │  editor.rs   │ │  theme.rs  │ │ markdown.rs  │
  │ notes.json,  │ │ TextBuffer,  │ │ Dark/Light │ │ Block/inline │
  │ MD/JSON I/O, │ │ visual wrap  │ │ palettes   │ │ parser &     │
  │ clipboard    │ │ & caret map  │ │            │ │ styled wrap  │
  └──────┬───────┘ └──────┬───────┘ └────────────┘ └──────────────┘
         │                │
         └───────┬────────┘
                 ▼
         ┌──────────────┐
         │   model.rs   │
         │ Note struct, │
         │ IDs, #tags,  │
         │ timestamps   │
         └──────────────┘
```

### Module Responsibilities

| Module | Responsibility |
| :--- | :--- |
| `src/main.rs` | CLI parsing (`-f`/`--file`, `-h`/`--help`), panic-safe raw-mode + alternate-screen lifecycle, and the 250ms draw-poll-tick event loop. |
| `src/app.rs` | Central `App` state container, `AppMode` finite-state machine, filtering/sorting queries, note mutations, undo stack, and mode-specific keyboard routing. |
| `src/model.rs` | `Note` domain schema, base-36 collision-resistant ID generator, code-aware `#tag` extractor, word/character counters, relative & local timestamp formatters, and first-run seed notes. |
| `src/storage.rs` | Crash-safe persistence (`notes.json` via temp file + rename), Markdown export, JSON backup export/import (merge with ID deduplication), and native clipboard copy (`arboard` with `pbcopy` fallback on macOS). |
| `src/editor.rs` | Unicode-safe multi-line `TextBuffer` indexed by character position (never raw UTF-8 byte offsets), Emacs/standard editing chords, and width-aware visual wrapping with cursor coordinate projection. |
| `src/markdown.rs` | Zero-regex two-pass Markdown renderer producing width-wrapped Ratatui `Line`s with hanging bullet indents, fenced code rails, inline code, links/URLs, emphasis, and `#tag` badges. |
| `src/theme.rs` | Semantic `Theme` palettes (`ThemeMode::Dark` and `ThemeMode::Light`) derived from Drift's slate + indigo color system. |
| `src/ui.rs` | Centered max-96-column layout, dynamic capture box, search bar, auto-panning filter pill strip, row-accurate virtual card scroller, floating toasts, and modal dialogs. |

---

## Key Implementation Details

### 1. Modal State Machine (`src/app.rs`)
Keyboard input is routed exclusively through `App::handle_key` based on `AppMode`:
- `Normal` — navigate the stream, pin, edit, copy, delete/undo, switch filters, or open overlays.
- `Capture` — multi-line note entry inside the top capture box; pressing `Esc` exits back to `Normal` while preserving any unsaved draft.
- `Editing(NoteId)` — replaces the selected card in-place with an inline multi-line editor.
- `Search` — live incremental filtering across both note content and `#tags`.
- `BackupMenu` / `ImportPrompt` / `TagPicker` / `Help` — centered modal overlays rendered with `ratatui::widgets::Clear`.

Every note mutation persists immediately via `storage::save_notes`, keeping disk state synchronized without requiring manual save commands.

### 2. Row-Accurate Virtual Card Scrolling (`src/ui.rs`)
Standard Ratatui lists clip whole items, which causes abrupt jumps with variable-height multi-line cards. Instead, `render_notes_stream` uses a two-pass virtual viewport:
1. **Measure pass**: Layouts each card's wrapped Markdown lines (or inline editor lines) to determine its exact height and virtual `y` offset, then adjusts `App::stream_scroll` so the selected card remains visible.
2. **Blit pass**: Allocates an offscreen `ratatui::buffer::Buffer` only for cards intersecting `[stream_scroll, stream_scroll + viewport_height)`, renders each card with full rounded/thick borders and metadata headers, and copies only the visible rows cell-by-cell into the terminal frame buffer. Inline editor cursor coordinates are transformed from card-local space to screen coordinates in the same pass.

### 3. Unicode-Safe Editing & Wrapping (`src/editor.rs`, `src/markdown.rs`)
- `TextBuffer` tracks `(row, col)` using character indices and converts to UTF-8 byte offsets only on mutation, avoiding UTF-8 boundary panics on multi-byte characters.
- Both `TextBuffer::visual_layout` and `markdown::render_markdown` measure terminal cell widths via `unicode_width::UnicodeWidthChar`, keeping CJK glyphs and emoji aligned within card borders.
- `model::extract_tags` strips fenced (`` ```...``` ``) and inline (`` `...` ``) code spans before scanning for `#tags` so hex colors and code comments are never misclassified as tags.

### 4. Persistence & Backup Formats (`src/storage.rs`)
- **Primary store (`notes.json`)**: Pretty-printed JSON array of `Note` objects written atomically via `<file>.json.tmp` + `fs::rename`:
  ```json
  [
    {
      "id": "n_m9abc12_3k4p9",
      "content": "Example note #rust",
      "tags": ["#rust"],
      "pinned": true,
      "createdAt": "2026-12-22T15:30:00+00:00",
      "updatedAt": "2026-12-22T15:30:00+00:00"
    }
  ]
  ```
- **JSON backup export** (`drift-backup-YYYY-MM-DD.json`): Writes `{ "exportedAt": "<rfc3339>", "notes": [...] }`.
- **JSON backup import**: Accepts both wrapped `{ "notes": [...] }` backups and bare `[...]` note arrays, merges non-empty notes, re-extracts `#tags`, and allocates new IDs on collision.
- **Markdown export** (`drift-notes-{all|filtered}-YYYY-MM-DD.md`): Formats each note under `### <local timestamp>[ ★]` separated by `---`.

### 5. Terminal Lifecycle Safety (`src/main.rs`)
Before enabling raw mode and entering the alternate screen, `main` registers a custom panic hook that restores raw mode and exits the alternate screen before printing the panic payload. On normal exit or error, cleanup runs unconditionally before returning.

---

## Keyboard Shortcuts

| Mode | Key | Action |
| :--- | :--- | :--- |
| Global | `Ctrl+C` | Quit immediately |
| Normal | `n` / `i` | Focus Instant Capture box |
| Normal | `/` | Focus live Search bar |
| Normal | `j` / `k` or `↑` / `↓` | Select next / previous note |
| Normal | `g` / `G` or `Home` / `End` | Jump to top / bottom of stream |
| Normal | `PageUp` / `PageDown` or `Ctrl+U` / `Ctrl+D` | Jump 5 notes up / down |
| Normal | `e` / `Enter` | Edit selected note inline |
| Normal | `p` | Pin / unpin selected note |
| Normal | `y` / `c` | Copy selected note to clipboard |
| Normal | `d` / `Delete` / `Backspace` | Delete selected note (undoable) |
| Normal | `u` | Undo last deletion |
| Normal | `Tab` / `Shift+Tab` or `←` / `→` | Cycle filter pills (`All`, `Pinned`, `#tags`) |
| Normal | `1` / `2` / `t` | Filter `All` / `Pinned` / open Tag Picker |
| Normal | `b` | Open Backup & Export menu |
| Normal | `T` | Toggle Dark / Light theme |
| Normal | `Esc` | Clear search query or reset active filter |
| Normal | `?` | Open Help modal |
| Normal | `q` | Quit |
| Capture / Edit | `Ctrl+S` or `Alt+Enter` / `Ctrl+Enter` | Save note or edit |
| Capture / Edit | `Enter` | Insert newline |
| Capture / Edit | `Ctrl+A` / `Ctrl+E` / `Ctrl+K` / `Ctrl+U` / `Ctrl+W` | Line start / end / kill forward / kill back / delete word |
| Capture / Edit | `Esc` | Exit capture (preserves draft) / cancel edit |

---

## Development & Verification

```bash
# Run unit and Ratatui TestBackend UI snapshot tests
cargo test

# Lint with Clippy (zero warnings enforced)
cargo clippy --all-targets -- -D warnings

# Generate and inspect Rustdoc documentation (including private items)
cargo doc --no-deps --document-private-items --open
```
