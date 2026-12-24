//! Panic-safe C FFI layer exposing `drift-core` to Swift/iOS.
//!
//! # Calling Convention & Memory Ownership
//! - All input pointers are NUL-terminated UTF-8 C strings (`const char *`).
//! - Every FFI function returning `*mut c_char` transfers ownership of a
//!   heap-allocated NUL-terminated UTF-8 string to the caller.
//! - The caller **must** release every non-null returned pointer exactly once
//!   via [`drift_string_free`].
//! - Every entry point wraps execution in [`std::panic::catch_unwind`] so a
//!   Rust panic can never unwind across the `extern "C"` boundary.
//! - Structured responses use a uniform JSON envelope:
//!   - Success: `{ "ok": true, "data": <payload> }`
//!   - Error:   `{ "ok": false, "error": "<message>" }`

use crate::model::{
    Note, char_count, extract_tags, format_exact_time, format_relative_time, seed_notes, word_count,
};
use crate::query::{Filter, FilterPill, filter_pills, filtered_notes, total_words};
use crate::storage::{
    format_json_backup, format_markdown_export, merge_json_backup, parse_notes_json,
    serialize_notes_json,
};
use chrono::Utc;
use serde::Serialize;
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;

#[derive(Serialize)]
struct OkEnvelope<T: Serialize> {
    ok: bool,
    data: T,
}

#[derive(Serialize)]
struct ErrEnvelope {
    ok: bool,
    error: String,
}

/// Convert a nullable `const char *` into a borrowed Rust `&str`.
///
/// # Safety
/// `ptr` must either be null or point to a valid NUL-terminated C string that
/// remains immutable for the duration of the FFI call.
unsafe fn cstr_to_str<'a>(ptr: *const c_char) -> Result<&'a str, String> {
    if ptr.is_null() {
        return Err("Null pointer passed to drift-core FFI".to_string());
    }
    unsafe { CStr::from_ptr(ptr) }
        .to_str()
        .map_err(|_| "Invalid UTF-8 string passed to drift-core FFI".to_string())
}

/// Allocate a NUL-terminated C string from `s`, sanitizing any interior NULs.
fn into_c_string(s: String) -> *mut c_char {
    let clean = if s.contains('\0') {
        s.replace('\0', "")
    } else {
        s
    };
    CString::new(clean)
        .unwrap_or_else(|_| CString::new("{}").expect("static string has no NUL"))
        .into_raw()
}

/// Serialize a `Result<T, String>` into `{ "ok": true, "data": ... }` or
/// `{ "ok": false, "error": "..." }` and return an owned C string.
fn json_result<T: Serialize>(res: Result<T, String>) -> *mut c_char {
    let payload = match res {
        Ok(data) => serde_json::to_string(&OkEnvelope { ok: true, data })
            .unwrap_or_else(|e| format!(r#"{{"ok":false,"error":"Serialization failed: {e}"}}"#)),
        Err(error) => serde_json::to_string(&ErrEnvelope { ok: false, error })
            .unwrap_or_else(|_| r#"{"ok":false,"error":"Unknown error"}"#.to_string()),
    };
    into_c_string(payload)
}

/// Execute `f` inside [`catch_unwind`] and encode its result as a JSON C string.
fn ffi_guard<T: Serialize, F: FnOnce() -> Result<T, String> + std::panic::UnwindSafe>(
    f: F,
) -> *mut c_char {
    match catch_unwind(f) {
        Ok(res) => json_result(res),
        Err(_) => json_result::<()>(Err("Internal Rust panic in drift-core".to_string())),
    }
}

/// Free a string previously returned by any `drift_*` FFI function.
///
/// Passing a null pointer is a safe no-op.
///
/// # Safety
/// `ptr` must either be null or a pointer returned by a `drift_*` FFI function
/// that has not yet been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn drift_string_free(ptr: *mut c_char) {
    if !ptr.is_null() {
        let _ = unsafe { CString::from_raw(ptr) };
    }
}

/// Parse raw `notes.json` text (or return first-run starter notes when `raw_json`
/// is null or empty if `seed_if_empty` is `true`), backfilling missing `#tags`.
///
/// # Safety
/// `raw_json` must be null or a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn drift_parse_or_seed_notes(
    raw_json: *const c_char,
    seed_if_empty: bool,
) -> *mut c_char {
    ffi_guard(|| {
        if raw_json.is_null() {
            return Ok(if seed_if_empty {
                seed_notes()
            } else {
                Vec::new()
            });
        }
        let raw = unsafe { cstr_to_str(raw_json)? };
        if raw.trim().is_empty() && seed_if_empty {
            return Ok(seed_notes());
        }
        Ok(parse_notes_json(raw))
    })
}

/// Pretty-print a JSON array of notes using the exact canonical `notes.json` format.
///
/// # Safety
/// `notes_json` must be a valid NUL-terminated UTF-8 JSON array of [`Note`]s.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn drift_serialize_notes(notes_json: *const c_char) -> *mut c_char {
    ffi_guard(|| {
        let raw = unsafe { cstr_to_str(notes_json)? };
        let notes: Vec<Note> =
            serde_json::from_str(raw).map_err(|e| format!("Invalid notes JSON: {e}"))?;
        serialize_notes_json(&notes)
    })
}

