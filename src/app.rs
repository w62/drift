//! Application state machine, filtering/sorting queries, and keyboard dispatch.
//!
//! [`App`] owns the canonical in-memory note list alongside all transient UI
//! state (active [`AppMode`], [`Filter`], search query, selection/scroll
//! indices, undo buffer, theme mode, external-sync file mtime tracker, and
//! toast timer).
//!
//! Domain operations (note creation, tag extraction, filtering/sorting,
//! serialization, and backup export/import) are delegated directly to the
//! shared [`drift_core`] crate so behavior stays identical between the desktop
//! TUI and the iOS app.

use crate::clipboard;
use crate::editor::TextBuffer;
use crate::theme::ThemeMode;
use chrono::Utc;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use drift_core::model::{Note, extract_tags};
use drift_core::query::{self, Filter, FilterPill};
use drift_core::storage;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// Interactive input mode controlling key routing and focus rings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppMode {
    /// Stream browsing mode: single-key navigation and note actions.
    Normal,
    /// Multi-line typing inside the top Instant Capture box.
    Capture,
    /// Multi-line inline editing of the note identified by its [`Note::id`].
    Editing(String),
    /// Live incremental search in the search bar.
    Search,
    /// Modal menu for Markdown/JSON export and JSON backup import.
    BackupMenu {
        /// Highlighted menu index (`0..4`).
        selected: usize,
    },
    /// Modal text prompt asking for a JSON backup file path to import.
    ImportPrompt {
        /// User-typed filesystem path.
        input: String,
    },
    /// Modal list allowing direct selection of `All`, `Pinned`, or any `#tag`.
    TagPicker {
        /// Highlighted index in [`App::filter_pills`].
        selected: usize,
    },
    /// Full keyboard-shortcut reference overlay.
    Help,
}

/// Snapshot of the most recently deleted note for single-step undo (`u`).
#[derive(Debug, Clone)]
pub struct DeletedNote {
    /// Complete removed [`Note`] record.
    pub note: Note,
    /// Original index inside [`App::notes`] so undo restores its exact slot.
    pub index: usize,
}

/// Short-lived status banner displayed above the footer until `expires_at`.
#[derive(Debug, Clone)]
pub struct Toast {
    /// Human-readable status text.
    pub message: String,
    /// Monotonic deadline checked by [`App::tick`].
    pub expires_at: Instant,
}

/// Central application state container for the Drift TUI.
pub struct App {
    /// Canonical list of all notes persisted to [`App::file_path`].
    pub notes: Vec<Note>,
    /// Path to the active `notes.json` storage file.
    pub file_path: PathBuf,
    /// Directory where Markdown and JSON exports are written (parent of `file_path`).
    pub export_dir: PathBuf,
    /// Active case-insensitive search substring matched against content and tags.
    pub search_query: String,
    /// Active pill filter (`All`, `Pinned`, or a specific `#tag`).
    pub active_filter: Filter,
    /// Current modal/input state governing keyboard handling.
    pub mode: AppMode,
    /// Draft buffer for the top Instant Capture box (preserved when pressing `Esc`).
    pub capture_buf: TextBuffer,
    /// Active buffer when [`App::mode`] is [`AppMode::Editing`].
    pub edit_buf: TextBuffer,
    /// Selected index within the derived [`App::filtered_notes`] slice.
    pub selected_idx: usize,
    /// Vertical row scroll offset of the notes stream viewport (maintained by [`crate::ui`]).
    pub stream_scroll: usize,
    /// Active color palette (`Dark` or `Light`).
    pub theme_mode: ThemeMode,
    /// Most recently deleted note, restorable with `u`.
    pub last_deleted: Option<DeletedNote>,
    /// Currently visible floating toast notification, if any.
    pub toast: Option<Toast>,
    /// Set to `true` when the user requests exit (`q` or `Ctrl+C`).
    pub should_quit: bool,
    /// Last observed modification timestamp of `file_path` for iCloud / external sync reload.
    last_known_mtime: Option<SystemTime>,
    /// Next wall-clock instant to check `file_path` metadata for external updates.
    next_sync_check: Instant,
}

