//! Ratatui rendering pipeline for Drift's layout, scrollable card stream, and
//! modal overlays.
//!
//! # Layout structure
//! [`draw`] centers all content inside a max-96-column container
//! ([`MAX_CONTENT_WIDTH`]) split vertically into:
//! 1. **Header** (`2` rows): Brand badge, note/word stats, and quick badges.
//! 2. **Instant Capture box** (`3` rows idle, `6` rows in [`AppMode::Capture`]).
//! 3. **Search bar** (`3` rows) with live cursor placement.
//! 4. **Filter pill bar** (`1` row) with horizontal auto-panning so the active
//!    pill stays visible even with many tags.
//! 5. **Notes stream** (`Min(4)` rows): Variable-height rounded note cards and
//!    inline editors.
//! 6. **Footer** (`1` row): Context-sensitive keyboard shortcut hints.
//!
//! # Row-accurate card scrolling
//! Because Ratatui's `List` widget clips whole items rather than individual
//! rows, [`render_notes_stream`] implements a lightweight two-pass virtual
//! scroller:
//! 1. Pre-lays out every card's wrapped Markdown or editor height and computes
//!    its virtual vertical offset `y`, then adjusts [`App::stream_scroll`] so
//!    the selected card fits within the viewport.
//! 2. Renders **only** cards intersecting `[stream_scroll, stream_scroll + height)`
//!    into an offscreen [`Buffer`] sized to that single card, then blits the
//!    visible rows cell-by-cell onto the frame buffer. This gives crisp borders,
//!    smooth partial-card clipping, O(viewport) allocation, and accurate screen
//!    cursor positioning during inline edits.

use crate::app::{App, AppMode, SyncStatus};
use crate::markdown::render_markdown;
use crate::theme::Theme;
use chrono::Utc;
use drift_core::model::{Note, format_exact_time, format_relative_time};
use drift_core::query::Filter;
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Padding, Paragraph, Widget};
use unicode_width::UnicodeWidthStr;

/// Maximum inner container width in columns (mirrors the original centered
/// single-column reading measure on wide terminals).
const MAX_CONTENT_WIDTH: u16 = 96;

/// Render the entire Drift TUI frame from `app`.
///
/// Takes `&mut App` solely so [`render_notes_stream`] can clamp `selected_idx`
/// and update `stream_scroll` to match the current terminal dimensions.
pub fn draw(frame: &mut Frame, app: &mut App) {
    let theme = Theme::for_mode(app.theme_mode);
    let full = frame.area();

    // Paint canvas background
    frame.render_widget(Block::default().style(Style::default().bg(theme.canvas)), full);

    // Center container (max-w-3xl feel) with breathing room on wide terminals
    let container = centered_container(full, MAX_CONTENT_WIDTH);

    let capture_height: u16 = match app.mode {
        AppMode::Capture => 6,
        _ => 3,
    };

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2),              // Header
            Constraint::Length(capture_height), // Instant Capture
            Constraint::Length(3),              // Search bar
            Constraint::Length(1),              // Filter pills
            Constraint::Length(1),              // Spacer
            Constraint::Min(4),                 // Notes stream
            Constraint::Length(1),              // Footer
        ])
        .split(container);

    let filtered = app.filtered_notes();

    render_header(frame, chunks[0], app, filtered.len(), &theme);
    render_capture_box(frame, chunks[1], app, &theme);
    render_search_bar(frame, chunks[2], app, &theme);
    render_filter_bar(frame, chunks[3], app, &theme);
    render_notes_stream(frame, chunks[5], app, &filtered, &theme);
    render_footer(frame, chunks[6], app, &theme);

    // Floating modal overlays
    match &app.mode {
        AppMode::BackupMenu { selected } => render_backup_menu(frame, container, *selected, &theme),
        AppMode::ImportPrompt { input } => render_import_prompt(frame, container, input, &theme),
        AppMode::TagPicker { selected } => render_tag_picker(frame, container, app, *selected, &theme),
        AppMode::Help => render_help_modal(frame, container, &theme),
        _ => {}
    }

    // Toast overlay (bottom-center above footer)
    if let Some(ref toast) = app.toast {
        render_toast(frame, container, &toast.message, &theme);
    }
}

/// Compute a horizontally centered container capped at `max_w` columns, adding
/// a 1-column side margin on narrower terminals.
fn centered_container(area: Rect, max_w: u16) -> Rect {
    let w = area.width.min(max_w);
    let x = area.x + area.width.saturating_sub(w) / 2;
    let margin_x = if area.width > max_w + 2 { 0 } else { 1.min(w / 4) };
    Rect::new(
        x + margin_x,
        area.y,
        w.saturating_sub(margin_x * 2),
        area.height,
    )
}

