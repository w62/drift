//! Shared Rust core library for Drift across desktop TUI, native macOS app,
//! sync server, and future mobile clients.
//!
//! `drift-core` encapsulates every platform-independent concern of Drift:
//! - [`model`]: [`model::Note`] schema with tombstone support (`deletedAt`),
//!   base-36 ID generation, code-aware `#tag` extraction, word/char counters,
//!   relative and local timestamp formatting, and first-run starter notes.
//! - [`query`]: [`query::Filter`], [`query::FilterPill`], tag frequency
//!   aggregation, and live search/filter/sort queries (excluding tombstones).
//! - [`storage`]: Crash-safe `notes.json` persistence, Markdown export, JSON
//!   backup export/import (merge), and sync-cursor sidecar persistence.
//! - [`sync`]: Local-first per-note Last-Write-Wins (LWW) tombstone merge
//!   engine, delta request/response types for `POST /sync`, and an optional
//!   blocking HTTP sync client (`http-sync` feature).
//! - [`ffi`]: Panic-safe `extern "C"` FFI boundary compiled into
//!   `DriftCore.xcframework` for native Apple/mobile frontends.

pub mod ffi;
pub mod model;
pub mod query;
pub mod storage;
pub mod sync;
