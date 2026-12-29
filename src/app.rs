//! What every key does.

use std::path::{Path, PathBuf};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::config::Config;
use crate::document::{Caret, Document, Kind};
use crate::file::{self, Opened, Stamp};
use crate::input::Input;
use crate::layout::{View, width_of};
use crate::search::{Found, Query};
use crate::syntax::{Format, Highlighter};
use crate::text::{Pos, Text};
use crate::theme::Theme;

/// What the app cannot do itself.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Quit,
    Copy(String),
    /// Ask the system for its clipboard, then call `paste_clipboard`.
    Paste,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum After {
    Stay,
    Quit,
}

#[derive(Debug)]
pub enum Question {
    /// Save before quitting?
    Quit,
    /// Another program has changed the file.
    Changed(After),
    /// The new name is that of another file.
    Overwrite(PathBuf, After),
}

#[derive(Debug)]
pub enum Mode {
    Edit,
    /// The first line on screen.
    Help(usize),
    /// With the place to go back to.
    Find(Input, Caret),
    GoTo(Input),
    SaveAs(Input, After),
    Ask(Question),
}

#[derive(Debug)]
pub struct Message {
    pub text: String,
    pub is_error: bool,
}

pub struct App {
    pub document: Document,
    pub view: View,
    pub mode: Mode,
    pub message: Option<Message>,
    pub highlighter: Highlighter,
    pub path: Option<PathBuf>,
    pub config: Config,
    pub theme: Theme,
    /// Ctrl+H is the Backspace key of this terminal.
    pub backspace_is_ctrl_h: bool,
    stamp: Option<Stamp>,
    /// Column to return to when moving up and down across short lines.
    goal: Option<usize>,
    /// Show the cursor in the middle if it has to scroll.
    center: bool,
    last_search: String,
    /// If the system has no clipboard, or it does not work.
    copied: String,
    /// `copied` is a line that was copied without selecting it.
    copied_line: bool,
    is_rescued: bool,
}

impl App {
    pub fn new(path: Option<PathBuf>, opened: Opened, config: Config) -> Self {
        let format = Format::detect(path.as_deref(), opened.text.line(0));
        let mut app = Self {
            document: Document::new(opened.text),
            view: View {
                tab: config.tab_width.into(),
                wrap: config.wrap,
                ..View::default()
            },
            mode: Mode::Edit,
            message: None,
            highlighter: Highlighter::new(format),
            path,
            theme: config.theme(),
            backspace_is_ctrl_h: false,
            stamp: opened.stamp,
            goal: None,
            center: false,
            last_search: String::new(),
            copied: String::new(),
            copied_line: false,
            is_rescued: false,
            config,
        };
        app.set_format(format);
        if let Some(note) = opened.note {
            app.say(note);
        }
        app
    }

    fn set_format(&mut self, format: Format) {
        let format = if self.config.highlight {
            format
        } else {
            Format::Plain
        };
        self.highlighter = Highlighter::new(format);
    }

    pub fn say(&mut self, text: impl Into<String>) {
        self.message = Some(Message {
            text: text.into(),
            is_error: false,
        });
    }

    pub fn fail(&mut self, text: impl Into<String>) {
        self.message = Some(Message {
            text: text.into(),
            is_error: true,
        });
    }

    fn text(&self) -> &Text {
        &self.document.text
    }

    fn cursor(&self) -> Pos {
        self.document.caret.cursor
    }

    pub fn key(&mut self, key: KeyEvent) -> Option<Action> {
        self.message = None;
        let action = match std::mem::replace(&mut self.mode, Mode::Edit) {
            Mode::Edit => self.edit(key),
            Mode::Help(top) => {
                self.mode = match key.code {
                    KeyCode::Down => Mode::Help(top + 1),
                    KeyCode::Up => Mode::Help(top.saturating_sub(1)),
                    _ => Mode::Edit,
                };
                None
            }
            Mode::Find(input, start) => self.find(key, input, start),
            Mode::GoTo(mut input) => {
                match key.code {
                    KeyCode::Enter => self.go_to(&input.text),
                    KeyCode::Esc => {}
                    _ if is_quit(key) => {}
                    _ => {
                        input.key(key);
                        self.mode = Mode::GoTo(input);
                    }
                }
                None
            }
            Mode::SaveAs(mut input, after) => match key.code {
                KeyCode::Enter => self.save_as(&input.text, after),
                KeyCode::Esc => None,
                _ if is_quit(key) => None,
                _ => {
                    input.key(key);
                    self.mode = Mode::SaveAs(input, after);
                    None
                }
            },
            Mode::Ask(question) => self.answer(key, question),
        };
        self.follow();
        action
    }

