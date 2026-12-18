//! The rules about `ex` and `vim`.
//!
//! They judge the files these editors edit, and the files their commands and
//! options write. They also judge the commands they run that the guard does
//! not read.
//!
//! How they read their command line is in `programs/editors.rs`.

use super::Checker;
use crate::programs::editors::editor_line;
use crate::unit::InputReader;
use crate::unit::{Arg, Unit};
use crate::Rule;

/// What a command or a script the guard does not read says.
const UNREAD: &str = "runs editor commands the guard does not read";

impl Checker<'_> {
    /// Judges what `ex`, `vi`, `vim`, `nvim`, `view`, `vimdiff` and `gvim` write.
    ///
    /// Each file it is given may be written, with or without a command that
    /// says so, since an editor's input may hold `:wq` too. So may each file
    /// an ex command on the line names (`-c 'w /etc/x'`). A command the guard
    /// does not read (`!`, `call`, `source`, `normal`, `edit`) is code it does
    /// not read. In ex mode, a here-document of plain text holds more
    /// commands. A file opened read-only (`-R`, `view`) is written only by a
    /// command that writes it. What an input it reads holds is judged as an
    /// input (see [`reads_input`](crate::programs::editors::reads_input)).
    pub(super) fn judge_editor(&mut self, unit: &Unit, key: &str) {
        let shell = unit.shell;
        let mut line = editor_line(unit, key);
        if line.ex && unit.reads == InputReader::Nothing {
            if let Some(Arg::Known(text)) = &unit.stdin {
                line.commands.push(Ok(text));
            }
        }
        let current = match line.files.as_slice() {
            [only] => only.known(),
            _ => None,
        };
        let mut writes_current = false;
        let mut written = Vec::new();
        let mut unread = line.unread.map(Some);
        for command in &line.commands {
            match command {
                Ok(text) => match ex_writes(text, ExNesting::Top, current) {
                    Some(writes) => {
                        writes_current |= writes.current;
                        written.extend(writes.files);
                    }
                    None => unread = unread.or(Some(None)),
                },
                Err(arg) => unread = unread.or(Some(Some(*arg))),
            }
        }
        if !line.read_only || writes_current {
            for file in &line.files {
                self.judge_content_write(shell, unit.scope(), file, "edits");
            }
        }
        for file in line.written.iter().chain(&written) {
            self.judge_content_write(shell, unit.scope(), file, "writes to");
        }
        if let Some(target) = unread {
            self.add_finding(Rule::Unknown, UNREAD, target);
        }
    }
}

/// What an ex command does, by its name.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ex {
    /// Writes the file it names, or the file it edits (`w`, `wq`, `x`,
    /// `saveas`, `update`).
    Write,
    /// Works on the lines of the file and writes nothing (`d`, `j`, `q`).
    Plain,
    /// Substitutes text, with code only in a `\=` expression.
    Substitute,
    /// Runs its command on each line that matches (`g`, `v`).
    Global,
    /// Sets options.
    ///
    /// The guard reads only the options that change how the text is read or
    /// written (`set ff=unix`).
    Set,
}

/// The ex commands the guard reads.
///
/// Each has its full name, the shortest abbreviation vim takes, and what it
/// does.
const EX_COMMANDS: [(&str, usize, Ex); 28] = [
    ("write", 1, Ex::Write),
    ("wq", 2, Ex::Write),
    ("wqall", 3, Ex::Write),
    ("wall", 2, Ex::Write),
    ("xit", 1, Ex::Write),
    ("xall", 2, Ex::Write),
    ("exit", 3, Ex::Write),
    ("update", 2, Ex::Write),
    ("saveas", 3, Ex::Write),
    ("quit", 1, Ex::Plain),
    ("qall", 2, Ex::Plain),
    ("quitall", 5, Ex::Plain),
    ("cquit", 2, Ex::Plain),
    ("substitute", 1, Ex::Substitute),
    ("delete", 1, Ex::Plain),
    ("join", 1, Ex::Plain),
    ("move", 1, Ex::Plain),
    ("copy", 2, Ex::Plain),
    ("t", 1, Ex::Plain),
    ("print", 1, Ex::Plain),
    ("number", 2, Ex::Plain),
    ("list", 1, Ex::Plain),
    ("sort", 3, Ex::Plain),
    ("global", 1, Ex::Global),
    ("vglobal", 1, Ex::Global),
    ("set", 2, Ex::Set),
    ("setlocal", 4, Ex::Set),
    ("setglobal", 4, Ex::Set),
];

