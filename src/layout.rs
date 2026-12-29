//! Which part of the text is on screen, and where. Columns are screen cells.

use unicode_width::UnicodeWidthStr;

use crate::text::{Pos, Text, back, first_character, simple};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct View {
    pub width: usize,
    pub height: usize,
    pub tab: usize,
    pub wrap: bool,
    /// Start of the first row on screen.
    pub top: Pos,
    /// Columns scrolled to the right, without wrapping.
    pub left: usize,
}

/// Bytes and columns of the first character of `text`, which starts at column `x`.
pub fn measure(text: &str, x: usize, tab: usize) -> (usize, usize) {
    if text.as_bytes().first() == Some(&b'\t') {
        return (1, tab - x % tab);
    }
    if let Some(length) = simple(text) {
        return (length, 1);
    }
    let character = first_character(text);
    // Control characters and lonely accents are drawn as a sign.
    (character.len(), character.width().max(1))
}

fn is_simple(text: &str) -> bool {
    text.bytes().all(|b| matches!(b, b' '..=b'~'))
}

/// Columns from the start of a row to a place in it.
pub fn width_of(row: &str, tab: usize) -> usize {
    if is_simple(row) {
        return row.len();
    }
    let (mut at, mut x) = (0, 0);
    while at < row.len() {
        let (bytes, columns) = measure(&row[at..], x, tab);
        at += bytes;
        x += columns;
    }
    x
}

/// The place in a row that is at, or just before, a column.
pub fn at_column(row: &str, column: usize, tab: usize) -> usize {
    let (mut at, mut x) = (0, 0);
    while at < row.len() {
        let (bytes, columns) = measure(&row[at..], x, tab);
        if x + columns > column {
            break;
        }
        at += bytes;
        x += columns;
    }
    at
}

impl Default for View {
    fn default() -> Self {
        Self {
            width: 80,
            height: 24,
            tab: 4,
            wrap: false,
            top: Pos::default(),
            left: 0,
        }
    }
}

impl View {
    /// Where the rows of a line start.
    pub fn rows(&self, line: &str) -> Vec<usize> {
        if !self.wrap {
            return vec![0];
        }
        let width = self.width.max(1);
        if is_simple(line) {
            // A full last row is followed by an empty one, for the cursor.
            return (0..=line.len()).step_by(width).collect();
        }
        let mut starts = vec![0];
        let (mut at, mut x) = (0, 0);
        while at < line.len() {
            let (bytes, mut columns) = measure(&line[at..], x, self.tab);
            // A tab only fills up the row. Something else moves to the next one,
            // unless it is wider than the whole window.
            if line.as_bytes()[at] != b'\t' && x + columns > width && x > 0 {
                starts.push(at);
                (_, columns) = measure(&line[at..], 0, self.tab);
                x = 0;
            }
            x += columns;
            at += bytes;
            if x >= width {
                starts.push(at);
                x = 0;
            }
        }
        starts
    }

    /// The row that a place is in: start, end, and the last place that is still in
    /// it. The end of a wrapped row is the start of the next one.
    fn row_of(&self, line: &str, col: usize) -> (usize, usize, usize) {
        let rows = self.rows(line);
        let row = rows.partition_point(|&start| start <= col).max(1) - 1;
        match rows.get(row + 1) {
            Some(&end) => (rows[row], end, back(line, end)),
            None => (rows[row], line.len(), line.len()),
        }
    }

    /// Column of a place in its row.
    pub fn column(&self, text: &Text, at: Pos) -> usize {
        let line = text.line(at.line);
        let (start, _, _) = self.row_of(line, at.col);
        width_of(&line[start..at.col], self.tab)
    }

    /// Start of the row that is `by` rows further, or the last possible one.
    fn step(&self, text: &Text, from: Pos, by: isize) -> Pos {
        let mut line = from.line;
        let mut rows = self.rows(text.line(line));
        let mut row = rows.partition_point(|&start| start <= from.col).max(1) - 1;
        for _ in 0..by.unsigned_abs() {
            if by > 0 {
                if row + 1 < rows.len() {
                    row += 1;
                } else if line < text.last_line() {
                    line += 1;
                    rows = self.rows(text.line(line));
                    row = 0;
                } else {
                    break;
                }
            } else if row > 0 {
                row -= 1;
            } else if line > 0 {
                line -= 1;
                rows = self.rows(text.line(line));
                row = rows.len() - 1;
            } else {
                break;
            }
        }
        Pos::new(line, rows[row])
    }

    /// `by` rows up or down, as close to `column` as possible.
    pub fn vertical(&self, text: &Text, from: Pos, by: isize, column: usize) -> Pos {
        let current = self.step(text, from, 0);
        let target = self.step(text, from, by);
        if target == current && by != 0 {
            return if by < 0 { Pos::default() } else { text.end() };
        }
        let line = text.line(target.line);
        let (start, end, last) = self.row_of(line, target.col);
        let col = start + at_column(&line[start..end], column, self.tab);
        Pos::new(target.line, col.min(last))
    }

    pub fn scroll(&mut self, text: &Text, by: isize) {
        self.top = self.step(text, self.top, by);
    }

    pub fn shows(&self, text: &Text, at: Pos) -> bool {
        let last = self.step(text, self.top, self.height.max(1).cast_signed() - 1);
        (self.top..=last).contains(&self.step(text, at, 0))
    }

