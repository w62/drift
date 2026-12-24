//! Shared filtering, tag aggregation, and stream sorting queries.
//!
//! Used identically by the Ratatui desktop frontend and the SwiftUI iOS client
//! (via [`crate::ffi`]) so both platforms display identical ordering, filter
//! pills, and search results.

use crate::model::{Note, word_count};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Active stream filter selected in the filter pill bar or tag picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Filter {
    /// Show every note regardless of pin status or tags.
    All,
    /// Show only notes with `pinned == true`.
    Pinned,
    /// Show only notes containing the exact lowercase `#tag`.
    Tag(String),
}

impl Filter {
    /// Parse a compact string representation (`"all"`, `"pinned"`, or `"#tag"`).
    pub fn from_wire(raw: &str) -> Self {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("pinned") {
            Filter::Pinned
        } else if trimmed.starts_with('#') {
            Filter::Tag(trimmed.to_lowercase())
        } else {
            Filter::All
        }
    }

    /// Encode this filter into its compact wire string (`"all"`, `"pinned"`, or `"#tag"`).
    pub fn to_wire(&self) -> String {
        match self {
            Filter::All => "all".to_string(),
            Filter::Pinned => "pinned".to_string(),
            Filter::Tag(tag) => tag.clone(),
        }
    }
}

/// Display entry rendered in the horizontal filter bar and tag pickers.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FilterPill {
    /// Wire identifier (`"all"`, `"pinned"`, or `"#tag"`).
    pub id: String,
    /// Human-readable display label (`"All"`, `"Pinned"`, or `"#tag"`).
    pub label: String,
    /// Number of notes matching this pill across the full dataset.
    pub count: usize,
}

impl FilterPill {
    /// Convert [`FilterPill::id`] back into a strongly typed [`Filter`].
    pub fn filter(&self) -> Filter {
        Filter::from_wire(&self.id)
    }
}

/// Aggregate `#tag` frequencies across `notes`, sorted by descending count and
/// then alphabetically by tag name.
pub fn tag_counts(notes: &[Note]) -> Vec<(String, usize)> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for note in notes {
        for tag in &note.tags {
            *counts.entry(tag.clone()).or_insert(0) += 1;
        }
    }
    let mut pairs: Vec<(String, usize)> = counts.into_iter().collect();
    pairs.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    pairs
}

/// Build the ordered list of filter pills: `All`, `Pinned`, followed by every
/// distinct `#tag` from [`tag_counts`].
pub fn filter_pills(notes: &[Note]) -> Vec<FilterPill> {
    let pinned_count = notes.iter().filter(|n| n.pinned).count();
    let mut pills = vec![
        FilterPill {
            id: "all".to_string(),
            label: "All".to_string(),
            count: notes.len(),
        },
        FilterPill {
            id: "pinned".to_string(),
            label: "Pinned".to_string(),
            count: pinned_count,
        },
    ];
    for (tag, count) in tag_counts(notes) {
        pills.push(FilterPill {
            id: tag.clone(),
            label: tag,
            count,
        });
    }
    pills
}

/// Sum whitespace-delimited word counts across `notes`.
pub fn total_words(notes: &[Note]) -> usize {
    notes.iter().map(|n| word_count(&n.content)).sum()
}

/// Filter `notes` by `active_filter` and case-insensitive `search_query`,
/// returning matches sorted with pinned notes first and then reverse-chronologically.
pub fn filtered_notes(notes: &[Note], active_filter: &Filter, search_query: &str) -> Vec<Note> {
    let q = search_query.trim().to_lowercase();
    let mut filtered: Vec<Note> = notes
        .iter()
        .filter(|note| {
            match active_filter {
                Filter::All => {}
                Filter::Pinned => {
                    if !note.pinned {
                        return false;
                    }
                }
                Filter::Tag(tag) => {
                    if !note.tags.iter().any(|t| t == tag) {
                        return false;
                    }
                }
            }
            if !q.is_empty() {
                let in_content = note.content.to_lowercase().contains(&q);
                let in_tags = note.tags.iter().any(|t| t.contains(&q));
                if !in_content && !in_tags {
                    return false;
                }
            }
            true
        })
        .cloned()
        .collect();

    filtered.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| b.created_timestamp_ms().cmp(&a.created_timestamp_ms()))
    });
    filtered
}
