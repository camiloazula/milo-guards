//! Reading the text of a cmd command: unquoted operators, carets, variables
//! and escapes.

use std::ops::Range;

use super::percent_expansion::{self, CmdVariables};
use super::place;
use crate::unit::{Arg, Split};

/// Returns how many bytes of `rest`, the text after a `^`, the caret escapes.
///
/// It escapes the character after it. When that is a line break (`\r\n` or
/// `\n`), it joins the next line, and escapes the first character of that
/// line too.
pub(super) fn caret_escapes(rest: &str) -> usize {
    let line = if rest.starts_with("\r\n") {
        2
    } else {
        usize::from(rest.starts_with('\n'))
    };
    line + rest[line..].chars().next().map_or(0, char::len_utf8)
}

/// Finds the first character of `text` that `stop` takes.
///
/// It is looked for outside double quotes and `%…%`, since cmd puts a
/// variable's value in before it reads the word. A character escaped with
/// `^` does not count.
pub(super) fn find_unquoted(text: &str, stop: impl Fn(char) -> bool) -> Option<usize> {
    let mut quoted = false;
    let mut skip = 0;
    for (at, c) in text.char_indices() {
        if at < skip {
            continue;
        }
        match c {
            '"' => quoted = !quoted,
            _ if quoted => {}
            '^' => skip = at + 1 + caret_escapes(&text[at + 1..]),
            '%' => {
                if let Some(close) = text[at + 1..].find('%') {
                    skip = at + close + 2;
                }
            }
            _ if stop(c) => return Some(at),
            _ => {}
        }
    }
    None
}

/// Returns the text cmd runs for `text`, a comment the grammar reads, with `'VBS` escaped.
///
/// A caret goes before each `'VBS` outside double quotes, so the grammar no
/// longer reads a comment for it. Then cmd takes the caret off: `rd /s /q C:\
/// ^'VBS` runs as `rd /s /q C:\ 'VBS` does. In quotes a caret stays. So a
/// `'VBS` there that the grammar may read a comment for cannot be read: the
/// answer is `None`. Such a `'VBS` comes after a space or a tab, or at the
/// start. A comment with no `'VBS` outside quotes to put a caret before is
/// `None` too.
pub(super) fn vbs_read(text: &str) -> Option<String> {
    let mut read = String::with_capacity(text.len() + 16);
    let mut quoted = false;
    let mut escaped = false;
    let mut changed = false;
    let mut previous = None;
    for (at, c) in text.char_indices() {
        if !escaped && c == '\'' && text[at..].starts_with("'VBS") {
            if !quoted {
                read.push('^');
                changed = true;
            } else if matches!(previous, None | Some(' ' | '\t')) {
                return None;
            }
        }
        read.push(c);
        if escaped {
            escaped = false;
        } else if c == '"' {
            quoted = !quoted;
        } else if c == '^' && !quoted {
            escaped = true;
        }
        previous = Some(c);
    }
    changed.then_some(read)
}

/// An argument and where it is in the source.
pub(super) type ArgInSource = (Arg, Range<usize>);

/// Returns one way cmd may read a command's first word (see [`CmdWalker::word`]).
///
/// It is `written`, a word as written, without the double quotes around it. The
/// text must be one plain word or one in a pair of quotes. `None` for a quote
/// left open.
pub(super) fn unquoted(written: &str) -> Option<&str> {
    match written.strip_prefix('"') {
        Some(rest) => rest.strip_suffix('"'),
        None => (!written.contains('"')).then_some(written),
    }
}

/// Finds the first `&` or `|` outside double quotes and not escaped with
/// `^`.
pub(super) fn unquoted_operator(text: &str) -> Option<usize> {
    match unquoted_any(text, &['&', '|']) {
        CommandTextScan::Found(at) => Some(at),
        CommandTextScan::Missing | CommandTextScan::Opaque(_) => None,
    }
}