    /// Start of the row, or if already there of the line. That is first where the
    /// text starts, then really the start.
    pub fn home(&self, text: &Text, at: Pos) -> Pos {
        let line = text.line(at.line);
        let (start, _, _) = self.row_of(line, at.col);
        let indent = line.len() - line.trim_start().len();
        let col = if start > 0 && at.col != start {
            start
        } else if at.col == indent {
            0
        } else {
            indent
        };
        Pos::new(at.line, col)
    }

    /// End of the row, or if already there of the line.
    pub fn end(&self, text: &Text, at: Pos) -> Pos {
        let line = text.line(at.line);
        let (_, _, last) = self.row_of(line, at.col);
        Pos::new(at.line, if at.col == last { line.len() } else { last })
    }

    /// Scrolls until the cursor is on screen.
    pub fn follow(&mut self, text: &Text, cursor: Pos, center: bool) {
        let height = self.height.max(1);
        // The text or the window may have changed.
        self.top.line = self.top.line.min(text.last_line());
        self.top.col = self.top.col.min(text.line(self.top.line).len());
        self.top = self.step(text, self.top, 0);
        let row = self.step(text, cursor, 0);
        let last = || self.step(text, self.top, height.cast_signed() - 1);
        if row < self.top || row.line >= self.top.line + height || row > last() {
            let above = if center {
                height / 2
            } else if row < self.top {
                0
            } else {
                height - 1
            };
            self.top = self.step(text, row, -above.cast_signed());
        }
        self.follow_sideways(text, cursor);
    }

    fn follow_sideways(&mut self, text: &Text, cursor: Pos) {
        if self.wrap {
            self.left = 0;
            return;
        }
        let x = width_of(&text.line(cursor.line)[..cursor.col], self.tab);
        // The outer columns can hold a sign that the line goes on.
        let room = self.width.saturating_sub(2).max(1);
        if x < room {
            // Nothing to gain from being scrolled.
            if x <= self.left {
                self.left = 0;
            }
        } else if x <= self.left {
            self.left = x - room / 2;
        }
        if x > self.left + room {
            self.left = x - room + room / 4;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(content: &str) -> Text {
        Text::from_bytes(content.as_bytes()).unwrap()
    }

    fn view(width: usize, height: usize, wrap: bool) -> View {
        View {
            width,
            height,
            wrap,
            ..View::default()
        }
    }

    #[test]
    fn rows_of_wide_characters_and_tabs() {
        let v = view(5, 5, true);
        assert_eq!(v.rows(""), [0]);
        assert_eq!(v.rows("abcd"), [0]);
        assert_eq!(v.rows("abcde"), [0, 5], "room for the cursor");
        assert_eq!(v.rows("abcdefg"), [0, 5]);
        assert_eq!(v.rows("日本語"), [0, 6], "no half characters");
        assert_eq!(v.rows("ab\tcd\te"), [0, 4, 7]);
    }

    /// nano once hung here.
    #[test]
    fn everything_ends_in_tiny_windows() {
        let line = "\t日本\tab\u{301}\t\t👨‍👩‍👧x";
        for width in 1..12 {
            for tab in [1, 4, 8] {
                let mut v = view(width, 1, true);
                v.tab = tab;
                let rows = v.rows(line);
                assert!(rows.windows(2).all(|r| r[0] < r[1]), "{width} {rows:?}");
                assert!(rows.iter().all(|&r| line.is_char_boundary(r)));
            }
        }
    }

    #[test]
    fn up_and_down_visit_every_row_once() {
        let t = text("a long line that wraps\n\n日本語日本語\nend");
        for width in 2..30 {
            let v = view(width, 3, true);
            let total: usize = (0..t.len()).map(|l| v.rows(t.line(l)).len()).sum();
            for column in [0, 1, 5, 99] {
                let mut at = Pos::default();
                let mut stops = vec![at];
                while v.step(&t, at, 1) != v.step(&t, at, 0) {
                    let next = v.vertical(&t, at, 1, column);
                    assert!(next > at, "width {width} {at:?} {next:?}");
                    at = next;
                    stops.push(at);
                }
                assert_eq!(stops.len(), total, "width {width} column {column}");
                while stops.len() > 2 {
                    assert_eq!(stops.pop(), Some(at));
                    at = v.vertical(&t, at, -1, column);
                }
            }
        }
    }

    #[test]
    fn the_cursor_is_always_on_screen() {
        let t = text(&"0123456789\tabc 日本語\n".repeat(50));
        for wrap in [false, true] {
            for (width, height) in [(1, 1), (3, 2), (10, 5), (80, 24)] {
                let mut v = view(width, height, wrap);
                for line in [0, 49, 25, 26, 3, 50] {
                    for col in [0, t.line(line).len(), 5] {
                        let cursor = Pos::new(line, col.min(t.line(line).len()));
                        v.follow(&t, cursor, false);
                        let row = v.step(&t, cursor, 0);
                        let last = v.step(&t, v.top, height as isize - 1);
                        assert!(v.top <= row && row <= last);
                        let x = v.column(&t, cursor) - v.left;
                        assert!(width < 3 || x < width, "{width} {x} {v:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn survives_text_that_became_shorter() {
        let mut v = view(4, 3, true);
        v.top = Pos::new(40, 17);
        v.follow(&text("ż"), Pos::default(), false);
        assert_eq!(v.top, Pos::default());
        v.top = Pos::new(0, 1);
        v.follow(&text("żż"), Pos::default(), false);
    }
}
