//! Drawing.

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use unicode_width::UnicodeWidthStr;

use crate::app::{App, Mode, Question};
use crate::layout::{View, at_column, measure, width_of};
use crate::search::Query;
use crate::syntax::Spans;
use crate::text::{Pos, first_character};

pub const HELP: &[(&str, &str)] = &[
    ("Ctrl+S", "Save"),
    ("Ctrl+O", "Save under another name"),
    ("Ctrl+Q, F10", "Quit"),
    ("Ctrl+Z, Ctrl+Y", "Undo, redo"),
    ("Shift+arrows", "Select. Ctrl+A selects everything"),
    (
        "Ctrl+X, C, V",
        "Cut, copy, paste. Without a selection: the line",
    ),
    ("Ctrl+F", "Find. Up and Down: other matches, Esc: back"),
    ("Ctrl+N or F3, Ctrl+P", "Next and previous match"),
    ("Ctrl+G", "Go to a line: 12, 12:5, or -1 for the last"),
    ("Tab, Shift+Tab", "Indent the selected lines more or less"),
    ("Ctrl+Left, Right", "Move by words"),
    ("Ctrl+Backspace, Del", "Delete a word"),
    ("Ctrl+Up, Down", "Scroll"),
    ("Ctrl+Home, End", "Start and end of the text"),
    ("F2", "Wrap long lines"),
    ("F4", "Line numbers"),
];

const HINTS: &str = " Ctrl+S Save  Ctrl+Q Quit  Ctrl+F Find  Ctrl+Z Undo  F1 Help";

const VERSION: &str = concat!("nanorust ", env!("CARGO_PKG_VERSION"));

/// The version is at the right, if there is room for it.
fn hints(width: usize) -> String {
    let room = width.saturating_sub(HINTS.len() + 1);
    if room < VERSION.len() + 2 {
        return HINTS.to_owned();
    }
    format!("{HINTS}{VERSION:>room$}")
}

pub fn draw(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    if area.is_empty() {
        return;
    }
    let buffer = frame.buffer_mut();
    let row = |y, height| Rect { y, height, ..area };
    // In tiny windows the text comes first, then questions, then the rest.
    let (bottom, cursor) = bottom(app, area.width.into());
    let asks = !matches!(app.mode, Mode::Edit | Mode::Help(_));
    let least = if asks { 0 } else { 1 };
    let bottom_height = to_u16(bottom.len()).min(area.height.saturating_sub(1).max(1 - least));
    let top_height = u16::from(area.height > bottom_height + 1);
    let middle = row(top_height, area.height - top_height - bottom_height);
    if let Mode::Help(top) = app.mode {
        help(buffer, middle, app, top);
    } else {
        let place = text(buffer, middle, app);
        if let Some(place) = place.filter(|_| cursor.is_none()) {
            frame.set_cursor_position(place);
        }
    }
    let buffer = frame.buffer_mut();
    if top_height > 0 {
        title(buffer, row(0, 1), app);
    }
    let start = area.height - bottom_height;
    for (y, (line, style)) in (start..area.height).zip(&bottom) {
        buffer.set_stringn(0, y, line, area.width.into(), *style);
    }
    if let Some(x) = cursor.filter(|_| bottom_height > 0) {
        frame.set_cursor_position((to_u16(x).min(area.width - 1), start));
    }
}

fn to_u16(n: usize) -> u16 {
    u16::try_from(n).unwrap_or(u16::MAX)
}

/// Without what could confuse the terminal, such as line breaks in file names.
fn printable(text: &str) -> String {
    let safe = |c: char| if c.is_control() { '?' } else { c };
    text.chars().map(safe).collect()
}

/// The last part that fits, because that one tells more about a path.
fn fit_end(text: &str, width: usize) -> String {
    if text.width() <= width {
        return text.to_owned();
    }
    let starts = text.char_indices().map(|(at, _)| at).chain([text.len()]);
    let mut ends = starts.map(|at| &text[at..]);
    let end = ends.find(|t| t.width() < width).unwrap_or_default();
    if width == 0 {
        String::new()
    } else {
        format!("…{end}")
    }
}

fn title(buffer: &mut Buffer, area: Rect, app: &App) {
    let width = usize::from(area.width);
    let text = &app.document.text;
    let cursor = app.document.caret.cursor;
    let character = 1 + characters(&text.line(cursor.line)[..cursor.col]);
    let mut right = String::new();
    for (part, shown) in [
        (app.highlighter.format.name(), true),
        ("CRLF", text.crlf),
        ("BOM", text.bom),
    ] {
        if shown && !part.is_empty() {
            right.push_str(part);
            right.push_str("  ");
        }
    }
    right.push_str(&format!("{}:{character} ", cursor.line + 1));
    if right.width() + 12 > width {
        right.clear();
    }
    let mark = if app.document.is_modified() { " *" } else { "" };
    let name = match &app.path {
        Some(path) => printable(&path.to_string_lossy()),
        None => "New text".to_owned(),
    };
    let room = width.saturating_sub(right.width() + mark.len() + 2);
    let style = app.theme.strip();
    buffer.set_style(area, style);
    let left = format!(" {}{mark}", fit_end(&name, room));
    buffer.set_stringn(0, area.y, left, width, style);
    buffer.set_string(area.width - to_u16(right.width()), area.y, right, style);
}

