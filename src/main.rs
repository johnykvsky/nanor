//! nanorust: a simple text editor for the terminal.

mod app;
mod clipboard;
mod config;
mod document;
mod file;
mod input;
mod layout;
mod search;
mod syntax;
mod text;
mod theme;
mod ui;

use std::ffi::OsString;
use std::io::{self, IsTerminal, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use ratatui::backend::CrosstermBackend;
use ratatui::crossterm::event::{
    self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyEventKind,
};
use ratatui::crossterm::execute;
use ratatui::{DefaultTerminal, Terminal};
use rustix::process::{Signal, getpid, kill_process};
use rustix::termios::{SpecialCodeIndex, tcgetattr};
use signal_hook::consts::{SIGCONT, SIGHUP, SIGINT, SIGQUIT, SIGTERM};
use signal_hook::iterator::Signals;

use app::{Action, App};
use config::Config;
use file::Opened;

const USAGE: &str = "\
Usage: nanorust [+LINE[:COLUMN]] [FILE]
       command | nanorust -

  +12, +12:5, FILE:12   start at this line and column
  -                     read the text from another program
  -h, --help            show this text
  -V, --version         show the version

Press F1 in the editor for the keys.";

type Shared = Arc<Mutex<App>>;

/// Also after a panic elsewhere: the text is still worth saving.
fn lock(app: &Shared) -> MutexGuard<'_, App> {
    app.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Unlike `eprintln!`, does not panic when the terminal is gone.
fn complain(text: &str) {
    let _ = writeln!(io::stderr(), "nanorust: {text}");
}

fn main() -> ExitCode {
    let arguments = match Arguments::parse(std::env::args_os().skip(1)) {
        Ok(arguments) => arguments,
        Err(e) => {
            complain(&format!("{e}\n\n{USAGE}"));
            return ExitCode::from(2);
        }
    };
    let result = match arguments {
        Arguments::Help => {
            let settings = config::path().map(|p| format!("\nSettings: {}", p.display()));
            writeln!(io::stdout(), "{USAGE}{}", settings.unwrap_or_default())
                .map_err(|e| e.to_string())
        }
        Arguments::Version => writeln!(io::stdout(), "nanorust {}", env!("CARGO_PKG_VERSION"))
            .map_err(|e| e.to_string()),
        Arguments::Edit { source, place } => start(source, place),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            complain(&e);
            ExitCode::FAILURE
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Source {
    Nothing,
    Pipe,
    File(PathBuf),
}

#[derive(Debug, PartialEq, Eq)]
enum Arguments {
    Help,
    Version,
    Edit {
        source: Source,
        place: Option<String>,
    },
}

impl Arguments {
    fn parse(arguments: impl Iterator<Item = OsString>) -> Result<Self, String> {
        let mut source = Source::Nothing;
        let mut place = None;
        let mut only_names = false;
        for argument in arguments {
            let new = match argument.to_str().filter(|_| !only_names) {
                Some("-h" | "--help") => return Ok(Self::Help),
                Some("-V" | "--version") => return Ok(Self::Version),
                Some("--") => {
                    only_names = true;
                    continue;
                }
                Some("-") => Source::Pipe,
                // As other programs call an editor. `+` alone is the end.
                Some(text) if text.starts_with('+') => {
                    let line = &text[1..];
                    place = Some(if line.is_empty() { "-1" } else { line }.to_owned());
                    continue;
                }
                Some(text) if text.starts_with('-') => {
                    return Err(format!("unknown option {text}"));
                }
                _ => Source::File(argument.into()),
            };
            if source != Source::Nothing {
                return Err("only one file at a time".into());
            }
            source = new;
        }
        Ok(Self::Edit { source, place })
    }
}

/// `main.rs:12:5`, as compilers write it, if only the part before is a file.
fn split_place(path: PathBuf) -> (PathBuf, Option<String>) {
    let Some(name) = path.to_str().filter(|_| path.symlink_metadata().is_err()) else {
        return (path, None);
    };
    let number = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    let mut end = name.len();
    for _ in 0..2 {
        let Some(colon) = name[..end].rfind(':') else {
            break;
        };
        // Compilers may add one more colon at the end.
        if !number(&name[colon + 1..end]) {
            break;
        }
        end = colon;
        if PathBuf::from(&name[..end]).is_file() {
            return (name[..end].into(), Some(name[end + 1..].to_owned()));
        }
    }
    (path, None)
}

fn start(source: Source, mut place: Option<String>) -> Result<(), String> {
    if !io::stdout().is_terminal() {
        return Err("the output has to be a terminal".into());
    }
    let from_pipe = match source {
        Source::Pipe => true,
        Source::Nothing => !io::stdin().is_terminal(),
        Source::File(_) => false,
    };
    let (path, opened) = if let Source::File(path) = source {
        let (path, found) = split_place(path);
        place = place.or(found);
        let opened = file::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        (Some(path), opened)
    } else {
        let text = if from_pipe {
            if io::stdin().is_terminal() {
                complain("type the text, Ctrl+D ends it");
            }
            file::read(io::stdin().lock()).map_err(|e| format!("the input {e}"))?
        } else {
            text::Text::default()
        };
        let opened = Opened {
            text,
            stamp: None,
            note: None,
        };
        (None, opened)
    };
    let (config, problem) = match config::path() {
        Some(path) => config::load(&path),
        None => (Config::default(), None),
    };
    let mut app = App::new(path, opened, config);
    if from_pipe && app.document.text.line_count() > 0 {
        app.document.mark_unsaved();
    }
    if let Some(place) = place {
        app.go_to(&place);
    }
    if let Some(problem) = problem {
        app.fail(problem);
    }
    app.backspace_is_ctrl_h = backspace_is_ctrl_h();
    run(&Arc::new(Mutex::new(app)))
}

/// Most terminals send Ctrl+H for Ctrl+Backspace, but some for Backspace.
fn backspace_is_ctrl_h() -> bool {
    tcgetattr(io::stdout()).is_ok_and(|t| t.special_codes[SpecialCodeIndex::VERASE] == 8)
}

fn run(app: &Shared) -> Result<(), String> {
    // From outside: Ctrl+C on the keyboard is only a key here.
    for signal in [SIGINT, SIGQUIT] {
        signal_hook::flag::register(signal, Arc::new(AtomicBool::new(false)))
            .map_err(|e| e.to_string())?;
    }
    // On a thread of its own: reading keys from a closed terminal may never end.
    let mut signals = Signals::new([SIGHUP, SIGTERM, SIGCONT]).map_err(|e| e.to_string())?;
    let shared = Arc::clone(app);
    std::thread::spawn(move || {
        for signal in signals.forever() {
            if signal == SIGCONT {
                // The shell has used the terminal meanwhile: draw everything.
                let _ = kill_process(getpid(), Signal::WINCH);
                continue;
            }
            // First of all, because the terminal may not answer any more.
            let report = rescue(&shared);
            leave();
            if let Some(report) = report {
                complain(&report);
            }
            std::process::exit(128 + signal);
        }
    });

    let mut terminal = ratatui::try_init().map_err(|e| e.to_string())?;
    let result = catch_unwind(AssertUnwindSafe(|| {
        // Pasted text must not be taken for keys.
        execute!(io::stdout(), EnableBracketedPaste)?;
        main_loop(&mut terminal, app)
    }));
    let problem = match result {
        Ok(Ok(())) => None,
        Ok(Err(e)) => Some(format!("the terminal failed: {e}")),
        Err(_) => Some("sorry, this is a mistake in nanorust".to_owned()),
    };
    // Not after a normal quit, where the answer may have been not to save.
    let report = problem.as_ref().and_then(|_| rescue(app));
    leave();
    match problem {
        None => Ok(()),
        Some(problem) => Err([Some(problem), report]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join("\nnanorust: ")),
    }
}

/// Saves the text for later if it has changes, and says where.
fn rescue(app: &Shared) -> Option<String> {
    Some(match lock(app).rescue()? {
        Ok(path) => format!("the unsaved text is in {}", path.display()),
        Err(e) => format!("the unsaved text is lost: {e}"),
    })
}

fn leave() {
    // On the way out there is nothing better to do about a failure.
    let _ = execute!(io::stdout(), DisableBracketedPaste);
    let _ = ratatui::try_restore();
}

fn main_loop(terminal: &mut DefaultTerminal, app: &Shared) -> io::Result<()> {
    loop {
        // Never waits for the terminal with the lock, which `rescue` needs.
        terminal.draw(|frame| ui::draw(frame, &mut lock(app)))?;
        loop {
            let action = match event::read()? {
                Event::Key(key) if key.kind != KeyEventKind::Release => lock(app).key(key),
                Event::Paste(text) => {
                    lock(app).paste(&text);
                    None
                }
                Event::Resize(..) => {
                    // Draws everything again. `terminal.clear()` would first ask
                    // the terminal for the cursor and swallow keys meanwhile.
                    *terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
                    execute!(
                        io::stdout(),
                        ratatui::crossterm::terminal::Clear(
                            ratatui::crossterm::terminal::ClearType::All
                        )
                    )?;
                    None
                }
                _ => None,
            };
            match action {
                Some(Action::Quit) => return Ok(()),
                Some(Action::Copy(text)) => {
                    if let Err(e) = clipboard::copy(&text) {
                        lock(app).fail(format!("Copied only inside the editor. {e}"));
                    }
                }
                Some(Action::Paste) => {
                    let text = clipboard::paste();
                    lock(app).paste_clipboard(text);
                }
                None => {}
            }
            // Fast typing is drawn once.
            if !event::poll(Duration::ZERO)? {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(arguments: &[&str]) -> Result<Arguments, String> {
        Arguments::parse(arguments.iter().map(OsString::from))
    }

    fn edit(source: Source, place: Option<&str>) -> Result<Arguments, String> {
        let place = place.map(str::to_owned);
        Ok(Arguments::Edit { source, place })
    }

    #[test]
    fn arguments() {
        let file = |name: &str| Source::File(name.into());
        assert_eq!(parse(&[]), edit(Source::Nothing, None));
        assert_eq!(parse(&["-"]), edit(Source::Pipe, None));
        assert_eq!(parse(&["+12", "a"]), edit(file("a"), Some("12")));
        assert_eq!(parse(&["a", "+3,4"]), edit(file("a"), Some("3,4")));
        assert_eq!(parse(&["+", "a"]), edit(file("a"), Some("-1")));
        assert_eq!(parse(&["--", "-x"]), edit(file("-x"), None));
        assert_eq!(parse(&["a", "--help"]), Ok(Arguments::Help));
        assert!(parse(&["-x"]).unwrap_err().contains("-x"));
        assert!(parse(&["a", "b"]).is_err());
    }

    #[test]
    fn a_line_after_the_name() {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name);
        std::fs::write(path("a"), "").unwrap();
        std::fs::write(path("a:7"), "").unwrap();
        let split = |name: &str| split_place(path(name));
        assert_eq!(split("a:12"), (path("a"), Some("12".into())));
        assert_eq!(split("a:12:5"), (path("a"), Some("12:5".into())));
        assert_eq!(split("a:7"), (path("a:7"), None), "a file of this name");
        assert_eq!(split("new:12"), (path("new:12"), None));
        assert_eq!(split("a:x"), (path("a:x"), None));
    }
}
