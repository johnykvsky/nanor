//! Text, cursor and selection, with undo. Knows nothing about the screen.

use crate::text::{Pos, Text, end_of};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Caret {
    pub cursor: Pos,
    /// The other end of the selection.
    pub anchor: Option<Pos>,
}

#[derive(Debug)]
struct Edit {
    at: Pos,
    removed: String,
    inserted: String,
}

/// Several keys of the same kind in a row are undone together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Typing,
    Backspace,
    Delete,
    /// Always on its own.
    Other,
}

#[derive(Debug)]
struct Step {
    edits: Vec<Edit>,
    kind: Kind,
    before: Caret,
    after: Caret,
}

#[derive(Debug, Default)]
pub struct Document {
    pub text: Text,
    pub caret: Caret,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// Length of `undo` when it was saved. `None`: cannot be reached any more.
    saved: Option<usize>,
    /// The cursor was moved: the next key starts a new step.
    sealed: bool,
    /// First line changed since the last look.
    touched: Option<usize>,
}

impl Document {
    pub fn new(text: Text) -> Self {
        Self {
            text,
            saved: Some(0),
            ..Self::default()
        }
    }

    pub fn is_modified(&self) -> bool {
        self.saved != Some(self.undo.len())
    }

    pub fn mark_saved(&mut self) {
        self.saved = Some(self.undo.len());
    }

    /// The text did not come from a file, for example from a pipe.
    pub fn mark_unsaved(&mut self) {
        self.saved = None;
    }

    pub fn take_touched(&mut self) -> Option<usize> {
        self.touched.take()
    }

    fn touch(&mut self, line: usize) {
        self.touched = Some(self.touched.map_or(line, |old| old.min(line)));
    }

    /// Start and end. `None` if nothing is selected.
    pub fn selection(&self) -> Option<(Pos, Pos)> {
        let Caret { cursor, anchor } = self.caret;
        let anchor = anchor.filter(|&a| a != cursor)?;
        Some((cursor.min(anchor), cursor.max(anchor)))
    }

    pub fn move_to(&mut self, to: Pos, select: bool) {
        self.sealed = true;
        self.caret.anchor = if select {
            self.caret.anchor.or(Some(self.caret.cursor))
        } else {
            None
        };
        self.caret.cursor = to;
    }

    pub fn select(&mut self, start: Pos, end: Pos) {
        self.sealed = true;
        self.caret = Caret {
            cursor: end,
            anchor: Some(start),
        };
    }

    /// Replaces the selection, or inserts at the cursor.
    pub fn insert(&mut self, text: &str, kind: Kind) {
        let cursor = self.caret.cursor;
        let (start, end) = self.selection().unwrap_or((cursor, cursor));
        self.replace(start, end, text, kind);
    }

    pub fn replace(&mut self, start: Pos, end: Pos, new: &str, kind: Kind) {
        let before = self.caret;
        if start == end && new.is_empty() {
            self.caret.anchor = None;
            return;
        }
        let removed = self.apply(start, end, new);
        self.caret = Caret {
            cursor: end_of(start, new),
            anchor: None,
        };
        let edit = Edit {
            at: start,
            removed,
            inserted: new.to_owned(),
        };
        self.remember(vec![edit], kind, before);
    }

    /// Several changes as one step. None may touch another one's line. `after`
    /// is where cursor and selection go.
    pub fn replace_many(&mut self, changes: &[(Pos, Pos, String)], after: Caret) {
        let before = self.caret;
        let mut edits = Vec::new();
        for (start, end, new) in changes {
            edits.push(Edit {
                at: *start,
                removed: self.apply(*start, *end, new),
                inserted: new.clone(),
            });
        }
        self.caret = after;
        if !edits.is_empty() {
            self.remember(edits, Kind::Other, before);
        }
    }

    fn apply(&mut self, start: Pos, end: Pos, new: &str) -> String {
        self.touch(start.line);
        self.text.swap(start, end, new)
    }

    fn remember(&mut self, mut edits: Vec<Edit>, kind: Kind, before: Caret) {
        self.redo.clear();
        if self.saved.is_some_and(|saved| saved > self.undo.len()) {
            self.saved = None;
        }
        let after = self.caret;
        // Never into the step that was saved, or undo could not come back to it.
        let may_join = !self.sealed && self.saved != Some(self.undo.len());
        self.sealed = false;
        if may_join
            && let Some(last) = self.undo.last_mut()
            && last.kind == kind
            && let ([old], [new]) = (last.edits.as_mut_slice(), edits.as_mut_slice())
            && join(old, new, kind)
        {
            last.after = after;
            return;
        }
        self.undo.push(Step {
            edits,
            kind,
            before,
            after,
        });
    }

    /// False if there is nothing to undo.
    pub fn undo(&mut self) -> bool {
        let Some(step) = self.undo.pop() else {
            return false;
        };
        for edit in step.edits.iter().rev() {
            self.apply(edit.at, end_of(edit.at, &edit.inserted), &edit.removed);
        }
        self.caret = step.before;
        self.sealed = true;
        self.redo.push(step);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(step) = self.redo.pop() else {
            return false;
        };
        for edit in &step.edits {
            self.apply(edit.at, end_of(edit.at, &edit.removed), &edit.inserted);
        }
        self.caret = step.after;
        self.sealed = true;
        self.undo.push(step);
        true
    }
}

