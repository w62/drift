//! Disk persistence, backup export/import, and system clipboard integration.
//!
//! All filesystem and OS-level side effects are isolated in this module so the
//! rest of the application ([`crate::app::App`], [`crate::ui`]) remains easy to
//! reason about and test.
//!
//! # Persistence format
//! Notes are stored as a pretty-printed JSON array (`notes.json` by default).
//! Writes go through a sibling temporary file (`*.json.tmp`) followed by
//! [`std::fs::rename`] to avoid truncating user data on unexpected crashes.
//!
//! # Backup compatibility
//! - [`export_json`] emits `{ "exportedAt": "...", "notes": [...] }`.
//! - [`import_json`] accepts both wrapped backups and bare JSON note arrays,
//!   merging non-empty entries and regenerating colliding IDs.
//! - [`export_markdown`] formats notes separated by horizontal rules (`---`)
//!   with local timestamps and a `★` indicator for pinned items.

use crate::model::{Note, extract_tags, format_exact_time, generate_id, seed_notes};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Load notes from `path`, seeding and saving starter notes if `path` does not
/// yet exist.
///
/// For existing files:
/// - Empty or whitespace-only files load as an empty `Vec`.
/// - Any note with an empty `tags` array has its tags backfilled from
///   `content` via [`extract_tags`].
pub fn load_notes(path: &Path) -> io::Result<Vec<Note>> {
    if !path.exists() {
        let seeded = seed_notes();
        let _ = save_notes(path, &seeded);
        return Ok(seeded);
    }

    let raw = fs::read_to_string(path)?;
    if raw.trim().is_empty() {
        return Ok(Vec::new());
    }

    let mut notes: Vec<Note> = serde_json::from_str(&raw).unwrap_or_default();
    for note in &mut notes {
        if note.tags.is_empty() {
            note.tags = extract_tags(&note.content);
        }
    }
    Ok(notes)
}

/// Persist `notes` to `path` as pretty-printed JSON.
///
/// Uses a write-to-temp-then-rename strategy (`<path>.json.tmp` -> `<path>`)
/// for crash safety, falling back to a direct write if atomic rename fails
/// (for instance across mount points or restricted permissions).
pub fn save_notes(path: &Path, notes: &[Note]) -> io::Result<()> {
    let pretty = serde_json::to_string_pretty(notes)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

    // Write via temp file in same directory for crash safety
    let tmp_path = path.with_extension("json.tmp");
    if fs::write(&tmp_path, &pretty).is_ok() && fs::rename(&tmp_path, path).is_ok() {
        return Ok(());
    }
    fs::write(path, pretty)
}

/// Export `notes` to `drift-notes-{suffix}-{YYYY-MM-DD}.md` inside `dir`.
///
/// Each note is headed with `### <exact_local_time>` (plus ` ★` when pinned)
/// and separated from adjacent notes by `\n\n---\n\n`. Returns the written
/// file path on success, or a user-facing error message if `notes` is empty or
/// writing fails.
pub fn export_markdown(notes: &[Note], suffix: &str, dir: &Path) -> Result<PathBuf, String> {
    if notes.is_empty() {
        return Err("No notes to export.".to_string());
    }
    let date_str = Utc::now().format("%Y-%m-%d").to_string();
    let filename = format!("drift-notes-{suffix}-{date_str}.md");
    let out_path = dir.join(filename);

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

    fs::write(&out_path, format!("{body}\n"))
        .map_err(|e| format!("Failed to write Markdown export: {e}"))?;
    Ok(out_path)
}

/// Envelope schema written by [`export_json`].
#[derive(Serialize)]
struct JsonBackupOut<'a> {
    #[serde(rename = "exportedAt")]
    exported_at: String,
    notes: &'a [Note],
}

/// Export all `notes` to `drift-backup-{YYYY-MM-DD}.json` inside `dir`.
pub fn export_json(notes: &[Note], dir: &Path) -> Result<PathBuf, String> {
    let date_str = Utc::now().format("%Y-%m-%d").to_string();
    let filename = format!("drift-backup-{date_str}.json");
    let out_path = dir.join(filename);

    let payload = JsonBackupOut {
        exported_at: Utc::now().to_rfc3339(),
        notes,
    };
    let pretty = serde_json::to_string_pretty(&payload)
        .map_err(|e| format!("Failed to serialize JSON backup: {e}"))?;
    fs::write(&out_path, pretty).map_err(|e| format!("Failed to write JSON backup: {e}"))?;
    Ok(out_path)
}

/// Permissive deserialization shape for imported notes so partial or
/// hand-authored JSON backups can be merged cleanly.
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

/// Read a JSON backup from `path` and merge valid notes into `existing`.
///
/// Merge rules:
/// - Entries with missing or blank `content` are skipped.
/// - Existing IDs are preserved only when non-empty and not already present in
///   `existing`; otherwise a fresh ID is allocated via [`generate_id`].
/// - `#tags` are always re-extracted from the trimmed content.
/// - Missing `createdAt`/`updatedAt` fields default to the current UTC instant.
///
/// Returns the number of notes added.
pub fn import_json(path: &Path, existing: &mut Vec<Note>) -> Result<usize, String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("Could not read file: {e}"))?;
    let parsed: IncomingBackup =
        serde_json::from_str(&raw).map_err(|_| "Invalid JSON backup file.".to_string())?;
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

/// Copy `text` to the OS clipboard.
///
/// Attempts native cross-platform access via [`arboard::Clipboard`] first. On
/// macOS, falls back to piping `text` into `pbcopy` if `arboard` cannot attach
/// to the pasteboard session.
pub fn copy_to_clipboard(text: &str) -> Result<(), String> {
    if let Ok(mut cb) = arboard::Clipboard::new()
        && cb.set_text(text.to_string()).is_ok()
    {
        return Ok(());
    }

    #[cfg(target_os = "macos")]
    {
        use std::io::Write;
        use std::process::{Command, Stdio};
        let mut child = Command::new("pbcopy")
            .stdin(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Clipboard unavailable: {e}"))?;
        if let Some(stdin) = child.stdin.as_mut() {
            stdin
                .write_all(text.as_bytes())
                .map_err(|e| format!("Clipboard write failed: {e}"))?;
        }
        let status = child
            .wait()
            .map_err(|e| format!("Clipboard wait failed: {e}"))?;
        if status.success() {
            return Ok(());
        }
    }

    Err("Clipboard unavailable".to_string())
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
        let dir = std::env::temp_dir().join(format!("drift_test_{label}_{nanos}"));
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
        // Existing ID was not duplicated
        let ids: HashSet<_> = target.iter().map(|n| n.id.as_str()).collect();
        assert_eq!(ids.len(), 4);

        let _ = fs::remove_dir_all(&dir);
    }
}
