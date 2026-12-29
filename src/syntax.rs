//! Colours for the formats that settings are usually written in.

use std::ops::Range;
use std::path::Path;

use crate::text::Text;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Token {
    Key,
    String,
    Number,
    /// `true`, `null`, and keywords of the shell.
    Word,
    Comment,
    Section,
    Variable,
}

pub type Spans = Vec<(Range<usize>, Token)>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Plain,
    Json,
    Yaml,
    Toml,
    Ini,
    Shell,
    /// Only lines that start with `#`, for example a commit message.
    Comments,
}

/// What a line starts in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
enum State {
    #[default]
    Normal,
    /// Until this quote.
    Quote(&'static str),
    BlockComment,
    /// In a TOML list over several lines, where `[` is not a section.
    List(usize),
    /// YAML text after `|`, as long as it is indented more than this.
    Block(usize),
    /// Shell text after `<<`, until this word. The flag: tabs may be before it.
    Heredoc(Box<str>, bool),
}

/// More would be slow, and nobody reads it.
const MAX_LINE: usize = 8192;
const STEP: usize = 64;

#[derive(Debug)]
pub struct Highlighter {
    pub format: Format,
    /// The state every 64 lines, as far as it was needed so far.
    states: Vec<State>,
}

impl Highlighter {
    pub fn new(format: Format) -> Self {
        Self {
            format,
            states: vec![State::Normal],
        }
    }

    pub fn changed_from(&mut self, line: usize) {
        self.states.truncate(line / STEP + 1);
    }

    /// Colours for lines from `first` on.
    pub fn lines(&mut self, text: &Text, first: usize, count: usize) -> Vec<Spans> {
        if self.format == Format::Plain {
            return vec![Vec::new(); count];
        }
        let known = (first / STEP).min(self.states.len() - 1);
        let mut state = self.states[known].clone();
        let mut spans = Vec::with_capacity(count);
        for number in known * STEP..first + count {
            if number % STEP == 0 && number / STEP == self.states.len() {
                self.states.push(state.clone());
            }
            let mut lexer = Lexer::new(text.line(number));
            state = lexer.line(self.format, state);
            if number >= first {
                spans.push(lexer.spans);
            }
        }
        spans
    }
}

impl Format {
    pub fn name(self) -> &'static str {
        match self {
            Self::Plain | Self::Comments => "",
            Self::Json => "JSON",
            Self::Yaml => "YAML",
            Self::Toml => "TOML",
            Self::Ini => "INI",
            Self::Shell => "Shell",
        }
    }

    pub fn detect(path: Option<&Path>, first_line: &str) -> Self {
        let name = path
            .and_then(Path::file_name)
            .map(|n| n.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        Self::from_name(&name).unwrap_or_else(|| Self::from_content(first_line))
    }

    fn from_name(name: &str) -> Option<Self> {
        // `config.toml.example` is TOML too.
        let mut name = name;
        while let Some((rest, end)) = name.rsplit_once('.') {
            let copies = [
                "example", "sample", "dist", "bak", "orig", "old", "new", "save",
            ];
            if rest.is_empty() || !copies.contains(&end) {
                break;
            }
            name = rest;
        }
        if name == ".env" || name.starts_with(".env.") {
            return Some(Self::Shell);
        }
        Some(match name {
            "cargo.lock" | "poetry.lock" | "uv.lock" | "pipfile" => Self::Toml,
            ".bashrc" | ".bash_profile" | ".bash_aliases" | ".profile" | ".zshrc" | ".zshenv"
            | ".zprofile" | "pkgbuild" => Self::Shell,
            ".gitconfig" | ".gitmodules" | ".editorconfig" | ".npmrc" => Self::Ini,
            ".prettierrc" | ".babelrc" | "composer.lock" | "flake.lock" => Self::Json,
            ".clang-format" | ".clang-tidy" => Self::Yaml,
            "commit_editmsg" | "merge_msg" | "tag_editmsg" | "git-rebase-todo" | "makefile"
            | "dockerfile" | "fstab" | "hosts" | "crontab" | "sudoers" => Self::Comments,
            _ => match name.rsplit_once('.')?.1 {
                "json" | "jsonc" | "json5" | "geojson" | "webmanifest" | "ipynb" => Self::Json,
                "yaml" | "yml" => Self::Yaml,
                "toml" => Self::Toml,
                "ini" | "conf" | "cfg" | "cnf" | "properties" | "desktop" | "service"
                | "socket" | "timer" | "mount" | "target" | "network" | "netdev" | "rules" => {
                    Self::Ini
                }
                "sh" | "bash" | "zsh" | "ksh" | "env" => Self::Shell,
                "gitignore" | "dockerignore" | "gitattributes" | "mk" | "dockerfile" => {
                    Self::Comments
                }
                "txt" | "md" => Self::Plain,
                _ => return None,
            },
        })
    }

    fn from_content(first_line: &str) -> Self {
        let line = first_line.trim();
        if let Some(program) = line.strip_prefix("#!") {
            let shells = ["sh", "bash", "zsh", "dash", "ksh"];
            let mut words = program.split(['/', ' ']);
            return if words.any(|w| shells.contains(&w)) {
                Self::Shell
            } else {
                Self::Plain
            };
        }
        let mut chars = line.chars().filter(|c| !c.is_whitespace());
        match (chars.next(), chars.next()) {
            (Some('{'), None | Some('"' | '}'))
            | (Some('['), None | Some('{' | '"' | '[' | ']')) => Self::Json,
            _ if line.starts_with("--- ") || line == "---" || line.starts_with("%YAML") => {
                Self::Yaml
            }
            _ => Self::Plain,
        }
    }
}

struct Lexer<'a> {
    line: &'a str,
    at: usize,
    spans: Spans,
}

