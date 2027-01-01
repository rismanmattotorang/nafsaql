//! The box a question is typed in: several lines, a cursor, and the questions sent before.

use crate::text::{cells, width};
use unicode_segmentation::UnicodeSegmentation;

/// Editable text with a cursor (a byte offset that always sits between two characters).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Composer {
    text: String,
    cursor: usize,
}

impl Composer {
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn cursor(&self) -> usize {
        self.cursor
    }
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
    pub fn is_blank(&self) -> bool {
        self.text.trim().is_empty()
    }

    /// Replaces the text; the cursor goes to the end.
    pub fn set(&mut self, text: &str) {
        self.text = text.replace("\r\n", "\n").replace('\r', "\n");
        self.cursor = self.text.len();
    }

    /// Empties the box and returns what it held.
    pub fn take(&mut self) -> String {
        self.cursor = 0;
        std::mem::take(&mut self.text)
    }

    pub fn insert_char(&mut self, c: char) {
        self.text.insert(self.cursor, c);
        self.cursor += c.len_utf8();
    }

    /// Inserts typed or pasted text. Line ends become `\n`; tabs become spaces; other control characters go.
    pub fn insert_str(&mut self, s: &str) {
        let s: String = s
            .replace("\r\n", "\n")
            .chars()
            .flat_map(|c| match c {
                '\r' | '\n' => vec!['\n'],
                '\t' => vec![' '; 4],
                c if c.is_control() => vec![],
                c => vec![c],
            })
            .collect();
        self.text.insert_str(self.cursor, &s);
        self.cursor += s.len();
    }

    fn prev_boundary(&self) -> usize {
        self.text[..self.cursor]
            .grapheme_indices(true)
            .next_back()
            .map(|(i, _)| i)
            .unwrap_or(0)
    }
    fn next_boundary(&self) -> usize {
        self.text[self.cursor..]
            .graphemes(true)
            .next()
            .map(|g| self.cursor + g.len())
            .unwrap_or(self.text.len())
    }

    pub fn left(&mut self) {
        self.cursor = self.prev_boundary();
    }
    pub fn right(&mut self) {
        self.cursor = self.next_boundary();
    }
    pub fn backspace(&mut self) {
        let p = self.prev_boundary();
        self.text.replace_range(p..self.cursor, "");
        self.cursor = p;
    }
    pub fn delete(&mut self) {
        let n = self.next_boundary();
        self.text.replace_range(self.cursor..n, "");
    }

    fn line_start(&self) -> usize {
        self.text[..self.cursor]
            .rfind('\n')
            .map(|i| i + 1)
            .unwrap_or(0)
    }
    fn line_end(&self) -> usize {
        self.text[self.cursor..]
            .find('\n')
            .map(|i| self.cursor + i)
            .unwrap_or(self.text.len())
    }
    pub fn home(&mut self) {
        self.cursor = self.line_start();
    }
    pub fn end(&mut self) {
        self.cursor = self.line_end();
    }

    fn word_left_pos(&self) -> usize {
        let before = &self.text[..self.cursor];
        let trimmed = before.trim_end_matches(|c: char| !c.is_alphanumeric());
        trimmed
            .char_indices()
            .rev()
            .find(|(_, c)| !c.is_alphanumeric())
            .map(|(i, c)| i + c.len_utf8())
            .unwrap_or(0)
    }
    fn word_right_pos(&self) -> usize {
        let after = &self.text[self.cursor..];
        let skipped = after.len()
            - after
                .trim_start_matches(|c: char| !c.is_alphanumeric())
                .len();
        let rest = &after[skipped..];
        self.cursor
            + skipped
            + rest
                .find(|c: char| !c.is_alphanumeric())
                .unwrap_or(rest.len())
    }
    pub fn word_left(&mut self) {
        self.cursor = self.word_left_pos();
    }
    pub fn word_right(&mut self) {
        self.cursor = self.word_right_pos();
    }
    pub fn delete_word_back(&mut self) {
        let p = self.word_left_pos();
        self.text.replace_range(p..self.cursor, "");
        self.cursor = p;
    }
    pub fn kill_to_start(&mut self) {
        let p = self.line_start();
        self.text.replace_range(p..self.cursor, "");
        self.cursor = p;
    }
    pub fn kill_to_end(&mut self) {
        let e = self.line_end();
        self.text.replace_range(self.cursor..e, "");
    }

