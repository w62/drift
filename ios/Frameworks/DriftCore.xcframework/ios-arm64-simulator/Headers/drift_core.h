#ifndef DRIFT_CORE_H
#define DRIFT_CORE_H

#include <stdbool.h>
#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

/**
 * Free a heap-allocated UTF-8 string returned by any `drift_*` function.
 * Passing NULL is a safe no-op.
 */
void drift_string_free(char *ptr);

/**
 * Parse raw `notes.json` text (or return starter notes if `raw_json` is NULL/empty
 * and `seed_if_empty` is true).
 */
char *drift_parse_or_seed_notes(const char *raw_json, bool seed_if_empty);

/**
 * Serialize a JSON array of notes into canonical pretty-printed `notes.json` text.
 */
char *drift_serialize_notes(const char *notes_json);

/**
 * Prepend a new note with extracted `#tags`, generated ID, and UTC timestamps.
 */
char *drift_add_note(const char *notes_json, const char *content);

/**
 * Update an existing note's content, re-extracting `#tags` and bumping `updatedAt`.
 */
char *drift_update_note(const char *notes_json, const char *id, const char *content);

/**
 * Toggle `pinned` on the note matching `id`.
 */
char *drift_toggle_pin(const char *notes_json, const char *id);

/**
 * Delete the note matching `id`, returning `{ notes, removed, index }` for Undo.
 */
char *drift_delete_note(const char *notes_json, const char *id);

/**
 * Restore a previously deleted note at `index`.
 */
char *drift_restore_note(const char *notes_json, const char *note_json, size_t index);

/**
 * Filter, sort, and summarize notes for a wire filter (`"all"`, `"pinned"`, or `"#tag"`)
 * and case-insensitive search query.
 */
char *drift_query_stream(const char *notes_json, const char *filter, const char *search_query);

/**
 * Extract unique lowercase `#tags` from `content`, ignoring code spans.
 */
char *drift_extract_tags(const char *content);

/**
 * Compute `{ words, chars }` for `content`.
 */
char *drift_word_char_counts(const char *content);

/**
 * Format an RFC 3339 UTC timestamp relative to the current clock.
 */
char *drift_format_relative_time(const char *iso);

/**
 * Format an RFC 3339 UTC timestamp in the device's local timezone.
 */
char *drift_format_exact_time(const char *iso);

/**
 * Format a JSON array of notes into a Markdown document string.
 */
char *drift_export_markdown(const char *notes_json);

/**
 * Format a JSON array of notes into `{ "exportedAt": "...", "notes": [...] }`.
 */
char *drift_export_json_backup(const char *notes_json);

/**
 * Merge an incoming JSON backup (bare array or `{ "notes": [...] }`) into `existing_notes_json`.
 */
char *drift_import_json_backup(const char *existing_notes_json, const char *incoming_json);

#ifdef __cplusplus
}
#endif

#endif /* DRIFT_CORE_H */
