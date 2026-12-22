//! Lightweight, zero-regex Markdown renderer targeting Ratatui [`Line`]s.
//!
//! [`render_markdown`] converts raw note text into width-wrapped, styled
//! terminal lines in two stages:
//!
//! 1. **Block pass**: Scans lines top-to-bottom for fenced code blocks
//!    (`` ```lang ... ``` ``), blank paragraph separators, unordered bullet
//!    items (`- ` / `* `), and regular paragraphs.
//! 2. **Inline pass ([`parse_inline`]) + styled word wrap ([`wrap_atoms`])**:
//!    Tokenizes each non-code line into [`StyledAtom`]s supporting:
//!    - Inline code (`` `code` ``)
//!    - Markdown links (`[label](https://...)`) and bare `http(s)://` URLs
//!    - Bold (`**text**`, `__text__`) and italic (`*text*`, `_text_`)
//!    - Inline `#tag` badges
//!
//! Because wrapping happens *after* inline styling using Unicode display widths
//! ([`unicode_width::UnicodeWidthChar`]), styles stay intact across line breaks
//! and cards know their exact rendered height before scrolling or blitting.

use crate::theme::Theme;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthChar;

/// An intermediate inline text fragment paired with its resolved [`Style`].
#[derive(Debug, Clone)]
struct StyledAtom {
    text: String,
    style: Style,
}

/// Render raw note Markdown into styled [`Line`]s wrapped to `max_width` cells.
///
/// Implementation details:
/// - `max_width` is clamped to at least `12` columns so degenerate narrow
///   viewports never loop infinitely or panic.
/// - Fenced code blocks are rendered with a vertical accent rail (`│ `) and
///   full-width `theme.code_bg` padding; long code lines are character-wrapped
///   via [`wrap_plain`].
/// - Bullet items render with a ` • ` prefix and a 3-column hanging indent on
///   wrapped continuation lines.
/// - Consecutive blank lines and trailing blank lines are collapsed so card
///   heights remain compact and predictable.
pub fn render_markdown(raw: &str, max_width: usize, theme: &Theme) -> Vec<Line<'static>> {
    let width = max_width.max(12);
    let mut out: Vec<Line<'static>> = Vec::new();
    let lines: Vec<&str> = raw.lines().collect();
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();

        // Fenced code block
        if let Some(rest) = trimmed.strip_prefix("```") {
            let lang = rest.trim();
            i += 1;
            let mut code_lines = Vec::new();
            while i < lines.len() {
                if lines[i].trim().starts_with("```") {
                    i += 1;
                    break;
                }
                code_lines.push(lines[i]);
                i += 1;
            }
            if !out.is_empty() && !line_is_blank(out.last()) {
                out.push(Line::from(""));
            }
            if !lang.is_empty() {
                let label = format!(" {lang} ");
                let pad_len = width.saturating_sub(label.len() + 2);
                out.push(Line::from(vec![
                    Span::styled("│ ", Style::default().fg(theme.border_pinned)),
                    Span::styled(
                        format!("{label}{}", " ".repeat(pad_len)),
                        Style::default()
                            .fg(theme.text_dim)
                            .bg(theme.code_bg)
                            .add_modifier(Modifier::ITALIC),
                    ),
                ]));
            }
            let code_inner_width = width.saturating_sub(3).max(8);
            if code_lines.is_empty() {
                out.push(Line::from(vec![
                    Span::styled("│ ", Style::default().fg(theme.border_pinned)),
                    Span::styled(
                        " ".repeat(code_inner_width),
                        Style::default().bg(theme.code_bg),
                    ),
                ]));
            } else {
                for cl in code_lines {
                    for chunk in wrap_plain(cl, code_inner_width) {
                        let used: usize = chunk.chars().map(char_w).sum();
                        let pad = code_inner_width.saturating_sub(used);
                        out.push(Line::from(vec![
                            Span::styled("│ ", Style::default().fg(theme.border_pinned)),
                            Span::styled(
                                format!(" {chunk}{}", " ".repeat(pad)),
                                Style::default().fg(theme.text).bg(theme.code_bg),
                            ),
                        ]));
                    }
                }
            }
            continue;
        }

        // Blank line -> paragraph separator (avoid consecutive blanks)
        if trimmed.is_empty() {
            if !out.is_empty() && !line_is_blank(out.last()) {
                out.push(Line::from(""));
            }
            i += 1;
            continue;
        }

        // Bullet list item (`- ` or `* `)
        if let Some(item_text) = parse_bullet(line) {
            let atoms = parse_inline(item_text, theme);
            let first_prefix = Span::styled(" • ", Style::default().fg(theme.accent));
            let cont_prefix = Span::raw("   ");
            let wrapped = wrap_atoms(&atoms, width, first_prefix, cont_prefix);
            out.extend(wrapped);
            i += 1;
            continue;
        }

        // Normal paragraph line
        let atoms = parse_inline(line, theme);
        let wrapped = wrap_atoms(&atoms, width, Span::raw(""), Span::raw(""));
        out.extend(wrapped);
        i += 1;
    }

    while line_is_blank(out.last()) {
        out.pop();
    }

    if out.is_empty() {
        out.push(Line::from(""));
    }

    out
}