#[derive(Serialize)]
struct AddNoteOut {
    notes: Vec<Note>,
    note: Note,
}

/// Prepend a newly created note to `notes_json`, extracting `#tags` and
/// assigning a unique ID and UTC timestamps.
///
/// # Safety
/// `notes_json` and `content` must be valid NUL-terminated UTF-8 strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn drift_add_note(
    notes_json: *const c_char,
    content: *const c_char,
) -> *mut c_char {
    ffi_guard(|| {
        let raw_notes = unsafe { cstr_to_str(notes_json)? };
        let raw_content = unsafe { cstr_to_str(content)? };
        let trimmed = raw_content.trim();
        if trimmed.is_empty() {
            return Err("Note cannot be empty.".to_string());
        }
        let mut notes: Vec<Note> =
            serde_json::from_str(raw_notes).map_err(|e| format!("Invalid notes JSON: {e}"))?;
        let note = Note::new(trimmed.to_string());
        notes.insert(0, note.clone());
        Ok(AddNoteOut { notes, note })
    })
}

/// Update an existing note's content, re-extracting `#tags` and bumping `updatedAt`.
///
/// # Safety
/// All pointer arguments must be valid NUL-terminated UTF-8 strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn drift_update_note(
    notes_json: *const c_char,
    id: *const c_char,
    content: *const c_char,
) -> *mut c_char {
    ffi_guard(|| {
        let raw_notes = unsafe { cstr_to_str(notes_json)? };
        let id = unsafe { cstr_to_str(id)? };
        let raw_content = unsafe { cstr_to_str(content)? };
        let trimmed = raw_content.trim();
        if trimmed.is_empty() {
            return Err("Note cannot be empty.".to_string());
        }
        let mut notes: Vec<Note> =
            serde_json::from_str(raw_notes).map_err(|e| format!("Invalid notes JSON: {e}"))?;
        let target = notes
            .iter_mut()
            .find(|n| n.id == id)
            .ok_or_else(|| "Note not found.".to_string())?;
        target.content = trimmed.to_string();
        target.tags = extract_tags(trimmed);
        target.updated_at = Utc::now().to_rfc3339();
        Ok(notes)
    })
}

#[derive(Serialize)]
struct TogglePinOut {
    notes: Vec<Note>,
    pinned: bool,
}

/// Toggle `pinned` on the note matching `id`.
///
/// # Safety
/// `notes_json` and `id` must be valid NUL-terminated UTF-8 strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn drift_toggle_pin(
    notes_json: *const c_char,
    id: *const c_char,
) -> *mut c_char {
    ffi_guard(|| {
        let raw_notes = unsafe { cstr_to_str(notes_json)? };
        let id = unsafe { cstr_to_str(id)? };
        let mut notes: Vec<Note> =
            serde_json::from_str(raw_notes).map_err(|e| format!("Invalid notes JSON: {e}"))?;
        let target = notes
            .iter_mut()
            .find(|n| n.id == id)
            .ok_or_else(|| "Note not found.".to_string())?;
        target.pinned = !target.pinned;
        let pinned = target.pinned;
        Ok(TogglePinOut { notes, pinned })
    })
}

#[derive(Serialize)]
struct DeleteNoteOut {
    notes: Vec<Note>,
    removed: Note,
    index: usize,
}

