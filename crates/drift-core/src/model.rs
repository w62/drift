//! Core domain model and pure note-processing utilities.
//!
//! This module defines the [`Note`] record persisted to `notes.json` and synced
//! across devices, along with stateless helpers for:
//! - Collision-resistant base-36 ID generation ([`generate_id`])
//! - Code-aware `#tag` extraction ([`extract_tags`])
//! - Word and character counting ([`word_count`], [`char_count`])
//! - Human-friendly relative and local-timezone timestamps
//!   ([`format_relative_time`], [`format_exact_time`])
//! - First-run starter notes ([`seed_notes`])
//!
//! # Sync Tombstones
//! Deletions are represented as soft-delete tombstones (`deletedAt: Some(...)`)
//! rather than immediate hard removals so multi-device sync can propagate
//! deletions deterministically without resurrecting deleted notes.

use chrono::{DateTime, Datelike, Duration, Local, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};

/// Process-local monotonic sequence counter mixed into [`generate_id`] so
/// rapid back-to-back note creations within the same millisecond never collide.
static ID_COUNTER: AtomicU64 = AtomicU64::new(1);

/// A single note entry in the Drift stream.
///
/// Timestamps are stored as RFC 3339 UTC strings (`createdAt`, `updatedAt`,
/// `deletedAt`) so notes remain timezone-independent across synced devices and
/// are converted to the local timezone at render or export time.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Note {
    /// Stable unique identifier in the form `n_<base36_ms>_<base36_suffix>`.
    pub id: String,
    /// Raw Markdown source text of the note (trimmed on save).
    pub content: String,
    /// Deduplicated, lowercase `#tags` extracted from [`Note::content`].
    #[serde(default)]
    pub tags: Vec<String>,
    /// Whether this note is pinned to the top of the stream.
    #[serde(default)]
    pub pinned: bool,
    /// Creation timestamp formatted as RFC 3339 UTC.
    #[serde(rename = "createdAt")]
    pub created_at: String,
    /// Last modification timestamp formatted as RFC 3339 UTC.
    #[serde(rename = "updatedAt")]
    pub updated_at: String,
    /// Soft-delete tombstone timestamp (RFC 3339 UTC) when deleted, or `None`
    /// when active. Omitted from JSON when `None` for clean backward compatibility.
    #[serde(rename = "deletedAt", default, skip_serializing_if = "Option::is_none")]
    pub deleted_at: Option<String>,
}

impl Note {
    /// Construct a new unpinned active note from raw user input.
    ///
    /// Leading and trailing whitespace is trimmed, `#tags` are extracted
    /// automatically via [`extract_tags`], and both `created_at` and
    /// `updated_at` are initialized to the same UTC instant.
    pub fn new(content: String) -> Self {
        let now = Utc::now().to_rfc3339();
        let trimmed = content.trim().to_string();
        let tags = extract_tags(&trimmed);
        Self {
            id: generate_id(),
            content: trimmed,
            tags,
            pinned: false,
            created_at: now.clone(),
            updated_at: now,
            deleted_at: None,
        }
    }

    /// Return `true` if this note is a soft-deleted sync tombstone.
    pub fn is_deleted(&self) -> bool {
        self.deleted_at.is_some()
    }

    /// Return `true` if the note has been modified since its initial creation.
    pub fn is_edited(&self) -> bool {
        !self.updated_at.is_empty() && self.updated_at != self.created_at
    }

    /// Mark this note as soft-deleted at the current UTC instant, bumping
    /// `updated_at` so sync propagates the tombstone to other devices.
    pub fn mark_deleted(&mut self) {
        let now = Utc::now().to_rfc3339();
        self.deleted_at = Some(now.clone());
        self.updated_at = now;
    }

    /// Clear a soft-delete tombstone and bump `updated_at` so an undo
    /// propagates cleanly across synced devices.
    pub fn restore(&mut self) {
        self.deleted_at = None;
        self.updated_at = Utc::now().to_rfc3339();
    }

    /// Parse [`Note::created_at`] into Unix epoch milliseconds for stream sorting.
    pub fn created_timestamp_ms(&self) -> i64 {
        parse_timestamp_ms(&self.created_at)
    }