fn characters(mut text: &str) -> usize {
    if text.is_ascii() {
        return text.len();
    }
    let mut count = 0;
    while !text.is_empty() {
        text = &text[first_character(text).len()..];
        count += 1;
    }
    count
}

/// Questions, messages or hints, and where the cursor is in a question.
fn bottom(app: &App, width: usize) -> (Vec<(String, Style)>, Option<usize>) {
    let hint = Style::new().fg(app.theme.hint);
    let error = Style::new().fg(app.theme.error);
    let strong = Style::new().bold();
    let wrapped = |text: &str, style: Style| {
        let text = printable(text);
        let view = View {
            width,
            wrap: true,
            ..View::default()
        };
        let starts = view.rows(&text);
        let ends = starts.iter().skip(1).copied().chain([text.len()]);
        let rows = starts
            .iter()
            .zip(ends)
            .map(|(&a, b)| (text[a..b].to_owned(), style));
        rows.collect::<Vec<_>>()
    };
    let (label, input) = match &app.mode {
        Mode::Ask(question) => {
            let text = match question {
                Question::Quit => "Save the changes?".to_owned(),
                Question::Changed(_) => {
                    "Another program has changed this file. Overwrite it?".to_owned()
                }
                Question::Overwrite(path, _) => {
                    format!("{} exists already. Overwrite it?", path.display())
                }
            };
            let lines = wrapped(&format!(" {text}  y yes  n no  Esc cancel"), strong);
            return (lines, Some(width));
        }
        Mode::Edit => {
            let lines = match &app.message {
                Some(m) => wrapped(
                    &format!(" {}", m.text),
                    if m.is_error { error } else { strong },
                ),
                None => vec![(hints(width), hint)],
            };
            return (lines, None);
        }
        Mode::Help(_) => return (vec![(" Any key closes this".to_owned(), hint)], None),
        Mode::Find(input, _) => (" Find: ", input),
        Mode::GoTo(input) => (" Go to line: ", input),
        Mode::SaveAs(input, _) => (" Save as: ", input),
    };
    let label = if label.len() + 5 > width { "" } else { label };
    let room = width.saturating_sub(label.len() + 1);
    let before = printable(&input.text[..input.cursor]);
    let before = fit_end(&before, room);
    let cursor = label.len() + before.width();
    let after = printable(&input.text[input.cursor..]);
    let mut lines = vec![(format!("{label}{before}{after}"), strong)];
    if let Some(m) = &app.message {
        lines.extend(wrapped(
            &format!(" {}", m.text),
            if m.is_error { error } else { hint },
        ));
    }
    (lines, Some(cursor))
}

fn help(buffer: &mut Buffer, area: Rect, app: &mut App, top: usize) {
    let height = usize::from(area.height);
    let title = VERSION.to_owned();
    let mut lines = vec![(title, String::new()), Default::default()];
    lines.extend(
        HELP.iter()
            .map(|&(key, what)| (key.to_owned(), what.to_owned())),
    );
    let top = top.min(lines.len().saturating_sub(height));
    app.mode = Mode::Help(top);
    let keys = Style::new().fg(app.theme.key);
    for (y, (key, what)) in (area.y..area.bottom()).zip(&lines[top..]) {
        let width = usize::from(area.width);
        buffer.set_stringn(0, y, format!(" {key}"), width, keys);
        if width > 24 {
            buffer.set_stringn(24, y, what, width - 24, Style::new());
        }
    }
}

/// Returns where the cursor is.
fn text(buffer: &mut Buffer, area: Rect, app: &mut App) -> Option<(u16, u16)> {
    if area.is_empty() {
        return None;
    }
    let digits = app.document.text.len().to_string().len();
    let numbers = app.config.line_numbers && usize::from(area.width) >= 4 * (digits + 2);
    let margin = if numbers { to_u16(digits + 2) } else { 0 };
    app.view.width = usize::from(area.width - margin);
    app.view.height = area.height.into();
    app.follow();

    let (view, document) = (app.view, &app.document);
    let height = usize::from(area.height);
    let colors = app.highlighter.lines(&document.text, view.top.line, height);
    let query = match &app.mode {
        Mode::Find(input, _) => Query::new(&input.text),
        _ => Query::new(""),
    };
    let area = Rect {
        x: margin,
        width: area.width - margin,
        ..area
    };
    let mut y = area.y;
    for (number, spans) in (view.top.line..document.text.len()).zip(colors) {
        let line = document.text.line(number);
        let starts = view.rows(line);
        for (i, &start) in starts.iter().enumerate() {
            if number == view.top.line && start < view.top.col {
                continue;
            }
            if y >= area.bottom() {
                break;
            }
            if numbers && i == 0 {
                let label = format!("{:>digits$}", number + 1);
                buffer.set_string(1, y, label, Style::new().fg(app.theme.line_number));
            }
            let row = Row {
                line,
                number,
                start,
                end: starts.get(i + 1).copied().unwrap_or(line.len()),
                is_last: i + 1 == starts.len(),
            };
            row.draw(
                buffer,
                Rect {
                    y,
                    height: 1,
                    ..area
                },
                app,
                &spans,
                &query,
            );
            y += 1;
        }
    }
    let cursor = document.caret.cursor;
    let x = view
        .column(&document.text, cursor)
        .saturating_sub(view.left);
    let y = rows_between(app, cursor);
    // Behind the last column only in windows of one or two.
    Some((area.x + to_u16(x).min(area.width - 1), area.y + to_u16(y)))
}

