use super::*;
use std::fs;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use tempfile::TempDir;

use crate::ui;

fn app(content: &str) -> App {
    let opened = Opened {
        text: Text::from_bytes(content.as_bytes()).unwrap(),
        stamp: None,
        note: None,
    };
    App::new(None, opened, Config::default())
}

fn open(folder: &TempDir, name: &str, content: &str) -> (App, PathBuf) {
    let path = folder.path().join(name);
    fs::write(&path, content).unwrap();
    let app = App::new(
        Some(path.clone()),
        file::open(&path).unwrap(),
        Config::default(),
    );
    (app, path)
}

/// Keys as in the help: `ctrl+s`, `shift+down`, or text to type.
fn press(app: &mut App, keys: &str) -> Option<Action> {
    let mut action = None;
    for key in keys.split(' ') {
        let mut modifiers = KeyModifiers::NONE;
        let mut name = key;
        for (prefix, modifier) in [
            ("ctrl+", KeyModifiers::CONTROL),
            ("alt+", KeyModifiers::ALT),
            ("shift+", KeyModifiers::SHIFT),
        ] {
            if let Some(rest) = name.strip_prefix(prefix) {
                (name, modifiers) = (rest, modifiers | modifier);
            }
        }
        let code = match name {
            "enter" => KeyCode::Enter,
            "esc" => KeyCode::Esc,
            "tab" => KeyCode::Tab,
            "backtab" => KeyCode::BackTab,
            "space" => KeyCode::Char(' '),
            "back" => KeyCode::Backspace,
            "del" => KeyCode::Delete,
            "left" => KeyCode::Left,
            "right" => KeyCode::Right,
            "up" => KeyCode::Up,
            "down" => KeyCode::Down,
            "home" => KeyCode::Home,
            "end" => KeyCode::End,
            "pgup" => KeyCode::PageUp,
            "pgdn" => KeyCode::PageDown,
            "f1" => KeyCode::F(1),
            "f2" => KeyCode::F(2),
            "f3" => KeyCode::F(3),
            "f4" => KeyCode::F(4),
            text => {
                for c in text.chars() {
                    action = app.key(KeyEvent::new(KeyCode::Char(c), modifiers));
                }
                continue;
            }
        };
        action = app.key(KeyEvent::new(code, modifiers));
    }
    action
}

fn content(app: &App) -> String {
    String::from_utf8(app.document.text.to_bytes()).unwrap()
}

fn message(app: &App) -> &str {
    app.message.as_ref().map_or("", |m| &m.text)
}

fn at(app: &App) -> (usize, usize) {
    (app.cursor().line, app.cursor().col)
}

fn screen(app: &mut App, width: u16, height: u16) -> Vec<String> {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| ui::draw(frame, app)).unwrap();
    let text = terminal.backend().to_string();
    let lines = text.lines().map(|l| l.trim_matches('"').trim_end());
    lines.map(str::to_owned).collect()
}

#[test]
fn types_saves_and_quits() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, path) = open(&dir, "a.txt", "one\r\ntwo\r\n");
    press(&mut app, "down end x enter żółć");
    assert_eq!(press(&mut app, "ctrl+q"), None);
    assert!(matches!(app.mode, Mode::Ask(Question::Quit)));
    press(&mut app, "x enter ctrl+y");
    assert!(matches!(app.mode, Mode::Ask(_)), "not an answer");
    assert_eq!(press(&mut app, "esc ctrl+s"), None);
    assert_eq!(
        fs::read(&path).unwrap(),
        "one\r\ntwox\r\nżółć\r\n".as_bytes()
    );
    assert_eq!(press(&mut app, "ctrl+q"), Some(Action::Quit));
}

#[test]
fn quitting_can_save_or_discard() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, path) = open(&dir, "a", "");
    assert_eq!(press(&mut app, "x ctrl+q n"), Some(Action::Quit));
    assert_eq!(fs::read(&path).unwrap(), b"");
    assert_eq!(press(&mut app, "ctrl+q y"), Some(Action::Quit));
    assert_eq!(fs::read(&path).unwrap(), b"x\n");
}

#[test]
fn asks_for_a_name_and_then_quits() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app("");
    let name = dir.path().join("new.json").display().to_string();
    press(&mut app, "x ctrl+q y");
    assert!(matches!(app.mode, Mode::SaveAs(_, After::Quit)));
    app.paste(&name);
    assert_eq!(press(&mut app, "enter"), Some(Action::Quit));
    assert_eq!(fs::read(&name).unwrap(), b"x\n");
    assert_eq!(app.highlighter.format, Format::Json);
}