impl<'a> Lexer<'a> {
    fn new(line: &'a str) -> Self {
        let mut end = line.len().min(MAX_LINE);
        while !line.is_char_boundary(end) {
            end -= 1;
        }
        Self {
            line: &line[..end],
            at: 0,
            spans: Vec::new(),
        }
    }

    fn rest(&self) -> &'a str {
        &self.line[self.at..]
    }

    fn peek(&self) -> Option<u8> {
        self.rest().bytes().next()
    }

    /// Goes on by some bytes and colours them.
    fn take(&mut self, bytes: usize, token: Token) {
        if bytes > 0 {
            self.spans.push((self.at..self.at + bytes, token));
            self.at += bytes;
        }
    }

    fn take_rest(&mut self, token: Token) {
        self.take(self.rest().len(), token);
    }

    fn skip_char(&mut self) {
        self.at += self.rest().chars().next().map_or(0, char::len_utf8);
    }

    fn skip_spaces(&mut self) {
        self.at += self.rest().len() - self.rest().trim_start().len();
    }

    /// After a space, or at the start.
    fn at_word_start(&self) -> bool {
        self.line[..self.at]
            .chars()
            .next_back()
            .is_none_or(|c| c.is_whitespace() || ";&|()".contains(c))
    }

    /// Returns the state of the next line.
    fn line(&mut self, format: Format, state: State) -> State {
        let depth = match state {
            State::Normal => 0,
            State::List(depth) => depth,
            State::Quote(quote) => {
                let rest = self.rest();
                let token = Token::String;
                match closing(rest, quote, format) {
                    Some(end) => self.take(end, token),
                    None => {
                        self.take_rest(token);
                        return State::Quote(quote);
                    }
                }
                return match format {
                    Format::Shell => self.shell(),
                    // Most likely a list that goes on, not a section.
                    _ => self.values(format, usize::from(self.rest().contains(','))),
                };
            }
            State::BlockComment => match self.rest().find("*/") {
                Some(end) => {
                    self.take(end + 2, Token::Comment);
                    0
                }
                None => {
                    self.take_rest(Token::Comment);
                    return state;
                }
            },
            State::Block(indent) => {
                let own = self.line.len() - self.line.trim_start_matches(' ').len();
                if own > indent || self.line.trim().is_empty() || self.line.len() == own {
                    self.take_rest(Token::String);
                    return state;
                }
                0
            }
            State::Heredoc(ref word, tabs) => {
                let line = self.line.trim_start_matches(|c| tabs && c == '\t');
                let token = if line == &**word {
                    Token::Word
                } else {
                    Token::String
                };
                self.take_rest(token);
                return if token == Token::Word {
                    State::Normal
                } else {
                    state
                };
            }
        };
        match format {
            Format::Plain => State::Normal,
            Format::Comments => {
                if self.line.trim_start().starts_with('#') {
                    self.take_rest(Token::Comment);
                }
                State::Normal
            }
            Format::Json => self.values(format, 0),
            Format::Toml => {
                self.skip_spaces();
                if depth == 0 && self.peek() == Some(b'[') {
                    let end = self.rest().find('#').unwrap_or(self.rest().len());
                    self.take(self.rest()[..end].trim_end().len(), Token::Section);
                }
                self.values(format, depth)
            }
            Format::Ini => self.ini(),
            Format::Yaml => self.yaml(),
            Format::Shell => self.shell(),
        }
    }

    /// JSON, TOML and lists in YAML: quotes, words, comments, and names before
    /// `:` or `=`.
    fn values(&mut self, format: Format, mut depth: usize) -> State {
        let separator = if format == Format::Toml { '=' } else { ':' };
        while let Some(byte) = self.peek() {
            let rest = self.rest();
            let start = self.at;
            match byte {
                b'#' if format != Format::Json => self.take_rest(Token::Comment),
                b'/' if format == Format::Json && rest.starts_with("//") => {
                    self.take_rest(Token::Comment);
                }
                b'/' if format == Format::Json && rest.starts_with("/*") => match rest.find("*/") {
                    Some(end) => self.take(end + 2, Token::Comment),
                    None => {
                        self.take_rest(Token::Comment);
                        return State::BlockComment;
                    }
                },
                b'"' | b'\'' => {
                    if let Some(quote) = self.quoted(format) {
                        return State::Quote(quote);
                    }
                }
                b'[' => {
                    depth += 1;
                    self.at += 1;
                }
                b']' => {
                    depth = depth.saturating_sub(1);
                    self.at += 1;
                }
                _ => {
                    let end = rest.find(|c: char| !is_plain(c)).unwrap_or(rest.len());
                    if end == 0 {
                        self.skip_char();
                    } else {
                        match kind_of(&rest[..end]) {
                            Some(token) => self.take(end, token),
                            None => self.at += end,
                        }
                    }
                }
            }
            // It was a name after all.
            if (is_plain(byte.into()) || matches!(byte, b'"' | b'\''))
                && self.rest().trim_start().starts_with(separator)
            {
                self.spans.retain(|(range, _)| range.start < start);
                self.spans.push((start..self.at, Token::Key));
            }
        }
        if format == Format::Toml && depth > 0 {
            State::List(depth)
        } else {
            State::Normal
        }
    }

    /// Text in quotes. Returns the quote if it is not closed in this line and
    /// may go on in the next one.
    fn quoted(&mut self, format: Format) -> Option<&'static str> {
        let rest = self.rest();
        let toml = format == Format::Toml;
        let quote = match rest.as_bytes()[0] {
            b'"' if toml && rest.starts_with("\"\"\"") => "\"\"\"",
            b'\'' if toml && rest.starts_with("'''") => "'''",
            b'"' => "\"",
            _ => "'",
        };
        if let Some(end) = closing(&rest[quote.len()..], quote, format) {
            self.take(quote.len() + end, Token::String);
            return None;
        }
        self.take_rest(Token::String);
        (quote.len() == 3 || matches!(format, Format::Yaml | Format::Shell)).then_some(quote)
    }

    fn ini(&mut self) -> State {
        self.skip_spaces();
        match self.peek() {
            Some(b'#' | b';') => self.take_rest(Token::Comment),
            Some(b'[') => {
                let end = self.rest().rfind(']').map_or(self.rest().len(), |e| e + 1);
                self.take(end, Token::Section);
            }
            _ => {
                let rest = self.rest();
                let end = match (rest.find('='), rest.find(": ")) {
                    (Some(a), Some(b)) => a.min(b),
                    (a, b) => match a.or(b) {
                        Some(end) => end,
                        None => return State::Normal,
                    },
                };
                self.take(rest[..end].trim_end().len(), Token::Key);
                self.at = self.line.len() - rest.len() + end + 1;
                self.skip_spaces();
                self.plain_value(&[" # ", " ; "]);
            }
        }
        State::Normal
    }

    /// One value without quotes, up to a comment.
    fn plain_value(&mut self, comments: &[&str]) {
        let rest = self.rest();
        let end = comments.iter().filter_map(|c| rest.find(c)).min();
        let value = rest[..end.unwrap_or(rest.len())].trim_end();
        let quoted =
            value.len() > 1 && value.starts_with(['"', '\'']) && value.ends_with(['"', '\'']);
        match kind_of(value) {
            _ if quoted => self.take(value.len(), Token::String),
            Some(token) => self.take(value.len(), token),
            None => {}
        }
        if let Some(end) = end {
            self.at = self.line.len() - rest.len() + end + 1;
            self.take_rest(Token::Comment);
        }
    }

    fn yaml(&mut self) -> State {
        if self.line.starts_with("---") || self.line.starts_with("...") {
            self.take(3, Token::Section);
        } else if self.line.starts_with('%') {
            self.take_rest(Token::Section);
        }
        self.skip_spaces();
        // How far the text after `|` has to be indented.
        let mut indent = self.at;
        loop {
            self.skip_spaces();
            let rest = self.rest();
            if rest.starts_with('#') {
                self.take_rest(Token::Comment);
            } else if rest.starts_with(['&', '*', '!']) {
                let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
                self.take(end, Token::Variable);
                continue;
            } else if rest == "-" || rest.starts_with("- ") {
                indent = self.at;
                self.at += 1;
                continue;
            } else if let Some(end) = yaml_key(rest) {
                indent = self.at;
                self.take(end, Token::Key);
                self.at += 1;
                continue;
            } else if rest.starts_with(['|', '>']) {
                let header = rest.split(" #").next().unwrap_or(rest).trim_end();
                if header[1..]
                    .bytes()
                    .all(|b| matches!(b, b'0'..=b'9' | b'+' | b'-'))
                {
                    self.take(header.len(), Token::Word);
                    self.skip_spaces();
                    self.take_rest(Token::Comment);
                    return State::Block(indent);
                }
            } else if rest.starts_with(['"', '\'']) {
                if let Some(quote) = self.quoted(Format::Yaml) {
                    return State::Quote(quote);
                }
                continue;
            } else if rest.starts_with(['[', '{']) {
                return self.values(Format::Yaml, 0);
            } else {
                self.plain_value(&[" #"]);
            }
            return State::Normal;
        }
    }

    fn shell(&mut self) -> State {
        let mut heredoc = None;
        while let Some(byte) = self.peek() {
            let rest = self.rest();
            match byte {
                b'#' if self.at_word_start() => self.take_rest(Token::Comment),
                b'\\' => {
                    self.at += 1;
                    self.skip_char();
                }
                b'"' | b'\'' => {
                    if let Some(quote) = self.quoted(Format::Shell) {
                        return State::Quote(quote);
                    }
                }
                b'$' => {
                    let name = |c: char| c.is_ascii_alphanumeric() || c == '_';
                    let end = match rest.as_bytes().get(1) {
                        Some(b'{') => rest.find('}').map_or(rest.len(), |e| e + 1),
                        Some(b'#' | b'?' | b'$' | b'!' | b'@' | b'*' | b'-') => 2,
                        Some(_) => 1 + rest[1..].find(|c| !name(c)).unwrap_or(rest.len() - 1),
                        None => 1,
                    };
                    if end > 1 {
                        self.take(end, Token::Variable);
                    } else {
                        self.at += 1;
                    }
                }
                b'<' if rest.starts_with("<<<") => self.at += 3,
                b'<' if rest.starts_with("<<") => {
                    self.at += 2;
                    let tabs = self.peek() == Some(b'-');
                    self.at += usize::from(tabs);
                    self.skip_spaces();
                    let rest = self.rest();
                    let end = rest
                        .find([' ', ';', '|', '&', '>', ')'])
                        .unwrap_or(rest.len());
                    let word = rest[..end].replace(['"', '\'', '\\'], "");
                    // Otherwise it is a calculation such as `1 << 2`.
                    if word.starts_with(|c: char| c.is_alphabetic() || c == '_')
                        && !self.line[..self.at].contains("((")
                    {
                        self.take(end, Token::Word);
                        heredoc = Some(State::Heredoc(word.into(), tabs));
                    }
                }
                _ => {
                    let plain = |c: char| c.is_alphanumeric() || "_-./+:,@%~".contains(c);
                    let end = rest.find(|c| !plain(c)).unwrap_or(rest.len());
                    let word = &rest[..end];
                    if end == 0 {
                        self.skip_char();
                    } else if !self.at_word_start() {
                        self.at += end;
                    } else if rest[end..].starts_with('=') && !word.contains(['-', '/', '.']) {
                        self.take(end, Token::Key);
                    } else if KEYWORDS.contains(&word) {
                        self.take(end, Token::Word);
                    } else if word.bytes().all(|b| b.is_ascii_digit()) {
                        self.take(end, Token::Number);
                    } else {
                        self.at += end;
                    }
                }
            }
        }
        heredoc.unwrap_or_default()
    }
}