/// Render the top header bar with brand title, filtered/total note stats, and
/// right-aligned shortcut badges (`[b] Backup`, `[T] Theme`, `[?]`).
fn render_header(
    frame: &mut Frame,
    area: Rect,
    app: &App,
    filtered_count: usize,
    theme: &Theme,
) {
    let total = app.active_note_count();
    let words = app.total_words();
    let note_word = if total == 1 { "note" } else { "notes" };
    let stats = if filtered_count != total {
        format!("Showing {filtered_count} of {total} {note_word} · {words} words")
    } else {
        format!("{total} {note_word} · {words} words")
    };

    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Min(20), Constraint::Length(46)])
        .split(area);

    let left = Paragraph::new(vec![
        Line::from(vec![
            Span::styled(
                " ⚡ ",
                Style::default()
                    .fg(theme.accent)
                    .bg(theme.elevated)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(" "),
            Span::styled(
                "Drift",
                Style::default()
                    .fg(theme.text_strong)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(Span::styled(stats, Style::default().fg(theme.text_muted))),
    ]);
    frame.render_widget(left, cols[0]);

    let mut right_spans = Vec::new();
    match app.sync_status {
        SyncStatus::LocalOnly => {}
        SyncStatus::Syncing => {
            right_spans.push(Span::styled(
                " [s] Syncing… ",
                Style::default().fg(theme.accent).bg(theme.surface),
            ));
            right_spans.push(Span::raw(" "));
        }
        SyncStatus::Synced => {
            right_spans.push(Span::styled(
                " [s] Synced ",
                Style::default().fg(theme.accent).bg(theme.surface),
            ));
            right_spans.push(Span::raw(" "));
        }
        SyncStatus::Error => {
            right_spans.push(Span::styled(
                " [s] Offline ",
                Style::default().fg(theme.danger).bg(theme.surface),
            ));
            right_spans.push(Span::raw(" "));
        }
    }

    let theme_badge = format!(" [T] {} ", app.theme_mode.label());
    right_spans.extend([
        Span::styled(
            " [b] Backup ",
            Style::default().fg(theme.text_muted).bg(theme.surface),
        ),
        Span::raw(" "),
        Span::styled(
            theme_badge,
            Style::default().fg(theme.text_muted).bg(theme.surface),
        ),
        Span::raw(" "),
        Span::styled(
            " [?] ",
            Style::default().fg(theme.text_muted).bg(theme.surface),
        ),
    ]);
    let right = Paragraph::new(Line::from(right_spans)).alignment(Alignment::Right);
    frame.render_widget(right, cols[1]);
}

/// Render the Instant Capture box, scrolling its wrapped [`crate::editor::TextBuffer`]
/// to follow the cursor and positioning the terminal caret when focused.
fn render_capture_box(frame: &mut Frame, area: Rect, app: &App, theme: &Theme) {
    let is_active = app.mode == AppMode::Capture;
    let border_color = if is_active {
        theme.border_selected
    } else {
        theme.border
    };

    let (words, chars) = app.capture_buf.words_and_chars();
    let w_label = if words == 1 { "word" } else { "words" };
    let c_label = if chars == 1 { "char" } else { "chars" };

    let title_top = if is_active {
        Line::from(vec![
            Span::styled(
                " Capture ",
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "(#tags & Markdown) ",
                Style::default().fg(theme.text_dim),
            ),
        ])
    } else {
        Line::from(Span::styled(
            " Capture [n] ",
            Style::default().fg(theme.text_muted),
        ))
    };

    let bottom_title = if is_active {
        Line::from(vec![
            Span::styled(
                format!(" {words} {w_label} · {chars} {c_label} "),
                Style::default().fg(theme.text_dim),
            ),
            Span::styled("│ ", Style::default().fg(theme.border)),
            Span::styled(
                "Ctrl+S / Alt+↵ Save · Esc Done ",
                Style::default().fg(theme.accent),
            ),
        ])
    } else if !app.capture_buf.is_empty() {
        Line::from(Span::styled(
            format!(" Draft ({words} {w_label}) · press n to resume "),
            Style::default().fg(theme.accent),
        ))
    } else {
        Line::from("")
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color))
        .style(Style::default().bg(theme.surface))
        .padding(Padding::horizontal(1))
        .title(title_top)
        .title_bottom(bottom_title.alignment(Alignment::Right));

    let inner = block.inner(area);
    frame.render_widget(block, area);

    if inner.width == 0 || inner.height == 0 {
        return;
    }

    if app.capture_buf.is_empty() && !is_active {
        let placeholder = Paragraph::new(Line::from(Span::styled(
            "Jot down a thought, snippet, or #tag...",
            Style::default().fg(theme.text_dim),
        )));
        frame.render_widget(placeholder, inner);
        return;
    }

    let (vlines, cursor_r, cursor_c) = app.capture_buf.visual_layout(inner.width as usize);
    let visible_h = inner.height as usize;
    let scroll = if cursor_r >= visible_h {
        cursor_r + 1 - visible_h
    } else {
        0
    };

    let lines: Vec<Line> = if app.capture_buf.is_empty() {
        vec![Line::from(Span::styled(
            "Jot down a thought, snippet, or #tag...",
            Style::default().fg(theme.text_dim),
        ))]
    } else {
        vlines
            .iter()
            .skip(scroll)
            .take(visible_h)
            .map(|l| Line::from(Span::styled(l.clone(), Style::default().fg(theme.text_strong))))
            .collect()
    };

    frame.render_widget(Paragraph::new(lines), inner);

    if is_active {
        let cy = inner.y + (cursor_r.saturating_sub(scroll)) as u16;
        let cx = inner.x + (cursor_c as u16).min(inner.width.saturating_sub(1));
        frame.set_cursor_position(Position::new(cx, cy));
    }
}

/// Render the live search input bar and place the terminal caret at the end of
/// the query while in [`AppMode::Search`].
fn render_search_bar(frame: &mut Frame, area: Rect, app: &App, theme: &Theme) {
    let is_active = app.mode == AppMode::Search;
    let border_color = if is_active {
        theme.border_selected
    } else {
        theme.border
    };

    let right_hint = if !app.search_query.is_empty() {
        Line::from(Span::styled(
            " [Esc] Clear ",
            Style::default().fg(theme.text_muted),
        ))
    } else {
        Line::from(Span::styled(" [/] ", Style::default().fg(theme.text_dim)))
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color))
        .style(Style::default().bg(theme.surface))
        .padding(Padding::horizontal(1))
        .title_top(right_hint.alignment(Alignment::Right));

    let inner = block.inner(area);
    frame.render_widget(block, area);

    let prefix = "/ ";
    let content = if app.search_query.is_empty() && !is_active {
        Line::from(vec![
            Span::styled(prefix, Style::default().fg(theme.text_dim)),
            Span::styled(
                "Search notes or #tags...",
                Style::default().fg(theme.text_dim),
            ),
        ])
    } else {
        Line::from(vec![
            Span::styled(prefix, Style::default().fg(theme.accent)),
            Span::styled(
                app.search_query.as_str(),
                Style::default().fg(theme.text_strong),
            ),
        ])
    };
    frame.render_widget(Paragraph::new(content), inner);

    if is_active && inner.width > 2 {
        let q_w = UnicodeWidthStr::width(app.search_query.as_str()) as u16;
        let cx = (inner.x + 2 + q_w).min(inner.x + inner.width.saturating_sub(1));
        frame.set_cursor_position(Position::new(cx, inner.y));
    }
}

/// Render the horizontal filter pill strip (`All`, `Pinned`, `#tags`),
/// advancing the leftmost visible pill (`start_idx`) whenever necessary so the
/// active pill stays inside the available width, with `‹`/`›` overflow markers.
fn render_filter_bar(frame: &mut Frame, area: Rect, app: &App, theme: &Theme) {
    let pills = app.filter_pills();
    let active_idx = pills
        .iter()
        .position(|p| p.filter() == app.active_filter)
        .unwrap_or(0);

    // Measure pills so we can horizontally pan if there are many tags
    let pill_widths: Vec<usize> = pills
        .iter()
        .map(|p| {
            let label_w = UnicodeWidthStr::width(p.label.as_str());
            let count_w = p.count.to_string().len();
            label_w + count_w + 4 // " label count " + gap
        })
        .collect();

    let max_w = area.width as usize;
    let mut start_idx = 0usize;
    let mut active_end = 0usize;
    for (idx, w) in pill_widths.iter().enumerate() {
        active_end += *w;
        if idx == active_idx {
            break;
        }
    }
    while active_end > max_w && start_idx < active_idx {
        active_end = active_end.saturating_sub(pill_widths[start_idx]);
        start_idx += 1;
    }

    let mut spans = Vec::new();
    if start_idx > 0 {
        spans.push(Span::styled("‹ ", Style::default().fg(theme.text_dim)));
    }

    let mut used = if start_idx > 0 { 2 } else { 0 };
    for pill in pills.iter().skip(start_idx) {
        let is_active = pill.filter() == app.active_filter;
        let w = UnicodeWidthStr::width(pill.label.as_str()) + pill.count.to_string().len() + 4;
        if used + w > max_w && !spans.is_empty() {
            spans.push(Span::styled("›", Style::default().fg(theme.text_dim)));
            break;
        }
        let (label_style, count_style) = if is_active {
            (
                Style::default()
                    .fg(theme.accent_fg)
                    .bg(theme.accent_bg)
                    .add_modifier(Modifier::BOLD),
                Style::default().fg(theme.tag_fg).bg(theme.accent_bg),
            )
        } else {
            (
                Style::default().fg(theme.text_muted).bg(theme.surface),
                Style::default().fg(theme.text_dim).bg(theme.surface),
            )
        };

        spans.push(Span::styled(format!(" {} ", pill.label), label_style));
        spans.push(Span::styled(format!("{} ", pill.count), count_style));
        spans.push(Span::raw(" "));
        used += w;
    }

    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

/// Render the scrollable vertical stream of note cards (or empty-state card).
///
/// Each card's rendered height is measured up front so `app.stream_scroll` can
/// track the selected card cleanly; only cards overlapping the visible row
/// range `[view_top, view_bottom)` are rendered into scratch buffers and
/// blitted into `frame.buffer_mut()`.
fn render_notes_stream(
    frame: &mut Frame,
    area: Rect,
    app: &mut App,
    filtered: &[Note],
    theme: &Theme,
) {
    if area.height == 0 || area.width < 10 {
        return;
    }

    if filtered.is_empty() {
        let is_filtered =
            !app.search_query.trim().is_empty() || app.active_filter != Filter::All;
        let title = if is_filtered {
            "No matching notes found"
        } else {
            "Your thought stream is empty"
        };
        let hint = if is_filtered {
            "Press Esc to clear your search or switch filters with Tab."
        } else {
            "Press n to start writing and Ctrl+S (or Alt+Enter) to save."
        };
        let empty_box = Paragraph::new(vec![
            Line::from(""),
            Line::from(Span::styled(
                title,
                Style::default()
                    .fg(theme.text_muted)
                    .add_modifier(Modifier::BOLD),
            )),
            Line::from(Span::styled(hint, Style::default().fg(theme.text_dim))),
        ])
        .alignment(Alignment::Center)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(theme.border))
                .style(Style::default().bg(theme.surface)),
        );
        let box_h = 6.min(area.height);
        frame.render_widget(empty_box, Rect::new(area.x, area.y, area.width, box_h));
        return;
    }

    if app.selected_idx >= filtered.len() {
        app.selected_idx = filtered.len() - 1;
    }

    let now = Utc::now();
    let card_inner_w = area.width.saturating_sub(4) as usize; // 2 border + 2 horiz padding

    // Pre-layout every card to know exact heights and vertical offsets
    struct CardLayout {
        y: usize,
        height: usize,
        is_editing: bool,
        md_lines: Vec<Line<'static>>,
        edit_vlines: Vec<String>,
        edit_cursor: (usize, usize),
    }

    let editing_id = match &app.mode {
        AppMode::Editing(id) => Some(id.as_str()),
        _ => None,
    };

    let mut cards: Vec<CardLayout> = Vec::with_capacity(filtered.len());
    let mut y_cursor = 0usize;

    for note in filtered {
        let is_editing = editing_id == Some(note.id.as_str());
        if is_editing {
            let (vlines, cr, cc) = app.edit_buf.visual_layout(card_inner_w.max(1));
            let editor_rows = vlines.len().clamp(3, 12);
            // top border + editor rows + bottom border (with action hint in bottom title)
            let height = editor_rows + 2;
            cards.push(CardLayout {
                y: y_cursor,
                height,
                is_editing: true,
                md_lines: Vec::new(),
                edit_vlines: vlines,
                edit_cursor: (cr, cc),
            });
            y_cursor += height + 1; // 1-row gap between cards
        } else {
            let md_lines = render_markdown(&note.content, card_inner_w, theme);
            // top border + meta row + md_lines + bottom border
            let height = md_lines.len() + 3;
            cards.push(CardLayout {
                y: y_cursor,
                height,
                is_editing: false,
                md_lines,
                edit_vlines: Vec::new(),
                edit_cursor: (0, 0),
            });
            y_cursor += height + 1;
        }
    }

    let total_height = y_cursor.saturating_sub(1);
    let viewport_h = area.height as usize;

    // Ensure selected card stays visible in viewport
    let sel = &cards[app.selected_idx];
    if sel.y < app.stream_scroll {
        app.stream_scroll = sel.y;
    } else if sel.y + sel.height > app.stream_scroll + viewport_h {
        if sel.height >= viewport_h {
            app.stream_scroll = sel.y;
        } else {
            app.stream_scroll = (sel.y + sel.height) - viewport_h;
        }
    }
    let max_scroll = total_height.saturating_sub(viewport_h);
    app.stream_scroll = app.stream_scroll.min(max_scroll);

    let view_top = app.stream_scroll;
    let view_bottom = view_top + viewport_h;

    let mut edit_cursor_screen: Option<Position> = None;

    for (idx, (note, card)) in filtered.iter().zip(cards.iter()).enumerate() {
        let card_top = card.y;
        let card_bottom = card.y + card.height;
        if card_bottom <= view_top || card_top >= view_bottom {
            continue;
        }

        let is_selected = idx == app.selected_idx;
        let card_h = card.height as u16;
        let mut scratch = Buffer::empty(Rect::new(0, 0, area.width, card_h));

        if card.is_editing {
            let (words, chars) = app.edit_buf.words_and_chars();
            let block = Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(theme.border_selected))
                .style(Style::default().bg(theme.surface))
                .padding(Padding::horizontal(1))
                .title(Line::from(Span::styled(
                    " Editing Note ",
                    Style::default()
                        .fg(theme.accent)
                        .add_modifier(Modifier::BOLD),
                )))
                .title_bottom(
                    Line::from(vec![
                        Span::styled(
                            format!(" {words}w · {chars}c │ "),
                            Style::default().fg(theme.text_dim),
                        ),
                        Span::styled(
                            "Ctrl+S / Alt+↵ Save · Esc Cancel ",
                            Style::default().fg(theme.accent),
                        ),
                    ])
                    .alignment(Alignment::Right),
                );
            let inner = block.inner(Rect::new(0, 0, area.width, card_h));
            block.render(Rect::new(0, 0, area.width, card_h), &mut scratch);

            let visible_rows = inner.height as usize;
            let (cr, cc) = card.edit_cursor;
            let ed_scroll = if cr >= visible_rows {
                cr + 1 - visible_rows
            } else {
                0
            };
            let lines: Vec<Line> = card
                .edit_vlines
                .iter()
                .skip(ed_scroll)
                .take(visible_rows)
                .map(|l| {
                    Line::from(Span::styled(
                        l.clone(),
                        Style::default().fg(theme.text_strong),
                    ))
                })
                .collect();
            Paragraph::new(lines).render(inner, &mut scratch);

            let cursor_in_card_y = inner.y as usize + cr.saturating_sub(ed_scroll);
            let cursor_global_y = card_top + cursor_in_card_y;
            if cursor_global_y >= view_top && cursor_global_y < view_bottom {
                let sy = area.y + (cursor_global_y - view_top) as u16;
                let sx = area.x + inner.x + (cc as u16).min(inner.width.saturating_sub(1));
                edit_cursor_screen = Some(Position::new(sx, sy));
            }
        } else {
            let border_color = if is_selected {
                theme.border_selected
            } else if note.pinned {
                theme.border_pinned
            } else {
                theme.border
            };

            let card_bg = if is_selected {
                theme.elevated
            } else {
                theme.surface
            };

            let mut block = Block::default()
                .borders(Borders::ALL)
                .border_type(if is_selected {
                    BorderType::Thick
                } else {
                    BorderType::Rounded
                })
                .border_style(Style::default().fg(border_color))
                .style(Style::default().bg(card_bg))
                .padding(Padding::horizontal(1));

            if is_selected {
                block = block.title_bottom(
                    Line::from(vec![
                        Span::styled(
                            " [p]in · [y]copy · [e]dit · ",
                            Style::default().fg(theme.text_muted),
                        ),
                        Span::styled("[d]el ", Style::default().fg(theme.danger)),
                    ])
                    .alignment(Alignment::Right),
                );
            }

            let card_rect = Rect::new(0, 0, area.width, card_h);
            let inner = block.inner(card_rect);
            block.render(card_rect, &mut scratch);

            // Metadata header line
            let rel = format_relative_time(&note.created_at, now);
            let exact = format_exact_time(&note.created_at);
            let edited = if note.is_edited() { " · edited" } else { "" };

            let mut meta_spans = Vec::new();
            if note.pinned {
                meta_spans.push(Span::styled(
                    "★ Pinned",
                    Style::default()
                        .fg(theme.pin_fg)
                        .add_modifier(Modifier::BOLD),
                ));
                meta_spans.push(Span::styled(" · ", Style::default().fg(theme.text_dim)));
            }
            meta_spans.push(Span::styled(rel, Style::default().fg(theme.text_muted)));
            meta_spans.push(Span::styled(
                format!(" · {exact}{edited}"),
                Style::default().fg(theme.text_dim),
            ));

            let mut all_lines = Vec::with_capacity(card.md_lines.len() + 1);
            all_lines.push(Line::from(meta_spans));
            all_lines.extend(card.md_lines.iter().cloned());

            Paragraph::new(all_lines).render(inner, &mut scratch);
        }

        // Blit the visible rows of this card onto the real frame buffer
        let dst = frame.buffer_mut();
        for local_y in 0..card.height {
            let global_y = card_top + local_y;
            if global_y < view_top || global_y >= view_bottom {
                continue;
            }
            let screen_y = area.y + (global_y - view_top) as u16;
            for local_x in 0..area.width {
                let src_cell = &scratch[(local_x, local_y as u16)];
                dst[(area.x + local_x, screen_y)] = src_cell.clone();
            }
        }
    }

    if let Some(pos) = edit_cursor_screen {
        frame.set_cursor_position(pos);
    }
}