    pub fn on_first_line(&self) -> bool {
        !self.text[..self.cursor].contains('\n')
    }
    pub fn on_last_line(&self) -> bool {
        !self.text[self.cursor..].contains('\n')
    }

    fn column(&self) -> usize {
        width(&self.text[self.line_start()..self.cursor])
    }
    fn at_column(&self, start: usize, end: usize, col: usize) -> usize {
        let mut w = 0;
        let mut pos = start;
        for (g, gw) in cells(&self.text[start..end]) {
            if w + gw > col {
                break;
            }
            w += gw;
            pos += g.len();
        }
        pos
    }
    /// Moves a line up, keeping the column. False when already on the first line.
    pub fn up(&mut self) -> bool {
        if self.on_first_line() {
            return false;
        }
        let col = self.column();
        let end = self.line_start() - 1;
        let start = self.text[..end].rfind('\n').map(|i| i + 1).unwrap_or(0);
        self.cursor = self.at_column(start, end, col);
        true
    }
    /// Moves a line down, keeping the column. False when already on the last line.
    pub fn down(&mut self) -> bool {
        if self.on_last_line() {
            return false;
        }
        let col = self.column();
        let start = self.line_end() + 1;
        let end = self.text[start..]
            .find('\n')
            .map(|i| start + i)
            .unwrap_or(self.text.len());
        self.cursor = self.at_column(start, end, col);
        true
    }

    /// The text as rows of at most `w` columns, and the row and column of the cursor. Long lines are cut where
    /// they reach the edge, so every character stays where the cursor arithmetic expects it.
    pub fn layout(&self, w: usize) -> (Vec<String>, (usize, usize)) {
        let w = w.max(2);
        let mut rows = Vec::new();
        let mut cursor = (0, 0);
        let mut offset = 0;
        for line in self.text.split('\n') {
            let mut row = String::new();
            let mut used = 0;
            let mut pos = offset;
            if self.cursor == pos {
                cursor = (rows.len(), 0);
            }
            for (g, gw) in cells(line) {
                if used + gw > w {
                    rows.push(std::mem::take(&mut row));
                    used = 0;
                    if self.cursor == pos {
                        cursor = (rows.len(), 0);
                    }
                }
                row.push_str(g);
                used += gw;
                pos += g.len();
                if self.cursor == pos {
                    cursor = (rows.len(), used);
                }
            }
            rows.push(row);
            offset += line.len() + 1;
        }
        // A cursor at the right edge of a full row is drawn at the start of the next one.
        if cursor.1 >= w {
            cursor = (cursor.0 + 1, 0);
            if cursor.0 >= rows.len() {
                rows.push(String::new());
            }
        }
        (rows, cursor)
    }
}

/// Questions sent earlier in this session; Up and Down walk through them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct History {
    entries: Vec<String>,
    pos: Option<usize>,
    draft: String,
}

