//! How `ex`, `vim` and the other editors of [`EDITORS`] read their command
//! line.
//!
//! This covers the files they edit, the ex commands they are given, and the
//! options that write a file or run what the guard does not read.
//!
//! What those commands write is judged in `detect/editors.rs`.

use crate::arg::{may_split, unknown_start, Arg};
use crate::unit::Unit;
use std::ops::ControlFlow;

/// The editors read here, by key.
///
/// They are vim under each name it is installed as, and `ex`, `vi` and `nvim`.
pub(crate) const EDITORS: [&str; 22] = [
    "ex",
    "vi",
    "vim",
    "nvim",
    "view",
    "vimdiff",
    "gvim",
    "gvimdiff",
    "gview",
    "vim.basic",
    "vim.tiny",
    "vim.nox",
    "vim.gtk",
    "vim.gtk3",
    "vimx",
    "rvim",
    "rview",
    "rgvim",
    "rgview",
    "evim",
    "eview",
    "gex",
];

/// The editors that open their files read-only, as `-R` does.
const READ_ONLY: [&str; 5] = ["view", "gview", "rview", "rgview", "eview"];

/// What the options of an editor's line give it to do.
#[derive(Default)]
pub(crate) struct Line<'a> {
    /// The files it edits.
    pub(crate) files: Vec<&'a Arg>,
    /// The files an option writes (`-w`, `--startuptime`, a viminfo file).
    pub(crate) written: Vec<Arg>,
    /// The ex commands it runs (`-c`, `+cmd`, `--cmd`).
    ///
    /// Each is the text, or the argument when it is dynamic.
    pub(crate) commands: Vec<Result<&'a str, &'a Arg>>,
    /// The first argument that runs what the guard does not read:
    ///
    /// - a script `-S` or `-s` reads
    /// - a vimrc `-u` names
    /// - keys `--remote-send` sends
    /// - a dynamic argument that may be an option
    /// - nvim's `-l` Lua script
    pub(crate) unread: Option<&'a Arg>,
    /// Whether it starts in ex mode (`ex`, `-e`, `-E`).
    ///
    /// In ex mode its input is read as ex commands.
    pub(crate) ex: bool,
    /// Whether it opens its files read-only (`-R`, `-M`, `-m`, `view`).
    ///
    /// Then a file is written only by a command that says so.
    pub(crate) read_only: bool,
    /// Whether its input is something other than commands.
    ///
    /// The input may be the text to edit (`-` out of ex mode), or a script `-s`
    /// types the keys of.
    pub(crate) input_not_commands: bool,
}

/// Whether an editor reads what it runs from the input it is handed.
///
/// The input is a pipe, a file or a here-document. What it runs is ex commands
/// in ex mode, and typed keys otherwise. It does not when that input is the
/// text it edits (`vim -`), or when `-s` gives the keys. Nor does it in ex mode
/// from a here-document of plain text. Those commands are read as `-c`'s are
/// (see `Checker::judge_editor` in `detect/editors.rs`).
pub(crate) fn reads_input(unit: &Unit, key: &str) -> bool {
    let line = editor_line(unit, key);
    if line.ex {
        !matches!(unit.stdin, Some(Arg::Known(_)))
    } else {
        !line.input_not_commands
    }
}