/// Remove the note matching `id`, returning the updated list alongside the
/// removed note and its original index so callers can implement Undo.
///
/// # Safety
/// `notes_json` and `id` must be valid NUL-terminated UTF-8 strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn drift_delete_note(
    notes_json: *const c_char,
    id: *const c_char,
) -> *mut c_char {
    ffi_guard(|| {
        let raw_notes = unsafe { cstr_to_str(notes_json)? };
        let id = unsafe { cstr_to_str(id)? };
        let mut notes: Vec<Note> =
            serde_json::from_str(raw_notes).map_err(|e| format!("Invalid notes JSON: {e}"))?;
        let index = notes
            .iter()
            .position(|n| n.id == id)
            .ok_or_else(|| "Note not found.".to_string())?;
        let removed = notes.remove(index);
        Ok(DeleteNoteOut {
            notes,
            removed,
            index,
        })
    })
}

/// Re-insert a previously deleted note at `index` (clamped to the list length).
///
/// # Safety
/// `notes_json` and `note_json` must be valid NUL-terminated UTF-8 JSON strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn drift_restore_note(
    notes_json: *const c_char,
    note_json: *const c_char,
    index: usize,
) -> *mut c_char {
    ffi_guard(|| {
        let raw_notes = unsafe { cstr_to_str(notes_json)? };
        let raw_note = unsafe { cstr_to_str(note_json)? };
        let mut notes: Vec<Note> =
            serde_json::from_str(raw_notes).map_err(|e| format!("Invalid notes JSON: {e}"))?;
        let note: Note =
            serde_json::from_str(raw_note).map_err(|e| format!("Invalid note JSON: {e}"))?;
        let insert_at = index.min(notes.len());
        notes.insert(insert_at, note);
        Ok(notes)
    })
}

#[derive(Serialize)]
struct StreamQueryOut {
    filtered: Vec<Note>,
    pills: Vec<FilterPill>,
    #[serde(rename = "totalWords")]
    total_words: usize,
    #[serde(rename = "totalNotes")]
    total_notes: usize,
    #[serde(rename = "effectiveFilter")]
    effective_filter: String,
}

/// Filter, sort, and summarize `notes_json` for a given wire filter
/// (`"all"`, `"pinned"`, or `"#tag"`) and search query.
///
/// Automatically falls back to `"all"` if an active `#tag` no longer exists in
/// any note.
///
/// # Safety
/// All pointer arguments must be valid NUL-terminated UTF-8 strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn drift_query_stream(
    notes_json: *const c_char,
    filter: *const c_char,
    search_query: *const c_char,
) -> *mut c_char {
    ffi_guard(|| {
        let raw_notes = unsafe { cstr_to_str(notes_json)? };
        let raw_filter = unsafe { cstr_to_str(filter)? };
        let query = unsafe { cstr_to_str(search_query)? };
        let notes: Vec<Note> =
            serde_json::from_str(raw_notes).map_err(|e| format!("Invalid notes JSON: {e}"))?;

        let mut active = Filter::from_wire(raw_filter);
        if let Filter::Tag(ref tag) = active
            && !notes.iter().any(|n| n.tags.iter().any(|t| t == tag))
        {
            active = Filter::All;
        }

        let pills = filter_pills(&notes);
        let filtered = filtered_notes(&notes, &active, query);
        Ok(StreamQueryOut {
            filtered,
            pills,
            total_words: total_words(&notes),
            total_notes: notes.len(),
            effective_filter: active.to_wire(),
        })
    })
}

/// Extract unique lowercase `#tags` from `content`, ignoring code spans.
///
/// # Safety
/// `content` must be a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn drift_extract_tags(content: *const c_char) -> *mut c_char {
    ffi_guard(|| {
        let text = unsafe { cstr_to_str(content)? };
        Ok(extract_tags(text))
    })
}

#[derive(Serialize)]
struct TextMetricsOut {
    words: usize,
    chars: usize,
}

/// Compute whitespace-delimited word count and Unicode scalar character count.
///
/// # Safety
/// `content` must be a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn drift_word_char_counts(content: *const c_char) -> *mut c_char {
    ffi_guard(|| {
        let text = unsafe { cstr_to_str(content)? };
        Ok(TextMetricsOut {
            words: word_count(text),
            chars: char_count(text),
        })
    })
}