/// Adds `new` to `old` if it continues it.
fn join(old: &mut Edit, new: &mut Edit, kind: Kind) -> bool {
    if kind != Kind::Typing && !(old.inserted.is_empty() && new.inserted.is_empty()) {
        return false;
    }
    match kind {
        Kind::Typing => {
            // Undo goes back word by word.
            let next_word = old.inserted.ends_with(char::is_whitespace)
                && !new.inserted.starts_with(char::is_whitespace);
            let continues = end_of(old.at, &old.inserted) == new.at;
            if next_word || !continues || !new.removed.is_empty() || new.inserted.contains('\n') {
                return false;
            }
            old.inserted.push_str(&new.inserted);
        }
        Kind::Backspace if end_of(new.at, &new.removed) == old.at => {
            old.at = new.at;
            new.removed.push_str(&old.removed);
            old.removed = std::mem::take(&mut new.removed);
        }
        Kind::Delete if new.at == old.at => old.removed.push_str(&new.removed),
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document(text: &str) -> Document {
        Document::new(Text::from_bytes(text.as_bytes()).unwrap())
    }

    fn content(document: &Document) -> String {
        String::from_utf8(document.text.to_bytes()).unwrap()
    }

    fn typing(document: &mut Document, text: &str) {
        for c in text.chars() {
            document.insert(&c.to_string(), Kind::Typing);
        }
    }

    #[test]
    fn undoes_word_by_word_and_back() {
        let mut d = document("");
        typing(&mut d, "one two  three");
        let mut seen = vec![content(&d)];
        while d.undo() {
            seen.push(content(&d));
        }
        assert_eq!(seen, ["one two  three\n", "one two  \n", "one \n", ""]);
        while d.redo() {}
        assert_eq!(content(&d), "one two  three\n");
        assert_eq!(d.caret.cursor, Pos::new(0, 14));
    }

    #[test]
    fn modified_follows_undo_past_the_save() {
        let mut d = document("x\n");
        assert!(!d.is_modified());
        typing(&mut d, "ab");
        d.mark_saved();
        assert!(!d.is_modified());
        // Without a break this would join the saved step.
        typing(&mut d, "c");
        assert!(d.is_modified());
        d.undo();
        assert!(!d.is_modified());
        assert_eq!(content(&d), "abx\n");
        d.undo();
        assert!(d.is_modified(), "older than the file");
        d.redo();
        assert!(!d.is_modified());
        d.undo();
        typing(&mut d, "z");
        assert!(d.is_modified());
        d.undo();
        assert!(d.is_modified(), "the saved text is gone for good");
    }

    #[test]
    fn deletions_join_only_in_a_row() {
        let mut d = document("abcdef\n");
        d.move_to(Pos::new(0, 4), false);
        for _ in 0..2 {
            let at = d.caret.cursor;
            d.replace(d.text.left(at), at, "", Kind::Backspace);
        }
        for _ in 0..2 {
            let at = d.caret.cursor;
            d.replace(at, d.text.right(at), "", Kind::Delete);
        }
        assert_eq!(content(&d), "ab\n");
        d.undo();
        assert_eq!(content(&d), "abef\n");
        d.undo();
        assert_eq!(content(&d), "abcdef\n");
        assert_eq!(d.caret.cursor, Pos::new(0, 4));
        assert!(!d.undo() && !d.is_modified());
    }

    #[test]
    fn typing_over_a_selection_brings_it_back() {
        let mut d = document("one\ntwo\n");
        d.select(Pos::new(0, 1), Pos::new(1, 2));
        typing(&mut d, "xy");
        assert_eq!(content(&d), "oxyo\n");
        d.undo();
        assert_eq!(content(&d), "one\ntwo\n");
        assert_eq!(d.selection(), Some((Pos::new(0, 1), Pos::new(1, 2))));
    }

    /// Random edits, all undone, all redone, compared with a plain string.
    #[test]
    fn random_edits_can_all_be_undone() {
        let mut seed = 7_u64;
        let mut random = |below: usize| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize % below
        };
        let mut d = document("zażółć\n日本 gęślą\n\njaźń\n");
        let start = content(&d);
        let kinds = [Kind::Typing, Kind::Backspace, Kind::Delete, Kind::Other];
        let mut history = vec![d.text.clone()];
        for _ in 0..2000 {
            let mut place = || {
                let line = random(d.text.len()) + 1;
                d.text.place(line, random(12))
            };
            let (a, b) = (place(), place());
            let (a, b) = (a.min(b), if random(3) == 0 { a.max(b) } else { a.min(b) });
            let new = ["", "x", "ż ", "\n", "a\nb\nc"][random(5)];
            d.replace(a, b, new, kinds[random(4)]);
            history.push(d.text.clone());
        }
        let end = d.text.clone();
        while d.undo() {
            assert!(history.contains(&d.text));
        }
        assert_eq!(content(&d), start);
        while d.redo() {}
        assert_eq!(d.text, end);
    }
}
