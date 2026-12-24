//! Unicode-safe multi-line text editor buffer for note capture and inline edits.
//!
//! [`TextBuffer`] stores logical lines as a `Vec<String>` and tracks the caret
//! using `(row, col)` where `col` is a **character index** (not a UTF-8 byte
//! offset). Converting to byte offsets on demand via [`TextBuffer::byte_idx`]
//! guarantees that multi-byte UTF-8 characters (emoji, CJK, accented glyphs)
//! can never cause slice panics.
//!
//! Because terminal widgets have fixed widths, [`TextBuffer::visual_layout`]
//! computes soft-wrapped display lines using [`unicode_width::UnicodeWidthChar`]
//! and projects the logical `(row, col)` caret onto the exact visual
//! `(visual_row, visual_col)` cell coordinate expected by Ratatui's
//! `Frame::set_cursor_position`.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use drift_core::model::{char_count, word_count};
use unicode_width::UnicodeWidthChar;

/// Multi-line text buffer supporting Emacs/standard cursor navigation, word
/// deletion, and width-aware visual wrapping.
///
/// Invariants:
/// - `lines` is always non-empty (`lines.len() >= 1`).
/// - `row < lines.len()`.
/// - `col <= lines[row].chars().count()`.
#[derive(Debug, Clone)]
pub struct TextBuffer {
    lines: Vec<String>,
    row: usize,
    col: usize, // char index within lines[row]
}

impl Default for TextBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl TextBuffer {
    /// Create an empty single-line buffer with the cursor at `(0, 0)`.
    pub fn new() -> Self {
        Self {
            lines: vec![String::new()],
            row: 0,
            col: 0,
        }
    }

    /// Initialize a buffer from existing multi-line text, placing the cursor
    /// at the end of the final line (matching inline-edit UX).
    pub fn from_text(text: &str) -> Self {
        let mut lines: Vec<String> = text.split('\n').map(|s| s.to_string()).collect();
        if lines.is_empty() {
            lines.push(String::new());
        }
        let row = lines.len() - 1;
        let col = lines[row].chars().count();
        Self { lines, row, col }
    }

    /// Serialize all logical lines back into a single `\n`-delimited string.
    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    /// Return `true` when the buffer contains no characters at all.
    pub fn is_empty(&self) -> bool {
        self.lines.len() == 1 && self.lines[0].is_empty()
    }

    /// Reset the buffer to a single empty line with the cursor at `(0, 0)`.
    pub fn clear(&mut self) {
        self.lines = vec![String::new()];
        self.row = 0;
        self.col = 0;
    }

    /// Compute `(word_count, char_count)` across the entire buffer for live
    /// status metrics.
    pub fn words_and_chars(&self) -> (usize, usize) {
        let t = self.text();
        (word_count(&t), char_count(&t))
    }

    /// Convert a character index within `s` into its corresponding UTF-8 byte
    /// offset (or `s.len()` when `char_idx` is at/past the end of the string).
    fn byte_idx(s: &str, char_idx: usize) -> usize {
        s.char_indices()
            .nth(char_idx)
            .map(|(b, _)| b)
            .unwrap_or(s.len())
    }

    /// Insert `ch` at the current cursor position and advance `col` by 1.
    pub fn insert_char(&mut self, ch: char) {
        let b = Self::byte_idx(&self.lines[self.row], self.col);
        self.lines[self.row].insert(b, ch);
        self.col += 1;
    }

    /// Split the current line at the cursor, moving the suffix to a new line
    /// below and placing the cursor at column `0` of the new line.
    pub fn insert_newline(&mut self) {
        let b = Self::byte_idx(&self.lines[self.row], self.col);
        let tail = self.lines[self.row].split_off(b);
        self.row += 1;
        self.lines.insert(self.row, tail);
        self.col = 0;
    }

    /// Delete the character immediately before the cursor, or join the current
    /// line onto the end of the previous line when at column `0`.
    pub fn backspace(&mut self) {
        if self.col > 0 {
            let start = Self::byte_idx(&self.lines[self.row], self.col - 1);
            let end = Self::byte_idx(&self.lines[self.row], self.col);
            self.lines[self.row].replace_range(start..end, "");
            self.col -= 1;
        } else if self.row > 0 {
            let current = self.lines.remove(self.row);
            self.row -= 1;
            self.col = self.lines[self.row].chars().count();
            self.lines[self.row].push_str(&current);
        }
    }