/// Reads an editor's arguments as vim does.
///
/// Options run until `--`, or anywhere with `+cmd`. A bundle of letters
/// (`-es`, `-sc wq`) is read one letter at a time. A letter that takes a
/// value takes the rest of the bundle or the next argument.
///
/// - `-s` is silent mode in ex mode (`ex`, after `-e` or `-E`), and
///   otherwise the script of keys to type.
/// - `-V[N][file]` takes only the rest of its bundle: the digits of a level,
///   then a file it writes.
/// - nvim's `-l script` (`-ll`) runs a Lua script, every word after it the
///   script's.
pub(crate) fn editor_line<'a>(unit: &'a Unit, key: &str) -> Line<'a> {
    let args = unit.args.as_slice();
    let mut line = Line {
        ex: matches!(key, "ex" | "gex"),
        read_only: READ_ONLY.contains(&key),
        ..Line::default()
    };
    let nvim = key == "nvim";
    let mut options = true;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known().filter(|_| options) else {
            // A dynamic argument may be an option, when it may split or starts
            // with one.
            let option = options
                && (may_split(arg, unit.shell)
                    || unknown_start(arg, unit.shell)
                        .is_some_and(|start| start.starts_with(['-', '+'])));
            if option {
                line.unread = line.unread.or(Some(arg));
            } else {
                line.files.push(arg);
            }
            continue;
        };
        if text == "--" {
            options = false;
        } else if let Some(command) = text.strip_prefix('+') {
            // `+`, `+N` and `+/pattern` only move the cursor.
            let moves = command.is_empty()
                || command.starts_with('/')
                || command.bytes().all(|b| b.is_ascii_digit());
            if !moves {
                line.commands.push(Ok(command));
            }
        } else if let Some(long) = text.strip_prefix("--") {
            match long {
                "cmd" => line.commands.extend(iter.next().map(command)),
                "startuptime" | "log" => line.written.extend(iter.next().cloned()),
                "remote-send" | "remote-expr" => {
                    line.unread = line.unread.or(iter.next()).or(Some(arg));
                }
                "servername" | "listen" | "server" => {
                    iter.next();
                }
                _ => {}
            }
        } else if let Some(bundle) = text.strip_prefix('-').filter(|bundle| !bundle.is_empty()) {
            if short_options(&mut line, arg, bundle, nvim, &mut iter).is_break() {
                return line;
            }
        } else if text == "-" {
            // Out of ex mode, the text to edit is read from the input.
            line.input_not_commands |= !line.ex;
        } else {
            line.files.push(arg);
        }
    }
    line
}

/// Reads the letters of a bundle, up to the first that takes a value.
///
/// `bundle` is the option word `arg` with its `-` taken off. It breaks off the
/// whole line when `nvim -l` runs a script, which the guard does not read.
fn short_options<'a>(
    line: &mut Line<'a>,
    arg: &'a Arg,
    bundle: &'a str,
    nvim: bool,
    iter: &mut std::slice::Iter<'a, Arg>,
) -> ControlFlow<()> {
    for (at, letter) in bundle.char_indices() {
        let rest = &bundle[at + letter.len_utf8()..];
        if letter == 'V' {
            let file = rest.trim_start_matches(|c: char| c.is_ascii_digit());
            if !file.is_empty() {
                line.written.push(Arg::Known(file.to_string()));
            }
            break;
        }
        if letter == 'l' && nvim {
            let script = if rest.is_empty() || rest == "l" {
                iter.next()
            } else {
                None
            };
            line.unread = line.unread.or(script).or(Some(arg));
            return ControlFlow::Break(());
        }
        if !takes_value(line, letter, rest) {
            continue;
        }
        let value = if rest.is_empty() { iter.next() } else { None };
        let given = value
            .and_then(Arg::known)
            .or((!rest.is_empty()).then_some(rest));
        match letter {
            'c' => line.commands.push(given.ok_or(value.unwrap_or(arg))),
            's' | 'S' => {
                line.input_not_commands |= letter == 's';
                line.unread = line.unread.or(value).or(Some(arg));
            }
            'u' | 'U' if !matches!(given, Some("NONE" | "NORC" | "DEFAULTS")) => {
                line.unread = line.unread.or(value).or(Some(arg));
            }
            'i' | 'w' | 'W' if given != Some("NONE") => {
                let attached = (!rest.is_empty()).then(|| Arg::Known(rest.to_string()));
                line.written.extend(value.cloned().or(attached));
            }
            _ => {}
        }
        break;
    }
    ControlFlow::Continue(())
}

/// Whether the one-letter option `letter`, with `rest` of its bundle after it,
/// takes a value.
///
/// A flag that sets the mode of `line` sets it here.
fn takes_value(line: &mut Line<'_>, letter: char, rest: &str) -> bool {
    match letter {
        'e' | 'E' => {
            line.ex = true;
            false
        }
        'R' | 'M' | 'm' => {
            line.read_only = true;
            false
        }
        's' => !line.ex,
        'w' => !rest.starts_with(|c: char| c.is_ascii_digit()),
        'c' | 'S' | 'u' | 'U' | 'i' | 'W' | 'T' | 't' | 'q' => true,
        _ => false,
    }
}

/// Returns an ex command given as an argument.
///
/// It is the command's text, or the argument when it is dynamic.
fn command(arg: &Arg) -> Result<&str, &Arg> {
    arg.known().ok_or(arg)
}