#[test]
fn a_failed_save_does_not_quit() {
    let mut app = app("");
    press(&mut app, "x ctrl+q y");
    app.paste("/proc/no/such");
    assert_eq!(press(&mut app, "enter"), None);
    assert!(message(&app).contains("Not saved"));
    assert!(app.document.is_modified());
}

#[test]
fn asks_before_overwriting_what_others_wrote() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, path) = open(&dir, "a", "one\n");
    let other = dir.path().join("b");
    fs::write(&other, "other\n").unwrap();
    fs::write(&path, "changed elsewhere\n").unwrap();
    press(&mut app, "x ctrl+s n");
    assert_eq!(fs::read(&path).unwrap(), b"changed elsewhere\n");
    press(&mut app, "ctrl+s y");
    assert_eq!(fs::read(&path).unwrap(), b"xone\n");

    press(&mut app, "ctrl+o back b enter");
    assert!(matches!(app.mode, Mode::Ask(Question::Overwrite(..))));
    press(&mut app, "n");
    assert_eq!(fs::read(&other).unwrap(), b"other\n");
    assert_eq!(app.path, Some(path.clone()));
    press(&mut app, "ctrl+o back b enter y");
    assert_eq!(fs::read(&other).unwrap(), b"xone\n");
    assert_eq!(app.path, Some(other));

    // Gone meanwhile: there is nothing to lose.
    fs::remove_file(dir.path().join("b")).unwrap();
    press(&mut app, "y ctrl+s");
    assert_eq!(message(&app), "Saved 1 line");
}