    /// Scrolls to the cursor and forgets outdated colours.
    pub fn follow(&mut self) {
        if let Some(line) = self.document.take_touched() {
            self.highlighter.changed_from(line);
        }
        let center = std::mem::take(&mut self.center);
        let cursor = self.cursor();
        self.view.follow(&self.document.text, cursor, center);
    }

    fn answer(&mut self, key: KeyEvent, question: Question) -> Option<Action> {
        let plain = !key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        match (key.code, question) {
            (KeyCode::Esc, _) => None,
            (KeyCode::Char('y' | 'Y'), Question::Quit) if plain => self.save(After::Quit),
            (KeyCode::Char('n' | 'N'), Question::Quit) if plain => Some(Action::Quit),
            (KeyCode::Char('y' | 'Y'), Question::Changed(after)) if plain => {
                let path = self.path.clone()?;
                self.write(path, after)
            }
            (KeyCode::Char('y' | 'Y'), Question::Overwrite(path, after)) if plain => {
                self.write(path, after)
            }
            (KeyCode::Char('n' | 'N'), _) if plain => None,
            // Anything else is not an answer.
            (_, question) => {
                self.mode = Mode::Ask(question);
                None
            }
        }
    }

    fn edit(&mut self, key: KeyEvent) -> Option<Action> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let cursor = self.cursor();
        let goal = self.goal.take();
        let page = self.view.height.saturating_sub(1).max(1).cast_signed();
        match key.code {
            _ if is_quit(key) => {
                if !self.document.is_modified() {
                    return Some(Action::Quit);
                }
                self.mode = Mode::Ask(Question::Quit);
            }
            KeyCode::Char('h') if ctrl && self.backspace_is_ctrl_h => self.backspace(false),
            KeyCode::Char('h') if ctrl => self.backspace(true),
            KeyCode::Char(c) if ctrl && !alt => return self.command(c.to_ascii_lowercase()),
            KeyCode::Char(c) if !ctrl && !alt => {
                self.document
                    .insert(c.encode_utf8(&mut [0; 4]), Kind::Typing);
            }
            KeyCode::F(1) => self.mode = Mode::Help(0),
            KeyCode::F(2) => {
                self.view.wrap = !self.view.wrap;
                self.say(if self.view.wrap {
                    "Long lines are wrapped"
                } else {
                    "Long lines are not wrapped"
                });
            }
            KeyCode::F(3) => self.find_again(!shift),
            // How terminals without extensions send Shift+F3.
            KeyCode::F(15) => self.find_again(false),
            KeyCode::F(4) => self.config.line_numbers = !self.config.line_numbers,
            KeyCode::Esc => self.document.move_to(cursor, false),
            KeyCode::Enter => self.new_line(),
            KeyCode::Tab => self.tab(),
            KeyCode::BackTab => self.indent(false),
            KeyCode::Backspace => self.backspace(ctrl || alt),
            KeyCode::Delete => self.delete(ctrl || alt),
            KeyCode::Up if ctrl => self.scroll(-1),
            KeyCode::Down if ctrl => self.scroll(1),
            KeyCode::Up => self.vertical(-1, shift, goal),
            KeyCode::Down => self.vertical(1, shift, goal),
            KeyCode::PageUp => {
                self.view.scroll(&self.document.text, -page);
                self.vertical(-page, shift, goal);
            }
            KeyCode::PageDown => {
                self.view.scroll(&self.document.text, page);
                self.vertical(page, shift, goal);
            }
            _ => {
                let selection = self.document.selection().filter(|_| !shift && !ctrl);
                let to = match (key.code, selection) {
                    (KeyCode::Left, Some((start, _))) => start,
                    (KeyCode::Right, Some((_, end))) => end,
                    (KeyCode::Left, _) if ctrl => self.text().word_left(cursor),
                    (KeyCode::Right, _) if ctrl => self.text().word_right(cursor),
                    (KeyCode::Left, _) => self.text().left(cursor),
                    (KeyCode::Right, _) => self.text().right(cursor),
                    (KeyCode::Home, _) if ctrl => Pos::default(),
                    (KeyCode::End, _) if ctrl => self.text().end(),
                    (KeyCode::Home, _) => self.view.home(self.text(), cursor),
                    (KeyCode::End, _) => self.view.end(self.text(), cursor),
                    _ => return None,
                };
                self.document.move_to(to, shift);
            }
        }
        None
    }

    fn command(&mut self, letter: char) -> Option<Action> {
        match letter {
            's' => return self.save(After::Stay),
            'o' => {
                let name = self.path.as_deref().map(Path::to_string_lossy);
                // Not a suggestion: often only the end has to change.
                self.mode = Mode::SaveAs(Input::new(&name.unwrap_or_default()), After::Stay);
            }
            'c' | 'x' => return self.copy(letter == 'x'),
            'v' => return Some(Action::Paste),
            'z' if !self.document.undo() => self.say("Nothing to undo"),
            'y' if !self.document.redo() => self.say("Nothing to redo"),
            'a' => self.document.select(Pos::default(), self.text().end()),
            'f' => {
                let selected = self.document.selection();
                let query = match selected.filter(|(a, b)| a.line == b.line) {
                    Some((start, end)) => self.text().slice(start, end),
                    None => self.last_search.clone(),
                };
                self.mode = Mode::Find(Input::suggestion(&query), self.document.caret);
            }
            // Shift+F3 looks like an answer of the terminal in many of them.
            'n' => self.find_again(true),
            'p' => self.find_again(false),
            'g' => self.mode = Mode::GoTo(Input::default()),
            _ => {}
        }
        None
    }

    /// Text from the terminal, all at once. Never taken for keys.
    pub fn paste(&mut self, text: &str) {
        match &mut self.mode {
            Mode::Edit => {
                self.message = None;
                self.goal = None;
                // Terminals send `\r` for a line break.
                let text = text.replace("\r\n", "\n").replace('\r', "\n");
                self.document.insert(&text, Kind::Other);
            }
            Mode::Find(input, start) => {
                input.insert(text);
                let (query, from) = (input.text.clone(), *start);
                self.search_from(&query, from);
            }
            Mode::GoTo(input) | Mode::SaveAs(input, _) => input.insert(text),
            Mode::Ask(_) | Mode::Help(_) => {}
        }
        self.follow();
    }

    /// `None` if the system has no text: then what was copied here.
    pub fn paste_clipboard(&mut self, text: Option<String>) {
        let text = text.unwrap_or_else(|| self.copied.clone());
        if text.is_empty() {
            self.say("Nothing to paste. Try Ctrl+Shift+V for the clipboard of the terminal");
        } else if self.copied_line && text == self.copied && self.document.selection().is_none() {
            // Above this line, and the cursor stays where it is.
            let cursor = self.cursor();
            let start = Pos::new(cursor.line, 0);
            let caret = Caret {
                cursor: Pos::new(cursor.line + 1, cursor.col),
                anchor: None,
            };
            self.document.replace_many(&[(start, start, text)], caret);
            self.follow();
        } else {
            self.paste(&text);
        }
    }

    /// The selection, or the whole line without one.
    fn copy(&mut self, cut: bool) -> Option<Action> {
        let line = self.cursor().line;
        let selection = self.document.selection();
        self.copied_line = selection.is_none();
        let (start, end) = selection.unwrap_or_else(|| {
            let end = if line < self.text().last_line() {
                Pos::new(line + 1, 0)
            } else {
                self.text().end()
            };
            (Pos::new(line, 0), end)
        });
        let mut text = self.text().slice(start, end);
        if text.is_empty() {
            return None;
        }
        if cut {
            self.document.replace(start, end, "", Kind::Other);
        }
        if self.copied_line && !text.ends_with('\n') {
            text.push('\n');
        }
        self.copied.clone_from(&text);
        Some(Action::Copy(text))
    }

    fn backspace(&mut self, word: bool) {
        let cursor = self.cursor();
        let start = if word {
            self.text().word_left(cursor)
        } else {
            self.text().left(cursor)
        };
        let (start, end) = self.document.selection().unwrap_or((start, cursor));
        self.document.replace(start, end, "", Kind::Backspace);
    }

    fn delete(&mut self, word: bool) {
        let cursor = self.cursor();
        let end = if word {
            self.text().word_right(cursor)
        } else {
            self.text().right(cursor)
        };
        let (start, end) = self.document.selection().unwrap_or((cursor, end));
        self.document.replace(start, end, "", Kind::Delete);
    }

    fn new_line(&mut self) {
        let cursor = self.cursor();
        let (mut start, end) = self.document.selection().unwrap_or((cursor, cursor));
        let before = &self.text().line(start.line)[..start.col];
        let mut new = String::from("\n");
        if self.config.auto_indent {
            let text = before.trim_start_matches([' ', '\t']);
            new.push_str(&before[..before.len() - text.len()]);
            // No lines that consist only of spaces.
            if text.is_empty() {
                start.col = 0;
            }
        }
        self.document.replace(start, end, &new, Kind::Other);
    }

    /// Spaces for one level, or `None` for a tab. As in the rest of the file.
    fn level(&self) -> Option<usize> {
        let lines = (0..self.text().len().min(1000)).map(|l| self.text().line(l));
        for line in lines {
            if line.starts_with('\t') {
                return None;
            }
            let spaces = line.len() - line.trim_start_matches(' ').len();
            // One space is more likely part of a comment.
            if (2..=8).contains(&spaces) && spaces < line.len() {
                return Some(spaces);
            }
        }
        let name = self.path.as_deref().and_then(Path::file_name);
        if name.is_some_and(|n| n.eq_ignore_ascii_case("makefile")) {
            None
        } else if self.highlighter.format == Format::Yaml {
            // Tabs are not allowed there, and two spaces are usual.
            Some(2)
        } else {
            self.config.tab_spaces.then_some(self.view.tab)
        }
    }

    fn tab(&mut self) {
        if self
            .document
            .selection()
            .is_some_and(|(a, b)| a.line != b.line)
        {
            return self.indent(true);
        }
        let start = self
            .document
            .selection()
            .map_or(self.cursor(), |(start, _)| start);
        let column = width_of(&self.text().line(start.line)[..start.col], self.view.tab);
        let new = match self.level() {
            Some(spaces) => " ".repeat(spaces - column % spaces),
            None => "\t".to_owned(),
        };
        self.document.insert(&new, Kind::Typing);
    }

    fn indent(&mut self, more: bool) {
        let mut caret = self.document.caret;
        let (start, end) = self
            .document
            .selection()
            .unwrap_or((caret.cursor, caret.cursor));
        // Not a line that is only touched by the end of the selection.
        let last = end.line - usize::from(end.col == 0 && end.line > start.line);
        let level = self.level();
        let mut changes = Vec::new();
        for line in start.line..=last {
            let text = self.text().line(line);
            let at = Pos::new(line, 0);
            let mut ends = [Some(&mut caret.cursor), caret.anchor.as_mut()];
            let ends = ends.iter_mut().flatten().filter(|p| p.line == line);
            if more {
                if !text.is_empty() {
                    let new = level.map_or("\t".to_owned(), |n| " ".repeat(n));
                    ends.filter(|p| p.col > 0).for_each(|p| p.col += new.len());
                    changes.push((at, at, new));
                }
            } else {
                let spaces = text.len() - text.trim_start_matches(' ').len();
                let remove = if text.starts_with('\t') {
                    1
                } else {
                    spaces.min(level.unwrap_or(self.view.tab))
                };
                if remove > 0 {
                    ends.for_each(|p| p.col = p.col.saturating_sub(remove));
                    changes.push((at, Pos::new(line, remove), String::new()));
                }
            }
        }
        self.document.replace_many(&changes, caret);
    }

    fn vertical(&mut self, by: isize, select: bool, goal: Option<usize>) {
        let cursor = self.cursor();
        let column = goal.unwrap_or_else(|| self.view.column(self.text(), cursor));
        let to = self.view.vertical(self.text(), cursor, by, column);
        self.document.move_to(to, select);
        self.goal = Some(column);
    }

    /// Moves the text and leaves the cursor in its place as long as possible.
    fn scroll(&mut self, by: isize) {
        self.view.scroll(&self.document.text, by);
        if !self.view.shows(&self.document.text, self.cursor()) {
            self.vertical(by, false, None);
        }
    }

    fn find(&mut self, key: KeyEvent, mut input: Input, start: Caret) -> Option<Action> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        match key.code {
            KeyCode::Esc => self.document.caret = start,
            KeyCode::Enter => {
                self.last_search.clone_from(&input.text);
                // Nothing typed yet: search for the suggestion.
                if self.document.caret == start && !input.text.is_empty() {
                    self.find_again(true);
                }
            }
            _ if is_quit(key) => self.document.caret = start,
            KeyCode::Down | KeyCode::Up | KeyCode::F(3 | 15) | KeyCode::Char('f')
                if ctrl || !matches!(key.code, KeyCode::Char(_)) =>
            {
                self.last_search.clone_from(&input.text);
                let back = matches!(key.code, KeyCode::Up | KeyCode::F(15)) || shift;
                self.find_again(!back);
                self.mode = Mode::Find(input, start);
            }
            _ => {
                let before = input.text.clone();
                input.key(key);
                if input.text != before {
                    self.search_from(&input.text, start);
                }
                self.mode = Mode::Find(input, start);
            }
        }
        None
    }

    /// While typing: the first match from where the search started.
    fn search_from(&mut self, query: &str, start: Caret) {
        let from = start.anchor.map_or(start.cursor, |a| a.min(start.cursor));
        let query = Query::new(query);
        self.document.caret = start;
        if !query.is_empty() {
            let found = query.next(self.text(), from);
            self.show(found);
        }
    }

    fn find_again(&mut self, forward: bool) {
        let query = Query::new(&self.last_search);
        if query.is_empty() {
            return self.say("Nothing to search for yet. Ctrl+F starts a search");
        }
        let cursor = self.cursor();
        let (start, end) = self.document.selection().unwrap_or((cursor, cursor));
        let found = if forward {
            query.next(self.text(), end)
        } else {
            query.previous(self.text(), start)
        };
        let only = found.is_some_and(|(a, b, _)| (a, b) == (start, end));
        self.show(found);
        if only {
            self.say("This is the only match");
        }
    }

    fn show(&mut self, found: Option<Found>) {
        match found {
            Some((start, end, again)) => {
                self.document.select(start, end);
                self.center = true;
                if again {
                    self.say("Search went past the end and started again");
                }
            }
            None => self.fail("Not found"),
        }
    }

    /// `12`, `12:5`, or `-1` for the last line.
    pub fn go_to(&mut self, place: &str) {
        let mut parts = place.trim().splitn(2, [':', ',']);
        let line = parts.next().unwrap_or_default().trim();
        let character = parts.next().map_or(Ok(1), |c| c.trim().parse::<usize>());
        let (Ok(line), Ok(character)) = (line.parse::<isize>(), character) else {
            if !place.trim().is_empty() {
                self.fail(
                    "Not a line number. Examples: 12, 12:5 with column, -1 for the last line",
                );
            }
            return;
        };
        let line = if line < 0 {
            (self.text().line_count() + 1).saturating_sub(line.unsigned_abs())
        } else {
            line.unsigned_abs()
        };
        let to = self.text().place(line, character);
        self.document.move_to(to, false);
        self.center = true;
    }

    fn save(&mut self, after: After) -> Option<Action> {
        let Some(path) = self.path.clone() else {
            self.mode = Mode::SaveAs(Input::default(), after);
            return None;
        };
        let now = file::stamp(&path);
        if now.is_some() && now != self.stamp {
            self.mode = Mode::Ask(Question::Changed(after));
            return None;
        }
        if now.is_some() && !self.document.is_modified() {
            self.say("No changes to save");
            return (after == After::Quit).then_some(Action::Quit);
        }
        self.write(path, after)
    }

    fn save_as(&mut self, name: &str, after: After) -> Option<Action> {
        if name.is_empty() {
            return None;
        }
        let path = match name.strip_prefix("~/") {
            Some(rest) => std::env::home_dir().unwrap_or_default().join(rest),
            None => PathBuf::from(name),
        };
        if name.ends_with('/') || path.is_dir() {
            self.fail(format!("{name} is a folder"));
            self.mode = Mode::SaveAs(Input::new(name), after);
            return None;
        }
        // The name on screen may be an approximation of one that is not UTF-8.
        if let Some(current) = self.path.clone()
            && (current.to_string_lossy() == name || file::same_file(&current, &path))
        {
            return self.save(after);
        }
        if path.exists() {
            self.mode = Mode::Ask(Question::Overwrite(path, after));
            return None;
        }
        self.write(path, after)
    }

    fn write(&mut self, path: PathBuf, after: After) -> Option<Action> {
        match file::save(&path, &self.document.text.to_bytes()) {
            Ok(stamp) => {
                self.document.mark_saved();
                self.stamp = stamp;
                let count = self.text().line_count();
                let lines = if count == 1 { "line" } else { "lines" };
                self.say(format!("Saved {count} {lines}"));
                if self.path.as_deref() != Some(&path) {
                    self.set_format(Format::detect(Some(&path), self.text().line(0)));
                    self.path = Some(path);
                }
                (after == After::Quit).then_some(Action::Quit)
            }
            Err(e) => {
                self.fail(format!("Not saved. {}: {e}", path.display()));
                None
            }
        }
    }

    /// Keeps unsaved text when the program has to end. Only the first call counts.
    pub fn rescue(&mut self) -> Option<std::io::Result<PathBuf>> {
        if !self.document.is_modified() || std::mem::replace(&mut self.is_rescued, true) {
            return None;
        }
        Some(file::rescue(
            self.path.as_deref(),
            &self.document.text.to_bytes(),
        ))
    }
}

fn is_quit(key: KeyEvent) -> bool {
    key.code == KeyCode::F(10)
        || key.code == KeyCode::Char('q') && key.modifiers.contains(KeyModifiers::CONTROL)
}

#[cfg(test)]
mod tests;
