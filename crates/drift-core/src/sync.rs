//! Local-first per-note sync protocol and Last-Write-Wins (LWW) merge engine.
//!
//! # Protocol (`POST /sync`)
//! Drift uses a single stateless delta endpoint shared across the Rust TUI,
//! native macOS app, and future Android/iOS clients:
//!
//! 1. **Client -> Server ([`SyncRequest`])**:
//!    - `since`: optional RFC 3339 cursor from the previous successful sync.
//!    - `notes`: every local note (including soft-delete tombstones) whose
//!      `effective_timestamp_ms >= since` (or all notes on initial sync).
//! 2. **Server merge**:
//!    - Merges incoming notes into SQLite using [`should_replace`] (per-note
//!      LWW on `max(updatedAt, deletedAt)` with deterministic tie-breaking).
//!    - Queries all server notes updated since `since` (with a small skew
//!      cushion so concurrent clock drift never drops a note).
//! 3. **Server -> Client ([`SyncResponse`])**:
//!    - `serverTime`: server UTC timestamp to store as the next `since` cursor.
//!    - `notes`: remote delta notes to merge locally via [`merge_notes`].

use crate::model::{Note, extract_tags, parse_timestamp_ms};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Clock-skew safety window (5 seconds) subtracted from `since` when selecting
/// outgoing local changes so minor device clock skew never skips a note.
const SKEW_WINDOW_MS: i64 = 5_000;

/// Payload sent by any Drift client to `POST /sync`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SyncRequest {
    /// Cursor (`serverTime`) from the previous successful sync, or `None` for
    /// a full initial synchronization.
    #[serde(default)]
    pub since: Option<String>,
    /// Local notes (including soft-delete tombstones) modified at or after `since`.
    #[serde(default)]
    pub notes: Vec<Note>,
}

/// Payload returned by `POST /sync` from `drift-sync`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SyncResponse {
    /// Authoritative server UTC timestamp to store as the client's next `since` cursor.
    #[serde(rename = "serverTime")]
    pub server_time: String,
    /// Server-side notes changed since the client's `since` cursor (including tombstones).
    #[serde(default)]
    pub notes: Vec<Note>,
}

/// Result of merging remote notes into a local collection.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MergeOutcome {
    /// Merged canonical note list (containing both active notes and tombstones).
    pub notes: Vec<Note>,
    /// Number of notes newly inserted or updated from the remote batch.
    #[serde(rename = "appliedRemote")]
    pub applied_remote: usize,
    /// New cursor timestamp (`serverTime`) to persist after the sync.
    #[serde(rename = "serverTime")]
    pub server_time: String,
}

/// Decide deterministically whether `candidate` should overwrite `existing`
/// under per-note Last-Write-Wins semantics.
///
/// Order of precedence:
/// 1. Higher `effective_timestamp_ms()` (`max(updatedAt, deletedAt)`).
/// 2. On exact millisecond ties: tombstone wins over active (`deleted_at.is_some()`),
///    then `pinned`, then lexicographically greater `content`. This guarantees
///    strong eventual consistency (all peers converge to the identical record
///    regardless of sync arrival order).
pub fn should_replace(existing: &Note, candidate: &Note) -> bool {
    let e_ts = existing.effective_timestamp_ms();
    let c_ts = candidate.effective_timestamp_ms();
    if c_ts != e_ts {
        return c_ts > e_ts;
    }
    let e_key = (existing.is_deleted(), existing.pinned, &existing.content);
    let c_key = (candidate.is_deleted(), candidate.pinned, &candidate.content);
    c_key > e_key
}

/// Normalize a note received over the wire (ensuring `#tags` match `content`).
pub fn normalize_note(mut note: Note) -> Note {
    note.tags = extract_tags(&note.content);
    note
}

/// Build a [`SyncRequest`] containing all local notes modified at or after
/// `since` (minus a 5-second clock-skew cushion), or all local notes when
/// `since` is `None`.
pub fn build_sync_request(local_notes: &[Note], since: Option<&str>) -> SyncRequest {
    let cutoff_ms = since
        .filter(|s| !s.trim().is_empty())
        .map(|s| parse_timestamp_ms(s).saturating_sub(SKEW_WINDOW_MS));

    let notes = match cutoff_ms {
        None => local_notes.to_vec(),
        Some(cutoff) => local_notes
            .iter()
            .filter(|n| n.effective_timestamp_ms() >= cutoff)
            .cloned()
            .collect(),
    };

    SyncRequest {
        since: since.filter(|s| !s.trim().is_empty()).map(str::to_string),
        notes,
    }
}

