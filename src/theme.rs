//! Colours. The background and normal text are always those of the terminal.

use ratatui::style::{Color, Style};
use serde::Deserialize;

use crate::syntax::Token;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(rename_all = "lowercase")]
pub enum ThemeName {
    /// The 16 colours of the terminal, so it follows the terminal's own theme.
    #[default]
    Terminal,
    Mariana,
    Catppuccin,
    Gruvbox,
    /// For terminals with a light background.
    Light,
}

/// A colour in the settings: a name such as `yellow`, or `#ffcc66`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct Paint(Color);

impl TryFrom<String> for Paint {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        text.parse()
            .map(Self)
            .map_err(|_| format!("`{text}` is not a colour, use a name or \"#rrggbb\""))
    }
}

#[cfg(test)]
impl serde::Serialize for Paint {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0.to_string())
    }
}

/// One list of names for the theme and for the settings that change it.
macro_rules! colors {
    ($($(#[$doc:meta])* $name:ident,)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct Theme {
            $($(#[$doc])* pub $name: Color,)*
        }

        /// What `[colors]` in the settings changes.
        #[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
        #[cfg_attr(test, derive(serde::Serialize))]
        #[serde(default, deny_unknown_fields)]
        pub struct Colors {
            $($name: Option<Paint>,)*
        }

        impl Theme {
            pub fn new(name: ThemeName, colors: &Colors) -> Self {
                let theme = Self::named(name);
                Self {
                    $($name: colors.$name.map_or(theme.$name, |paint| paint.0),)*
                }
            }
        }

        #[cfg(test)]
        const NAMES: &[&str] = &[$(stringify!($name)),*];
    };
}

colors! {
    key,
    string,
    number,
    /// `true`, `null`, and keywords of the shell.
    word,
    comment,
    section,
    variable,
    line_number,
    /// Text that was searched for.
    found,
    error,
    /// Signs that are not part of the text.
    hint,
    /// The strip at the top.
    bar,
    bar_text,
}

impl Theme {
    fn named(name: ThemeName) -> Self {
        let rgb = Color::from_u32;
        match name {
            ThemeName::Terminal => Self {
                key: Color::Blue,
                string: Color::Green,
                number: Color::Yellow,
                word: Color::Magenta,
                comment: Color::DarkGray,
                section: Color::LightBlue,
                variable: Color::Cyan,
                line_number: Color::DarkGray,
                found: Color::Yellow,
                error: Color::Red,
                hint: Color::DarkGray,
                bar: Color::Cyan,
                bar_text: Color::Black,
            },
            ThemeName::Mariana => Self {
                key: rgb(0x7aaee3),
                string: rgb(0x99c794),
                number: rgb(0xf9ae58),
                word: rgb(0xc695c6),
                comment: rgb(0x9aa2ae),
                section: rgb(0xf9ae58),
                variable: rgb(0x5fb4b4),
                line_number: rgb(0x9aa2ae),
                found: rgb(0xf9ae58),
                error: rgb(0xf97b80),
                hint: rgb(0x9aa2ae),
                bar: rgb(0x7aaee3),
                bar_text: rgb(0x1b2229),
            },
            ThemeName::Catppuccin => Self {
                key: rgb(0x89b4fa),
                string: rgb(0xa6e3a1),
                number: rgb(0xf9e2af),
                word: rgb(0xf5c2e7),
                comment: rgb(0xa6adc8),
                section: rgb(0xfab387),
                variable: rgb(0x94e2d5),
                line_number: rgb(0xa6adc8),
                found: rgb(0xf9e2af),
                error: rgb(0xf38ba8),
                hint: rgb(0xa6adc8),
                bar: rgb(0xcba6f7),
                bar_text: rgb(0x11111b),
            },
            ThemeName::Gruvbox => Self {
                key: rgb(0x8fb3a5),
                string: rgb(0xb8bb26),
                number: rgb(0xfabd2f),
                word: rgb(0xdf97aa),
                comment: rgb(0xb8a993),
                section: rgb(0xfe8019),
                variable: rgb(0x8ec07c),
                line_number: rgb(0xb8a993),
                found: rgb(0xfabd2f),
                error: rgb(0xff7a66),
                hint: rgb(0xb8a993),
                bar: rgb(0xd79921),
                bar_text: rgb(0x1d2021),
            },
            ThemeName::Light => Self {
                key: rgb(0x0550ae),
                string: rgb(0x116329),
                number: rgb(0x953800),
                word: rgb(0x7a3fc4),
                comment: rgb(0x57606a),
                section: rgb(0x953800),
                variable: rgb(0x0a6070),
                line_number: rgb(0x57606a),
                found: rgb(0x953800),
                error: rgb(0xb31d28),
                hint: rgb(0x57606a),
                bar: rgb(0x0550ae),
                bar_text: rgb(0xffffff),
            },
        }
    }

    pub fn strip(&self) -> Style {
        Style::new().fg(self.bar_text).bg(self.bar)
    }

    /// Text that was searched for.
    pub fn found(&self) -> Style {
        Style::new().fg(self.bar_text).bg(self.found)
    }

    pub fn token(&self, token: Token) -> Style {
        Style::new().fg(match token {
            Token::Key => self.key,
            Token::String => self.string,
            Token::Number => self.number,
            Token::Word => self.word,
            Token::Comment => self.comment,
            Token::Section => self.section,
            Token::Variable => self.variable,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As in the web guidelines (WCAG): 1 is invisible, 21 is black on white.
    fn contrast(a: Color, b: Color) -> f64 {
        let light = |color| {
            let Color::Rgb(r, g, b) = color else {
                panic!("{color} has no fixed value");
            };
            let part = |v: u8| {
                let v = f64::from(v) / 255.0;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * part(r) + 0.7152 * part(g) + 0.0722 * part(b)
        };
        let (a, b) = (light(a), light(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn everything_is_readable() {
        // Usual terminal backgrounds, from black to the lightest dark one.
        let dark = [0x000000, 0x1e1e1e, 0x282828, 0x303841];
        let light = [0xffffff, 0xfafafa, 0xeff1f5];
        for (name, backgrounds) in [
            (ThemeName::Mariana, &dark[..]),
            (ThemeName::Catppuccin, &dark),
            (ThemeName::Gruvbox, &dark),
            (ThemeName::Light, &light),
        ] {
            let t = Theme::named(name);
            let on_background = [
                t.key,
                t.string,
                t.number,
                t.word,
                t.comment,
                t.section,
                t.variable,
                t.line_number,
                t.error,
                t.hint,
            ];
            for color in on_background {
                for &background in backgrounds {
                    let contrast = contrast(color, Color::from_u32(background));
                    assert!(
                        contrast >= 4.5,
                        "{name:?} {color} on {background:06x}: {contrast:.1}"
                    );
                }
            }
            for strip in [t.bar, t.found] {
                let contrast = contrast(t.bar_text, strip);
                assert!(contrast >= 4.5, "{name:?} strip {strip}: {contrast:.1}");
            }
        }
    }

    #[test]
    fn settings_change_single_colors() {
        for name in NAMES {
            let colors: Colors = toml::from_str(&format!("{name} = \"#010203\"")).unwrap();
            let theme = Theme::new(ThemeName::Gruvbox, &colors);
            assert_ne!(theme, Theme::named(ThemeName::Gruvbox), "{name}");
        }
        let colors: Colors = toml::from_str("key = 'light-red'").unwrap();
        let theme = Theme::new(ThemeName::Terminal, &colors);
        assert_eq!((theme.key, theme.string), (Color::LightRed, Color::Green));
        let error = toml::from_str::<Colors>("key = 'yelow'").unwrap_err();
        assert!(error.to_string().contains("`yelow` is not a colour"));
        assert!(toml::from_str::<Colors>("keys = 'red'").is_err());
    }
}