/// The options `:set` may change that write and run nothing, by full and
/// short name.
const PLAIN_OPTIONS: [&str; 50] = [
    "all",
    "autoindent",
    "ai",
    "binary",
    "bin",
    "bomb",
    "compatible",
    "cp",
    "encoding",
    "enc",
    "endofline",
    "eol",
    "expandtab",
    "et",
    "fileencoding",
    "fenc",
    "fileencodings",
    "fencs",
    "fileformat",
    "ff",
    "fileformats",
    "ffs",
    "fixendofline",
    "fixeol",
    "hlsearch",
    "hls",
    "ignorecase",
    "ic",
    "incsearch",
    "is",
    "list",
    "magic",
    "more",
    "number",
    "nu",
    "paste",
    "shiftwidth",
    "sw",
    "smartcase",
    "scs",
    "softtabstop",
    "sts",
    "tabstop",
    "ts",
    "textwidth",
    "tw",
    "wrap",
    "wrapscan",
    "ws",
    "undolevels",
];

/// What a list of ex commands writes.
#[derive(Default)]
struct Writes {
    /// The files it writes by name.
    files: Vec<Arg>,
    /// Whether it writes the file it edits (`w`, `wq`, `x` with no name).
    current: bool,
}

/// Returns whether the words of a `:set` change only options that write and run nothing.
///
/// Examples are `ff=unix`, `noet`, `ts&`, `ic!` and `ff?`.
fn plain_set(argument: &str) -> bool {
    argument.split_whitespace().all(|word| {
        let name = word
            .split(['=', ':', '+', '-', '^', '!', '&', '?'])
            .next()
            .unwrap_or(word);
        let name = ["no", "inv"]
            .iter()
            .find_map(|prefix| {
                name.strip_prefix(prefix)
                    .filter(|base| PLAIN_OPTIONS.contains(base))
            })
            .unwrap_or(name);
        PLAIN_OPTIONS.contains(&name)
    })
}

/// Where an ex command that [`ex_writes`] reads stands.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ExNesting {
    /// On the editor's command line, or in its input.
    Top,
    /// In the command a `:g` runs on each line it matches.
    InGlobal,
}

/// Returns what a list of ex commands writes.
///
/// It is the files it names (`w /etc/x`, `saveas f`), and whether it writes the
/// file it edits. A named file is dynamic when vim expands it: `$X`, a
/// wildcard, or `%` except where it stands for `current`, the one file edited.
///
/// `None` when it holds a command the guard does not read, or a write through a
/// program (`w !sh`). A bar or a new line ends a command, and `"` starts a
/// comment to the end of its line. In the command a `:g` runs
/// ([`ExNesting::InGlobal`]) another `:g` is not read.
fn ex_writes(text: &str, nesting: ExNesting, current: Option<&str>) -> Option<Writes> {
    let mut writes = Writes::default();
    let mut rest = text;
    loop {
        rest = skip_range(rest.trim_start_matches([' ', '\t', '\r', '\n', ':', '|']));
        if rest.is_empty() {
            return Some(writes);
        }
        if let Some(comment) = rest.strip_prefix('"') {
            rest = comment.split_once('\n').map_or("", |(_, next)| next);
            continue;
        }
        let (kind, after) = ex_command(rest)?;
        if kind == Ex::Global {
            if nesting == ExNesting::InGlobal {
                return None;
            }
            // The rest of the line, bars and all, is the command `:g` runs
            // on each line its pattern matches.
            let after = after.trim_start();
            let delimiter = after.chars().next()?;
            if delimiter.is_ascii_alphanumeric() || matches!(delimiter, '"' | '|' | '\\' | '\n') {
                return None;
            }
            let inner = skip_pattern(&after[delimiter.len_utf8()..], delimiter);
            let (inner, next) = inner.split_once('\n').unwrap_or((inner, ""));
            let found = ex_writes(inner, ExNesting::InGlobal, current)?;
            writes.current |= found.current;
            writes.files.extend(found.files);
            rest = next;
            continue;
        }
        let (argument, next) = split_bar(after);
        match kind {
            Ex::Write => match write_target(argument, current) {
                Target::File(file) => writes.files.push(file),
                Target::Current => writes.current = true,
                Target::Program => return None,
            },
            Ex::Substitute if argument.contains("\\=") => return None,
            Ex::Set if !plain_set(argument) => return None,
            _ => {}
        }
        rest = next;
    }
}