/// Merge `remote_notes` into `local_notes` using deterministic per-note LWW.
///
/// Preserves existing relative ordering for local notes and prepends newly
/// discovered remote notes, returning `(merged_notes, applied_remote_count)`.
pub fn merge_notes(local_notes: &[Note], remote_notes: &[Note]) -> (Vec<Note>, usize) {
    let mut index_by_id: HashMap<String, usize> = HashMap::with_capacity(local_notes.len());
    let mut merged: Vec<Note> = Vec::with_capacity(local_notes.len() + remote_notes.len());

    for note in local_notes {
        index_by_id.insert(note.id.clone(), merged.len());
        merged.push(note.clone());
    }

    let mut applied_remote = 0usize;
    let mut newly_added = Vec::new();

    for remote in remote_notes {
        let normalized = normalize_note(remote.clone());
        if let Some(&idx) = index_by_id.get(&normalized.id) {
            if should_replace(&merged[idx], &normalized) {
                merged[idx] = normalized;
                applied_remote += 1;
            }
        } else {
            index_by_id.insert(normalized.id.clone(), usize::MAX);
            newly_added.push(normalized);
            applied_remote += 1;
        }
    }

    if !newly_added.is_empty() {
        newly_added.extend(merged);
        merged = newly_added;
    }

    (merged, applied_remote)
}

/// Apply a [`SyncResponse`] from `drift-sync` onto `local_notes`.
pub fn apply_sync_response(local_notes: &[Note], response: &SyncResponse) -> MergeOutcome {
    let (notes, applied_remote) = merge_notes(local_notes, &response.notes);
    MergeOutcome {
        notes,
        applied_remote,
        server_time: response.server_time.clone(),
    }
}

/// Execute a blocking `POST /sync` round-trip against a `drift-sync` server.
///
/// Enabled via the `http-sync` Cargo feature (used by the desktop TUI on a
/// background thread so UI rendering never stalls).
#[cfg(feature = "http-sync")]
pub fn sync_with_server(
    base_url: &str,
    bearer_token: Option<&str>,
    local_notes: &[Note],
    since: Option<&str>,
) -> Result<MergeOutcome, String> {
    use std::time::Duration;

    let endpoint = format!("{}/sync", base_url.trim_end_matches('/'));
    let request_body = build_sync_request(local_notes, since);

    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    let mut req = client.post(&endpoint).json(&request_body);
    if let Some(token) = bearer_token.filter(|t| !t.trim().is_empty()) {
        req = req.bearer_auth(token.trim());
    }

    let resp = req
        .send()
        .map_err(|e| format!("Sync request failed: {e}"))?;

    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().unwrap_or_default();
        return Err(format!(
            "Sync server returned {status}{}",
            if body.trim().is_empty() {
                String::new()
            } else {
                format!(": {}", body.trim())
            }
        ));
    }

    let sync_resp: SyncResponse = resp
        .json()
        .map_err(|e| format!("Invalid sync response JSON: {e}"))?;

    Ok(apply_sync_response(local_notes, &sync_resp))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, Utc};

    fn make_note(id: &str, content: &str, offset_secs: i64, deleted: bool) -> Note {
        let ts = (Utc::now() + Duration::seconds(offset_secs)).to_rfc3339();
        Note {
            id: id.to_string(),
            content: content.to_string(),
            tags: extract_tags(content),
            pinned: false,
            created_at: ts.clone(),
            updated_at: ts.clone(),
            deleted_at: if deleted { Some(ts) } else { None },
        }
    }

    #[test]
    fn lww_merge_handles_edits_new_notes_and_tombstones() {
        let local = vec![
            make_note("n1", "old local #a", -60, false),
            make_note("n2", "newer local #b", 10, false),
        ];
        let remote = vec![
            make_note("n1", "newer remote #a", 0, false),
            make_note("n2", "stale remote #b", -30, false),
            make_note("n3", "remote only #c", 5, false),
        ];

        let (merged, applied) = merge_notes(&local, &remote);
        assert_eq!(applied, 2); // n1 updated + n3 inserted
        assert_eq!(merged.len(), 3);
        assert_eq!(
            merged.iter().find(|n| n.id == "n1").unwrap().content,
            "newer remote #a"
        );
        assert_eq!(
            merged.iter().find(|n| n.id == "n2").unwrap().content,
            "newer local #b"
        );

        // Tombstone with newer timestamp deletes n2 cleanly
        let tombstone = vec![make_note("n2", "newer local #b", 30, true)];
        let (after_del, applied_del) = merge_notes(&merged, &tombstone);
        assert_eq!(applied_del, 1);
        assert!(after_del.iter().find(|n| n.id == "n2").unwrap().is_deleted());
    }
}