/// Render the bottom mode-sensitive shortcut hint strip.
fn render_footer(frame: &mut Frame, area: Rect, app: &App, theme: &Theme) {
    let text = match app.mode {
        AppMode::Normal => {
            "n new · / search · j/k move · e edit · p pin · y copy · d del · u undo · s sync · Tab filter · b backup · q quit"
        }
        AppMode::Capture => "Ctrl+S / Alt+↵ save note · Enter newline · Esc return to stream",
        AppMode::Editing(_) => "Ctrl+S / Alt+↵ save changes · Enter newline · Esc cancel edit",
        AppMode::Search => "Type to search notes & #tags · Enter browse matches · Esc clear",
        AppMode::BackupMenu { .. } => "j/k select · Enter run · 1-4 quick pick · Esc close",
        AppMode::ImportPrompt { .. } => "Enter JSON file path to merge · Enter import · Esc cancel",
        AppMode::TagPicker { .. } => "j/k select filter · Enter apply · Esc close",
        AppMode::Help => "Esc / ? / q close help",
    };

    let footer = Paragraph::new(Line::from(Span::styled(
        text,
        Style::default().fg(theme.text_dim),
    )))
    .alignment(Alignment::Center);
    frame.render_widget(footer, area);
}

/// Render a high-contrast floating toast overlay just above the footer.
fn render_toast(frame: &mut Frame, container: Rect, message: &str, theme: &Theme) {
    let msg_w = (UnicodeWidthStr::width(message) as u16 + 6).min(container.width.saturating_sub(2));
    if msg_w < 6 || container.height < 4 {
        return;
    }
    let x = container.x + container.width.saturating_sub(msg_w) / 2;
    let y = container.y + container.height.saturating_sub(4);
    let rect = Rect::new(x, y, msg_w, 3);

    frame.render_widget(Clear, rect);
    let toast = Paragraph::new(Line::from(Span::styled(
        format!(" {message} "),
        Style::default()
            .fg(theme.toast_fg)
            .bg(theme.toast_bg)
            .add_modifier(Modifier::BOLD),
    )))
    .alignment(Alignment::Center)
    .block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme.accent))
            .style(Style::default().bg(theme.toast_bg)),
    );
    frame.render_widget(toast, rect);
}