const KEYWORDS: &[&str] = &[
    "if", "then", "else", "elif", "fi", "for", "in", "do", "done", "while", "until", "case",
    "esac", "function", "select", "return", "exit", "break", "continue", "local", "export",
    "readonly", "declare", "unset", "shift", "source", "alias", "set", "trap", "eval", "exec",
];

/// Where text in quotes ends, after the quote.
fn closing(text: &str, quote: &str, format: Format) -> Option<usize> {
    let single = quote.starts_with('\'');
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        if !single && rest.starts_with('\\') {
            at += 1 + rest[1..].chars().next().map_or(0, char::len_utf8);
        } else if single && format == Format::Yaml && rest.starts_with("''") {
            at += 2;
        } else if rest.starts_with(quote) {
            return Some(at + quote.len());
        } else {
            at += rest.chars().next().map_or(1, char::len_utf8);
        }
    }
    None
}

/// Length of a name with `:` behind it.
fn yaml_key(text: &str) -> Option<usize> {
    let end = match text.as_bytes().first()? {
        b'{' | b'[' | b'|' | b'>' | b'#' => return None,
        &quote @ (b'"' | b'\'') => {
            let quote = if quote == b'"' { "\"" } else { "'" };
            1 + closing(&text[1..], quote, Format::Yaml)?
        }
        _ => {
            let comment = text.find(" #").unwrap_or(text.len());
            let text = &text[..comment];
            text.find(": ")
                .or(text.ends_with(':').then(|| text.len() - 1))?
        }
    };
    let after = text[end..].strip_prefix(':')?;
    (after.is_empty() || after.starts_with(char::is_whitespace)).then_some(end)
}

