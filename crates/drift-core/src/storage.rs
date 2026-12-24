//! Disk persistence, iCloud Drive path discovery, and Markdown/JSON backups.
//!
//! # Persistence & iCloud Drive Sync
//! Both the macOS TUI and the iOS app persist notes in the identical
//! pretty-printed JSON array schema (`notes.json`).
//!
//! - On macOS, [`icloud_notes_path`] resolves the ubiquity container directory
//!   matching the iOS app's `iCloud.com.drift.notes` entitlement:
//!   `~/Library/Mobile Documents/iCloud~com~drift~notes/Documents/notes.json`.
//! - On iOS, Swift coordinates reads/writes with `NSFileCoordinator` and
//!   delegates parsing, serialization, and merge logic to [`parse_notes_json`],
//!   [`serialize_notes_json`], [`format_markdown_export`],
//!   [`format_json_backup`], and [`merge_json_backup`].

use crate::model::{Note, extract_tags, format_exact_time, generate_id, seed_notes};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// iCloud ubiquity container identifier shared between the iOS app entitlements
/// and the macOS TUI (`--icloud`).
pub const ICLOUD_CONTAINER_ID: &str = "iCloud.com.drift.notes";

/// Directory name inside `~/Library/Mobile Documents/` corresponding to
/// [`ICLOUD_CONTAINER_ID`] (Apple replaces `.` with `~`).
pub const ICLOUD_MOBILE_DOCS_DIR: &str = "iCloud~com~drift~notes";

/// Resolve the macOS iCloud Drive `notes.json` path shared with Drift for iOS.
///
/// Returns `None` if `HOME` is unset in the environment.
pub fn icloud_notes_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(
        PathBuf::from(home)
            .join("Library")
            .join("Mobile Documents")
            .join(ICLOUD_MOBILE_DOCS_DIR)
            .join("Documents")
            .join("notes.json"),
    )
}

/// Parse a raw JSON string into [`Note`]s, backfilling missing `#tags`.
///
/// Returns an empty `Vec` if `raw` is whitespace-only or malformed.
pub fn parse_notes_json(raw: &str) -> Vec<Note> {
    if raw.trim().is_empty() {
        return Vec::new();
    }
    let mut notes: Vec<Note> = serde_json::from_str(raw).unwrap_or_default();
    for note in &mut notes {
        if note.tags.is_empty() {
            note.tags = extract_tags(&note.content);
        }
    }
    notes
}

/// Serialize `notes` into pretty-printed JSON matching `notes.json`.
pub fn serialize_notes_json(notes: &[Note]) -> Result<String, String> {
    serde_json::to_string_pretty(notes).map_err(|e| format!("Failed to serialize notes: {e}"))
}

/// Load notes from `path`, seeding and saving starter notes if `path` does not
/// yet exist. Creates missing parent directories automatically (useful when
/// initializing an iCloud Drive `Documents/` folder for the first time).
pub fn load_notes(path: &Path) -> io::Result<Vec<Note>> {
    if !path.exists() {
        let seeded = seed_notes();
        let _ = save_notes(path, &seeded);
        return Ok(seeded);
    }

    let raw = fs::read_to_string(path)?;
    Ok(parse_notes_json(&raw))
}

/// Persist `notes` to `path` as pretty-printed JSON.
///
/// Creates missing parent directories and writes via a sibling temporary file
/// (`<path>.json.tmp` -> `<path>`) for crash safety, falling back to a direct
/// write if atomic rename fails.
pub fn save_notes(path: &Path, notes: &[Note]) -> io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    let pretty = serde_json::to_string_pretty(notes)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

    let tmp_path = path.with_extension("json.tmp");
    if fs::write(&tmp_path, &pretty).is_ok() && fs::rename(&tmp_path, path).is_ok() {
        return Ok(());
    }
    fs::write(path, pretty)
}

