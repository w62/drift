# Drift

Drift is a fast, keyboard-first fragmented notes workspace built around a shared Rust core (`drift-core`) with two native frontends that stay continuously synced via **iCloud Drive**:

1. **macOS / Desktop Terminal UI (`drift`)** — Ratatui + Crossterm TUI with Vim-style navigation, inline Markdown rendering, and automatic reload on external sync.
2. **iOS App (`ios/Drift.xcodeproj`)** — Native SwiftUI app tailored for **iPhone 16** linking `DriftCore.xcframework` directly via C FFI, with `NSFileCoordinator` + `NSMetadataQuery` iCloud Drive persistence (and automatic local Documents fallback).

---

## Quick Start

### Desktop TUI (macOS / Linux)
```bash
# Run with default ./notes.json
cargo run

# Sync with Drift on iPhone 16 via iCloud Drive
cargo run -- --icloud

# Or point to any custom JSON file
cargo run -- --file ~/notes/drift.json
```

### iOS App (iPhone 16)
1. **Build the shared Rust XCFramework** (already generated at `ios/Frameworks/DriftCore.xcframework`; re-run after changing `crates/drift-core`):
   ```bash
   ./ios/scripts/build_xcframework.sh
   ```
2. **Open in Xcode**:
   ```bash
   open ios/Drift.xcodeproj
   ```
3. **Configure Signing & iCloud for your iPhone 16**:
   - Select the **Drift** target → **Signing & Capabilities**.
   - Choose your Apple Developer **Team** and set a unique **Bundle Identifier** (e.g., `com.yourname.drift`).
   - Under **iCloud**, ensure **iCloud Documents** is enabled and the container matches `NoteStore.iCloudContainerID` (default `iCloud.com.drift.notes`; if you customize the container ID, also update `ICLOUD_CONTAINER_ID` / `ICLOUD_MOBILE_DOCS_DIR` in `crates/drift-core/src/storage.rs` and `ios/Drift/Info.plist`).
   - Connect your **iPhone 16**, select it as the run destination, and press **⌘R**.

> **Note:** Even without a paid Apple Developer account (free Personal Team signing), Drift automatically falls back to persistent on-device storage (`On My iPhone / Drift / notes.json`, exposed in the iPhone Files app) and supports full Markdown/JSON export and JSON merge import.

---

## Architecture

Drift is structured as a Cargo workspace plus a native SwiftUI iOS client sharing the exact same Rust domain logic:

```text
                       ┌──────────────────────────────────────┐
                       │         crates/drift-core            │
                       │  model.rs · query.rs · storage.rs    │
                       │  + panic-safe C FFI (ffi.rs)         │
                       └──────────┬────────────────┬──────────┘
                                  │ Rust rlib      │ DriftCore.xcframework
                                  ▼                │ (aarch64-apple-ios + sim)
                  ┌──────────────────────────┐     ▼
                  │     src/ (Mac TUI)       │  ┌──────────────────────────────┐
                  │  main.rs · app.rs        │  │       ios/Drift/ (iOS)       │
                  │  ui.rs · editor.rs       │  │  DriftCoreBridge.swift       │
                  │  markdown.rs · theme.rs  │  │  NoteStore.swift (iCloud)    │
                  │  clipboard.rs            │  │  ContentView · CaptureSheet  │
                  └────────────┬─────────────┘  │  NoteCardView · BackupSheet  │
                               │                └──────────────┬───────────────┘
                               │                               │
                               │   notes.json (iCloud Drive)   │
                               └──────────────┬────────────────┘
                                              ▼
                 ~/Library/Mobile Documents/iCloud~com~drift~notes/Documents/notes.json
```

### Module Responsibilities

#### Shared Rust Core (`crates/drift-core/`)
| File | Responsibility |
| :--- | :--- |
| `src/model.rs` | `Note` domain schema, base-36 collision-resistant ID generator, code-aware `#tag` extractor, word/character counters, relative & local timestamp formatters, and first-run starter notes. |
| `src/query.rs` | Shared `Filter`, `FilterPill`, tag frequency aggregation, live search/filter/sort queries (pinned first, then reverse-chronological). |
| `src/storage.rs` | Crash-safe atomic `notes.json` persistence, macOS iCloud Drive path discovery (`icloud_notes_path`), Markdown export, JSON backup export, and permissive JSON merge import. |
| `src/ffi.rs` | Panic-safe `extern "C"` boundary (`catch_unwind`, JSON result envelopes, `drift_string_free`) compiled as a `staticlib` for iOS. |
| `include/drift_core.h` & `module.modulemap` | C header and Clang module map imported directly by Swift as `import DriftCoreFFI`. |