fn is_plain(c: char) -> bool {
    c.is_alphanumeric() || "_-.+".contains(c)
}

fn kind_of(word: &str) -> Option<Token> {
    let words = [
        "true", "false", "null", "yes", "no", "on", "off", "~", "inf", "nan",
    ];
    if words.iter().any(|w| word.eq_ignore_ascii_case(w)) {
        return Some(Token::Word);
    }
    let digits = word.trim_start_matches(['+', '-']);
    let number = digits.starts_with(|c: char| c.is_ascii_digit())
        && (digits.parse::<f64>().is_ok()
            || digits.starts_with("0x")
            // Dates, times and 1_000.
            || digits.bytes().all(|b| b.is_ascii_digit() || b"_:-.TZ+".contains(&b)));
    number.then_some(Token::Number)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Token::*;

    /// All coloured parts, line by line.
    fn colors(format: Format, text: &str) -> Vec<(&str, Token)> {
        let lines = Text::from_bytes(text.as_bytes()).unwrap();
        let spans = Highlighter::new(format).lines(&lines, 0, lines.len());
        let found = text.split('\n').zip(spans).flat_map(|(line, spans)| {
            let mut end = 0;
            for (range, _) in &spans {
                assert!(range.start >= end, "in order: {spans:?}");
                end = range.end;
            }
            spans
                .into_iter()
                .map(|(range, token)| (&line[range], token))
        });
        found.collect()
    }

    #[test]
    fn json() {
        let text = "{\"a\\\"b\" : \"c:\", // no\n \"n\": [-1.5e3, true, null], /* x\n y */ \"ż\": \"open\n}";
        let expected = [
            ("\"a\\\"b\"", Key),
            ("\"c:\"", String),
            ("// no", Comment),
            ("\"n\"", Key),
            ("-1.5e3", Number),
            ("true", Word),
            ("null", Word),
            ("/* x", Comment),
            (" y */", Comment),
            ("\"ż\"", Key),
            ("\"open", String),
        ];
        assert_eq!(colors(Format::Json, text), expected);
    }

    #[test]
    fn toml() {
        let text = "[a.b] # c\nx.y = 'C:\\' # d\nl = [\n  [\"q\", 1],\n]\n[[t]]\ns = \"\"\"\n[no]\n\"\"\"\nd = 2026-01-02\nt = { on = true }";
        let expected = [
            ("[a.b]", Section),
            ("# c", Comment),
            ("x.y", Key),
            ("'C:\\'", String),
            ("# d", Comment),
            ("l", Key),
            ("\"q\"", String),
            ("1", Number),
            ("[[t]]", Section),
            ("s", Key),
            ("\"\"\"", String),
            ("[no]", String),
            ("\"\"\"", String),
            ("d", Key),
            ("2026-01-02", Number),
            ("t", Key),
            ("on", Key),
            ("true", Word),
        ];
        assert_eq!(colors(Format::Toml, text), expected);
    }

    #[test]
    fn yaml() {
        let text = "---\n# c\n- name: http://x # d\n  run: |\n    # text\n\n    a: b\n  on: true\nk: &id [1, 'it''s', {z: 2}]\n\"q r\": \"two\n  lines\"\np: a#b\nt: 12:30";
        let expected = [
            ("---", Section),
            ("# c", Comment),
            ("name", Key),
            ("# d", Comment),
            ("run", Key),
            ("|", Word),
            ("    # text", String),
            ("    a: b", String),
            ("on", Key),
            ("true", Word),
            ("k", Key),
            ("&id", Variable),
            ("1", Number),
            ("'it''s'", String),
            ("z", Key),
            ("2", Number),
            ("\"q r\"", Key),
            ("\"two", String),
            ("  lines\"", String),
            ("p", Key),
            ("t", Key),
            ("12:30", Number),
        ];
        assert_eq!(colors(Format::Yaml, text), expected);
    }

    #[test]
    fn ini() {
        let text = "; c\n[remote \"x\"]\n url = git@x:y\ncolor = #ffcc66\nn: 5\na=yes # d\nplain";
        let expected = [
            ("; c", Comment),
            ("[remote \"x\"]", Section),
            ("url", Key),
            ("color", Key),
            ("n", Key),
            ("5", Number),
            ("a", Key),
            ("yes", Word),
            ("# d", Comment),
        ];
        assert_eq!(colors(Format::Ini, text), expected);
    }

    #[test]
    fn shell() {
        let text = "#!/bin/sh\nA=\"x # y\" # c\nif [ $# -gt 1 ]; then echo a#b \\' ${A%/*}; fi\ncat <<-'EOF' | x\nif 'text\n\tEOF\nB='two\nlines' x\necho $((1 << 2)) <<< z";
        let expected = [
            ("#!/bin/sh", Comment),
            ("A", Key),
            ("\"x # y\"", String),
            ("# c", Comment),
            ("if", Word),
            ("$#", Variable),
            ("1", Number),
            ("then", Word),
            ("${A%/*}", Variable),
            ("fi", Word),
            ("'EOF'", Word),
            ("if 'text", String),
            ("\tEOF", Word),
            ("B", Key),
            ("'two", String),
            ("lines'", String),
            ("1", Number),
            ("2", Number),
        ];
        assert_eq!(colors(Format::Shell, text), expected);
    }

    #[test]
    fn finds_the_format() {
        let detect = |name: &str, line: &str| Format::detect(Some(Path::new(name)), line);
        for (name, format) in [
            ("a/Config.TOML.example", Format::Toml),
            ("x.yml", Format::Yaml),
            (".env.local", Format::Shell),
            (".git/COMMIT_EDITMSG", Format::Comments),
            (".example", Format::Plain),
            ("notes.txt", Format::Plain),
            (".gitignore", Format::Comments),
        ] {
            assert_eq!(detect(name, ""), format, "{name}");
        }
        assert_eq!(detect("run", "#!/usr/bin/env bash"), Format::Shell);
        assert_eq!(detect("run", "#!/usr/bin/python"), Format::Plain);
        assert_eq!(Format::detect(None, "[{\"a\": 1}]"), Format::Json);
        assert_eq!(Format::detect(None, "[section]"), Format::Plain);
    }

    #[test]
    fn a_change_far_above_is_seen() {
        let mut text = Text::from_bytes("a = 1\n".repeat(500).as_bytes()).unwrap();
        let mut highlighter = Highlighter::new(Format::Toml);
        assert_eq!(highlighter.lines(&text, 400, 1)[0][0].1, Key);
        let at = crate::text::Pos::new(70, 0);
        text.swap(at, at, "x = '''");
        highlighter.changed_from(70);
        assert_eq!(highlighter.lines(&text, 400, 1)[0], [(0..5, String)]);
    }

    /// No panics and no endless loops, whatever the text is.
    #[test]
    fn survives_nonsense() {
        let parts = [
            "\"", "'", "\\", "ż", "[", "]", "{", ":", ": ", "#", " #", "<<", "$", "${", "|", "- ",
            "=", "/*", "\"\"\"", " ", "\t", "\r", "1", "-", "&", "%", "---", "\n", "日",
        ];
        let mut seed = 1_usize;
        let mut content = std::string::String::new();
        for _ in 0..30_000 {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345) & 0x7fff_ffff;
            content.push_str(parts[(seed >> 8) % parts.len()]);
        }
        content.push_str(&"ż".repeat(MAX_LINE));
        for format in [
            Format::Json,
            Format::Yaml,
            Format::Toml,
            Format::Ini,
            Format::Shell,
        ] {
            colors(format, &content);
        }
    }
}
