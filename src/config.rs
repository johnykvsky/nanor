//! Settings from `~/.config/nanorust/config.toml`.

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::theme::{Colors, Theme, ThemeName};

/// The file for the first start: all settings with their default values.
const TEMPLATE: &str = r##"# Settings of nanorust. They are read when it starts.
# A line that is missing means the default value.

# Numbers in front of the lines. F4 switches them.
line_numbers = true

# Continue long lines in the next row. F2 switches it.
wrap = false

# Columns of a tab.
tab_width = 4

# What the Tab key inserts if the file has no indented lines yet:
# true for spaces, false for a tab.
tab_spaces = true

# A new line starts as far to the right as the one above.
auto_indent = true

# Colours in JSON, YAML, TOML, INI and shell files.
highlight = true

# "terminal": the colours of your terminal.
# For dark terminals: "mariana", "catppuccin", "gruvbox". For light ones: "light".
# The background is always that of the terminal.
theme = "terminal"

# Changes single colours of the theme: "#ffcc66", or a name such as "yellow".
# Has to stay at the end of the file. Remove the # in front of a line to use it.
[colors]
# key = "blue"
# string = "green"
# number = "yellow"
# word = "magenta"
# comment = "darkgray"
# section = "lightblue"
# variable = "cyan"
# line_number = "darkgray"
# found = "yellow"
# error = "red"
# hint = "darkgray"
# bar = "cyan"
# bar_text = "black"
"##;

// Unknown names are an error, so that a typo is reported and not ignored.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub line_numbers: bool,
    pub wrap: bool,
    pub tab_width: u8,
    /// Only for files without indented lines.
    pub tab_spaces: bool,
    pub auto_indent: bool,
    pub highlight: bool,
    pub theme: ThemeName,
    /// Changes to the theme.
    pub colors: Colors,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            line_numbers: true,
            wrap: false,
            tab_width: 4,
            tab_spaces: true,
            auto_indent: true,
            highlight: true,
            theme: ThemeName::Terminal,
            colors: Colors::default(),
        }
    }
}

impl Config {
    pub fn theme(&self) -> Theme {
        Theme::new(self.theme, &self.colors)
    }
}

pub fn path() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::home_dir().map(|h| h.join(".config")))
        .map(|p| p.join("nanorust/config.toml"))
}

/// Reads the settings, and creates the file when there is none. A broken file
/// is left alone: the defaults apply and the message says what is wrong.
pub fn load(path: &Path) -> (Config, Option<String>) {
    let problem = |what: &str, e: &dyn std::fmt::Display| {
        let e = e.to_string();
        // One line is all there is room for.
        let e = e.split_whitespace().collect::<Vec<_>>().join(" ");
        let message = format!("Default settings are used. {what} {}: {e}", path.display());
        (Config::default(), Some(message))
    };
    match fs::read_to_string(path) {
        Ok(text) => match toml::from_str::<Config>(&text) {
            Ok(config) if !(1..=16).contains(&config.tab_width) => {
                problem("Mistake in", &"tab_width has to be 1 to 16")
            }
            Ok(config) => (config, None),
            Err(e) => {
                let before = &text[..e.span().map_or(0, |s| s.start)];
                let line = before.matches('\n').count() + 1;
                problem("Mistake in", &format!("line {line}, {}", e.message()))
            }
        },
        // An editor has to work without a home folder that can be written.
        Err(e) if e.kind() == ErrorKind::NotFound => {
            // The file is only for convenience.
            let _ = create(path);
            (Config::default(), None)
        }
        Err(e) => problem("Cannot read", &e),
    }
}

fn create(path: &Path) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?
        .write_all(TEMPLATE.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_a_file_that_loads_again() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("nanorust/config.toml");
        assert_eq!(load(&file), (Config::default(), None));
        assert!(fs::read_to_string(&file).unwrap().contains("line_numbers"));
        assert_eq!(load(&file), (Config::default(), None));
    }

    #[test]
    fn the_template_has_every_setting_with_its_default() {
        let template: toml::Table = toml::from_str(TEMPLATE).unwrap();
        let defaults = toml::Table::try_from(Config::default()).unwrap();
        assert_eq!(template, defaults);
    }

    #[test]
    fn the_colors_in_the_template_are_the_default_ones() {
        let used = TEMPLATE.split_once("[colors]").unwrap().1.replace("# ", "");
        let colors: Colors = toml::from_str(&used).unwrap();
        let theme = Theme::new(ThemeName::Terminal, &Colors::default());
        assert_eq!(Theme::new(ThemeName::Terminal, &colors), theme);
        // The other way round: none is missing.
        assert_eq!(Theme::new(ThemeName::Light, &colors), theme);
    }

    #[test]
    fn a_broken_file_is_reported_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        for (text, reason) in [
            ("\noops", "line 2"),
            ("wrap = true\nline_number = true", "line 2"),
            ("tab_width = 0", "1 to 16"),
        ] {
            fs::write(&file, text).unwrap();
            let (config, error) = load(&file);
            assert_eq!(config, Config::default());
            let error = error.unwrap();
            assert!(error.contains(reason) && !error.contains('\n'), "{error}");
            assert_eq!(fs::read_to_string(&file).unwrap(), text);
        }
        fs::write(&file, "wrap = true").unwrap();
        assert!(load(&file).0.wrap);
    }

    #[test]
    fn works_without_a_place_for_settings() {
        assert_eq!(
            load(Path::new("/proc/no/config.toml")),
            (Config::default(), None)
        );
    }
}