#[test]
fn a_name_that_is_not_utf8_is_kept() {
    use std::os::unix::ffi::OsStrExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(std::ffi::OsStr::from_bytes(b"caf\xe9"));
    // Not every file system allows such names.
    if fs::write(&path, "").is_err() {
        return;
    }
    let mut app = App::new(
        Some(path.clone()),
        file::open(&path).unwrap(),
        Config::default(),
    );
    press(&mut app, "x ctrl+o enter");
    assert_eq!(fs::read(&path).unwrap(), b"x\n");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn copies_selections_and_lines() {
    let mut app = app("one\ntwo\nthree");
    let copied = press(&mut app, "right shift+right shift+down ctrl+c");
    assert_eq!(copied, Some(Action::Copy("ne\ntw".into())));
    assert_eq!(
        press(&mut app, "ctrl+x"),
        Some(Action::Copy("ne\ntw".into()))
    );
    assert_eq!(content(&app), "oo\nthree");
    app.paste_clipboard(Some("X\r\nY\rZ".into()));
    assert_eq!(content(&app), "oX\nY\nZo\nthree");
    press(&mut app, "ctrl+z ctrl+z");
    assert_eq!(content(&app), "one\ntwo\nthree");
    // Without a selection: the line, and pasted above another one.
    press(&mut app, "esc ctrl+end");
    assert_eq!(
        press(&mut app, "ctrl+x"),
        Some(Action::Copy("three\n".into()))
    );
    press(&mut app, "ctrl+home right");
    app.paste_clipboard(None);
    assert_eq!(content(&app), "three\none\ntwo\n");
    assert_eq!(at(&app), (1, 1));
    // Something else was copied in another program.
    app.paste_clipboard(Some("X".into()));
    assert_eq!(content(&app), "three\noXne\ntwo\n");
    assert_eq!(press(&mut super::tests::app(""), "ctrl+x"), None);
}

#[test]
fn pasted_text_is_never_a_key() {
    let mut app = app("x\n");
    app.paste("  a\r  b\r");
    assert_eq!(content(&app), "  a\n  b\nx\n", "not indented twice");
    press(&mut app, "ctrl+q");
    app.paste("n");
    assert!(matches!(app.mode, Mode::Ask(_)));
    press(&mut app, "esc ctrl+z");
    assert_eq!(content(&app), "x\n", "undone at once");
}

#[test]
fn new_lines_are_indented_without_leaving_spaces() {
    let mut app = app("  ab\n");
    press(&mut app, "end enter enter c");
    assert_eq!(content(&app), "  ab\n\n  c\n");
    press(&mut app, "ctrl+z ctrl+z ctrl+z");
    assert_eq!(content(&app), "  ab\n");
    press(&mut app, "ctrl+home right enter");
    assert_eq!(content(&app), "\n  ab\n", "the rest keeps its place");
}

#[test]
fn tab_does_as_the_file_does() {
    for (start, tabbed) in [
        ("", "    "),
        ("a:\n  b\n", "  a:\n  b\n"),
        ("a\n\tb\n", "\ta\n\tb\n"),
        ("/*\n * a\n */\n", "    /*\n * a\n */\n"),
    ] {
        let mut app = app(start);
        press(&mut app, "tab");
        assert_eq!(
            content(&app).trim_end_matches('\n'),
            tabbed.trim_end_matches('\n')
        );
    }
    let dir = tempfile::tempdir().unwrap();
    let (mut app, _) = open(&dir, "Makefile", "all:\n");
    press(&mut app, "down tab");
    assert_eq!(app.text().line(1), "\t");
    let (mut app, _) = open(&dir, "a.yaml", "ab:\n");
    press(&mut app, "right tab");
    assert_eq!(app.text().line(0), "a b:", "to the next stop");
}

#[test]
fn indents_selected_lines() {
    let mut app = app("a\n\n  b\nc\n");
    press(
        &mut app,
        "right shift+down shift+down shift+down shift+home tab",
    );
    assert_eq!(content(&app), "  a\n\n    b\nc\n");
    assert_eq!(app.document.caret.anchor, Some(Pos::new(0, 3)));
    press(&mut app, "backtab backtab backtab");
    assert_eq!(content(&app), "a\n\nb\nc\n");
    press(&mut app, "ctrl+z ctrl+z ctrl+z");
    assert_eq!(content(&app), "a\n\n  b\nc\n");
}

#[test]
fn moves_and_remembers_the_column() {
    let mut app = app("long line\n\n  日本語 x\n");
    press(&mut app, "end down down");
    assert_eq!(at(&app), (2, "  日本語 ".len()), "column 9");
    press(&mut app, "up up");
    assert_eq!(at(&app), (0, 9));
    press(&mut app, "up");
    assert_eq!(at(&app), (0, 0), "nothing above: the start");
    press(&mut app, "ctrl+end up home");
    assert_eq!(at(&app), (2, 2));
    press(&mut app, "home");
    assert_eq!(at(&app), (2, 0));
    press(&mut app, "ctrl+a left");
    assert_eq!(at(&app), (0, 0));
    press(&mut app, "ctrl+right ctrl+shift+right ctrl+back");
    assert_eq!(content(&app), "long \n\n  日本語 x\n");
}

#[test]
fn finds_while_typing() {
    let mut app = app("foo\nbar Foo\nżFOO\n");
    press(&mut app, "ctrl+f fo");
    assert_eq!(
        app.document.selection(),
        Some((Pos::new(0, 0), Pos::new(0, 2)))
    );
    press(&mut app, "o down");
    assert_eq!(at(&app), (1, 7));
    press(&mut app, "esc");
    assert_eq!((at(&app), app.document.selection()), ((0, 0), None));
    press(&mut app, "ctrl+f foo enter f3 ctrl+n");
    assert_eq!(at(&app), (2, 5));
    press(&mut app, "f3");
    assert!(message(&app).contains("started again"));
    press(&mut app, "shift+f3");
    assert_eq!(at(&app), (2, 5));
    press(&mut app, "ctrl+p f3");
    assert_eq!(at(&app), (2, 5));
    press(&mut app, "ctrl+f ż enter f3");
    assert_eq!(message(&app), "This is the only match");
    press(&mut app, "ctrl+f nope");
    assert_eq!(message(&app), "Not found");
    press(&mut app, "esc ctrl+home ctrl+f enter");
    assert_eq!(at(&app), (2, 2), "Enter alone repeats the last search");
}

#[test]
fn goes_to_lines() {
    let mut app = app("a\nżółw\nc\n");
    for (place, expected) in [
        ("2:3", (1, 4)),
        ("99", (3, 0)),
        ("-1", (2, 0)),
        ("-99", (0, 0)),
        (" 2 , 1 ", (1, 0)),
    ] {
        app.go_to(place);
        assert_eq!(at(&app), expected, "{place}");
    }
    press(&mut app, "ctrl+g 3x enter");
    assert!(message(&app).contains("Not a line number"));
    assert_eq!(at(&app), (1, 0));
}

#[test]
fn backspace_in_all_terminals() {
    let mut app = app("one two");
    press(&mut app, "end ctrl+h");
    assert_eq!(content(&app), "one ");
    app.backspace_is_ctrl_h = true;
    press(&mut app, "ctrl+h");
    assert_eq!(content(&app), "one");
    press(&mut app, "alt+x");
    assert_eq!(content(&app), "one", "shortcuts are not typed");
}

#[test]
fn rescues_only_unsaved_text_and_only_once() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, path) = open(&dir, "a", "old\n");
    assert!(app.rescue().is_none());
    press(&mut app, "x");
    let saved = app.rescue().unwrap().unwrap();
    assert_eq!(fs::read(saved).unwrap(), b"xold\n");
    assert_eq!(fs::read(path).unwrap(), b"old\n");
    assert!(app.rescue().is_none());
}