/// Compute a centered popup rectangle clamped inside `area`.
fn centered_modal(area: Rect, width: u16, height: u16) -> Rect {
    let w = width.min(area.width.saturating_sub(2));
    let h = height.min(area.height.saturating_sub(2));
    let x = area.x + area.width.saturating_sub(w) / 2;
    let y = area.y + area.height.saturating_sub(h) / 2;
    Rect::new(x, y, w, h)
}

/// Render the Backup & Export modal menu (`b`).
fn render_backup_menu(frame: &mut Frame, container: Rect, selected: usize, theme: &Theme) {
    let rect = centered_modal(container, 46, 9);
    frame.render_widget(Clear, rect);

    let items = [
        ("1", "Export All as Markdown", ".md"),
        ("2", "Export Filtered as Markdown", ".md"),
        ("3", "Export JSON Backup", ".json"),
        ("4", "Import JSON Backup", "merge"),
    ];

    let inner_w = rect.width.saturating_sub(4) as usize;
    let mut lines = Vec::new();
    for (idx, (num, label, badge)) in items.iter().enumerate() {
        let is_sel = idx == selected;
        let bg = if is_sel { theme.accent_bg } else { theme.surface };
        let fg = if is_sel { theme.accent_fg } else { theme.text };
        let badge_fg = if is_sel {
            theme.tag_fg
        } else if *badge == "merge" {
            theme.accent
        } else {
            theme.text_dim
        };

        let left = format!(" [{num}] {label}");
        let pad = inner_w.saturating_sub(left.len() + badge.len() + 1);
        lines.push(Line::from(vec![
            Span::styled(
                format!("{left}{}", " ".repeat(pad)),
                Style::default().fg(fg).bg(bg),
            ),
            Span::styled(format!("{badge} "), Style::default().fg(badge_fg).bg(bg)),
        ]));
        if idx == 1 {
            lines.push(Line::from(Span::styled(
                "─".repeat(inner_w),
                Style::default().fg(theme.border),
            )));
        }
    }

    let modal = Paragraph::new(lines).block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme.border_selected))
            .style(Style::default().bg(theme.surface))
            .padding(Padding::horizontal(1))
            .title(Line::from(Span::styled(
                " Backup & Export ",
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            )))
            .title_bottom(
                Line::from(Span::styled(
                    " Enter run · Esc close ",
                    Style::default().fg(theme.text_dim),
                ))
                .alignment(Alignment::Right),
            ),
    );
    frame.render_widget(modal, rect);
}