    /// Delete the character under the cursor, or merge the following line into
    /// the current line when at the end of the line.
    pub fn delete(&mut self) {
        let line_len = self.lines[self.row].chars().count();
        if self.col < line_len {
            let start = Self::byte_idx(&self.lines[self.row], self.col);
            let end = Self::byte_idx(&self.lines[self.row], self.col + 1);
            self.lines[self.row].replace_range(start..end, "");
        } else if self.row + 1 < self.lines.len() {
            let next = self.lines.remove(self.row + 1);
            self.lines[self.row].push_str(&next);
        }
    }

    /// Move the cursor one character left, wrapping to the end of the previous
    /// line if already at column `0`.
    pub fn move_left(&mut self) {
        if self.col > 0 {
            self.col -= 1;
        } else if self.row > 0 {
            self.row -= 1;
            self.col = self.lines[self.row].chars().count();
        }
    }

    /// Move the cursor one character right, wrapping to column `0` of the next
    /// line if already at the end of the current line.
    pub fn move_right(&mut self) {
        let line_len = self.lines[self.row].chars().count();
        if self.col < line_len {
            self.col += 1;
        } else if self.row + 1 < self.lines.len() {
            self.row += 1;
            self.col = 0;
        }
    }

    /// Move the cursor up one logical line, clamping `col` to the target line's
    /// length.
    pub fn move_up(&mut self) {
        if self.row > 0 {
            self.row -= 1;
            let len = self.lines[self.row].chars().count();
            self.col = self.col.min(len);
        }
    }

    /// Move the cursor down one logical line, clamping `col` to the target
    /// line's length.
    pub fn move_down(&mut self) {
        if self.row + 1 < self.lines.len() {
            self.row += 1;
            let len = self.lines[self.row].chars().count();
            self.col = self.col.min(len);
        }
    }

    /// Move the cursor to the start of the current logical line (`Home` / `Ctrl+A`).
    pub fn move_home(&mut self) {
        self.col = 0;
    }

    /// Move the cursor to the end of the current logical line (`End` / `Ctrl+E`).
    pub fn move_end(&mut self) {
        self.col = self.lines[self.row].chars().count();
    }

    /// Delete from the cursor through the end of the current line (`Ctrl+K`).
    pub fn kill_to_end(&mut self) {
        let b = Self::byte_idx(&self.lines[self.row], self.col);
        self.lines[self.row].truncate(b);
    }

    /// Delete from the start of the current line up to the cursor (`Ctrl+U`).
    pub fn kill_to_start(&mut self) {
        let b = Self::byte_idx(&self.lines[self.row], self.col);
        self.lines[self.row].drain(..b);
        self.col = 0;
    }

    /// Delete the previous whitespace-delimited word (`Ctrl+W` / `Alt+Backspace`),
    /// or join with the previous line if at column `0`.
    pub fn delete_word_back(&mut self) {
        if self.col == 0 {
            self.backspace();
            return;
        }
        let chars: Vec<char> = self.lines[self.row].chars().collect();
        let mut target = self.col;
        while target > 0 && chars[target - 1].is_whitespace() {
            target -= 1;
        }
        while target > 0 && !chars[target - 1].is_whitespace() {
            target -= 1;
        }
        let start = Self::byte_idx(&self.lines[self.row], target);
        let end = Self::byte_idx(&self.lines[self.row], self.col);
        self.lines[self.row].replace_range(start..end, "");
        self.col = target;
    }