/// Rows from the top of the window to the cursor.
fn rows_between(app: &App, cursor: Pos) -> usize {
    let (view, text) = (&app.view, &app.document.text);
    (view.top.line..=cursor.line)
        .map(|number| {
            let rows = view.rows(text.line(number));
            let from = if number == view.top.line {
                view.top.col
            } else {
                0
            };
            let to = if number == cursor.line {
                cursor.col
            } else {
                usize::MAX
            };
            rows.iter().filter(|&&r| r >= from && r <= to).count()
        })
        .sum::<usize>()
        - 1
}

struct Row<'a> {
    line: &'a str,
    number: usize,
    start: usize,
    end: usize,
    is_last: bool,
}

impl Row<'_> {
    fn draw(&self, buffer: &mut Buffer, area: Rect, app: &App, spans: &Spans, query: &Query) {
        let (view, theme) = (&app.view, &app.theme);
        let hint = Style::new().fg(theme.hint);
        let row = &self.line[self.start..self.end];
        let selection = app.document.selection();
        let is_selected = |col| {
            let at = Pos::new(self.number, col);
            selection.is_some_and(|(start, end)| start <= at && at < end)
        };
        let mut at = self.start + at_column(row, view.left, view.tab);
        let mut x = width_of(&self.line[self.start..at], view.tab);
        let right = view.left + view.width;
        let mut found = query.first(self.line, 0);
        let mut spans = spans.iter().peekable();
        while at < self.end && x < right {
            let (bytes, columns) = measure(&self.line[at..self.end], x, view.tab);
            while found.is_some_and(|(_, end)| end <= at) {
                found = found.and_then(|(_, end)| query.first(self.line, end));
            }
            while spans.next_if(|(range, _)| range.end <= at).is_some() {}
            let (symbol, is_sign) = symbol(&self.line[at..at + bytes]);
            // Readable in every theme, unlike a colour behind other colours.
            let style = if is_selected(at) {
                Style::new().add_modifier(Modifier::REVERSED)
            } else if found.is_some_and(|(start, _)| start <= at) {
                theme.found()
            } else if is_sign {
                hint
            } else {
                match spans.peek() {
                    Some((range, token)) if range.start <= at => theme.token(*token),
                    _ => Style::new(),
                }
            };
            for column in x.max(view.left)..(x + columns).min(right) {
                let cell = &mut buffer[(area.x + to_u16(column - view.left), area.y)];
                cell.set_style(style);
            }
            // Not half a character at the edges.
            if x >= view.left && x + columns <= right {
                let cell = &mut buffer[(area.x + to_u16(x - view.left), area.y)];
                cell.set_symbol(symbol);
            }
            at += bytes;
            x += columns;
        }
        // A selected line break.
        if self.is_last && x < right && x >= view.left && is_selected(self.line.len()) {
            let cell = &mut buffer[(area.x + to_u16(x - view.left), area.y)];
            cell.set_style(Style::new().add_modifier(Modifier::REVERSED));
        }
        if !view.wrap && view.width > 2 {
            let mut sign = |x, sign| {
                buffer[(x, area.y)].set_symbol(sign).set_style(hint);
            };
            if view.left > 0 && !row.is_empty() {
                sign(area.x, "<");
            }
            if at < self.end || x > right {
                sign(area.right() - 1, ">");
            }
        }
    }
}

/// What to draw for a character, and whether that is only a sign for it.
fn symbol(character: &str) -> (&str, bool) {
    const CONTROL: [&str; 32] = [
        "␀", "␁", "␂", "␃", "␄", "␅", "␆", "␇", "␈", "␉", "␊", "␋", "␌", "␍", "␎", "␏", "␐", "␑",
        "␒", "␓", "␔", "␕", "␖", "␗", "␘", "␙", "␚", "␛", "␜", "␝", "␞", "␟",
    ];
    match character.as_bytes() {
        [b'\t'] => (" ", false),
        [byte @ 0..32] => (CONTROL[usize::from(*byte)], true),
        [b' '..=b'~'] => (character, false),
        // Also marks that would silently turn the text around.
        _ if character.width() == 0 || character.starts_with(char::is_control) => ("·", true),
        _ => (first_character(character), false),
    }
}