impl App {
    /// Load notes from `file_path` (seeding starter notes if absent) and
    /// initialize default UI state in Dark mode.
    pub fn load(file_path: PathBuf) -> Self {
        let export_dir = file_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));

        let notes = storage::load_notes(&file_path).unwrap_or_default();
        let last_known_mtime = file_mtime(&file_path);

        Self {
            notes,
            file_path,
            export_dir,
            search_query: String::new(),
            active_filter: Filter::All,
            mode: AppMode::Normal,
            capture_buf: TextBuffer::new(),
            edit_buf: TextBuffer::new(),
            selected_idx: 0,
            stream_scroll: 0,
            theme_mode: ThemeMode::Dark,
            last_deleted: None,
            toast: None,
            should_quit: false,
            last_known_mtime,
            next_sync_check: Instant::now() + Duration::from_secs(2),
        }
    }

    /// Display a floating toast banner for `duration_ms` milliseconds,
    /// replacing any previous toast immediately.
    pub fn show_toast(&mut self, msg: impl Into<String>, duration_ms: u64) {
        self.toast = Some(Toast {
            message: msg.into(),
            expires_at: Instant::now() + Duration::from_millis(duration_ms),
        });
    }

    /// Periodic maintenance hook called on each event-loop tick:
    /// 1. Expires transient toast banners.
    /// 2. Checks `file_path` every 2 seconds for external updates (such as
    ///    iCloud Drive sync from iPhone 16) and reloads automatically when idle.
    pub fn tick(&mut self) {
        let now = Instant::now();
        if let Some(ref toast) = self.toast
            && now >= toast.expires_at
        {
            self.toast = None;
        }

        if now >= self.next_sync_check {
            self.next_sync_check = now + Duration::from_secs(2);
            if !matches!(self.mode, AppMode::Editing(_)) {
                self.reload_if_changed_externally();
            }
        }
    }

    /// Reload `notes.json` if its filesystem `mtime` changed since our last read/write.
    fn reload_if_changed_externally(&mut self) {
        let current_mtime = file_mtime(&self.file_path);
        if current_mtime.is_some()
            && current_mtime != self.last_known_mtime
            && let Ok(reloaded) = storage::load_notes(&self.file_path)
        {
            self.last_known_mtime = current_mtime;
            if reloaded != self.notes {
                self.notes = reloaded;
                if let Filter::Tag(ref tag) = self.active_filter
                    && !self.notes.iter().any(|n| n.tags.iter().any(|t| t == tag))
                {
                    self.active_filter = Filter::All;
                }
                self.clamp_selection();
                self.show_toast("Synced external changes", 2500);
            }
        }
    }

    /// Flush [`App::notes`] to disk and refresh [`App::last_known_mtime`].
    fn persist(&mut self) {
        match storage::save_notes(&self.file_path, &self.notes) {
            Ok(()) => {
                self.last_known_mtime = file_mtime(&self.file_path);
            }
            Err(err) => {
                self.show_toast(format!("Failed to save notes: {err}"), 4500);
            }
        }
    }

    /// Sum whitespace-delimited word counts across all stored notes.
    pub fn total_words(&self) -> usize {
        query::total_words(&self.notes)
    }

    /// Build the ordered list of filter pills (`All`, `Pinned`, `#tags`).
    pub fn filter_pills(&self) -> Vec<FilterPill> {
        query::filter_pills(&self.notes)
    }

    /// Compute the visible stream by applying [`App::active_filter`] and
    /// [`App::search_query`], sorted pinned-first then reverse-chronologically.
    pub fn filtered_notes(&self) -> Vec<Note> {
        query::filtered_notes(&self.notes, &self.active_filter, &self.search_query)
    }

    /// Clamp [`App::selected_idx`] so it always points inside the current
    /// filtered stream (or `0` when the stream is empty).
    pub fn clamp_selection(&mut self) {
        let len = self.filtered_notes().len();
        if len == 0 {
            self.selected_idx = 0;
        } else if self.selected_idx >= len {
            self.selected_idx = len - 1;
        }
    }

    /// Return a clone of the currently highlighted note in the filtered stream.
    fn selected_note(&self) -> Option<Note> {
        self.filtered_notes().get(self.selected_idx).cloned()
    }

    /// Commit [`App::capture_buf`] as a new note at the head of [`App::notes`].
    pub fn add_note(&mut self) {
        let raw = self.capture_buf.text();
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            self.show_toast("Note cannot be empty.", 2500);
            return;
        }

        let note = Note::new(trimmed.to_string());
        let new_id = note.id.clone();
        self.notes.insert(0, note);
        self.capture_buf.clear();
        self.persist();

        if let Some(pos) = self.filtered_notes().iter().position(|n| n.id == new_id) {
            self.selected_idx = pos;
        } else {
            self.clamp_selection();
        }
        self.show_toast("Note saved", 2500);
    }

    /// Toggle the pinned flag on the selected note and follow it after re-sorting.
    pub fn toggle_pin_selected(&mut self) {
        let Some(target) = self.selected_note() else {
            return;
        };
        let target_id = target.id.clone();
        let mut now_pinned = false;
        if let Some(note) = self.notes.iter_mut().find(|n| n.id == target_id) {
            note.pinned = !note.pinned;
            now_pinned = note.pinned;
        }
        self.persist();
        if let Some(pos) = self.filtered_notes().iter().position(|n| n.id == target_id) {
            self.selected_idx = pos;
        } else {
            self.clamp_selection();
        }
        self.show_toast(
            if now_pinned {
                "Note pinned"
            } else {
                "Note unpinned"
            },
            2000,
        );
    }

    /// Populate [`App::edit_buf`] with the selected note's raw text and enter
    /// [`AppMode::Editing`].
    pub fn start_edit_selected(&mut self) {
        let Some(target) = self.selected_note() else {
            return;
        };
        self.edit_buf = TextBuffer::from_text(&target.content);
        self.mode = AppMode::Editing(target.id);
    }

    /// Save [`App::edit_buf`] back into the note matching `id`.
    pub fn save_edit(&mut self, id: &str) {
        let raw = self.edit_buf.text();
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            self.show_toast("Note cannot be empty.", 3000);
            return;
        }
        if let Some(note) = self.notes.iter_mut().find(|n| n.id == id) {
            note.content = trimmed.to_string();
            note.tags = extract_tags(trimmed);
            note.updated_at = Utc::now().to_rfc3339();
        }
        self.mode = AppMode::Normal;
        self.edit_buf.clear();
        self.persist();
        self.clamp_selection();
        self.show_toast("Note updated", 2500);
    }

    /// Discard in-progress inline edits and return to [`AppMode::Normal`].
    pub fn cancel_edit(&mut self) {
        self.mode = AppMode::Normal;
        self.edit_buf.clear();
    }

    /// Remove the selected note and stash it in [`App::last_deleted`] for undo.
    pub fn delete_selected(&mut self) {
        let Some(target) = self.selected_note() else {
            return;
        };
        let Some(idx) = self.notes.iter().position(|n| n.id == target.id) else {
            return;
        };
        let removed = self.notes.remove(idx);

        if let Filter::Tag(ref tag) = self.active_filter {
            let still_exists = self.notes.iter().any(|n| n.tags.iter().any(|t| t == tag));
            if !still_exists {
                self.active_filter = Filter::All;
            }
        }

        self.last_deleted = Some(DeletedNote {
            note: removed,
            index: idx,
        });
        self.persist();
        self.clamp_selection();
        self.show_toast("Note deleted · Press u to undo", 5000);
    }

    /// Re-insert the most recently deleted note at its original index.
    pub fn undo_delete(&mut self) {
        let Some(deleted) = self.last_deleted.take() else {
            self.show_toast("Nothing to undo", 2000);
            return;
        };
        let id = deleted.note.id.clone();
        let insert_at = deleted.index.min(self.notes.len());
        self.notes.insert(insert_at, deleted.note);
        self.persist();
        if let Some(pos) = self.filtered_notes().iter().position(|n| n.id == id) {
            self.selected_idx = pos;
        } else {
            self.clamp_selection();
        }
        self.show_toast("Restored deleted note", 2500);
    }

    /// Copy the selected note's raw Markdown text to the system clipboard.
    pub fn copy_selected(&mut self) {
        let Some(target) = self.selected_note() else {
            return;
        };
        match clipboard::copy_to_clipboard(&target.content) {
            Ok(()) => self.show_toast("Copied to clipboard", 2500),
            Err(err) => self.show_toast(err, 3500),
        }
    }

    /// Advance (`forward == true`) or rewind (`forward == false`) through filter pills.
    pub fn cycle_filter(&mut self, forward: bool) {
        let pills = self.filter_pills();
        if pills.is_empty() {
            return;
        }
        let cur = pills
            .iter()
            .position(|p| p.filter() == self.active_filter)
            .unwrap_or(0);
        let next = if forward {
            (cur + 1) % pills.len()
        } else {
            (cur + pills.len() - 1) % pills.len()
        };
        self.active_filter = pills[next].filter();
        self.selected_idx = 0;
        self.stream_scroll = 0;
    }

    /// Apply `filter`, toggling back to [`Filter::All`] if already active.
    pub fn set_filter(&mut self, filter: Filter) {
        if self.active_filter == filter && filter != Filter::All {
            self.active_filter = Filter::All;
        } else {
            self.active_filter = filter;
        }
        self.selected_idx = 0;
        self.stream_scroll = 0;
    }

    /// Recognize save chords (`Ctrl+S`, `Alt+Enter`, `Ctrl+Enter`).
    fn is_save_shortcut(key: KeyEvent) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        match key.code {
            KeyCode::Char('s') if ctrl => true,
            KeyCode::Enter if ctrl || alt => true,
            _ => false,
        }
    }

    /// Top-level keyboard event router: intercepts `Ctrl+C`, then delegates by mode.
    pub fn handle_key(&mut self, key: KeyEvent) {
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.should_quit = true;
            return;
        }

        match self.mode.clone() {
            AppMode::Normal => self.handle_normal_key(key),
            AppMode::Capture => self.handle_capture_key(key),
            AppMode::Editing(id) => self.handle_edit_key(key, &id),
            AppMode::Search => self.handle_search_key(key),
            AppMode::BackupMenu { selected } => self.handle_backup_menu_key(key, selected),
            AppMode::ImportPrompt { input } => self.handle_import_prompt_key(key, input),
            AppMode::TagPicker { selected } => self.handle_tag_picker_key(key, selected),
            AppMode::Help => self.handle_help_key(key),
        }
    }

    /// Handle single-key navigation, filtering, and note actions in [`AppMode::Normal`].
    fn handle_normal_key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let len = self.filtered_notes().len();

        match key.code {
            KeyCode::Char('q') => self.should_quit = true,
            KeyCode::Char('n') | KeyCode::Char('i') => {
                self.mode = AppMode::Capture;
            }
            KeyCode::Char('/') => {
                self.mode = AppMode::Search;
            }
            KeyCode::Char('j') | KeyCode::Down => {
                if len > 0 && self.selected_idx + 1 < len {
                    self.selected_idx += 1;
                }
            }
            KeyCode::Char('k') | KeyCode::Up => {
                self.selected_idx = self.selected_idx.saturating_sub(1);
            }
            KeyCode::Char('g') | KeyCode::Home => {
                self.selected_idx = 0;
            }
            KeyCode::Char('G') | KeyCode::End => {
                if len > 0 {
                    self.selected_idx = len - 1;
                }
            }
            KeyCode::PageDown => {
                if len > 0 {
                    self.selected_idx = (self.selected_idx + 5).min(len - 1);
                }
            }
            KeyCode::PageUp => {
                self.selected_idx = self.selected_idx.saturating_sub(5);
            }
            KeyCode::Char('d') if ctrl => {
                if len > 0 {
                    self.selected_idx = (self.selected_idx + 5).min(len - 1);
                }
            }
            KeyCode::Char('u') if ctrl => {
                self.selected_idx = self.selected_idx.saturating_sub(5);
            }
            KeyCode::Char('p') => self.toggle_pin_selected(),
            KeyCode::Char('e') | KeyCode::Enter => self.start_edit_selected(),
            KeyCode::Char('d') | KeyCode::Delete | KeyCode::Backspace => self.delete_selected(),
            KeyCode::Char('u') => self.undo_delete(),
            KeyCode::Char('y') | KeyCode::Char('c') => self.copy_selected(),
            KeyCode::Tab | KeyCode::Char('l') | KeyCode::Right => self.cycle_filter(true),
            KeyCode::BackTab | KeyCode::Char('h') | KeyCode::Left => self.cycle_filter(false),
            KeyCode::Char('1') => self.set_filter(Filter::All),
            KeyCode::Char('2') => self.set_filter(Filter::Pinned),
            KeyCode::Char('t') => {
                let pills = self.filter_pills();
                let current = pills
                    .iter()
                    .position(|p| p.filter() == self.active_filter)
                    .unwrap_or(0);
                self.mode = AppMode::TagPicker { selected: current };
            }
            KeyCode::Char('b') => {
                self.mode = AppMode::BackupMenu { selected: 0 };
            }
            KeyCode::Char('T') => {
                self.theme_mode = self.theme_mode.toggle();
                self.show_toast(
                    format!("Switched to {} theme", self.theme_mode.label()),
                    2000,
                );
            }
            KeyCode::Char('?') => {
                self.mode = AppMode::Help;
            }
            KeyCode::Esc => {
                if !self.search_query.is_empty() {
                    self.search_query.clear();
                    self.selected_idx = 0;
                    self.stream_scroll = 0;
                    self.show_toast("Cleared search", 1800);
                } else if self.active_filter != Filter::All {
                    self.active_filter = Filter::All;
                    self.selected_idx = 0;
                    self.stream_scroll = 0;
                }
            }
            _ => {}
        }
    }

    /// Handle text entry and save/exit bindings in [`AppMode::Capture`].
    fn handle_capture_key(&mut self, key: KeyEvent) {
        if Self::is_save_shortcut(key) {
            self.add_note();
            return;
        }
        if key.code == KeyCode::Esc {
            self.mode = AppMode::Normal;
            return;
        }
        self.capture_buf.handle_key(key);
    }

    /// Handle inline text editing and save/cancel bindings in [`AppMode::Editing`].
    fn handle_edit_key(&mut self, key: KeyEvent, id: &str) {
        if Self::is_save_shortcut(key) {
            self.save_edit(id);
            return;
        }
        if key.code == KeyCode::Esc {
            self.cancel_edit();
            return;
        }
        self.edit_buf.handle_key(key);
    }

    /// Handle incremental search typing, apply (`Enter`/`Down`), and clear (`Esc`).
    fn handle_search_key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => {
                self.search_query.clear();
                self.selected_idx = 0;
                self.stream_scroll = 0;
                self.mode = AppMode::Normal;
            }
            KeyCode::Enter | KeyCode::Down => {
                self.mode = AppMode::Normal;
            }
            KeyCode::Backspace => {
                self.search_query.pop();
                self.selected_idx = 0;
                self.stream_scroll = 0;
            }
            KeyCode::Char('u') if ctrl => {
                self.search_query.clear();
                self.selected_idx = 0;
                self.stream_scroll = 0;
            }
            KeyCode::Char(c) if !ctrl => {
                self.search_query.push(c);
                self.selected_idx = 0;
                self.stream_scroll = 0;
            }
            _ => {}
        }
    }

    /// Handle selection and numeric hotkeys (`1`–`4`) inside [`AppMode::BackupMenu`].
    fn handle_backup_menu_key(&mut self, key: KeyEvent, selected: usize) {
        const ITEM_COUNT: usize = 4;
        match key.code {
            KeyCode::Esc | KeyCode::Char('b') | KeyCode::Char('q') => {
                self.mode = AppMode::Normal;
            }
            KeyCode::Char('j') | KeyCode::Down => {
                self.mode = AppMode::BackupMenu {
                    selected: (selected + 1) % ITEM_COUNT,
                };
            }
            KeyCode::Char('k') | KeyCode::Up => {
                self.mode = AppMode::BackupMenu {
                    selected: (selected + ITEM_COUNT - 1) % ITEM_COUNT,
                };
            }
            KeyCode::Char('1') => self.run_backup_action(0),
            KeyCode::Char('2') => self.run_backup_action(1),
            KeyCode::Char('3') => self.run_backup_action(2),
            KeyCode::Char('4') => self.run_backup_action(3),
            KeyCode::Enter => self.run_backup_action(selected),
            _ => {}
        }
    }

    /// Execute one of the four backup/export actions.
    fn run_backup_action(&mut self, idx: usize) {
        match idx {
            0 => {
                self.mode = AppMode::Normal;
                match storage::export_markdown(&self.notes, "all", &self.export_dir) {
                    Ok(path) => self.show_toast(
                        format!(
                            "Exported {} notes -> {}",
                            self.notes.len(),
                            path.file_name().unwrap_or_default().to_string_lossy()
                        ),
                        4000,
                    ),
                    Err(e) => self.show_toast(e, 3500),
                }
            }
            1 => {
                self.mode = AppMode::Normal;
                let filtered = self.filtered_notes();
                match storage::export_markdown(&filtered, "filtered", &self.export_dir) {
                    Ok(path) => self.show_toast(
                        format!(
                            "Exported {} notes -> {}",
                            filtered.len(),
                            path.file_name().unwrap_or_default().to_string_lossy()
                        ),
                        4000,
                    ),
                    Err(e) => self.show_toast(e, 3500),
                }
            }
            2 => {
                self.mode = AppMode::Normal;
                match storage::export_json(&self.notes, &self.export_dir) {
                    Ok(path) => self.show_toast(
                        format!(
                            "Exported {} notes -> {}",
                            self.notes.len(),
                            path.file_name().unwrap_or_default().to_string_lossy()
                        ),
                        4000,
                    ),
                    Err(e) => self.show_toast(e, 3500),
                }
            }
            3 => {
                self.mode = AppMode::ImportPrompt {
                    input: String::new(),
                };
            }
            _ => self.mode = AppMode::Normal,
        }
    }

    /// Handle path input and merge execution inside [`AppMode::ImportPrompt`].
    fn handle_import_prompt_key(&mut self, key: KeyEvent, mut input: String) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => {
                self.mode = AppMode::Normal;
            }
            KeyCode::Enter => {
                let trimmed = input.trim();
                if trimmed.is_empty() {
                    self.show_toast("Please enter a JSON file path.", 3000);
                    self.mode = AppMode::ImportPrompt { input };
                    return;
                }
                let path = PathBuf::from(trimmed);
                match storage::import_json(&path, &mut self.notes) {
                    Ok(added) => {
                        self.persist();
                        self.clamp_selection();
                        let noun = if added == 1 { "note" } else { "notes" };
                        self.show_toast(format!("Imported {added} {noun}"), 3500);
                        self.mode = AppMode::Normal;
                    }
                    Err(e) => {
                        self.show_toast(e, 4000);
                        self.mode = AppMode::ImportPrompt { input };
                    }
                }
            }
            KeyCode::Backspace => {
                input.pop();
                self.mode = AppMode::ImportPrompt { input };
            }
            KeyCode::Char('u') if ctrl => {
                input.clear();
                self.mode = AppMode::ImportPrompt { input };
            }
            KeyCode::Char(c) if !ctrl => {
                input.push(c);
                self.mode = AppMode::ImportPrompt { input };
            }
            _ => {
                self.mode = AppMode::ImportPrompt { input };
            }
        }
    }

    /// Handle vertical navigation and filter application inside [`AppMode::TagPicker`].
    fn handle_tag_picker_key(&mut self, key: KeyEvent, selected: usize) {
        let pills = self.filter_pills();
        let count = pills.len();
        if count == 0 {
            self.mode = AppMode::Normal;
            return;
        }
        match key.code {
            KeyCode::Esc | KeyCode::Char('t') | KeyCode::Char('q') => {
                self.mode = AppMode::Normal;
            }
            KeyCode::Char('j') | KeyCode::Down => {
                self.mode = AppMode::TagPicker {
                    selected: (selected + 1) % count,
                };
            }
            KeyCode::Char('k') | KeyCode::Up => {
                self.mode = AppMode::TagPicker {
                    selected: (selected + count - 1) % count,
                };
            }
            KeyCode::Enter => {
                if let Some(pill) = pills.get(selected) {
                    self.set_filter(pill.filter());
                }
                self.mode = AppMode::Normal;
            }
            _ => {}
        }
    }

    /// Dismiss [`AppMode::Help`] on `Esc`, `?`, `q`, or `Enter`.
    fn handle_help_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc | KeyCode::Char('?') | KeyCode::Char('q') | KeyCode::Enter => {
                self.mode = AppMode::Normal;
            }
            _ => {}
        }
    }
}