/// Returns `text` with each `%…%` taken out.
pub(super) fn without_substitutions(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('%') {
        kept.push_str(&rest[..at]);
        let Some(close) = rest[at + 1..].find('%') else {
            kept.push_str(&rest[at..]);
            return kept;
        };
        rest = &rest[at + close + 2..];
    }
    kept.push_str(rest);
    kept
}

/// What a scan of a command's text for characters finds.
pub(super) enum CommandTextScan {
    /// The first of them outside double quotes and not escaped with `^`.
    Found(usize),
    Missing,
    /// A `%…%` in the text holds a quote, a caret or an operator.
    ///
    /// Cmd puts its value in before it reads the quotes, the carets and the
    /// operators. So where they are is dynamic. The value held is the first of
    /// the characters outside every `%…%`, wherever the quotes are.
    Opaque(Option<usize>),
}

/// Returns where the first of `found` is, outside double quotes and not escaped.
///
/// Inside double quotes a `^` is a character; outside, it escapes. The text
/// is read as cmd reads it, which puts in the value of each `%…%` first (see
/// [`percent_expansion::read_pairs`]).
pub(super) fn unquoted_any(text: &str, found: &[char]) -> CommandTextScan {
    let phase = percent_expansion::read_pairs(text, found, CmdVariables::Defined);
    if phase.uncertain {
        CommandTextScan::Opaque(phase.first)
    } else {
        phase
            .unquoted
            .map_or(CommandTextScan::Missing, CommandTextScan::Found)
    }
}

/// Returns `text` with cmd's escapes taken off and known places put in.
///
/// It puts in the variables that name a known place.
///
/// An escape is like `^&`, which is `&`. The answer is `None` when another
/// variable makes the text dynamic. Another variable is any other one (`%X%`,
/// `%%f`, `!X!`), or one the line sets, or the PowerShell line that starts this
/// cmd.
pub(super) fn expand(text: &str, split: &Split) -> Option<String> {
    expand_variables(&unescape(text), split)
}

/// Returns `text` with known places put in and its carets left as they are.
///
/// The variables put in are those that name a known place, as [`expand`] gives.
pub(super) fn expand_variables(text: &str, split: &Split) -> Option<String> {
    if text.matches('!').count() >= 2 {
        return None;
    }
    let mut value = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('%') {
        value.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let end = after.find('%')?;
        let name = &after[..end];
        // A PowerShell line that starts this cmd may have changed it
        // (`$env:TEMP = …`, `Set-Item Env:TEMP …`): cmd is handed the
        // session's environment.
        if split.is_reassigned(name) || split.is_reassigned(&format!("env:{name}")) {
            return None;
        }
        value.push_str(place(name)?);
        rest = &after[end + 1..];
    }
    value.push_str(rest);
    Some(value)
}

/// Returns `text` as cmd hands it to a program.
///
/// The carets outside double quotes are taken off, and the ones inside kept.
/// So `^"` is a quote cmd does not read as one, but the program does. A
/// caret and a line break go together.
pub(super) fn uncaret(text: &str) -> String {
    let mut value = String::with_capacity(text.len());
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '^' if !quoted => {
                skip_line_break(&mut chars);
                if let Some(next) = chars.next() {
                    value.push(next);
                }
            }
            '"' => {
                quoted = !quoted;
                value.push(c);
            }
            _ => value.push(c),
        }
    }
    value
}

/// Takes a line break, `\r\n` or `\n`, off `chars`.
///
/// It is called after the `^` that joins the next line to this one.
pub(super) fn skip_line_break(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    if chars.peek() == Some(&'\r') {
        chars.next();
    }
    if chars.peek() == Some(&'\n') {
        chars.next();
    }
}

/// Takes cmd's escapes off `text`.
///
/// Cmd's escape character is `^`: `^&` is `&`, and a `^` before a line break
/// joins the next line.
pub(super) fn unescape(text: &str) -> String {
    let mut value = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '^' {
            skip_line_break(&mut chars);
            if let Some(next) = chars.next() {
                value.push(next);
            }
        } else {
            value.push(c);
        }
    }
    value
}