/// Returns the kind of ex command at the front of `rest`, and the rest.
///
/// What follows its name has a `!` after the name taken off. It is `None` for
/// a command the guard does not read.
fn ex_command(rest: &str) -> Option<(Ex, &str)> {
    let length = match rest.as_bytes()[0] {
        byte if byte.is_ascii_alphabetic() => {
            rest.bytes().take_while(u8::is_ascii_alphabetic).count()
        }
        b'&' if rest.starts_with("&&") => 2,
        b'&' | b'~' | b'#' | b'=' => 1,
        byte @ (b'<' | b'>') => rest.bytes().take_while(|&b| b == byte).count(),
        b'|' | b'\n' => 0,
        _ => return None,
    };
    let (name, after) = rest.split_at(length);
    let after = after.strip_prefix('!').unwrap_or(after);
    let kind = match name {
        "" | "<" | ">" | "#" | "=" => Ex::Plain,
        "&" | "&&" | "~" => Ex::Substitute,
        name if name.starts_with(['<', '>']) => Ex::Plain,
        name => {
            EX_COMMANDS
                .iter()
                .find(|(full, least, _)| name.len() >= *least && full.starts_with(name))?
                .2
        }
    };
    Some((kind, after))
}

/// Where a write command writes.
enum Target {
    /// The file it names.
    File(Arg),
    /// The file the editor edits: the command names none.
    Current,
    /// A program (`w !sh`).
    Program,
}

/// Returns where a write command's argument writes.
///
/// The target comes after its `++opt` words and a `>>`, if any.
///
/// A `%` (not `%:` and a modifier) is `current`, the one file the editor edits,
/// when there is one.
fn write_target(argument: &str, current: Option<&str>) -> Target {
    let mut text = argument.trim();
    while let Some(option) = text.strip_prefix("++") {
        text = option
            .split_once([' ', '\t'])
            .map_or("", |(_, rest)| rest)
            .trim_start();
    }
    let text = text.strip_prefix(">>").unwrap_or(text).trim();
    if text.starts_with('!') {
        return Target::Program;
    }
    if text.is_empty() {
        return Target::Current;
    }
    let expanded = |text: &str| text.contains(['%', '#', '<', '`', '$', '*', '?', '[', '{', '\\']);
    Target::File(match current {
        Some(file) if !text.contains("%:") && !expanded(&text.replace('%', "")) => {
            Arg::Known(text.replace('%', file))
        }
        _ if expanded(text) => Arg::Unknown(text.to_string()),
        _ => Arg::Known(text.to_string()),
    })
}

/// Returns the text past an ex range.
///
/// A range holds line numbers, `.`, `$`, `%`, marks (`'a`) and patterns
/// (`/x/`, `?x?`). It also holds the `,`, `;`, `+` and `-` between them.
fn skip_range(mut text: &str) -> &str {
    loop {
        let Some(first) = text.chars().next() else {
            return text;
        };
        text = match first {
            '%' | '$' | '.' | ',' | ';' | '+' | '-' | ' ' | '\t' => &text[1..],
            digit if digit.is_ascii_digit() => &text[1..],
            '\'' => {
                let mark = text[1..].chars().next().map_or(0, char::len_utf8);
                &text[1 + mark..]
            }
            '/' | '?' => skip_pattern(&text[1..], first),
            '\\' if text[1..].starts_with(['/', '?', '&']) => &text[2..],
            _ => return text,
        };
    }
}

/// Returns the text past a pattern that ends at `delimiter`.
///
/// A `\` escapes the character after it. It is all of the text when the
/// pattern does not end.
fn skip_pattern(text: &str, delimiter: char) -> &str {
    let mut chars = text.char_indices();
    while let Some((at, c)) = chars.next() {
        if c == '\\' {
            chars.next();
        } else if c == delimiter {
            return &text[at + c.len_utf8()..];
        }
    }
    ""
}

/// Returns an ex command's argument, and the text after it.
///
/// The argument runs up to the first `|` a `\` does not escape, or the end of
/// its line.
fn split_bar(text: &str) -> (&str, &str) {
    let mut chars = text.char_indices();
    while let Some((at, c)) = chars.next() {
        if c == '\\' && !text[at + 1..].starts_with('\n') {
            chars.next();
        } else if c == '|' || c == '\n' {
            return (&text[..at], &text[at + 1..]);
        }
    }
    (text, "")
}