/// Format an RFC 3339 timestamp relative to the current UTC clock.
///
/// # Safety
/// `iso` must be a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn drift_format_relative_time(iso: *const c_char) -> *mut c_char {
    ffi_guard(|| {
        let s = unsafe { cstr_to_str(iso)? };
        Ok(format_relative_time(s, Utc::now()))
    })
}

/// Format an RFC 3339 timestamp in the device's local timezone.
///
/// # Safety
/// `iso` must be a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn drift_format_exact_time(iso: *const c_char) -> *mut c_char {
    ffi_guard(|| {
        let s = unsafe { cstr_to_str(iso)? };
        Ok(format_exact_time(s))
    })
}

/// Export `notes_json` as a Markdown document string.
///
/// # Safety
/// `notes_json` must be a valid NUL-terminated UTF-8 JSON array of [`Note`]s.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn drift_export_markdown(notes_json: *const c_char) -> *mut c_char {
    ffi_guard(|| {
        let raw = unsafe { cstr_to_str(notes_json)? };
        let notes: Vec<Note> =
            serde_json::from_str(raw).map_err(|e| format!("Invalid notes JSON: {e}"))?;
        format_markdown_export(&notes)
    })
}

/// Export `notes_json` as a `{ "exportedAt": "...", "notes": [...] }` backup string.
///
/// # Safety
/// `notes_json` must be a valid NUL-terminated UTF-8 JSON array of [`Note`]s.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn drift_export_json_backup(notes_json: *const c_char) -> *mut c_char {
    ffi_guard(|| {
        let raw = unsafe { cstr_to_str(notes_json)? };
        let notes: Vec<Note> =
            serde_json::from_str(raw).map_err(|e| format!("Invalid notes JSON: {e}"))?;
        format_json_backup(&notes)
    })
}

#[derive(Serialize)]
struct ImportBackupOut {
    notes: Vec<Note>,
    added: usize,
}

/// Merge an incoming JSON backup string into `existing_notes_json`.
///
/// # Safety
/// Both arguments must be valid NUL-terminated UTF-8 strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn drift_import_json_backup(
    existing_notes_json: *const c_char,
    incoming_json: *const c_char,
) -> *mut c_char {
    ffi_guard(|| {
        let raw_existing = unsafe { cstr_to_str(existing_notes_json)? };
        let raw_incoming = unsafe { cstr_to_str(incoming_json)? };
        let mut notes: Vec<Note> =
            serde_json::from_str(raw_existing).map_err(|e| format!("Invalid notes JSON: {e}"))?;
        let added = merge_json_backup(raw_incoming, &mut notes)?;
        Ok(ImportBackupOut { notes, added })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    unsafe fn take_json(ptr: *mut c_char) -> Value {
        assert!(!ptr.is_null());
        let s = unsafe { CStr::from_ptr(ptr) }.to_str().unwrap().to_string();
        unsafe { drift_string_free(ptr) };
        serde_json::from_str(&s).unwrap()
    }

    #[test]
    fn ffi_end_to_end_lifecycle() {
        unsafe {
            let seeded = take_json(drift_parse_or_seed_notes(std::ptr::null(), true));
            assert_eq!(seeded["ok"], true);
            let notes_str = serde_json::to_string(&seeded["data"]).unwrap();
            let c_notes = CString::new(notes_str).unwrap();

            let c_content = CString::new("Hello from #iphone16!").unwrap();
            let added = take_json(drift_add_note(c_notes.as_ptr(), c_content.as_ptr()));
            assert_eq!(added["ok"], true);
            let id = added["data"]["note"]["id"].as_str().unwrap().to_string();
            let updated_notes = serde_json::to_string(&added["data"]["notes"]).unwrap();

            let c_updated = CString::new(updated_notes).unwrap();
            let c_filter = CString::new("#iphone16").unwrap();
            let c_empty = CString::new("").unwrap();
            let queried = take_json(drift_query_stream(
                c_updated.as_ptr(),
                c_filter.as_ptr(),
                c_empty.as_ptr(),
            ));
            assert_eq!(queried["ok"], true);
            assert_eq!(queried["data"]["filtered"].as_array().unwrap().len(), 1);

            let c_id = CString::new(id).unwrap();
            let deleted = take_json(drift_delete_note(c_updated.as_ptr(), c_id.as_ptr()));
            assert_eq!(deleted["ok"], true);
            assert_eq!(deleted["data"]["notes"].as_array().unwrap().len(), 3);
        }
    }
}
