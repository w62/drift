# Drift

Drift is a pure-Rust, local-first fragmented notes system composed of three workspace crates:

1. **`drift`** (`src/`) — A fast, keyboard-first Terminal UI (TUI) built with [Ratatui](https://ratatui.rs/) and [Crossterm](https://docs.rs/crossterm), featuring inline Markdown rendering, Unicode-safe multi-line editing, live search, `#tag` filtering, Dark/Light themes, undoable soft-deletes, Markdown/JSON backup tools, and non-blocking background HTTP sync.
2. **`drift-sync`** (`crates/drift-sync/`) — A minimal, self-hostable HTTP sync server built with [Axum](https://docs.rs/axum) and [SQLite (`rusqlite`)](https://docs.rs/rusqlite) exposing `GET /health` and `POST /sync` with optional constant-time Bearer token authentication, WAL-mode durability, and clock-skew-safe delta queries.
3. **`drift-core`** (`crates/drift-core/`) — A shared Rust core library encapsulating the `Note` domain model, soft-delete tombstones, `#tag` extraction, filtering/sorting queries, atomic `notes.json` persistence, deterministic Last-Write-Wins (LWW) sync merging, an optional blocking HTTP sync client, and a panic-safe C FFI layer ready for future mobile clients (Android/iOS).

---

## Table of Contents

1. [Quick Start](#quick-start)
2. [Workspace Architecture](#workspace-architecture)
3. [Shared Core (`drift-core`) Deep Dive](#shared-core-drift-core-deep-dive)
4. [Sync Server (`drift-sync`) Deep Dive](#sync-server-drift-sync-deep-dive)
5. [Terminal UI (`drift`) Deep Dive](#terminal-ui-drift-deep-dive)
6. [CLI Reference & Environment Variables](#cli-reference--environment-variables)
7. [Keyboard Shortcuts](#keyboard-shortcuts)
8. [Deployment & Multi-Device Sync Guide](#deployment--multi-device-sync-guide)
9. [Development, Testing & Rustdoc](#development-testing--rustdoc)
10. [Development Workflow (`agy` CLI)](#development-workflow-agy-cli)

---

## Quick Start

### Local-Only Mode (No Server Required)
```bash
cargo run
```
On first launch, if `./notes.json` does not exist, Drift seeds three starter notes and saves them immediately. Every edit, pin, delete, or restore is persisted atomically to disk.

### Multi-Device Sync Mode (`drift-sync` + `drift` TUI)
```bash
# Terminal 1: Start the Axum + SQLite sync server
cargo run -p drift-sync -- --bind 127.0.0.1:8787 --db drift-sync.db --token my-secret-token

# Terminal 2: Launch the TUI connected to drift-sync
cargo run -- --file notes.json --sync-url http://127.0.0.1:8787 --sync-token my-secret-token
```
You can also configure sync via environment variables so you don't have to repeat CLI flags:
```bash
export DRIFT_SYNC_URL="http://127.0.0.1:8787"
export DRIFT_SYNC_TOKEN="my-secret-token"
cargo run
```

---

## Workspace Architecture

```text
drift/
├── Cargo.toml                          # Workspace manifest + root `drift` TUI binary
├── src/                                # Desktop TUI binary (`drift`)
│   ├── main.rs                         # CLI flags, panic-safe terminal setup, 250ms loop
│   ├── app.rs                          # Elm/TEA state machine, key dispatch, background sync worker
│   ├── ui.rs                           # Ratatui layout, two-pass virtual card scroller, modals
│   ├── editor.rs                       # Unicode-safe multi-line TextBuffer + cursor projection
│   ├── markdown.rs                     # Zero-regex two-pass Markdown renderer + styled word wrap
│   ├── theme.rs                        # Semantic Dark and Light RGB color palettes
│   └── clipboard.rs                    # Cross-platform clipboard (`arboard` + macOS `pbcopy`)
└── crates/
    ├── drift-core/                     # Shared library (`rlib` + `staticlib`)
    │   ├── Cargo.toml                  # Optional `http-sync` feature (`reqwest` blocking client)
    │   ├── include/
    │   │   ├── drift_core.h            # C ABI header for future Android/iOS frontends
    │   │   └── module.modulemap        # Clang module definition (`DriftCoreFFI`)
    │   └── src/
    │       ├── lib.rs                  # Public module exports
    │       ├── model.rs                # Note struct, base-36 IDs, #tag extractor, timestamps
    │       ├── query.rs                # Tombstone-aware Filter, FilterPill, search & sorting
    │       ├── storage.rs              # Atomic notes.json I/O, sync cursor sidecar, MD/JSON backups
    │       ├── sync.rs                 # SyncRequest/SyncResponse, LWW merge, blocking HTTP client
    │       └── ffi.rs                  # Panic-safe `extern "C"` JSON-envelope FFI bindings
    └── drift-sync/                     # Standalone HTTP sync server binary
        ├── Cargo.toml                  # Axum 0.8 + Tokio + rusqlite 0.36
        └── src/
            └── main.rs                 # GET /health, POST /sync, SQLite WAL, Bearer auth
```

### End-to-End Data Flow

```text
                     ┌───────────────────────────────────────┐
                     │           drift (TUI Client)          │
                     │                                       │
                     │  KeyEvent ──► App::handle_key()       │
                     │                   │                   │
                     │                   ▼                   │
                     │         mutate `App::notes`           │
                     │           │               │           │
                     │           ▼               ▼           │
                     │   notes.json       std::thread::spawn │
                     │  (atomic write)    (non-blocking sync)│
                     │                           │           │
                     │  App::tick() ◄── mpsc ◄───┼───────────┼──┐
                     │  (re-merge &    channel   │           │  │
                     │   save cursor)            │           │  │
                     └───────────────────────────┼───────────┘  │
                                                 │              │
                        POST /sync               │              │ SyncResponse
                  { since, notes: [...] }        ▼              │ { serverTime, notes }
                     ┌──────────────────────────────────────────┴───┐
                     │          drift-sync (Axum + SQLite)          │
                     │                                              │
                     │  1. Constant-time Bearer token check         │
                     │  2. BEGIN SQLite transaction                 │
                     │  3. Per-note LWW upsert (`should_replace`)   │
                     │     + stamp `server_updated_ms = now_ms`     │
                     │  4. SELECT WHERE `server_updated_ms >=       │
                     │     since_ms - 5_000`                        │
                     │  5. COMMIT & return `{ serverTime, notes }`  │
                     └──────────────────────┬───────────────────────┘
                                            ▼
                                      drift-sync.db
                                      (SQLite WAL)
```

---

## Shared Core (`drift-core`) Deep Dive

### 1. Domain Model & Tombstones (`crates/drift-core/src/model.rs`)

Every note is serialized using camelCase JSON keys for clean interoperability across clients and backups:

```json
{
  "id": "n_m9abc12_3k4p9",
  "content": "Welcome to **Drift** #welcome #tips",
  "tags": ["#welcome", "#tips"],
  "pinned": true,
  "createdAt": "2026-12-25T02:18:46.484133+00:00",
  "updatedAt": "2026-12-25T02:18:46.484133+00:00",
  "deletedAt": null
}
```

- **`deletedAt` (Sync Tombstone)**: Omitted from JSON when `None` (`skip_serializing_if = "Option::is_none"`). When a user deletes a note, `Note::mark_deleted()` sets both `deleted_at` and `updated_at` to `Utc::now().to_rfc3339()` instead of removing the element from `notes.json`. Keeping the tombstone ensures that when Device A deletes a note offline and later syncs with Device B, the deletion propagates cleanly rather than being resurrected by Device B's older copy. Calling `Note::restore()` (Undo) clears `deleted_at` and bumps `updated_at` so the undo propagates as well.
- **Collision-Resistant IDs (`generate_id`)**: Produces `n_<base36_millis>_<base36_suffix>` without external RNG crates by mixing a process-local monotonic `AtomicU64` (`ID_COUNTER` stepped by an LCG multiplier `6364136223846793005`), sub-second nanoseconds, and the process ID modulo `36^5` (`60_466_176`).
- **Code-Aware `#tag` Extraction (`extract_tags`)**:
  1. `strip_code_spans` replaces all fenced code blocks (`` ```...``` ``) and inline code spans (`` `...` ``) with spaces so CSS hex colors (`#0f1115`), shell comments, or preprocessor directives inside code are never parsed as tags.
  2. Scans for `#` preceded only by start-of-string, whitespace, or `(` (ignoring URL anchors like `https://example.com#section`), followed by an ASCII alphanumeric and any run of `[a-zA-Z0-9_-]`.
  3. Lowercases and deduplicates while preserving first-seen order.
- **Timestamps (`format_relative_time`, `format_exact_time`)**:
  - Stored as timezone-independent RFC 3339 UTC strings; rendered in the user's local timezone via `chrono::Local`.
  - Relative buckets: `< 45s` → `"Just now"`, `< 60m` → `"<N>m ago"`, `< 24h` → `"<N>h ago"`, `1d` → `"Yesterday"`, `< 7d` → `"<N>d ago"`, older → `"Mon D"` (same year) or `"Mon D, YYYY"` (prior year).

### 2. Queries & Filtering (`crates/drift-core/src/query.rs`)

All query functions filter out soft-deleted tombstones (`!note.is_deleted()`) automatically:
- `active_count(notes)` / `total_words(notes)` — header statistics over active notes only.
- `tag_counts(notes)` — aggregates `#tag` frequencies, sorted descending by count and then alphabetically.
- `filter_pills(notes)` — produces `[All, Pinned, #tag1, #tag2, ...]`.
- `filtered_notes(notes, filter, search_query)` — filters by `Filter::All` / `Filter::Pinned` / `Filter::Tag(String)` plus case-insensitive substring matching across both `content` and `tags`, then sorts **pinned notes first** and **reverse-chronologically by `createdAt`**.

### 3. Local Storage & Backups (`crates/drift-core/src/storage.rs`)

- **Atomic writes (`save_notes`)**: Ensures parent directories exist, serializes pretty-printed JSON, writes to `<path>.json.tmp`, and atomically renames over `<path>` (`fs::rename`) so a crash or power loss mid-write cannot corrupt `notes.json`.
- **Sync cursor sidecar (`load_sync_cursor` / `save_sync_cursor`)**: Persists `{ "lastSyncAt": "<rfc3339>" }` in `<notes_filename>.sync.json` beside `notes.json`, keeping `notes.json` strictly a JSON array of notes.
- **Exports & Imports**:
  - `format_markdown_export` / `export_markdown`: Writes active notes to `drift-notes-{all|filtered}-YYYY-MM-DD.md` under `### <exact_local_time>[ ★]` headers separated by `---`.
  - `format_json_backup` / `export_json`: Writes active notes to `drift-backup-YYYY-MM-DD.json` as `{ "exportedAt": "...", "notes": [...] }`.
  - `merge_json_backup` / `import_json`: Accepts either bare JSON note arrays (`[...]`) or wrapped backups (`{ "notes": [...] }`), skips blank or deleted entries, preserves non-colliding IDs (allocating fresh IDs on collision), and re-extracts `#tags`.

### 4. Sync Engine (`crates/drift-core/src/sync.rs`)

- **Effective Mutation Timestamp**: Every note's LWW version timestamp is `Note::effective_timestamp_ms() = max(parse(updatedAt), parse(deletedAt))`.
- **Deterministic Conflict Resolution (`should_replace`)**:
  1. Higher `effective_timestamp_ms()` wins.
  2. On an exact millisecond tie, ties break lexicographically on `(is_deleted, pinned, content)`. Because this order is total, symmetric, and deterministic, every peer converges to the exact same state regardless of message arrival order (strong eventual consistency).
- **Outgoing Delta Selection (`build_sync_request`)**:
  - On initial sync (`since: None`), sends all local notes (including tombstones).
  - On subsequent syncs (`since: Some(cursor)`), sends local notes with `effective_timestamp_ms >= parse(cursor) - 5_000` (a 5-second clock-skew cushion, `SKEW_WINDOW_MS`).
- **Blocking HTTP Client (`sync_with_server`, feature `http-sync`)**: Enabled by the desktop TUI; sends `POST <base_url>/sync` with a 10-second timeout and optional `Authorization: Bearer <token>` header via `reqwest::blocking::Client`, then merges the response via `apply_sync_response`.

### 5. C FFI Layer (`crates/drift-core/src/ffi.rs` & `include/drift_core.h`)

Compiled as `staticlib` alongside `rlib` so future Android (JNI/NDK) or iOS (C ABI) clients can reuse `drift-core` without duplicating business logic:
- Every FFI entry point wraps execution in `std::panic::catch_unwind` so panics never unwind across `extern "C"`.
- Returns heap-allocated NUL-terminated UTF-8 JSON envelopes (`{"ok":true,"data":...}` or `{"ok":false,"error":"..."}`), freed via `drift_string_free(char *ptr)`.
- Exposes CRUD, query, timestamp formatting, export/import, and delta sync functions (`drift_build_sync_request`, `drift_apply_sync_response`).

---

## Sync Server (`drift-sync`) Deep Dive

Source: [`crates/drift-sync/src/main.rs`](file:///Users/william/projects/drift/crates/drift-sync/src/main.rs)

### HTTP API Specification

#### `GET /health`
Unauthenticated liveness probe suitable for Docker, systemd, Fly.io, or uptime monitors.

- **Response (`200 OK`)**:
  ```json
  {
    "status": "ok",
    "notes": 42
  }
  ```
  (`notes` counts active rows where `deleted_at IS NULL`.)

#### `POST /sync`
Stateless delta synchronization endpoint.

- **Headers**:
  - `Content-Type: application/json`
  - `Authorization: Bearer <token>` *(required when `--token` / `DRIFT_SYNC_TOKEN` is configured)*
- **Request Body (`SyncRequest`)**:
  ```json
  {
    "since": "2026-12-25T02:18:46.484133+00:00",
    "notes": [
      {
        "id": "n_my2d37f8_f4gy5",
        "content": "hello. #work",
        "tags": ["#work"],
        "pinned": false,
        "createdAt": "2026-12-25T02:18:46.484133+00:00",
        "updatedAt": "2026-12-25T02:18:46.484133+00:00"
      }
    ]
  }
  ```
  *(Pass `"since": null` or omit it on a client's first sync to receive the full server dataset.)*
- **Response Body (`200 OK`, `SyncResponse`)**:
  ```json
  {
    "serverTime": "2026-12-25T02:37:33.901843+00:00",
    "notes": [ /* all rows with server_updated_ms >= since_ms - 5000 */ ]
  }
  ```
- **Error Responses**:
  - `401 Unauthorized` — missing or mismatched Bearer token (verified in constant time via `constant_time_eq`).
  - `400 Bad Request` / `422 Unprocessable Entity` — malformed JSON payload.
  - `500 Internal Server Error` — SQLite I/O or lock error.

### SQLite Schema & Clock-Skew Protection

`init_db` initializes SQLite with Write-Ahead Logging (`WAL`) and `synchronous = NORMAL` for fast transactional commits and crash safety:

```sql
CREATE TABLE IF NOT EXISTS notes (
    id                TEXT PRIMARY KEY,
    content           TEXT NOT NULL,
    tags_json         TEXT NOT NULL,
    pinned            INTEGER NOT NULL DEFAULT 0,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    deleted_at        TEXT,
    server_updated_ms INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_notes_server_updated_ms
    ON notes(server_updated_ms);
```

**Why `server_updated_ms` matters**:
If Client A's system clock is 10 minutes slow when it edits a note and uploads it to `drift-sync`, querying by client `updated_at` would cause Client B (whose cursor is already newer than Client A's clock) to miss the update. Instead, `drift-sync` stamps every inserted or updated row with the **server's own UTC millisecond clock (`now_ms`)** in `server_updated_ms`, and `query_notes_since` queries `WHERE server_updated_ms >= parse(since) - 5_000`. That guarantees every other device pulls the update on its next delta sync regardless of device clock skew.

### Transactional Semantics & Shutdown
- Each `POST /sync` executes all incoming LWW upserts and the outgoing delta `SELECT` inside a **single SQLite transaction** guarded by `Arc<Mutex<Connection>>`.
- `axum::serve(...).with_graceful_shutdown(shutdown_signal())` listens for `SIGINT` (`Ctrl+C`) so in-flight HTTP requests drain and SQLite checkpoints cleanly on exit.

---

## Terminal UI (`drift`) Deep Dive

### 1. Terminal Lifecycle & Event Loop (`src/main.rs`)

- **Panic-Safe Restoration**: Before calling `enable_raw_mode()` and `EnterAlternateScreen`, `main()` wraps `std::panic::take_hook()` with a custom panic hook that disables raw mode and leaves the alternate screen before printing the panic backtrace. On normal exit or error, cleanup runs unconditionally (`disable_raw_mode`, `LeaveAlternateScreen`, `show_cursor`).
- **250ms Tick Cadence**: `run_event_loop` draws the current frame, polls `crossterm::event::poll(Duration::from_millis(250))`, processes only `KeyEventKind::Press` events (preventing duplicate triggers on terminals that emit release/repeat events), and calls `App::tick()`.

### 2. Application State Machine (`src/app.rs`)

Drift uses a unidirectional Elm/TEA architecture centered on `App` and its finite-state machine `AppMode`:

| `AppMode` | Purpose | Transitions Out |
| :--- | :--- | :--- |
| `Normal` | Stream browsing, note actions, filter cycling | `n`/`i` → `Capture`; `e`/`Enter` → `Editing(id)`; `/` → `Search`; `b` → `BackupMenu`; `t` → `TagPicker`; `?` → `Help`; `q` → Quit |
| `Capture` | Multi-line typing in the top Instant Capture box | `Ctrl+S` / `Alt+Enter` / `Ctrl+Enter` → save note (stays in `Capture` for rapid entry); `Esc` → `Normal` (preserves unsaved draft) |
| `Editing(id)` | In-place multi-line edit of the selected note card | `Ctrl+S` / `Alt+Enter` / `Ctrl+Enter` → save & `Normal`; `Esc` → discard & `Normal` |
| `Search` | Live incremental filtering as you type | `Enter` / `Down` → keep query & `Normal`; `Esc` → clear query & `Normal` |
| `BackupMenu { selected }` | Export All MD, Export Filtered MD, Export JSON, Import JSON | `1`–`3`/`Enter` → run export & `Normal`; `4` → `ImportPrompt`; `Esc`/`b`/`q` → `Normal` |
| `ImportPrompt { input }` | File-path entry for merging a JSON backup | `Enter` → merge & `Normal`; `Esc` → `Normal` |
| `TagPicker { selected }` | Scrollable jump list of `All`, `Pinned`, and all `#tags` | `Enter` → apply filter & `Normal`; `Esc`/`t`/`q` → `Normal` |
| `Help` | Full keyboard-shortcut overlay | `Esc` / `?` / `Enter` / `q` → `Normal` |

#### Non-Blocking Background Sync Architecture
Network calls never execute on the UI thread:
1. `App::trigger_sync(manual)` clones `self.notes` and `self.sync_cursor.last_sync_at`, sets `sync_status = SyncStatus::Syncing`, and spawns a background `std::thread` that calls `drift_core::sync::sync_with_server(...)` and sends the result over a `std::sync::mpsc::channel`.
2. On every 250ms tick, `App::tick()` calls `rx.try_recv()`.
3. When a response arrives, `apply_background_sync()` **re-merges** `outcome.notes` against the *current* `self.notes` via `drift_core::sync::merge_notes(&self.notes, &outcome.notes)` — so even if you typed or edited a note while the HTTP request was in flight, your local change is never clobbered.
4. Sync runs automatically on startup, immediately after any local mutation (`add_note`, `save_edit`, `toggle_pin_selected`, `delete_selected`, `undo_delete`, `import_json`), every **30 seconds** while idle (paused during `AppMode::Editing`), and on demand when pressing `s`.

### 3. Unicode-Safe Multi-Line Editor (`src/editor.rs`)

`TextBuffer` powers both the top Instant Capture box and inline card editing:
- **Invariants**: `lines` always has `>= 1` element; `row < lines.len()`; `col <= lines[row].chars().count()`.
- **UTF-8 Safety**: `col` is always a **character index**, converted to UTF-8 byte offsets on demand via `TextBuffer::byte_idx`. Multi-byte emoji and CJK characters can never trigger byte-boundary slice panics.
- **Visual Cursor Projection (`visual_layout`)**: Soft-wraps logical lines against `max_width` using `unicode_width::UnicodeWidthChar`, returning `(visual_lines, cursor_vrow, cursor_vcol)` so Ratatui places the hardware terminal cursor on the exact cell even across wrapped wide characters.
- **Supported Chords**: Arrow keys, `Home`/`End`, `Backspace`/`Delete`, `Tab` (2 spaces), `Enter` (newline), `Ctrl+A` (line start), `Ctrl+E` (line end), `Ctrl+K` (kill to end), `Ctrl+U` (kill to start), `Ctrl+W` / `Alt+Backspace` (delete word back).

### 4. Zero-Regex Markdown Renderer (`src/markdown.rs`)

`render_markdown(raw, max_width, theme)` converts raw note text into width-wrapped `Vec<ratatui::text::Line<'static>>` in two passes:
1. **Block pass**:
   - Fenced code blocks (`` ```lang ... ``` ``): rendered with an indigo left rail (`│ `), optional italic language banner, full-width `code_bg` fill, and character-wrapped code lines (`wrap_plain`).
   - Bullet lists (`- ` / `* `): rendered with ` • ` prefix and a 3-column hanging indent on wrapped continuation lines.
   - Blank lines: collapsed so consecutive or trailing blanks don't waste vertical card height.
2. **Inline pass (`parse_inline`) + Styled Word Wrap (`wrap_atoms`)**:
   - Precedence order: inline code (`` `...` ``) → Markdown links (`[label](http(s)://...)`) → bare URLs (`http(s)://...`) → bold (`**...**`, `__...__`) → italic (`*...*`, whitespace-delimited `_..._`) → `#tag` badges.
   - Background-styled spans (inline code & `#tag` pills) stay atomic during word-wrapping whenever they fit on a line, falling back to character wrapping only if a token exceeds line width.

### 5. Layout & Row-Accurate Virtual Card Scroller (`src/ui.rs`, `src/theme.rs`)

- **Centered Container**: Caps content width at `MAX_CONTENT_WIDTH = 96` columns on wide terminals for comfortable reading, with a 1-column side margin on narrow terminals.
- **Dynamic Layout**: Header (2 rows, with live stats and `[s] Synced` / `Syncing…` / `Offline` badge) → Instant Capture (3 rows idle, 6 rows focused) → Search Bar (3 rows) → Auto-Panning Filter Pill Bar (1 row with `‹`/`›` overflow indicators) → Notes Stream (`Min(4)` rows) → Mode-Sensitive Footer (1 row) + Floating Toast & Modal Overlays.
- **Two-Pass Virtual Card Scrolling (`render_notes_stream`)**:
  Standard Ratatui `List` widgets jump by whole items rather than rows. Instead:
  1. **Measure pass**: Pre-computes every card's exact rendered height (borders + metadata row + wrapped Markdown lines, or inline editor rows) and virtual `y` offset, then adjusts `App::stream_scroll` so the selected card fits inside the viewport.
  2. **Offscreen Blit pass**: Iterates only cards intersecting `[stream_scroll, stream_scroll + viewport_height)`, renders each card with full rounded/thick borders into a per-card scratch `ratatui::buffer::Buffer`, and blits only visible rows cell-by-cell onto `frame.buffer_mut()`. Inline editor cursor coordinates are transformed from card-local coordinates into terminal screen coordinates during the same pass.
- **Themes (`src/theme.rs`)**: Semantic 24-bit RGB palettes for `ThemeMode::Dark` (`#0f1115` canvas, `#161920` surface, `#818cf8`/`#4f46e5` indigo accents) and `ThemeMode::Light` (`#f8f9fb` canvas, `#ffffff` surface, `#4f46e5` indigo accents), toggled live with `T`.
- **Clipboard (`src/clipboard.rs`)**: Uses `arboard::Clipboard` across platforms, with an automatic `pbcopy` pipe fallback on macOS.

---

## CLI Reference & Environment Variables

### `drift` (Desktop TUI)
```text
Usage: drift [--file <path>] [--sync-url <url>] [--sync-token <token>]

Options:
  -f, --file <path>      Path to local notes JSON file (default: notes.json)
  --sync-url <url>       Base URL of drift-sync server (env: DRIFT_SYNC_URL)
  --sync-token <token>   Bearer token for drift-sync (env: DRIFT_SYNC_TOKEN)
  -h, --help             Show this help message
```
*(A bare positional `<path>` is also accepted as the notes file path.)*

### `drift-sync` (Sync Server)
```text
Usage: drift-sync [--bind <addr>] [--db <path>] [--token <secret>]

Options:
  -b, --bind <addr>    Listen address (default: 127.0.0.1:8787, env: DRIFT_SYNC_BIND)
  -d, --db <path>      SQLite database file (default: drift-sync.db, env: DRIFT_SYNC_DB)
  -t, --token <secret> Optional Bearer auth token (env: DRIFT_SYNC_TOKEN)
  -h, --help           Show this help message
```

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
| Normal | `d` / `Delete` / `Backspace` | Soft-delete selected note (undoable) |
| Normal | `u` | Undo last deletion |
| Normal | `s` | Trigger immediate sync with `drift-sync` |
| Normal | `Tab` / `Shift+Tab` or `←` / `→` or `h` / `l` | Cycle filter pills (`All`, `Pinned`, `#tags`) |
| Normal | `1` / `2` / `t` | Filter `All` / `Pinned` / open Tag Picker modal |
| Normal | `b` | Open Backup & Export menu |
| Normal | `T` | Toggle Dark / Light theme |
| Normal | `Esc` | Clear active search query or reset active filter |
| Normal | `?` | Open Keyboard Shortcuts help modal |
| Normal | `q` | Quit Drift |
| Capture / Edit | `Ctrl+S` or `Alt+Enter` / `Ctrl+Enter` | Save note or inline edit |
| Capture / Edit | `Enter` | Insert newline |
| Capture / Edit | `Ctrl+A` / `Ctrl+E` | Move cursor to start / end of line |
| Capture / Edit | `Ctrl+K` / `Ctrl+U` / `Ctrl+W` | Kill to end / kill to start / delete word back |
| Capture / Edit | `Esc` | Exit capture (preserves draft) / cancel inline edit |
| Search | `Enter` / `Down` | Keep search query and browse matching notes |
| Search | `Ctrl+U` / `Esc` | Clear search query (`Esc` also exits search mode) |

---

## Deployment & Multi-Device Sync Guide

1. **Private LAN / Tailscale (Simplest & Recommended)**:
   - Run `drift-sync` on an always-on Mac, Raspberry Pi, or home server bound to your Tailscale IP (e.g., `--bind 100.x.y.z:8787 --token <strong-secret>`).
   - Tailscale encrypts traffic end-to-end via WireGuard; point every desktop TUI (and future Android/iOS client) to `http://100.x.y.z:8787`.
2. **Public VPS / Fly.io / Cloud**:
   - Bind `drift-sync` to `127.0.0.1:8787` behind Caddy or Nginx for automatic HTTPS/TLS, and always set `DRIFT_SYNC_TOKEN` to a high-entropy random secret.
   - Back up `drift-sync.db` periodically (SQLite's `sqlite3 drift-sync.db ".backup backup.db"` is safe while `drift-sync` is running in WAL mode).

---

## Development, Testing & Rustdoc

```zsh
# Run all unit, FFI, two-client sync integration, and Ratatui TestBackend snapshot tests
cargo test --workspace

# Enforce zero Clippy warnings across all workspace crates and test targets
cargo clippy --workspace --all-targets -- -D warnings

# Verify Rustdoc with warnings denied for each crate
cargo rustdoc -p drift-core -- --document-private-items -D warnings
cargo rustdoc -p drift-sync -- --document-private-items -D warnings
cargo rustdoc -p drift -- --document-private-items -D warnings

# Build and open full workspace Rustdoc (including private implementation details)
cargo doc --workspace --no-deps --document-private-items --open

# Build optimized release binaries (target/release/drift and target/release/drift-sync)
cargo build --workspace --release
```

---

## Development Workflow (`agy` CLI)

Step-by-step procedures for ending a session, resuming work on Drift, or switching to another project with the Antigravity CLI (`agy`).

### 1. Ending a Session Safely
All source files, tests, and documentation changes are already written to disk. To exit the `agy` terminal session:
- Type `/exit` or `/quit`, **or**
- Press `Ctrl+D` twice.

### 2. Continuing Work on Drift Later

#### Resume your most recent conversation in this directory
```zsh
cd /Users/william/projects/drift
agy -c
```

#### Resume a specific past conversation by ID
If you started other conversations in between, list saved conversations and resume the one you want:
```zsh
cd /Users/william/projects/drift
agy conversations list
agy -r <conversation-id>
```

#### Start a brand-new conversation on Drift
```zsh
cd /Users/william/projects/drift
agy
```
All architecture details live in this `README.md` and inline Rustdoc, so a new conversation can pick up immediately from the workspace.

### 3. Working on Another Project in Another Directory

#### Switch to a separate project (Recommended)
Exit the current session (or open a new terminal tab — multiple `agy` sessions can run in parallel), move to the other repository, and launch `agy`:
```zsh
cd /path/to/other-project
agy
```

#### Access multiple directories in a single session
Pass `--add-dir` (repeatable) to include additional directories in the same workspace:
```zsh
agy --add-dir /path/to/other-project
```

### 4. Starting Drift Services When Resuming Development
```zsh
# Terminal 1: start the sync server
cargo run -p drift-sync -- --bind 127.0.0.1:8787 --token my-secret

# Terminal 2: launch the TUI connected to drift-sync
cargo run -- --sync-url http://127.0.0.1:8787 --sync-token my-secret
```
