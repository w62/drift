# Drift

Drift is a local-first, keyboard-friendly fragmented notes suite built around a shared Rust core (`drift-core`), a lightweight Rust sync server (`drift-sync`), and two native frontends (with the same sync API ready for future Android/iOS apps):

1. **Desktop Terminal UI (`drift`)** — Ratatui + Crossterm TUI with Vim-style navigation, inline Markdown rendering, and non-blocking background HTTP sync.
2. **Native macOS 27+ Desktop App (`macos/DriftMac.xcodeproj`)** — SwiftUI two-column `NavigationSplitView` desktop app linking `DriftCore.xcframework` via C FFI, with inline Markdown/editing, native `⌘,` Sync Settings, and `URLSession` delta sync.
3. **Sync Server (`drift-sync`)** — Minimal Axum + SQLite (`rusqlite`) server exposing `POST /sync` and `GET /health` with optional Bearer token authentication and deterministic per-note Last-Write-Wins (LWW) tombstone merging.

---

## Quick Start

### 1. Start the Sync Server (`drift-sync`)
Run locally, on a VPS, or privately over Tailscale:
```bash
# Optional Bearer token (recommended when exposed beyond localhost)
cargo run -p drift-sync -- --bind 127.0.0.1:8787 --db drift-sync.db --token my-secret-token
```
Environment variables `DRIFT_SYNC_BIND`, `DRIFT_SYNC_DB`, and `DRIFT_SYNC_TOKEN` are also supported.

### 2. Run the Desktop TUI (`drift`)
```bash
# Local-only mode (persists to ./notes.json)
cargo run

# Local-first + automatic background sync with drift-sync
cargo run -- --sync-url http://127.0.0.1:8787 --sync-token my-secret-token
```
Press `s` in Normal mode to trigger an immediate manual sync. Environment variables `DRIFT_SYNC_URL` and `DRIFT_SYNC_TOKEN` are also supported.

### 3. Build & Run the Native macOS 27+ App (`Drift.app`)
1. **Build the macOS Rust XCFramework** (already built at `macos/Frameworks/DriftCore.xcframework`; re-run after changing `crates/drift-core`):
   ```bash
   ./macos/scripts/build_xcframework.sh
   ```
2. **Open in Xcode** (requires macOS 27.0+ SDK / Xcode 27+):
   ```bash
   open macos/DriftMac.xcodeproj
   ```
3. Press **⌘R** to launch `Drift.app`, then open **Settings (`⌘,`)** to enter your `drift-sync` URL (e.g. `http://127.0.0.1:8787`) and optional Bearer token, click **Test Connection**, and click **Sync Now (`⌘R`)**.

---

## Architecture

Drift is organized as a multi-crate Cargo workspace plus a native SwiftUI macOS 27+ desktop client sharing one Rust sync and domain engine:

```text
                       ┌──────────────────────────────────────┐
                       │         crates/drift-core            │
                       │  model.rs · query.rs · storage.rs    │
                       │  sync.rs (LWW + tombstones) · ffi.rs │
                       └──────┬───────────────┬───────────────┘
                              │               │
             ┌────────────────┤               │ DriftCore.xcframework
             │ Rust rlib      │ Rust rlib     │ (arm64 macOS 27+)
             ▼                ▼               ▼
   ┌──────────────────┐ ┌──────────────┐ ┌───────────────────────────┐
   │   src/ (TUI)     │ │ drift-sync   │ │   macos/DriftMac/         │
   │ Ratatui + worker │ │ Axum + SQLite│ │ SwiftUI macOS 27+ App     │
   │ reqwest /sync    │◄┤ POST /sync   │◄┤ URLSession POST /sync     │
   └──────────────────┘ └──────────────┘ └───────────────────────────┘
         │                     │                       │
         ▼                     ▼                       ▼
     notes.json          drift-sync.db     ~/Library/Application Support/
   + .sync.json            (SQLite WAL)          Drift/notes.json
```

### Sync Protocol (`POST /sync`)

Every Drift client (TUI, macOS 27+ app, and future Android/iOS clients) stays 100% functional offline and exchanges compact JSON deltas with `drift-sync`:

1. **Tombstones (`deletedAt`)**: Deleting a note stamps `deletedAt` and `updatedAt` instead of erasing the record immediately, ensuring deletions propagate cleanly across devices without resurrecting deleted notes. All queries and exports automatically hide tombstones.
2. **Delta Request (`SyncRequest`)**:
   ```json
   {
     "since": "2026-12-24T16:30:00+00:00",
     "notes": [ /* local notes & tombstones updated since cursor */ ]
   }
   ```
3. **Deterministic Per-Note LWW Merge**: Both `drift-sync` and every client resolve conflicts per note ID using `drift_core::sync::should_replace` (highest `max(updatedAt, deletedAt)` wins, with deterministic tie-breaking on `(is_deleted, pinned, content)`).
4. **Server Clock Cursor (`SyncResponse`)**: `drift-sync` records `server_updated_ms` on every SQLite row so `since` delta queries never miss notes due to client clock skew, returning `{ "serverTime": "...", "notes": [...] }`.

### Module Responsibilities

