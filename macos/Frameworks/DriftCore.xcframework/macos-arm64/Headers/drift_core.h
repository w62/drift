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
 * Toggle `pinned` on the note matching `id` and bump `updatedAt`.
 */
char *drift_toggle_pin(const char *notes_json, const char *id);

/**
 * Soft-delete the note matching `id` (stamping `deletedAt` tombstone for sync).
 */
char *drift_delete_note(const char *notes_json, const char *id);

/**
 * Restore a soft-deleted note matching `id` (clearing `deletedAt` and bumping `updatedAt`).
 */
char *drift_restore_note(const char *notes_json, const char *id);

/**
 * Filter, sort, and summarize active notes for a wire filter (`"all"`, `"pinned"`, or `"#tag"`)
 * and case-insensitive search query.
 */
char *drift_query_stream(const char *notes_json, const char *filter, const char *search_query);

/**
 * Build a `POST /sync` JSON request payload containing notes modified since `since`
 * (pass NULL or empty string for an initial full sync).
 */
char *drift_build_sync_request(const char *notes_json, const char *since);

/**
 * Apply a `POST /sync` JSON response onto `notes_json` using per-note LWW merge.
 */
char *drift_apply_sync_response(const char *notes_json, const char *response_json);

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
 * Format active notes from `notes_json` into a Markdown document string.
 */
char *drift_export_markdown(const char *notes_json);

/**
 * Format active notes from `notes_json` into `{ "exportedAt": "...", "notes": [...] }`.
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