    /// Return the latest mutation timestamp (`max(updatedAt, deletedAt)`) in
    /// Unix epoch milliseconds for Last-Write-Wins sync resolution.
    pub fn effective_timestamp_ms(&self) -> i64 {
        let updated = parse_timestamp_ms(&self.updated_at);
        let deleted = self
            .deleted_at
            .as_deref()
            .map(parse_timestamp_ms)
            .unwrap_or(i64::MIN);
        updated.max(deleted)
    }
}

/// Parse an RFC 3339 timestamp into Unix epoch milliseconds, returning `0` on error.
pub fn parse_timestamp_ms(iso: &str) -> i64 {
    DateTime::parse_from_rfc3339(iso)
        .map(|dt| dt.timestamp_millis())
        .unwrap_or(0)
}

/// Generate a unique note ID formatted as `n_<base36_ms>_<base36_suffix>`.
pub fn generate_id() -> String {
    let millis = Utc::now().timestamp_millis().max(0) as u64;
    let seq = ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id() as u64;
    let nanos = Utc::now().timestamp_subsec_nanos() as u64;
    let mix = seq
        .wrapping_mul(6364136223846793005)
        .wrapping_add(nanos ^ (pid << 17));
    format!("n_{}_{}", to_base36(millis), to_base36(mix % 60_466_176))
}

/// Encode an unsigned 64-bit integer as lowercase base-36 (`0-9a-z`).
fn to_base36(mut n: u64) -> String {
    const CHARS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    if n == 0 {
        return "0".to_string();
    }
    let mut out = Vec::new();
    while n > 0 {
        out.push(CHARS[(n % 36) as usize] as char);
        n /= 36;
    }
    out.into_iter().rev().collect()
}