#### Shared Rust Core (`crates/drift-core/`)
| File | Responsibility |
| :--- | :--- |
| `src/model.rs` | `Note` schema (`id`, `content`, `tags`, `pinned`, `createdAt`, `updatedAt`, `deletedAt`), base-36 ID generator, code-aware `#tag` extractor, timestamp formatters, and seed notes. |
| `src/query.rs` | Tombstone-aware `Filter`, `FilterPill`, tag frequency aggregation, live search, and pinned-first reverse-chronological sorting. |
| `src/storage.rs` | Crash-safe atomic `notes.json` persistence, `<notes>.sync.json` cursor sidecar, Markdown export, JSON backup export, and permissive JSON merge import. |
| `src/sync.rs` | `SyncRequest` / `SyncResponse`, deterministic LWW merge engine (`merge_notes`, `should_replace`), delta builder (`build_sync_request`), and optional blocking HTTP client (`http-sync` feature). |
| `src/ffi.rs` | Panic-safe `extern "C"` FFI (`drift_string_free`, CRUD, queries, `drift_build_sync_request`, `drift_apply_sync_response`) exported via `include/drift_core.h` and `module.modulemap`. |

#### Sync Server (`crates/drift-sync/`)
| File | Responsibility |
| :--- | :--- |
| `src/main.rs` | Axum HTTP server (`GET /health`, `POST /sync`), SQLite WAL schema (`rusqlite`), transactional LWW upsert + `server_updated_ms` delta queries, constant-time Bearer token auth, and graceful shutdown. |

#### Desktop TUI (`src/`)
| File | Responsibility |
| :--- | :--- |
| `src/main.rs` | CLI parsing (`--file`, `--sync-url`, `--sync-token`, env vars), panic-safe terminal lifecycle, and 250ms draw-poll-tick loop. |
| `src/app.rs` | `App` state machine, tombstone delete/undo, non-blocking background sync worker (`mpsc`), and 30-second periodic sync. |
| `src/editor.rs` | Unicode-safe multi-line `TextBuffer` with visual wrapping and cursor projection. |
| `src/markdown.rs` | Zero-regex terminal Markdown renderer with hanging bullets, fenced code rails, and `#tag` badges. |
| `src/ui.rs` & `src/theme.rs` | Centered Ratatui layout, header sync status badge, row-accurate offscreen card scroller, modals, and Dark/Light themes. |
| `src/clipboard.rs` | Native desktop clipboard copy (`arboard` + `pbcopy` fallback). |

#### Native macOS 27+ Desktop App (`macos/`)
| File | Responsibility |
| :--- | :--- |
| `scripts/build_xcframework.sh` | Compiles `drift-core` (`aarch64-apple-darwin`) and packages `macos/Frameworks/DriftCore.xcframework`. |
| `DriftMac/Bridge/DriftCoreBridge.swift` | Memory-safe Swift 6 wrapper around `DriftCoreFFI` (including sync request/response helpers). |
| `DriftMac/Services/NoteStore.swift` | `@MainActor @Observable` store persisting `notes.json` + `.sync.json` in `~/Library/Application Support/Drift/` and syncing via `URLSession` to `POST /sync` every 30s and on mutations. |
| `DriftMac/Views/ContentView.swift` | Two-column `NavigationSplitView` with Streams/Tags sidebar, toolbar sync/backup/theme controls, inline Instant Capture card, live search, and Undo toast. |
| `DriftMac/Views/NoteCardView.swift` | Markdown card renderer with hover actions, double-click inline editing (`⌘↵` save / `Esc` cancel), fenced code blocks, and clickable `#tag` chips. |
| `DriftMac/Views/SyncSettingsView.swift` | Native macOS Settings window (`⌘,`) for server URL, Bearer token, `GET /health` connection test, and Finder reveal. |
| `DriftMac/Views/BackupSheet.swift` | Native `.fileExporter` / `.fileImporter` for Markdown and JSON backups. |

---

## Keyboard Shortcuts

### Desktop TUI
| Key | Action |
| :--- | :--- |
| `n` / `i` | Focus Instant Capture (`Ctrl+S` or `Alt+↵` save, `Esc` exit) |
| `/` | Live search notes & `#tags` (`Enter` browse, `Esc` clear) |
| `j` / `k` or `↑` / `↓` | Navigate note stream (`g`/`G` top/bottom) |
| `e` / `Enter` | Edit selected note inline |
| `p` / `y` / `d` / `u` | Pin · Copy · Soft-delete · Undo delete |
| `s` | Trigger immediate sync with `drift-sync` |
| `Tab` / `Shift+Tab` / `t` | Cycle filter pills or open Tag Picker |
| `b` / `T` / `?` / `q` | Backup menu · Toggle theme · Help · Quit |

### Native macOS App
| Shortcut | Action |
| :--- | :--- |
| `⌘N` | Focus Instant Capture box |
| `⌘↵` | Save capture or inline edit |
| `⌘F` | Focus live Search bar |
| `⌘R` | Sync Now with `drift-sync` |
| `⇧⌘Z` | Undo last deleted note |
| `⌘,` | Open Sync Settings |

---

## Development & Verification

```bash
# Run all Rust workspace tests (drift-core + drift-sync + TUI + UI snapshots)
cargo test --workspace

# Lint Rust workspace with Clippy
cargo clippy --workspace --all-targets -- -D warnings

# Generate Rustdoc documentation
cargo doc --workspace --no-deps --document-private-items --open

# Rebuild macOS DriftCore.xcframework
./macos/scripts/build_xcframework.sh

# Build native macOS 27+ app from CLI
unset LIBRARY_PATH
DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer \
  xcodebuild -project macos/DriftMac.xcodeproj -scheme DriftMac \
  -configuration Release -sdk macosx -arch arm64 CODE_SIGNING_ALLOWED=NO build
```