/// Return `true` if `line` is `Some` and contains only empty spans.
fn line_is_blank(line: Option<&Line<'_>>) -> bool {
    match line {
        None => false,
        Some(l) => l.spans.iter().all(|s| s.content.is_empty()),
    }
}

/// Extract the item text of a Markdown unordered list item (`- ` or `* `).
fn parse_bullet(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    if let Some(rest) = trimmed.strip_prefix("- ") {
        Some(rest)
    } else if let Some(rest) = trimmed.strip_prefix("* ") {
        Some(rest)
    } else {
        None
    }
}

/// Display width of a single character in terminal cells.
fn char_w(ch: char) -> usize {
    UnicodeWidthChar::width(ch).unwrap_or(0)
}

/// Hard-wrap raw code text at character boundaries to fit within `max_width`.
fn wrap_plain(text: &str, max_width: usize) -> Vec<String> {
    if text.is_empty() {
        return vec![String::new()];
    }
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut w = 0;
    for ch in text.chars() {
        let cw = char_w(ch);
        if w + cw > max_width && !current.is_empty() {
            lines.push(std::mem::take(&mut current));
            w = 0;
        }
        current.push(ch);
        w += cw;
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

/// Single-pass left-to-right scanner for inline Markdown constructs.
///
/// Precedence order (highest first):
/// 1. Inline code (`` `...` ``) — suppresses formatting inside code spans
/// 2. Markdown links (`[label](https://...)`)
/// 3. Bare `http://` / `https://` URLs
/// 4. Bold (`**...**`, `__...__`)
/// 5. Italic (`*...*`, whitespace-delimited `_..._`)
/// 6. `#tags` (start of line, whitespace, or `(` prefix)
fn parse_inline(input: &str, theme: &Theme) -> Vec<StyledAtom> {
    let base = Style::default().fg(theme.text);
    let mut atoms: Vec<StyledAtom> = Vec::new();
    let mut buf = String::new();
    let chars: Vec<char> = input.chars().collect();
    let len = chars.len();
    let mut i = 0;

    let flush = |buf: &mut String, atoms: &mut Vec<StyledAtom>| {
        if !buf.is_empty() {
            atoms.push(StyledAtom {
                text: std::mem::take(buf),
                style: base,
            });
        }
    };

    while i < len {
        // 1. Inline code: `code`
        if chars[i] == '`'
            && let Some(end) = find_char(&chars, i + 1, '`')
            && end > i + 1
        {
            flush(&mut buf, &mut atoms);
            let code: String = chars[i + 1..end].iter().collect();
            atoms.push(StyledAtom {
                text: format!(" {code} "),
                style: Style::default()
                    .fg(theme.inline_code_fg)
                    .bg(theme.inline_code_bg),
            });
            i = end + 1;
            continue;
        }

        // 2. Markdown link: [label](https://...)
        if chars[i] == '['
            && let Some((label, next_i)) = parse_md_link(&chars, i)
        {
            flush(&mut buf, &mut atoms);
            atoms.push(StyledAtom {
                text: label,
                style: Style::default()
                    .fg(theme.link)
                    .add_modifier(Modifier::UNDERLINED),
            });
            i = next_i;
            continue;
        }

        // 3. Bare URL: http:// or https://
        if (i == 0 || chars[i - 1].is_whitespace() || chars[i - 1] == '(')
            && (starts_with_chars(&chars, i, "https://") || starts_with_chars(&chars, i, "http://"))
        {
            let mut end = i;
            while end < len && !chars[end].is_whitespace() && chars[end] != ')' {
                end += 1;
            }
            flush(&mut buf, &mut atoms);
            let url: String = chars[i..end].iter().collect();
            atoms.push(StyledAtom {
                text: url,
                style: Style::default()
                    .fg(theme.link)
                    .add_modifier(Modifier::UNDERLINED),
            });
            i = end;
            continue;
        }

        // 4. Bold: **text** or __text__
        if i + 1 < len
            && ((chars[i] == '*' && chars[i + 1] == '*')
                || (chars[i] == '_' && chars[i + 1] == '_'))
        {
            let delim = chars[i];
            if let Some(end) = find_double(&chars, i + 2, delim)
                && end > i + 2
            {
                flush(&mut buf, &mut atoms);
                let inner: String = chars[i + 2..end].iter().collect();
                atoms.push(StyledAtom {
                    text: inner,
                    style: Style::default()
                        .fg(theme.text_strong)
                        .add_modifier(Modifier::BOLD),
                });
                i = end + 2;
                continue;
            }
        }

        // 5. Italic: *text* or _text_
        if chars[i] == '*' || (chars[i] == '_' && (i == 0 || chars[i - 1].is_whitespace())) {
            let delim = chars[i];
            if let Some(end) = find_char(&chars, i + 1, delim)
                && end > i + 1
            {
                flush(&mut buf, &mut atoms);
                let inner: String = chars[i + 1..end].iter().collect();
                atoms.push(StyledAtom {
                    text: inner,
                    style: base.add_modifier(Modifier::ITALIC),
                });
                i = end + 1;
                continue;
            }
        }

        // 6. #tag highlight
        if chars[i] == '#'
            && (i == 0 || chars[i - 1].is_whitespace() || chars[i - 1] == '(')
            && i + 1 < len
            && chars[i + 1].is_ascii_alphanumeric()
        {
            let mut end = i + 2;
            while end < len
                && (chars[end].is_ascii_alphanumeric() || chars[end] == '_' || chars[end] == '-')
            {
                end += 1;
            }
            flush(&mut buf, &mut atoms);
            let tag: String = chars[i..end].iter().collect();
            atoms.push(StyledAtom {
                text: tag,
                style: Style::default()
                    .fg(theme.tag_fg)
                    .bg(theme.tag_bg)
                    .add_modifier(Modifier::BOLD),
            });
            i = end;
            continue;
        }

        buf.push(chars[i]);
        i += 1;
    }

    flush(&mut buf, &mut atoms);
    atoms
}

/// Find the first index `>= start` where `chars[idx] == target`.
fn find_char(chars: &[char], start: usize, target: char) -> Option<usize> {
    (start..chars.len()).find(|&idx| chars[idx] == target)
}

/// Find the first index `>= start` where two consecutive `target` chars occur.
fn find_double(chars: &[char], start: usize, target: char) -> Option<usize> {
    let mut i = start;
    while i + 1 < chars.len() {
        if chars[i] == target && chars[i + 1] == target {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Return `true` if `chars[start..]` starts with the characters of `needle`.
fn starts_with_chars(chars: &[char], start: usize, needle: &str) -> bool {
    for (idx, nc) in (start..).zip(needle.chars()) {
        if idx >= chars.len() || chars[idx] != nc {
            return false;
        }
    }
    true
}

/// Parse `[label](http(s)://...)` starting at `chars[start] == '['`.
///
/// Returns `(label, next_index_after_closing_paren)` on a valid HTTP(S) link.
fn parse_md_link(chars: &[char], start: usize) -> Option<(String, usize)> {
    let close_bracket = find_char(chars, start + 1, ']')?;
    if close_bracket == start + 1 {
        return None;
    }
    if close_bracket + 1 >= chars.len() || chars[close_bracket + 1] != '(' {
        return None;
    }
    let url_start = close_bracket + 2;
    if !(starts_with_chars(chars, url_start, "https://")
        || starts_with_chars(chars, url_start, "http://"))
    {
        return None;
    }
    let close_paren = find_char(chars, url_start, ')')?;
    if (url_start..close_paren).any(|idx| chars[idx].is_whitespace()) {
        return None;
    }
    let label: String = chars[start + 1..close_bracket].iter().collect();
    Some((label, close_paren + 1))
}

/// Word-wrap styled atoms into [`Line`]s with separate first-line and
/// continuation prefixes (enabling hanging indents for bullet items).
///
/// Atoms carrying a background fill (inline code and `#tag` badges) are kept
/// atomic whenever they fit on a fresh line so badges don't split awkwardly
/// mid-token; oversized tokens fall back to character-level splitting.
fn wrap_atoms(
    atoms: &[StyledAtom],
    max_width: usize,
    first_prefix: Span<'static>,
    cont_prefix: Span<'static>,
) -> Vec<Line<'static>> {
    // Tokenize atoms into whitespace / non-whitespace chunks while keeping styles.
    let mut tokens: Vec<StyledAtom> = Vec::new();
    for atom in atoms {
        // Keep badges (inline code / tags with background) atomic when possible
        if atom.style.bg.is_some() {
            tokens.push(atom.clone());
            continue;
        }
        let mut cur = String::new();
        let mut in_space = None;
        for ch in atom.text.chars() {
            let sp = ch.is_whitespace();
            if in_space == Some(sp) || in_space.is_none() {
                cur.push(ch);
                in_space = Some(sp);
            } else {
                tokens.push(StyledAtom {
                    text: std::mem::take(&mut cur),
                    style: atom.style,
                });
                cur.push(ch);
                in_space = Some(sp);
            }
        }
        if !cur.is_empty() {
            tokens.push(StyledAtom {
                text: cur,
                style: atom.style,
            });
        }
    }

    let first_pw: usize = first_prefix.content.chars().map(char_w).sum();
    let cont_pw: usize = cont_prefix.content.chars().map(char_w).sum();

    let mut result: Vec<Line<'static>> = Vec::new();
    let mut cur_spans: Vec<Span<'static>> = Vec::new();
    let mut cur_w = 0usize;

    let start_line = |is_first: bool, spans: &mut Vec<Span<'static>>, w: &mut usize| {
        spans.clear();
        if is_first {
            if !first_prefix.content.is_empty() {
                spans.push(first_prefix.clone());
            }
            *w = first_pw;
        } else {
            if !cont_prefix.content.is_empty() {
                spans.push(cont_prefix.clone());
            }
            *w = cont_pw;
        }
    };

    start_line(true, &mut cur_spans, &mut cur_w);

    for tok in tokens {
        let tok_w: usize = tok.text.chars().map(char_w).sum();
        let is_space = tok.text.chars().all(|c| c.is_whitespace());
        let line_prefix_w = if result.is_empty() { first_pw } else { cont_pw };

        if is_space && cur_w == line_prefix_w {
            // Skip leading whitespace on wrapped line
            continue;
        }

        if cur_w + tok_w <= max_width {
            cur_spans.push(Span::styled(tok.text, tok.style));
            cur_w += tok_w;
        } else if cur_w > line_prefix_w && tok_w <= max_width.saturating_sub(cont_pw) {
            // Wrap onto next line
            result.push(Line::from(std::mem::take(&mut cur_spans)));
            start_line(false, &mut cur_spans, &mut cur_w);
            if !is_space {
                cur_spans.push(Span::styled(tok.text, tok.style));
                cur_w += tok_w;
            }
        } else {
            // Token is longer than a single line; hard-split by character width
            for ch in tok.text.chars() {
                let cw = char_w(ch);
                if cur_w + cw > max_width && cur_w > line_prefix_w {
                    result.push(Line::from(std::mem::take(&mut cur_spans)));
                    start_line(false, &mut cur_spans, &mut cur_w);
                }
                cur_spans.push(Span::styled(ch.to_string(), tok.style));
                cur_w += cw;
            }
        }
    }

    if !cur_spans.is_empty() || result.is_empty() {
        result.push(Line::from(cur_spans));
    }

    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::ThemeMode;

    #[test]
    fn renders_markdown_blocks_and_tags() {
        let theme = Theme::for_mode(ThemeMode::Dark);
        let md = "Hello **world** with *italic*, `code`, [link](https://example.com), and #rust\n\
            - First bullet\n\
            - Second bullet\n\
            ```rust\n\
            let x = 1;\n\
            ```";
        let lines = render_markdown(md, 60, &theme);
        assert!(lines.len() >= 5);
        let joined: String = lines
            .iter()
            .map(|l| {
                l.spans
                    .iter()
                    .map(|s| s.content.as_ref())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(joined.contains("Hello world with italic,  code , link, and #rust"));
        assert!(joined.contains("• First bullet"));
        assert!(joined.contains("let x = 1;"));
    }
}