#[test]
fn draws_text_numbers_and_signs() {
    let mut app = app("ab\tc\n\u{1b}[31m\u{202e}\n0123456789012345678901234567890123456789\n");
    let lines = screen(&mut app, 30, 7);
    assert!(lines[0].starts_with(" New text") && lines[0].ends_with("1:1"));
    assert_eq!(lines[1], " 1 ab  c");
    assert_eq!(lines[2], " 2 ␛[31m·");
    assert_eq!(lines[3], " 3 01234567890123456789012345>");
    assert_eq!(lines[4], " 4");
    press(&mut app, "down down end");
    let lines = screen(&mut app, 30, 7);
    assert!(
        lines[3].starts_with(" 3 <") && lines[3].ends_with('9'),
        "{}",
        lines[3]
    );
    press(&mut app, "f2 f4");
    let lines = screen(&mut app, 30, 7);
    assert_eq!(lines[3], "012345678901234567890123456789");
    assert_eq!(lines[4], "0123456789");
}

#[test]
fn shows_the_version_if_there_is_room() {
    let version = concat!("nanorust ", env!("CARGO_PKG_VERSION"));
    let mut app = app("");
    let wide = screen(&mut app, 80, 5);
    assert!(wide[4].ends_with(version) && wide[4].contains("F1 Help"));
    assert!(screen(&mut app, 70, 5)[4].ends_with("F1 Help"));
    press(&mut app, "f1");
    assert!(screen(&mut app, 70, 5)[1].contains(version));
}

/// nano had crashes and hangs in small windows, with wide characters and tabs.
#[test]
fn draws_in_every_size_and_mode() {
    let text = "\tab\t日本語日本語 e\u{301}👨‍👩‍👧\u{200b}\r x\n\n0123456789012345678901234567890\n";
    let keys = [
        "ctrl+end",
        "up end",
        "f2",
        "home",
        "left",
        "ctrl+a",
        "f4",
        "ctrl+f 日",
        "esc ctrl+g 1",
        "esc x ctrl+q",
        "esc ctrl+o żółć",
        "esc f1",
        "down down",
        "esc f3",
        "ctrl+down",
        "pgdn",
        "pgup",
        "f2 ctrl+end up end",
    ];
    for width in (1..14).chain([40]) {
        for height in (1..6).chain([20]) {
            let mut app = app(text);
            for key in keys {
                press(&mut app, key);
                screen(&mut app, width, height);
            }
            app.fail("a long message ".repeat(20));
            screen(&mut app, width, height);
        }
    }
}

#[test]
fn a_question_is_visible_in_one_line() {
    let mut app = app("text");
    assert_eq!(screen(&mut app, 20, 1), [" 1 text"]);
    press(&mut app, "x ctrl+q");
    assert!(screen(&mut app, 20, 1)[0].contains("Save the changes?"));
}

/// Random keys: no crash, and undo leads back to the start.
#[test]
fn survives_random_keys() {
    let start = "a: 'ż\n\t- 日本 e\u{301}\n\n  [x]: |\n    text\n";
    let keys = [
        "x",
        "ż",
        "'",
        "space",
        "enter",
        "enter",
        "back",
        "del",
        "tab",
        "backtab",
        "left",
        "right",
        "up",
        "down",
        "home",
        "end",
        "shift+down",
        "shift+up",
        "shift+right",
        "ctrl+left",
        "ctrl+shift+right",
        "ctrl+back",
        "ctrl+del",
        "ctrl+z",
        "ctrl+y",
        "ctrl+x",
        "ctrl+c",
        "pgdn",
        "pgup",
        "f2",
        "ctrl+down",
        "ctrl+up",
        "ctrl+f e enter",
        "f3",
        "shift+f3",
        "esc",
        "paste",
    ];
    let mut seed = 3_usize;
    for wrap in [false, true] {
        let mut app = app(start);
        app.highlighter = Highlighter::new(Format::Yaml);
        app.view.wrap = wrap;
        for i in 0..6000 {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345) & 0x7fff_ffff;
            match keys[(seed >> 8) % keys.len()] {
                "paste" => app.paste_clipboard(None),
                key => {
                    press(&mut app, key);
                }
            }
            if i % 20 == 0 {
                screen(&mut app, 12, 6);
                let fresh = Highlighter::new(Format::Yaml).lines(app.text(), 0, app.text().len());
                let count = app.text().len();
                let kept = app.highlighter.lines(&app.document.text, 0, count);
                assert_eq!(kept, fresh, "colours are up to date");
            }
        }
        while app.document.undo() {}
        assert_eq!(content(&app), start);
    }
}
