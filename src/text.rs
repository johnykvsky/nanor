//! The text as lines, and what is in the file but not in the lines.

use unicode_segmentation::UnicodeSegmentation;

/// A place between two characters. `col` counts bytes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pos {
    pub line: usize,
    pub col: usize,
}

impl Pos {
    pub fn new(line: usize, col: usize) -> Self {
        Self { line, col }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Text {
    /// Never empty. The last one is empty if the file ends with a line break.
    lines: Vec<String>,
    /// Every line ends with `\r\n`. In files that mix both, `\r` is a character.
    pub crlf: bool,
    /// The file starts with a byte order mark.
    pub bom: bool,
    /// Saving adds a missing line break at the end. Not for files that had none.
    pub final_newline: bool,
}

impl Default for Text {
    fn default() -> Self {
        Self {
            lines: vec![String::new()],
            crlf: false,
            bom: false,
            final_newline: true,
        }
    }
}

const BOM: &str = "\u{feff}";

impl Text {
    /// The error says where the text stops being UTF-8.
    pub fn from_bytes(data: &[u8]) -> Result<Self, String> {
        let all = std::str::from_utf8(data).map_err(|e| {
            let line = data[..e.valid_up_to()]
                .iter()
                .filter(|&&b| b == b'\n')
                .count();
            format!("not UTF-8 text (line {})", line + 1)
        })?;
        let content = all.strip_prefix(BOM).unwrap_or(all);
        let mut breaks = content.match_indices('\n').peekable();
        let crlf = breaks.peek().is_some()
            && breaks.all(|(at, _)| content.as_bytes()[..at].last() == Some(&b'\r'));
        let lines = content
            .split('\n')
            .map(|line| {
                let line = if crlf {
                    line.strip_suffix('\r').unwrap_or(line)
                } else {
                    line
                };
                line.to_owned()
            })
            .collect::<Vec<_>>();
        let mut text = Self {
            lines,
            crlf,
            bom: content.len() != all.len(),
            final_newline: content.is_empty() || content.ends_with('\n'),
        };
        // The `\r` of a last line without `\n` is not part of a line break.
        if crlf && content.ends_with('\r') && !text.final_newline {
            let last = text.last_line();
            text.lines[last].push('\r');
        }
        Ok(text)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let end = if self.crlf { "\r\n" } else { "\n" };
        let size: usize = self.lines.iter().map(|l| l.len() + end.len()).sum();
        let mut data = Vec::with_capacity(size + BOM.len());
        if self.bom {
            data.extend(BOM.as_bytes());
        }
        for (i, line) in self.lines.iter().enumerate() {
            if i > 0 {
                data.extend(end.as_bytes());
            }
            data.extend(line.as_bytes());
        }
        if self.final_newline && self.lines.last().is_some_and(|l| !l.is_empty()) {
            data.extend(end.as_bytes());
        }
        data
    }

    pub fn len(&self) -> usize {
        self.lines.len()
    }

    pub fn line(&self, line: usize) -> &str {
        self.lines.get(line).map_or("", String::as_str)
    }

    pub fn last_line(&self) -> usize {
        self.lines.len() - 1
    }

    pub fn end(&self) -> Pos {
        let line = self.last_line();
        Pos::new(line, self.lines[line].len())
    }

    /// As people count lines: a line break at the end does not start a new one.
    pub fn line_count(&self) -> usize {
        self.lines.len() - usize::from(self.lines.last().is_some_and(String::is_empty))
    }

    pub fn slice(&self, start: Pos, end: Pos) -> String {
        if start.line == end.line {
            return self.lines[start.line][start.col..end.col].to_owned();
        }
        let mut text = self.lines[start.line][start.col..].to_owned();
        for line in &self.lines[start.line + 1..end.line] {
            text.push('\n');
            text.push_str(line);
        }
        text.push('\n');
        text.push_str(&self.lines[end.line][..end.col]);
        text
    }

    /// The only way to change the text. Returns what was there before.
    pub fn swap(&mut self, start: Pos, end: Pos, new: &str) -> String {
        let old = self.slice(start, end);
        if start.line == end.line && !new.contains('\n') {
            self.lines[start.line].replace_range(start.col..end.col, new);
            return old;
        }
        let tail = self.lines[end.line].split_off(end.col);
        self.lines[start.line].truncate(start.col);
        let mut parts = new.split('\n');
        self.lines[start.line].push_str(parts.next().unwrap_or_default());
        let added = parts.map(str::to_owned);
        self.lines.splice(start.line + 1..=end.line, added);
        let last = start.line + new.matches('\n').count();
        self.lines[last].push_str(&tail);
        old
    }

    /// Start of the character before or after, also across lines.
    pub fn left(&self, at: Pos) -> Pos {
        if at.col > 0 {
            Pos::new(at.line, back(self.line(at.line), at.col))
        } else if at.line > 0 {
            Pos::new(at.line - 1, self.lines[at.line - 1].len())
        } else {
            at
        }
    }

    pub fn right(&self, at: Pos) -> Pos {
        let line = self.line(at.line);
        if at.col < line.len() {
            Pos::new(at.line, at.col + first_character(&line[at.col..]).len())
        } else if at.line < self.last_line() {
            Pos::new(at.line + 1, 0)
        } else {
            at
        }
    }

    /// Start of this word, or of the one before.
    pub fn word_left(&self, at: Pos) -> Pos {
        if at.col == 0 {
            return self.left(at);
        }
        let before = &self.line(at.line)[..at.col];
        let trimmed = before.trim_end();
        let kind = trimmed.chars().next_back().map(is_word);
        let word =
            trimmed.trim_end_matches(|c: char| !c.is_whitespace() && Some(is_word(c)) == kind);
        Pos::new(at.line, word.len())
    }

    /// Start of the next word.
    pub fn word_right(&self, at: Pos) -> Pos {
        let line = self.line(at.line);
        let rest = &line[at.col..];
        let Some(first) = rest.chars().next() else {
            return self.right(at);
        };
        let after = rest
            .trim_start_matches(|c: char| !c.is_whitespace() && is_word(c) == is_word(first))
            .trim_start();
        Pos::new(at.line, line.len() - after.len())
    }

    /// Line and character, counted from 1. Out of range means as far as possible.
    pub fn place(&self, line: usize, character: usize) -> Pos {
        let line = line.clamp(1, self.len()) - 1;
        let text = self.line(line);
        let col = text
            .grapheme_indices(true)
            .nth(character.saturating_sub(1))
            .map_or(text.len(), |(at, _)| at);
        Pos::new(line, col)
    }
}

/// Letters, digits and accents, which stay with their letter.
fn is_word(c: char) -> bool {
    use unicode_width::UnicodeWidthChar;
    c.is_alphanumeric() || c == '_' || c.width() == Some(0)
}

/// Where the last character before `at` starts.
pub fn back(line: &str, at: usize) -> usize {
    match line.as_bytes()[..at].last() {
        Some(b) if b.is_ascii() => at - 1,
        _ => at - line[..at].graphemes(true).next_back().map_or(0, str::len),
    }
}

/// Length of the first character if it is a common one, without anything that
/// could belong to it. Saves the slow way for most text in Latin letters.
pub fn simple(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let length = match bytes.first()? {
        b' '..=b'~' => 1,
        // Letters with accents, U+00C0 to U+02FF.
        0xc3..=0xcb => 2,
        _ => return None,
    };
    // Accents of their own start at U+0300.
    bytes
        .get(length)
        .is_none_or(|&b| b < 0xcc)
        .then_some(length)
}

/// Several `char`s can look like one: a letter with accents, or many emojis.
pub fn first_character(text: &str) -> &str {
    match simple(text) {
        Some(length) => &text[..length],
        None => text.graphemes(true).next().unwrap_or_default(),
    }
}

/// Where `text` ends if it is inserted at `at`.
pub fn end_of(at: Pos, text: &str) -> Pos {
    match text.rfind('\n') {
        Some(last) => Pos::new(at.line + text.matches('\n').count(), text.len() - last - 1),
        None => Pos::new(at.line, at.col + text.len()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unchanged_files_stay_the_same_byte_for_byte() {
        for data in [
            "",
            "a",
            "a\n",
            "a\r\nb\r\n",
            "a\r\nb",
            "a\r\nb\nc\r\n",
            "\r",
            "a\rb\n",
            "\n\n",
            "\r\n",
            "\u{feff}a\n",
            "\u{feff}",
            "a\r\r\nb\r\r\n",
            "a\r\nb\r",
            "x\0y\n",
        ] {
            let text = Text::from_bytes(data.as_bytes()).unwrap();
            assert_eq!(text.to_bytes(), data.as_bytes(), "{data:?}");
        }
        assert!(Text::from_bytes(b"a\r\nb\r\n").unwrap().crlf);
        assert!(!Text::from_bytes(b"a\r\nb\n").unwrap().crlf);
    }

    #[test]
    fn other_encodings_are_refused() {
        let error = Text::from_bytes(b"one\ntwo\ncaf\xe9\n").unwrap_err();
        assert!(error.contains("line 3"), "{error}");
        assert!(Text::from_bytes(b"\xff\xfea\0").is_err());
    }

    #[test]
    fn new_text_ends_with_a_line_break() {
        let mut text = Text::default();
        assert_eq!(text.to_bytes(), b"");
        text.swap(Pos::default(), Pos::default(), "a\nb");
        assert_eq!(text.to_bytes(), b"a\nb\n");
        assert_eq!((text.len(), text.line_count()), (2, 2));
    }

    #[test]
    fn replaces_and_goes_back() {
        let original = Text::from_bytes("one\ntwo\nthree\n".as_bytes()).unwrap();
        let places = [(0, 0), (0, 3), (1, 1), (2, 5), (3, 0)].map(|(l, c)| Pos::new(l, c));
        for (i, &start) in places.iter().enumerate() {
            for &end in &places[i..] {
                for new in ["", "x", "\n", "x\ny", "\n\nlast"] {
                    let mut text = original.clone();
                    let old = text.swap(start, end, new);
                    assert_eq!(text.slice(start, end_of(start, new)), new);
                    text.swap(start, end_of(start, new), &old);
                    assert_eq!(text, original);
                }
            }
        }
    }

    #[test]
    fn moves_by_what_looks_like_one_character() {
        let line = "e\u{301}👨‍👩‍👧日\tz";
        let text = Text::from_bytes(line.as_bytes()).unwrap();
        let mut stops = vec![Pos::default()];
        while *stops.last().unwrap() != text.end() {
            stops.push(text.right(*stops.last().unwrap()));
        }
        assert_eq!(stops.len(), 6);
        while let Some(at) = stops.pop() {
            let left = stops.last().copied().unwrap_or_default();
            assert_eq!(text.left(at), left);
        }
    }

    #[test]
    fn the_quick_way_gives_the_same() {
        use unicode_width::UnicodeWidthStr;
        for c in ('\0'..='\u{2ff}').chain(['\u{301}', '\u{200d}', '日', '👍']) {
            for next in ["", "a", "ż", "\u{301}", "\u{200d}", "日", "\t"] {
                let text = format!("{c}{next}");
                if let Some(length) = simple(&text) {
                    let slow = text.graphemes(true).next().unwrap();
                    assert_eq!((length, slow.width()), (slow.len(), 1), "{text:?}");
                }
            }
        }
    }

    #[test]
    fn moves_by_words() {
        let text = Text::from_bytes("  foo_1 += zażółć;\nnext".as_bytes()).unwrap();
        let mut at = Pos::default();
        let mut stops = Vec::new();
        while at != text.end() {
            at = text.word_right(at);
            stops.push((at.line, at.col));
        }
        let semicolon = "  foo_1 += zażółć".len();
        let right = [
            (0, 2),
            (0, 8),
            (0, 11),
            (0, semicolon),
            (0, semicolon + 1),
            (1, 0),
            (1, 4),
        ];
        assert_eq!(stops, right);
        let mut stops = Vec::new();
        while at != Pos::default() {
            at = text.word_left(at);
            stops.push((at.line, at.col));
        }
        let left = [
            (1, 0),
            (0, semicolon + 1),
            (0, semicolon),
            (0, 11),
            (0, 8),
            (0, 2),
            (0, 0),
        ];
        assert_eq!(stops, left);
    }

    #[test]
    fn places() {
        let text = Text::from_bytes("żółw\nb\n".as_bytes()).unwrap();
        assert_eq!(text.place(1, 3), Pos::new(0, 4));
        assert_eq!(text.place(0, 0), Pos::default());
        assert_eq!(text.place(99, 99), Pos::new(2, 0));
        assert_eq!(text.place(1, 99), Pos::new(0, 7));
    }
}