/// Read the last-modified timestamp of `path`, returning `None` if unavailable.
fn file_mtime(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).ok()?.modified().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_notes_path(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("drift_app_{label}_{nanos}.json"))
    }

    #[test]
    fn crud_pin_filter_search_and_undo() {
        let path = temp_notes_path("crud");
        let mut app = App::load(path.clone());
        assert_eq!(app.notes.len(), 3);

        // Add a note
        app.mode = AppMode::Capture;
        for ch in "Testing #rust-tui workflow".chars() {
            app.capture_buf.insert_char(ch);
        }
        app.add_note();
        assert_eq!(app.notes.len(), 4);
        assert!(app.capture_buf.is_empty());

        // Search
        app.search_query = "rust-tui".to_string();
        assert_eq!(app.filtered_notes().len(), 1);
        app.search_query.clear();

        // Filter by tag
        app.set_filter(Filter::Tag("#rust-tui".to_string()));
        assert_eq!(app.filtered_notes().len(), 1);

        // Edit selected
        app.start_edit_selected();
        let edit_id = match &app.mode {
            AppMode::Editing(id) => id.clone(),
            _ => panic!("expected editing mode"),
        };
        app.edit_buf = TextBuffer::from_text("Updated #rust-tui note");
        app.save_edit(&edit_id);
        assert_eq!(app.filtered_notes()[0].content, "Updated #rust-tui note");

        // Delete & auto-reset empty tag filter, then Undo
        app.delete_selected();
        assert_eq!(app.notes.len(), 3);
        assert_eq!(app.active_filter, Filter::All);

        app.undo_delete();
        assert_eq!(app.notes.len(), 4);

        let _ = fs::remove_file(&path);
    }
}