/// Format `notes` as a standalone Markdown document suitable for saving to disk
/// or sharing via the iOS Share Sheet.
pub fn format_markdown_export(notes: &[Note]) -> Result<String, String> {
    if notes.is_empty() {
        return Err("No notes to export.".to_string());
    }
    let body = notes
        .iter()
        .map(|n| {
            let star = if n.pinned { " ★" } else { "" };
            format!(
                "### {}{}\n\n{}",
                format_exact_time(&n.created_at),
                star,
                n.content
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n---\n\n");
    Ok(format!("{body}\n"))
}

/// Export `notes` to `drift-notes-{suffix}-{YYYY-MM-DD}.md` inside `dir`.
pub fn export_markdown(notes: &[Note], suffix: &str, dir: &Path) -> Result<PathBuf, String> {
    let body = format_markdown_export(notes)?;
    let date_str = Utc::now().format("%Y-%m-%d").to_string();
    let filename = format!("drift-notes-{suffix}-{date_str}.md");
    let out_path = dir.join(filename);

    fs::write(&out_path, body).map_err(|e| format!("Failed to write Markdown export: {e}"))?;
    Ok(out_path)
}

/// Envelope schema written by [`format_json_backup`] and [`export_json`].
#[derive(Serialize)]
struct JsonBackupOut<'a> {
    #[serde(rename = "exportedAt")]
    exported_at: String,
    notes: &'a [Note],
}

/// Format all `notes` into a pretty-printed `{ "exportedAt": ..., "notes": [...] }`
/// JSON backup string.
pub fn format_json_backup(notes: &[Note]) -> Result<String, String> {
    let payload = JsonBackupOut {
        exported_at: Utc::now().to_rfc3339(),
        notes,
    };
    serde_json::to_string_pretty(&payload)
        .map_err(|e| format!("Failed to serialize JSON backup: {e}"))
}

/// Export all `notes` to `drift-backup-{YYYY-MM-DD}.json` inside `dir`.
pub fn export_json(notes: &[Note], dir: &Path) -> Result<PathBuf, String> {
    let date_str = Utc::now().format("%Y-%m-%d").to_string();
    let filename = format!("drift-backup-{date_str}.json");
    let out_path = dir.join(filename);
    let pretty = format_json_backup(notes)?;
    fs::write(&out_path, pretty).map_err(|e| format!("Failed to write JSON backup: {e}"))?;
    Ok(out_path)
}

/// Permissive deserialization shape for imported notes.
#[derive(Deserialize)]
struct IncomingNote {
    id: Option<String>,
    content: Option<String>,
    pinned: Option<bool>,
    #[serde(rename = "createdAt")]
    created_at: Option<String>,
    #[serde(rename = "updatedAt")]
    updated_at: Option<String>,
}

/// Supports both bare note arrays (`[...]`) and wrapped backups
/// (`{ "exportedAt": "...", "notes": [...] }`).
#[derive(Deserialize)]
#[serde(untagged)]
enum IncomingBackup {
    Array(Vec<IncomingNote>),
    Wrapped { notes: Vec<IncomingNote> },
}

/// Parse a raw JSON backup string (`[...]` or `{ "notes": [...] }`) and merge
/// valid notes into `existing`, returning the number of added notes.
pub fn merge_json_backup(raw: &str, existing: &mut Vec<Note>) -> Result<usize, String> {
    let parsed: IncomingBackup =
        serde_json::from_str(raw).map_err(|_| "Invalid JSON backup file.".to_string())?;
    let incoming = match parsed {
        IncomingBackup::Array(v) => v,
        IncomingBackup::Wrapped { notes } => notes,
    };

    let mut existing_ids: HashSet<String> = existing.iter().map(|n| n.id.clone()).collect();
    let mut added = 0usize;

    for item in incoming {
        let Some(raw_content) = item.content else {
            continue;
        };
        let trimmed = raw_content.trim();
        if trimmed.is_empty() {
            continue;
        }

        let id = match item.id {
            Some(candidate) if !candidate.is_empty() && !existing_ids.contains(&candidate) => {
                candidate
            }
            _ => generate_id(),
        };
        existing_ids.insert(id.clone());

        let now = Utc::now().to_rfc3339();
        let created_at = item.created_at.unwrap_or_else(|| now.clone());
        let updated_at = item.updated_at.unwrap_or_else(|| created_at.clone());
        let tags = extract_tags(trimmed);

        existing.push(Note {
            id,
            content: trimmed.to_string(),
            tags,
            pinned: item.pinned.unwrap_or(false),
            created_at,
            updated_at,
        });
        added += 1;
    }

    Ok(added)
}

/// Read a JSON backup from `path` and merge valid notes into `existing`.
pub fn import_json(path: &Path, existing: &mut Vec<Note>) -> Result<usize, String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("Could not read file: {e}"))?;
    merge_json_backup(&raw, existing)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("drift_core_test_{label}_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn roundtrip_save_load_export_import() {
        let dir = temp_dir("roundtrip");
        let db = dir.join("notes.json");

        let seeded = load_notes(&db).unwrap();
        assert_eq!(seeded.len(), 3);
        assert!(db.exists());

        let md_path = export_markdown(&seeded, "all", &dir).unwrap();
        let md_text = fs::read_to_string(&md_path).unwrap();
        assert!(md_text.contains("★"));
        assert!(md_text.contains("---"));

        let json_path = export_json(&seeded, &dir).unwrap();
        let mut target = vec![seeded[0].clone()];
        let imported = import_json(&json_path, &mut target).unwrap();
        assert_eq!(imported, 3);
        assert_eq!(target.len(), 4);
        let ids: HashSet<_> = target.iter().map(|n| n.id.as_str()).collect();
        assert_eq!(ids.len(), 4);

        let _ = fs::remove_dir_all(&dir);
    }
}
