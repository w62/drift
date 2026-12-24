//! Shared Rust core library for Drift across desktop TUI and iOS.
//!
//! `drift-core` encapsulates every platform-independent concern of Drift:
//! - [`model`]: [`model::Note`] schema, collision-resistant base-36 ID
//!   generation, code-aware `#tag` extraction, word/char counters, relative and
//!   local timestamp formatting, and first-run starter notes.
//! - [`query`]: [`query::Filter`], [`query::FilterPill`], tag frequency
//!   aggregation, and live search/filter/sort queries.
//! - [`storage`]: Crash-safe `notes.json` persistence, Markdown export, JSON
//!   backup export/import (merge), and macOS iCloud Drive container path
//!   resolution.
//! - [`ffi`]: Panic-safe `extern "C"` FFI boundary compiled into
//!   `DriftCore.xcframework` for the SwiftUI iOS application.

pub mod ffi;
pub mod model;
pub mod query;
pub mod storage;