/// Render the JSON backup import path modal with live terminal cursor placement.
fn render_import_prompt(frame: &mut Frame, container: Rect, input: &str, theme: &Theme) {
    let rect = centered_modal(container, 56, 6);
    frame.render_widget(Clear, rect);

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border_selected))
        .style(Style::default().bg(theme.surface))
        .padding(Padding::horizontal(1))
        .title(Line::from(Span::styled(
            " Import JSON Backup (merge) ",
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        )))
        .title_bottom(
            Line::from(Span::styled(
                " Enter import · Esc cancel ",
                Style::default().fg(theme.text_dim),
            ))
            .alignment(Alignment::Right),
        );

    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let lines = vec![
        Line::from(Span::styled(
            "Path to JSON file:",
            Style::default().fg(theme.text_muted),
        )),
        Line::from(""),
        if input.is_empty() {
            Line::from(Span::styled(
                "e.g. drift-backup-2026-12-22.json",
                Style::default().fg(theme.text_dim),
            ))
        } else {
            Line::from(Span::styled(
                input,
                Style::default()
                    .fg(theme.text_strong)
                    .add_modifier(Modifier::BOLD),
            ))
        },
    ];
    frame.render_widget(Paragraph::new(lines), inner);

    if inner.height >= 3 && inner.width > 0 {
        let w = UnicodeWidthStr::width(input) as u16;
        let cx = (inner.x + w).min(inner.x + inner.width.saturating_sub(1));
        frame.set_cursor_position(Position::new(cx, inner.y + 2));
    }
}