    /// Dispatch a terminal [`KeyEvent`] to the buffer's editing primitives.
    ///
    /// Supported bindings include arrow keys, `Home`/`End`, `Backspace`/`Delete`,
    /// `Tab` (inserts two spaces), `Enter` (newline when unmodified), and Emacs
    /// line-editing chords (`Ctrl+A`, `Ctrl+E`, `Ctrl+K`, `Ctrl+U`, `Ctrl+W`,
    /// `Alt+Backspace`). Returns `true` if the event was consumed.
    pub fn handle_key(&mut self, key: KeyEvent) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);

        match key.code {
            KeyCode::Char('a') if ctrl => {
                self.move_home();
                true
            }
            KeyCode::Char('e') if ctrl => {
                self.move_end();
                true
            }
            KeyCode::Char('k') if ctrl => {
                self.kill_to_end();
                true
            }
            KeyCode::Char('u') if ctrl => {
                self.kill_to_start();
                true
            }
            KeyCode::Char('w') if ctrl => {
                self.delete_word_back();
                true
            }
            KeyCode::Char(c) if !ctrl && !alt => {
                self.insert_char(c);
                true
            }
            KeyCode::Tab => {
                self.insert_char(' ');
                self.insert_char(' ');
                true
            }
            KeyCode::Enter if !ctrl && !alt => {
                self.insert_newline();
                true
            }
            KeyCode::Backspace => {
                if alt {
                    self.delete_word_back();
                } else {
                    self.backspace();
                }
                true
            }
            KeyCode::Delete => {
                self.delete();
                true
            }
            KeyCode::Left => {
                self.move_left();
                true
            }
            KeyCode::Right => {
                self.move_right();
                true
            }
            KeyCode::Up => {
                self.move_up();
                true
            }
            KeyCode::Down => {
                self.move_down();
                true
            }
            KeyCode::Home => {
                self.move_home();
                true
            }
            KeyCode::End => {
                self.move_end();
                true
            }
            _ => false,
        }
    }

    /// Soft-wrap all logical lines into display rows of at most `max_width`
    /// terminal cells, returning `(visual_lines, cursor_visual_row, cursor_visual_col)`.
    ///
    /// Character widths are measured with [`UnicodeWidthChar::width`] so wide
    /// glyphs (e.g., CJK or emoji) wrap accurately without overflowing box
    /// borders. When the cursor sits immediately after a character that filled
    /// the last cell of a row, an extra visual row is emitted so the terminal
    /// caret stays cleanly inside the viewport.
    pub fn visual_layout(&self, max_width: usize) -> (Vec<String>, usize, usize) {
        let width = max_width.max(1);
        let mut visual_lines = Vec::new();
        let mut cursor_vrow = 0;
        let mut cursor_vcol = 0;

        for (r_idx, line) in self.lines.iter().enumerate() {
            let mut cur = String::new();
            let mut cur_w = 0usize;
            let mut cursor_placed = false;

            for (c_idx, ch) in line.chars().enumerate() {
                if r_idx == self.row && c_idx == self.col && !cursor_placed {
                    cursor_vrow = visual_lines.len();
                    cursor_vcol = cur_w;
                    cursor_placed = true;
                }
                let cw = UnicodeWidthChar::width(ch).unwrap_or(0);
                if cur_w + cw > width && !cur.is_empty() {
                    visual_lines.push(std::mem::take(&mut cur));
                    cur_w = 0;
                    if r_idx == self.row && c_idx == self.col && cursor_placed {
                        cursor_vrow = visual_lines.len();
                        cursor_vcol = 0;
                    }
                }
                cur.push(ch);
                cur_w += cw;
            }

            if r_idx == self.row && !cursor_placed {
                cursor_vrow = visual_lines.len();
                cursor_vcol = cur_w.min(width.saturating_sub(1));
                if cur_w >= width {
                    visual_lines.push(std::mem::take(&mut cur));
                    cursor_vrow = visual_lines.len();
                    cursor_vcol = 0;
                }
            }

            visual_lines.push(cur);
        }

        if visual_lines.is_empty() {
            visual_lines.push(String::new());
        }

        (visual_lines, cursor_vrow, cursor_vcol)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multiline_editing_and_unicode() {
        let mut buf = TextBuffer::new();
        for ch in "Hello 🌍".chars() {
            buf.insert_char(ch);
        }
        buf.insert_newline();
        for ch in "Line 2".chars() {
            buf.insert_char(ch);
        }
        assert_eq!(buf.text(), "Hello 🌍\nLine 2");
        assert_eq!(buf.words_and_chars(), (4, 14));

        buf.move_home();
        buf.backspace();
        assert_eq!(buf.text(), "Hello 🌍Line 2");
    }
}