impl History {
    pub fn push(&mut self, text: &str) {
        let t = text.trim();
        if !t.is_empty() && self.entries.last().map(String::as_str) != Some(t) {
            self.entries.push(t.to_string());
            if self.entries.len() > 200 {
                self.entries.remove(0);
            }
        }
        self.pos = None;
        self.draft.clear();
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn browsing(&self) -> bool {
        self.pos.is_some()
    }

    /// The entry before the one shown. `current` is what the box holds; it is kept to come back to.
    pub fn earlier(&mut self, current: &str) -> Option<&str> {
        let next = match self.pos {
            None if self.entries.is_empty() => return None,
            None => {
                self.draft = current.to_string();
                self.entries.len() - 1
            }
            Some(0) => return None,
            Some(p) => p - 1,
        };
        self.pos = Some(next);
        Some(&self.entries[next])
    }

    /// The entry after the one shown; past the newest it is the text that was being typed.
    pub fn later(&mut self) -> Option<&str> {
        let p = self.pos?;
        if p + 1 < self.entries.len() {
            self.pos = Some(p + 1);
            Some(&self.entries[p + 1])
        } else {
            self.pos = None;
            Some(&self.draft)
        }
    }

    /// Typing ends the walk.
    pub fn reset(&mut self) {
        self.pos = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(text: &str) -> Composer {
        let mut c = Composer::default();
        c.set(text);
        c
    }

    #[test]
    fn typing_and_deleting() {
        let mut c = Composer::default();
        for ch in "héllo".chars() {
            c.insert_char(ch);
        }
        c.left();
        c.left();
        c.backspace();
        assert_eq!(c.text(), "hélo");
        c.delete();
        assert_eq!(c.text(), "héo");
        c.home();
        c.delete();
        c.end();
        c.insert_str(" you\r\nthere\tx\x1b");
        assert_eq!(c.text(), "éo you\nthere    x");
    }

    #[test]
    fn cursor_moves_by_whole_characters() {
        let mut c = with("a👩‍👩‍👧e\u{301}日");
        c.left();
        assert_eq!(&c.text()[c.cursor()..], "日");
        c.left();
        assert_eq!(&c.text()[c.cursor()..], "e\u{301}日");
        c.left();
        assert_eq!(c.cursor(), 1);
        c.backspace();
        c.delete();
        assert_eq!(c.text(), "e\u{301}日");
    }

    #[test]
    fn words_and_kills() {
        let mut c = with("alpha beta  gamma");
        c.word_left();
        assert_eq!(&c.text()[c.cursor()..], "gamma");
        c.word_left();
        assert_eq!(&c.text()[c.cursor()..], "beta  gamma");
        c.word_right();
        assert_eq!(&c.text()[c.cursor()..], "  gamma");
        c.delete_word_back();
        assert_eq!(c.text(), "alpha   gamma");
        c.kill_to_end();
        assert_eq!(c.text(), "alpha ");
        c.kill_to_start();
        assert_eq!(c.text(), "");
    }

    #[test]
    fn up_and_down_keep_the_column() {
        let mut c = with("first line\nab\nthird line");
        assert!(c.on_last_line() && !c.on_first_line());
        assert!(c.up());
        assert_eq!(c.cursor(), "first line\nab".len());
        assert!(c.up());
        assert_eq!(c.cursor(), 2);
        assert!(!c.up());
        assert!(c.down() && c.down());
        assert_eq!(&c.text()[c.cursor()..], "ird line");
        assert!(!c.down());
    }

    #[test]
    fn layout_wraps_and_places_the_cursor() {
        let c = with("abcdef\nxy");
        let (rows, cur) = c.layout(4);
        assert_eq!(rows, vec!["abcd", "ef", "xy"]);
        assert_eq!(cur, (2, 2));
        let mut c = with("abcd");
        assert_eq!(
            c.layout(4),
            (vec!["abcd".to_string(), String::new()], (1, 0))
        );
        c.home();
        assert_eq!(c.layout(4).1, (0, 0));
        // Wide characters are never cut in half.
        let (rows, cur) = with("日本語").layout(5);
        assert_eq!(rows, vec!["日本", "語"]);
        assert_eq!(cur, (1, 2));
        assert_eq!(
            Composer::default().layout(10),
            (vec![String::new()], (0, 0))
        );
    }

    #[test]
    fn history_walks_back_and_returns_to_the_draft() {
        let mut h = History::default();
        assert_eq!(h.earlier("typing"), None);
        h.push("one");
        h.push("two");
        h.push("two");
        assert_eq!(h.len(), 2);
        assert_eq!(h.earlier("draft"), Some("two"));
        assert_eq!(h.earlier("two"), Some("one"));
        assert_eq!(h.earlier("one"), None);
        assert_eq!(h.later(), Some("two"));
        assert_eq!(h.later(), Some("draft"));
        assert_eq!(h.later(), None);
        assert!(!h.browsing());
    }
}