/// Render the scrollable tag/filter picker modal (`t`).
fn render_tag_picker(
    frame: &mut Frame,
    container: Rect,
    app: &App,
    selected: usize,
    theme: &Theme,
) {
    let pills = app.filter_pills();
    let max_rows = pills.len().min(12) as u16;
    let rect = centered_modal(container, 38, max_rows + 3);
    frame.render_widget(Clear, rect);

    let visible = max_rows as usize;
    let scroll = if selected >= visible {
        selected + 1 - visible
    } else {
        0
    };

    let inner_w = rect.width.saturating_sub(4) as usize;
    let lines: Vec<Line> = pills
        .iter()
        .enumerate()
        .skip(scroll)
        .take(visible)
        .map(|(idx, pill)| {
            let is_sel = idx == selected;
            let is_cur = pill.filter() == app.active_filter;
            let bg = if is_sel { theme.accent_bg } else { theme.surface };
            let fg = if is_sel { theme.accent_fg } else { theme.text };
            let marker = if is_cur { "● " } else { "  " };
            let left = format!(" {marker}{}", pill.label);
            let count_str = format!("{} ", pill.count);
            let pad = inner_w
                .saturating_sub(UnicodeWidthStr::width(left.as_str()) + count_str.len());
            Line::from(vec![
                Span::styled(
                    format!("{left}{}", " ".repeat(pad)),
                    Style::default().fg(fg).bg(bg),
                ),
                Span::styled(
                    count_str,
                    Style::default()
                        .fg(if is_sel { theme.tag_fg } else { theme.text_dim })
                        .bg(bg),
                ),
            ])
        })
        .collect();

    let modal = Paragraph::new(lines).block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme.border_selected))
            .style(Style::default().bg(theme.surface))
            .padding(Padding::horizontal(1))
            .title(Line::from(Span::styled(
                " Filter by Tag ",
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            )))
            .title_bottom(
                Line::from(Span::styled(
                    " Enter apply · Esc close ",
                    Style::default().fg(theme.text_dim),
                ))
                .alignment(Alignment::Right),
            ),
    );
    frame.render_widget(modal, rect);
}

