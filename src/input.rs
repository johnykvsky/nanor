//! One line of editable text, for questions.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::text::{back, first_character};

#[derive(Debug, Clone, Default)]
pub struct Input {
    pub text: String,
    pub cursor: usize,
    /// The first letter typed replaces what is there.
    fresh: bool,
}

impl Input {
    pub fn new(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            cursor: text.len(),
            fresh: false,
        }
    }

    pub fn suggestion(text: &str) -> Self {
        Self {
            fresh: true,
            ..Self::new(text)
        }
    }

    pub fn insert(&mut self, text: &str) {
        if std::mem::take(&mut self.fresh) {
            *self = Self::default();
        }
        // A line break at the end often comes along when copying.
        let line = text.trim_end_matches(['\n', '\r']);
        for c in line.chars().filter(|c| !c.is_control() || *c == '\t') {
            self.text.insert(self.cursor, c);
            self.cursor += c.len_utf8();
        }
    }

    pub fn key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        match key.code {
            KeyCode::Char(c) if !ctrl && !alt => {
                self.insert(c.encode_utf8(&mut [0; 4]));
                return;
            }
            KeyCode::Char('u') if ctrl => {
                self.text.drain(..self.cursor);
                self.cursor = 0;
            }
            KeyCode::Backspace if self.cursor > 0 => {
                let start = back(&self.text, self.cursor);
                self.text.drain(start..self.cursor);
                self.cursor = start;
            }
            KeyCode::Delete => {
                let end = self.cursor + first_character(&self.text[self.cursor..]).len();
                self.text.drain(self.cursor..end);
            }
            KeyCode::Left if self.cursor > 0 => self.cursor = back(&self.text, self.cursor),
            KeyCode::Right => self.cursor += first_character(&self.text[self.cursor..]).len(),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.text.len(),
            _ => return,
        }
        self.fresh = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(input: &mut Input, code: KeyCode) {
        input.key(KeyEvent::new(code, KeyModifiers::NONE));
    }

    #[test]
    fn edits_whole_characters() {
        let mut input = Input::new("ne\u{301}ż");
        for code in [
            KeyCode::Right,
            KeyCode::Left,
            KeyCode::Backspace,
            KeyCode::Char('ó'),
        ] {
            press(&mut input, code);
        }
        assert_eq!(input.text, "nóż");
        for code in [
            KeyCode::Home,
            KeyCode::Backspace,
            KeyCode::Delete,
            KeyCode::Delete,
        ] {
            press(&mut input, code);
        }
        assert_eq!(input.text, "ż");
        press(&mut input, KeyCode::End);
        press(&mut input, KeyCode::Delete);
        assert_eq!(input.text, "ż");
    }

    #[test]
    fn a_suggestion_is_replaced_or_edited() {
        let mut input = Input::suggestion("old");
        input.insert("new\r\n");
        assert_eq!(input.text, "new");
        let mut input = Input::suggestion("old");
        press(&mut input, KeyCode::Left);
        press(&mut input, KeyCode::Char('x'));
        assert_eq!(input.text, "olxd");
    }
}
