//! Finding text. Small letters also find capital ones, but not the other way.

use crate::text::{Pos, Text};

pub struct Query {
    text: String,
    exact: bool,
}

/// Start, end, and whether the search went past the end of the text.
pub type Found = (Pos, Pos, bool);

impl Query {
    pub fn new(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            exact: text.chars().any(char::is_uppercase),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// The first match at or after a byte.
    pub fn first(&self, line: &str, from: usize) -> Option<(usize, usize)> {
        if self.is_empty() || from > line.len() {
            return None;
        }
        let rest = &line[from..];
        if self.exact {
            let at = from + rest.find(&self.text)?;
            return Some((at, at + self.text.len()));
        }
        if self.text.is_ascii() && rest.is_ascii() {
            let (query, rest) = (self.text.as_bytes(), rest.as_bytes());
            let first = [query[0], query[0].to_ascii_uppercase()];
            let mut at = 0;
            while let Some(next) = rest[at..].iter().position(|b| first.contains(b)) {
                at += next;
                let end = at + query.len();
                if rest.get(at..end)?.eq_ignore_ascii_case(query) {
                    return Some((from + at, from + end));
                }
                at += 1;
            }
            return None;
        }
        rest.char_indices()
            .find_map(|(at, _)| Some((from + at, from + at + self.length(&rest[at..])?)))
    }

    /// Length of the match that `text` starts with. Not always that of the query:
    /// some small letters have more bytes than the capital one.
    fn length(&self, text: &str) -> Option<usize> {
        let mut wanted = self.text.chars();
        for (at, c) in text.char_indices() {
            for small in c.to_lowercase() {
                if wanted.next() != Some(small) {
                    return None;
                }
            }
            if wanted.as_str().is_empty() {
                return Some(at + c.len_utf8());
            }
        }
        None
    }

    fn last(&self, line: &str, before: usize) -> Option<(usize, usize)> {
        let mut result = None;
        let mut from = 0;
        while let Some(found) = self.first(line, from).filter(|&(at, _)| at < before) {
            result = Some(found);
            from = found.1;
        }
        result
    }

    /// The next match that starts at `from` or later, or else from the top.
    pub fn next(&self, text: &Text, from: Pos) -> Option<Found> {
        for step in 0..=text.len() {
            let line = (from.line + step) % text.len();
            let col = if step == 0 { from.col } else { 0 };
            if let Some((start, end)) = self.first(text.line(line), col) {
                let again = from.line + step >= text.len();
                return Some((Pos::new(line, start), Pos::new(line, end), again));
            }
        }
        None
    }

    /// The match before `from`, or else from the end.
    pub fn previous(&self, text: &Text, from: Pos) -> Option<Found> {
        for step in 0..=text.len() {
            let line = (from.line + text.len() - step) % text.len();
            let before = if step == 0 { from.col } else { usize::MAX };
            if let Some((start, end)) = self.last(text.line(line), before) {
                return Some((Pos::new(line, start), Pos::new(line, end), step > from.line));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_letters_find_all_capital_ones_only_themselves() {
        let line = "İstanbul ŻÓŁĆ żółć Foo foo";
        let found = |query: &str| {
            let query = Query::new(query);
            let mut from = 0;
            let mut found = Vec::new();
            while let Some((start, end)) = query.first(line, from) {
                found.push(&line[start..end]);
                from = end;
            }
            found
        };
        assert_eq!(found("żółć"), ["ŻÓŁĆ", "żółć"]);
        assert_eq!(found("foo"), ["Foo", "foo"]);
        assert_eq!(found("Foo"), ["Foo"]);
        assert_eq!(found("stan"), ["stan"]);
        assert!(found("").is_empty());
        assert_eq!(Query::new("aab").first("xAaAB", 0), Some((2, 5)));
        assert_eq!(Query::new("abc").first("xab", 0), None);
    }

    #[test]
    fn goes_around_in_both_directions() {
        let text = Text::from_bytes(b"a b a\nb\na\n").unwrap();
        let query = Query::new("a");
        let mut at = Pos::default();
        let mut places = Vec::new();
        for _ in 0..4 {
            let (start, end, again) = query.next(&text, at).unwrap();
            places.push((start.line, start.col, again));
            at = end;
        }
        let expected = [(0, 0, false), (0, 4, false), (2, 0, false), (0, 0, true)];
        assert_eq!(places, expected);
        places.clear();
        at = Pos::new(0, 4);
        for _ in 0..3 {
            let (start, _, again) = query.previous(&text, at).unwrap();
            places.push((start.line, start.col, again));
            at = start;
        }
        assert_eq!(places, [(0, 0, false), (2, 0, true), (0, 4, false)]);
        assert_eq!(Query::new("x").next(&text, at), None);
        assert_eq!(Query::new("x").previous(&text, at), None);
        // The only match, seen from its own end.
        let one = Text::from_bytes(b"..x.").unwrap();
        let found = Query::new("x").next(&one, Pos::new(0, 3));
        assert_eq!(found, Some((Pos::new(0, 2), Pos::new(0, 3), true)));
    }
}