/// Render the keyboard-shortcuts reference modal (`?`).
fn render_help_modal(frame: &mut Frame, container: Rect, theme: &Theme) {
    let rect = centered_modal(container, 58, 20);
    frame.render_widget(Clear, rect);

    let rows = [
        ("n / i", "Capture new note"),
        ("Ctrl+S / Alt+↵", "Save capture or inline edit"),
        ("/", "Live search notes & #tags"),
        ("j / k  or  ↑ / ↓", "Navigate note stream"),
        ("g / G", "Jump to top / bottom of stream"),
        ("e / Enter", "Edit selected note inline"),
        ("p", "Pin / unpin selected note"),
        ("y / c", "Copy selected note to clipboard"),
        ("d / Delete", "Delete selected note (undoable)"),
        ("u", "Undo last deleted note"),
        ("s", "Sync now with drift-sync server"),
        ("Tab / Shift+Tab", "Cycle filter pills (All, Pinned, #tags)"),
        ("1 / 2 / t", "Filter All / Pinned / open Tag Picker"),
        ("b", "Backup menu (Export MD/JSON, Import JSON)"),
        ("T", "Toggle Dark / Light theme"),
        ("Esc", "Cancel edit/capture or clear search/filter"),
        ("q / Ctrl+C", "Quit Drift"),
    ];

    let lines: Vec<Line> = rows
        .iter()
        .map(|(k, desc)| {
            Line::from(vec![
                Span::styled(
                    format!(" {:<17}", k),
                    Style::default()
                        .fg(theme.accent)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(*desc, Style::default().fg(theme.text)),
            ])
        })
        .collect();

    let modal = Paragraph::new(lines).block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme.border_selected))
            .style(Style::default().bg(theme.surface))
            .padding(Padding::horizontal(1))
            .title(Line::from(Span::styled(
                " Drift — Keyboard Shortcuts ",
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            )))
            .title_bottom(
                Line::from(Span::styled(
                    " Press Esc or ? to close ",
                    Style::default().fg(theme.text_dim),
                ))
                .alignment(Alignment::Right),
            ),
    );
    frame.render_widget(modal, rect);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::ThemeMode;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn render_snapshot(app: &mut App, width: u16, height: u16) -> String {
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|f| draw(f, app)).unwrap();
        let buf = terminal.backend().buffer();
        let mut out = String::new();
        for y in 0..height {
            for x in 0..width {
                out.push_str(buf[(x, y)].symbol());
            }
            out.push('\n');
        }
        out
    }

    #[test]
    fn renders_all_modes_themes_and_sizes_without_panic() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("drift_ui_{nanos}.json"));
        let mut app = App::load(path.clone(), None);

        // Normal dark mode
        let screen = render_snapshot(&mut app, 100, 36);
        assert!(screen.contains("Drift"));
        assert!(screen.contains("3 notes"));
        assert!(screen.contains("Pinned"));
        assert!(screen.contains("#welcome"));

        // Light mode + Capture mode + Toast
        app.theme_mode = ThemeMode::Light;
        app.mode = AppMode::Capture;
        app.capture_buf.insert_char('H');
        app.capture_buf.insert_char('i');
        app.show_toast("Note saved", 5000);
        let cap = render_snapshot(&mut app, 100, 36);
        assert!(cap.contains("Note saved"));
        assert!(cap.contains("1 word · 2 chars"));

        // Inline edit mode
        app.mode = AppMode::Normal;
        app.start_edit_selected();
        let ed = render_snapshot(&mut app, 100, 36);
        assert!(ed.contains("Editing Note"));

        // Search mode (empty state)
        app.cancel_edit();
        app.mode = AppMode::Search;
        app.search_query = "zzz_no_match_zzz".to_string();
        let search_empty = render_snapshot(&mut app, 100, 36);
        assert!(search_empty.contains("No matching notes found"));
        app.search_query.clear();

        // Modals
        app.mode = AppMode::BackupMenu { selected: 2 };
        assert!(render_snapshot(&mut app, 100, 36).contains("Backup & Export"));

        app.mode = AppMode::ImportPrompt {
            input: "backup.json".to_string(),
        };
        assert!(render_snapshot(&mut app, 100, 36).contains("Import JSON Backup"));

        app.mode = AppMode::TagPicker { selected: 0 };
        assert!(render_snapshot(&mut app, 100, 36).contains("Filter by Tag"));

        app.mode = AppMode::Help;
        assert!(render_snapshot(&mut app, 100, 36).contains("Keyboard Shortcuts"));

        // Compact terminal size edge case
        app.mode = AppMode::Normal;
        let _ = render_snapshot(&mut app, 40, 14);

        let _ = fs::remove_file(&path);
    }
}