#### Desktop TUI (`src/`)
| File | Responsibility |
| :--- | :--- |
| `src/main.rs` | CLI parsing (`--icloud`, `-f`/`--file`, `-h`/`--help`), panic-safe raw-mode + alternate-screen lifecycle, and 250ms draw-poll-tick loop. |
| `src/app.rs` | `App` state machine, `AppMode` keyboard routing, undo stack, and 2-second `mtime` sync watcher that reloads external iCloud updates automatically. |
| `src/editor.rs` | Unicode-safe multi-line `TextBuffer` indexed by character position with Emacs editing chords and visual line wrapping. |
| `src/markdown.rs` | Zero-regex Markdown renderer producing width-wrapped Ratatui `Line`s with hanging bullet indents, fenced code rails, and `#tag` badges. |
| `src/theme.rs` | Semantic Dark and Light color palettes. |
| `src/ui.rs` | Centered max-96-column layout, auto-panning filter strip, row-accurate offscreen card scroller, toasts, and modals. |
| `src/clipboard.rs` | Native desktop clipboard copy (`arboard` + `pbcopy` fallback on macOS). |

#### iOS App (`ios/`)
| File | Responsibility |
| :--- | :--- |
| `scripts/build_xcframework.sh` | Cross-compiles `drift-core` for `aarch64-apple-ios` (iPhone 16) and `aarch64-apple-ios-sim` (Apple Silicon Simulator) and packages `ios/Frameworks/DriftCore.xcframework`. |
| `Drift/Bridge/DriftCoreBridge.swift` | Memory-safe Swift wrapper around `DriftCoreFFI` (automatically frees every C string via `defer { drift_string_free(ptr) }`). |
| `Drift/Services/NoteStore.swift` | `@MainActor @Observable` store coordinating `notes.json` reads/writes via `NSFileCoordinator` and observing live remote iCloud updates via `NSMetadataQuery`, with automatic local fallback. |
| `Drift/Theme/DriftTheme.swift` | Slate + Indigo Dark/Light SwiftUI palette matching the TUI. |
| `Drift/Views/ContentView.swift` | Main iPhone 16 interface: header + sync status, quick capture, live search, horizontal filter pills, swipe-to-pin/delete stream, pull-to-refresh, floating `+` compose button, and Undo toast. |
| `Drift/Views/CaptureSheet.swift` | Multi-line capture & edit sheet with live Rust-computed word/char metrics and `#tag` preview chips. |
| `Drift/Views/NoteCardView.swift` | Markdown card view with monospace fenced code blocks, bullet lists, tappable `#tag` pills, and context menu. |
| `Drift/Views/BackupSheet.swift` | iCloud sync status, manual Sync Now trigger, native `.fileExporter` for Markdown/JSON, and `.fileImporter` for JSON merge import. |

---

## Persistence & Sync Architecture

Both platforms read and write the exact same `notes.json` array schema:

```json
[
  {
    "id": "n_m9abc12_3k4p9",
    "content": "Example note #rust",
    "tags": ["#rust"],
    "pinned": true,
    "createdAt": "2026-12-24T07:15:00+00:00",
    "updatedAt": "2026-12-24T07:15:00+00:00"
  }
]
```

- **iPhone 16**: Resolves `FileManager.default.url(forUbiquityContainerIdentifier: "iCloud.com.drift.notes")`. When iCloud Drive is signed in, `notes.json` lives inside the ubiquitous `Documents/` directory and every read/write runs through `NSFileCoordinator` while `NSMetadataQuery` listens for remote changes. If iCloud is unavailable or offline, Drift seamlessly persists to `Documents/notes.json` (exposed in the iOS Files app via `UIFileSharingEnabled`) and migrates notes when iCloud becomes available.
- **Mac TUI**: Run `drift --icloud` to point at `~/Library/Mobile Documents/iCloud~com~drift~notes/Documents/notes.json`. The TUI writes atomically via temp file + rename and polls file `mtime` every 2 seconds to hot-reload edits synced from your iPhone.

---

## Keyboard Shortcuts (Desktop TUI)

| Mode | Key | Action |
| :--- | :--- | :--- |
| Global | `Ctrl+C` | Quit immediately |
| Normal | `n` / `i` | Focus Instant Capture box |
| Normal | `/` | Focus live Search bar |
| Normal | `j` / `k` or `↑` / `↓` | Select next / previous note |
| Normal | `g` / `G` or `Home` / `End` | Jump to top / bottom |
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
| Normal | `?` / `q` | Help modal / Quit |
| Capture / Edit | `Ctrl+S` or `Alt+Enter` / `Ctrl+Enter` | Save note or edit |
| Capture / Edit | `Enter` | Insert newline |
| Capture / Edit | `Esc` | Exit capture (preserves draft) / cancel edit |

---

## Development & Verification

```bash
# Run all Rust workspace tests (drift-core + FFI + TUI + Ratatui UI snapshots)
cargo test --workspace

# Lint Rust workspace with Clippy
cargo clippy --workspace --all-targets -- -D warnings

# Generate Rustdoc documentation
cargo doc --workspace --no-deps --document-private-items --open

# Rebuild iOS XCFramework (iPhone 16 + Apple Silicon Simulator)
./ios/scripts/build_xcframework.sh

# Build iOS app from CLI (unsigned check)
unset LIBRARY_PATH
DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer \
  xcodebuild -project ios/Drift.xcodeproj -scheme Drift \
  -configuration Release -sdk iphoneos -arch arm64 CODE_SIGNING_ALLOWED=NO build
```
