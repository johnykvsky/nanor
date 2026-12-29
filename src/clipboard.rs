//! The clipboard of the system.

use std::io::{self, Read, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use rustix::process::{Pid, Signal, kill_process};

/// Uses the clipboard tool of the system, or else asks the terminal. The latter
/// also works over ssh, but not every terminal allows it.
pub fn copy(text: &str) -> io::Result<()> {
    match tool() {
        Some(tool) => run(tool.name, tool.copy, text.as_bytes().to_vec()).map(|_| ()),
        None => {
            let mut out = io::stdout().lock();
            write!(out, "\x1b]52;c;{}\x07", base64(text.as_bytes()))?;
            out.flush()
        }
    }
}

/// `None` if there is no text in it, or no way to ask.
pub fn paste() -> Option<String> {
    let tool = tool()?;
    let data = run(tool.name_paste, tool.paste, Vec::new()).ok()?;
    String::from_utf8(data).ok().filter(|text| !text.is_empty())
}

struct Tool {
    name: &'static str,
    copy: &'static [&'static str],
    name_paste: &'static str,
    paste: &'static [&'static str],
}

fn tool() -> Option<Tool> {
    let set = |name| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    // The clipboard of the other computer would be of no use.
    if set("SSH_CONNECTION") {
        return None;
    }
    if cfg!(target_os = "macos") {
        return Some(Tool {
            name: "pbcopy",
            copy: &[],
            name_paste: "pbpaste",
            paste: &[],
        });
    }
    if set("WAYLAND_DISPLAY") && in_path("wl-copy") {
        return Some(Tool {
            name: "wl-copy",
            copy: &["--type", "text/plain"],
            name_paste: "wl-paste",
            paste: &["--no-newline", "--type", "text"],
        });
    }
    if set("DISPLAY") && in_path("xclip") {
        return Some(Tool {
            name: "xclip",
            copy: &["-selection", "clipboard"],
            name_paste: "xclip",
            paste: &["-selection", "clipboard", "-o"],
        });
    }
    if set("DISPLAY") && in_path("xsel") {
        return Some(Tool {
            name: "xsel",
            copy: &["--clipboard", "--input"],
            name_paste: "xsel",
            paste: &["--clipboard", "--output"],
        });
    }
    None
}

fn in_path(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(program).is_file()))
}

/// Gives up after two seconds: the program that owns the clipboard may hang.
fn run(name: &str, arguments: &[&str], input: Vec<u8>) -> io::Result<Vec<u8>> {
    let copying = !input.is_empty();
    let mut child = Command::new(name)
        .args(arguments)
        .stdin(Stdio::piped())
        // Tools stay in the background after copying and would keep a pipe open.
        .stdout(if copying {
            Stdio::null()
        } else {
            Stdio::piped()
        })
        .stderr(Stdio::null())
        .spawn()?;
    let pid = Pid::from_child(&child);
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let result = (|| {
            // Closed at the end of the statement: the tool waits for that.
            let written = child.stdin.take().map(|mut pipe| pipe.write_all(&input));
            let mut output = Vec::new();
            if let Some(mut pipe) = child.stdout.take() {
                pipe.read_to_end(&mut output)?;
            }
            let status = child.wait()?;
            if !status.success() {
                return Err(io::Error::other(format!("the tool failed ({status})")));
            }
            written.transpose()?;
            Ok(output)
        })();
        // Nobody is waiting any more after the time limit.
        let _ = sender.send(result);
    });
    let result = receiver
        .recv_timeout(Duration::from_secs(2))
        .unwrap_or_else(|_| {
            // Fails only if it has just ended by itself.
            let _ = kill_process(pid, Signal::KILL);
            Err(io::Error::other("the tool does not answer"))
        });
    result.map_err(|e| io::Error::other(format!("{name}: {e}")))
}

fn base64(data: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for chunk in data.chunks(3) {
        let byte = |i: usize| u32::from(chunk.get(i).copied().unwrap_or(0));
        let bits = byte(0) << 16 | byte(1) << 8 | byte(2);
        for i in 0..4 {
            let digit = DIGITS[(bits >> (18 - 6 * i)) as usize & 63];
            text.push(if i <= chunk.len() {
                char::from(digit)
            } else {
                '='
            });
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_like_everyone_else() {
        for (data, text) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("/ż?>", "L8W8Pz4="),
        ] {
            assert_eq!(base64(data.as_bytes()), text);
        }
    }

    #[test]
    fn runs_tools_with_a_time_limit() {
        // More than fits into a pipe at once.
        let long = vec![b'x'; 1 << 20];
        assert!(run("cat", &[], long).is_ok());
        assert_eq!(run("echo", &["-n", "hi"], Vec::new()).unwrap(), b"hi");
        assert!(run("false", &[], Vec::new()).is_err());
        assert!(run("no-such-tool", &[], Vec::new()).is_err());
        let error = run("sleep", &["60"], Vec::new()).unwrap_err();
        assert!(error.to_string().contains("does not answer"));
    }
}