/// Replace fenced code blocks (`` ```...``` ``) and inline code spans
/// (`` `...` ``) with single spaces before tag scanning.
fn strip_code_spans(text: &str) -> String {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0;

    while i < len {
        if i + 3 <= len && &bytes[i..i + 3] == b"```" {
            i += 3;
            while i < len {
                if i + 3 <= len && &bytes[i..i + 3] == b"```" {
                    i += 3;
                    break;
                }
                i += 1;
            }
            out.push(' ');
            continue;
        }

        if bytes[i] == b'`' {
            i += 1;
            while i < len && bytes[i] != b'`' {
                i += 1;
            }
            if i < len {
                i += 1;
            }
            out.push(' ');
            continue;
        }

        let ch = text[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

/// Extract unique lowercase `#tags` from `text`, preserving first-seen order.
pub fn extract_tags(text: &str) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let cleaned = strip_code_spans(text);
    let chars: Vec<char> = cleaned.chars().collect();
    let mut seen = HashSet::new();
    let mut result = Vec::new();

    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '#' {
            let valid_prefix = i == 0 || chars[i - 1].is_whitespace() || chars[i - 1] == '(';
            if valid_prefix && i + 1 < chars.len() && chars[i + 1].is_ascii_alphanumeric() {
                let start = i;
                let mut end = i + 2;
                while end < chars.len()
                    && (chars[end].is_ascii_alphanumeric()
                        || chars[end] == '_'
                        || chars[end] == '-')
                {
                    end += 1;
                }
                let tag: String = chars[start..end].iter().collect::<String>().to_lowercase();
                if seen.insert(tag.clone()) {
                    result.push(tag);
                }
                i = end;
                continue;
            }
        }
        i += 1;
    }

    result
}

/// Count whitespace-delimited words in `text`.
pub fn word_count(text: &str) -> usize {
    text.split_whitespace().count()
}

/// Count Unicode scalar values (`char`s) in `text`.
pub fn char_count(text: &str) -> usize {
    text.chars().count()
}

/// Format an RFC 3339 timestamp relative to `now`.
pub fn format_relative_time(iso: &str, now: DateTime<Utc>) -> String {
    let Ok(parsed) = DateTime::parse_from_rfc3339(iso) else {
        return iso.to_string();
    };
    let then_utc = parsed.with_timezone(&Utc);
    let diff_sec = (now - then_utc).num_seconds().max(0);

    if diff_sec < 45 {
        return "Just now".to_string();
    }
    let diff_min = diff_sec / 60;
    if diff_min < 60 {
        return format!("{diff_min}m ago");
    }
    let diff_hr = diff_min / 60;
    if diff_hr < 24 {
        return format!("{diff_hr}h ago");
    }
    let diff_day = diff_hr / 24;
    if diff_day == 1 {
        return "Yesterday".to_string();
    }
    if diff_day < 7 {
        return format!("{diff_day}d ago");
    }

    let local_then = then_utc.with_timezone(&Local);
    let local_now = now.with_timezone(&Local);
    if local_then.year() != local_now.year() {
        local_then.format("%b %-d, %Y").to_string()
    } else {
        local_then.format("%b %-d").to_string()
    }
}

/// Format an RFC 3339 timestamp as a human-readable local date and time.
pub fn format_exact_time(iso: &str) -> String {
    let Ok(parsed) = DateTime::parse_from_rfc3339(iso) else {
        return iso.to_string();
    };
    parsed
        .with_timezone(&Local)
        .format("%b %-d, %Y, %H:%M")
        .to_string()
}

/// Build the initial starter notes created when Drift launches without an
/// existing `notes.json` file.
pub fn seed_notes() -> Vec<Note> {
    let now = Utc::now();
    let t1 = (now - Duration::minutes(4)).to_rfc3339();
    let t2 = (now - Duration::minutes(42)).to_rfc3339();
    let t3 = (now - Duration::hours(3)).to_rfc3339();

    let c1 = "Welcome to **Drift** — a fast, local-first stream for fragmented thoughts.\n\
        - Capture notes instantly in the terminal TUI (`n`) or native macOS app (`Cmd+N`)\n\
        - Type any #tag to auto-categorize and filter your stream\n\
        - Sync across desktop, macOS, and future mobile apps via `drift-sync`\n\
        #welcome #tips"
        .to_string();

    let c2 = "Quick Rust snippet for debouncing or batching events:\n\
        ```rust\n\
        use std::time::{Duration, Instant};\n\
        let deadline = Instant::now() + Duration::from_millis(200);\n\
        while Instant::now() < deadline { /* collect batch */ }\n\
        ```\n\
        #dev #snippets"
        .to_string();

    let c3 = "Book recommendation from coffee chat: *The Art of Doing Science and Engineering* \
        by Richard Hamming. Check out notes on style and taste in research. #reading #ideas"
        .to_string();

    vec![
        Note {
            id: generate_id(),
            tags: extract_tags(&c1),
            content: c1,
            pinned: true,
            created_at: t1.clone(),
            updated_at: t1,
            deleted_at: None,
        },
        Note {
            id: generate_id(),
            tags: extract_tags(&c2),
            content: c2,
            pinned: false,
            created_at: t2.clone(),
            updated_at: t2,
            deleted_at: None,
        },
        Note {
            id: generate_id(),
            tags: extract_tags(&c3),
            content: c3,
            pinned: false,
            created_at: t3.clone(),
            updated_at: t3,
            deleted_at: None,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_tags_ignoring_code_and_deduplicating() {
        let text = "Check #Rust and (#Dev-Ops) plus #rust!\n\
            Inline `#notatag` and color `#0f1115`.\n\
            ```css\n\
            body { color: #ffffff; /* #ignored */ }\n\
            ```\n\
            Trailing #tag_2 and url https://example.com#anchor";
        let tags = extract_tags(text);
        assert_eq!(tags, vec!["#rust", "#dev-ops", "#tag_2"]);
    }

    #[test]
    fn formats_relative_times() {
        let now = Utc::now();
        assert_eq!(
            format_relative_time(&(now - Duration::seconds(10)).to_rfc3339(), now),
            "Just now"
        );
        assert_eq!(
            format_relative_time(&(now - Duration::minutes(5)).to_rfc3339(), now),
            "5m ago"
        );
        assert_eq!(
            format_relative_time(&(now - Duration::hours(3)).to_rfc3339(), now),
            "3h ago"
        );
        assert_eq!(
            format_relative_time(&(now - Duration::hours(25)).to_rfc3339(), now),
            "Yesterday"
        );
        assert_eq!(
            format_relative_time(&(now - Duration::days(4)).to_rfc3339(), now),
            "4d ago"
        );
    }

    #[test]
    fn generates_unique_ids() {
        let ids: HashSet<String> = (0..100).map(|_| generate_id()).collect();
        assert_eq!(ids.len(), 100);
    }
}
