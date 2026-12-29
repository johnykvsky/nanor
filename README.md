# nanorust

A simple text editor for the terminal, for quick changes to settings and notes.

[![CI](https://github.com/johnykvsky/nanorust/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/johnykvsky/nanorust/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)
![Rust 1.88+](https://img.shields.io/badge/rust-1.88%2B-orange)
![Platform: Linux](https://img.shields.io/badge/platform-Linux-lightgrey)

![nanorust with a YAML file](nanorust.png)

## Features

- The usual keys: Ctrl+S saves, Ctrl+Z undoes, Ctrl+C and Ctrl+V copy and paste, Shift+arrows select
- Colours for JSON, YAML, TOML, INI and shell files
- Line numbers and wrapping of long lines, both switched with one key
- Search while typing, and going to a line
- Indents new lines, and uses tabs or spaces as the file does
- Saves in one step where possible, so there is never half a file
- Asks before overwriting a file that another program has changed
- Keeps unsaved text when the terminal is closed
- Settings in one TOML file with comments, five colour themes
- Small and quick: see [Benchmark](#benchmark)

## Download

[Releases](https://github.com/johnykvsky/nanorust/releases) have a build for x86-64, made on Ubuntu
24.04: it needs glibc 2.39 or newer. To install it for the current user, with `~/.local/bin` in your
`PATH`:

```sh
tar -xzf nanorust-*-linux-x86_64.tar.gz -C ~/.local --strip-components=1
```

## Build and install

Needs Rust 1.88 or newer.

```sh
make build
make install     # to ~/.local/bin
```

## Usage

```sh
nanorust notes.txt
nanorust +12:5 notes.txt     # line 12, character 5. Also: notes.txt:12:5
command | nanorust -         # text from another program
```

As the editor of git and other programs: `export EDITOR=nanorust`.

## Companion app

[midrust](https://github.com/johnykvsky/midrust) is a simple single-panel file manager for the
terminal, with the same colour themes and the same kind of settings file. Each works without the
other. To edit files with nanorust on F4 there, set this in `~/.config/midrust/config.toml`:

```toml
editor = "nanorust"
```

## Keys

| Key | Action |
|---|---|
| Ctrl+S | Save |
| Ctrl+O | Save under another name |
| Ctrl+Q, F10 | Quit |
| Ctrl+Z, Ctrl+Y | Undo, redo |
| Shift with arrows, Home, End, PgUp, PgDn | Select. Ctrl+A selects everything, Esc nothing |
| Ctrl+X, Ctrl+C, Ctrl+V | Cut, copy, paste. Without a selection: the whole line |
| Ctrl+F | Find. Up and Down: other matches, Enter: stay there, Esc: back |
| Ctrl+N or F3, Ctrl+P | Next and previous match. Shift+F3 works in some terminals |
| Ctrl+G | Go to a line: `12`, `12:5`, or `-1` for the last one |
| Tab, Shift+Tab | Indent the selected lines more or less |
| Ctrl+Left, Ctrl+Right | Move by words |
| Ctrl+Backspace, Ctrl+Delete | Delete a word |
| Ctrl+Up, Ctrl+Down | Scroll |
| Ctrl+Home, Ctrl+End | Start and end of the text |
| F1 | Help: version and all keys |
| F2, F4 | Wrap long lines, line numbers |

### Good to know

- Small letters in a search also find capital ones. With a capital letter only exact matches count.
- A file keeps its line breaks (LF or CRLF), its byte order mark, and a missing line break at the end.
  New files end with a line break.
- If the terminal is closed or the program is stopped, unsaved text goes to `NAME.save` next to the
  file. The next start mentions it.
- Saving keeps the owner, permissions, access lists, links and other names of a file. Where replacing
  it in one step would lose one of them, the file is overwritten instead.
- Copying uses `wl-copy`, `xclip` or `xsel`. Without them, and over ssh, it asks the terminal (OSC 52),
  which not every terminal allows. The terminal's own paste, often Ctrl+Shift+V, always works.

## Settings

`~/.config/nanorust/config.toml` is created on the first start, with a comment for every setting.
It is read at every start.

| Setting | Default | Meaning |
|---|---|---|
| `line_numbers` | `true` | Numbers in front of the lines |
| `wrap` | `false` | Continue long lines in the next row |
| `tab_width` | `4` | Columns of a tab |
| `tab_spaces` | `true` | Tab inserts spaces, if the file has no indented lines yet |
| `auto_indent` | `true` | A new line starts as far to the right as the one above |
| `highlight` | `true` | Colours in files of a known format |
| `theme` | `"terminal"` | `"terminal"`, `"mariana"`, `"catppuccin"`, `"gruvbox"` or `"light"` |

The background and normal text are always those of the terminal. All themes but `terminal` need a
terminal with 24-bit colours. Single colours can be changed at the end of the file, with `#rrggbb` or
a name such as `yellow`:

```toml
[colors]
comment = "#9aa2ae"
```

The names are `key`, `string`, `number`, `word` (such as `true`), `comment`, `section`, `variable`,
`line_number`, `found`, `error`, `hint`, `bar` and `bar_text`.

## Benchmark

Compared with [GNU nano](https://nano-editor.org) 9.3 from the Manjaro packages. December 2026, AMD
Ryzen 7 5800H, Manjaro Linux. Lower is better.

| | nanorust | nano with colours | nano without |
|---|---|---|---|
| Startup until the text is visible | **2.1 ms** | 4.5 ms | 3.0 ms |
| Memory, small file | 1.7 MB | 2.1 MB | **1.6 MB** |
| Response to a typed letter | 0.3 ms | 0.1 ms | **0.1 ms** |
| Open 86 MB, 1.5 million lines | **120 ms** | 421 ms | 420 ms |
| Memory, 86 MB file | **128 MB** | 208 MB | 208 MB |
| Find a word at its end | **183 ms** | 356 ms | 355 ms |
| Save it | **56 ms** | 154 ms | 152 ms |
| Open one line of 11 MB | **11.8 ms** | 919 ms | 50 ms |
| Response to a letter at its end | **37 ms** | 984 ms | 98 ms |
| Program size | 1.1 MB | **0.3 MB** | **0.3 MB** |

- `make bench` repeats this. Medians of 5 to 50 runs in a simulated terminal of 140x40, only 3 for
  opening the long line. A real terminal adds its own time. Memory is the proportional share (PSS);
  the one with the small file is a single reading.
- nano has colours for far more formats, and Manjaro leaves them all off. "With colours" loads all
  that come with nano, "without" none.
- The files were on a RAM disk. With a real disk, saving takes longer in both.
- nano does more: replacing, regular expressions, several files, spell checking, macros and more.

## Limits

- One file at a time, up to 1 GB, and only UTF-8. Other files are refused, not damaged.
- No replacing, regular expressions, mouse, plugins or completion.
- Colours stop after 8,192 bytes of a line. Multi-line values without quotes in YAML have none.
- Characters that depend on their neighbours, such as Arabic letters, look as the terminal draws them.
- While a file is overwritten and not replaced (see above), a power cut can damage it.
- `kill -9` and power cuts lose unsaved text. The first can leave a hidden `.nanorust-*.tmp` file.
- A program that watches one single file, such as a container with that file mounted, may not notice
  that it was replaced.
- macOS was never built or tested.

## Development

`make check` runs formatting, clippy and all tests. GitHub runs the same on every push, and also
checks the oldest supported Rust and known security problems in the dependencies. Releases are
started by hand: raise the version in `Cargo.toml`, then Actions > Release > Run workflow.

MIT license.
