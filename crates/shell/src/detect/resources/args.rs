//! Reading a cloud CLI's arguments.
//!
//! This finds its command and words past the options that take a value. It
//! also finds the rehearsal and help flags, and a dynamic operand.

use super::values::KUBECTL_VALUES;
use crate::path::brace_list;
use crate::unit::{may_split, Arg, Split, Unit};
use crate::Shell;

/// Returns whether an argument is an option.
///
/// It is one when it starts with `-` and is more than that.
///
/// Read from what is written, so `--namespace=$NS` is one too.
fn is_option(arg: &Arg) -> bool {
    let text = written(arg);
    text.len() > 1 && text.starts_with('-')
}

/// Returns the first word that is not an option, with what follows it.
///
/// An option listed in `values` takes the next word as its value; `--` ends
/// options.
pub(crate) fn command<'a>(args: &'a [Arg], values: &[&str]) -> Option<(&'a Arg, &'a [Arg])> {
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        at += 1;
        if arg.known() == Some("--") {
            let word = args.get(at)?;
            return Some((word, args.get(at + 1..).unwrap_or_default()));
        }
        if is_option(arg) {
            if arg.known().is_some_and(|text| values.contains(&text)) {
                at += 1;
            }
        } else {
            return Some((arg, args.get(at..).unwrap_or_default()));
        }
    }
    None
}

/// Returns the arguments flags can be read from, and the index of any ending `--`.
///
/// pflag and Go's flag package give an option that takes a value the next
/// word, even when it starts with `-`. So the value of each option in
/// `values` is left out: `--cache-dir --dry-run=server` is a directory, not
/// a rehearsal. Nothing after `--` is a flag.
pub(super) fn walk<'a>(args: &'a [Arg], values: &[&str]) -> (Vec<&'a Arg>, Option<usize>) {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        match arg.known() {
            Some("--") => return (found, Some(at)),
            Some(text) if is_option(arg) && values.contains(&text) => at += 1,
            _ => found.push(arg),
        }
        at += 1;
    }
    (found, None)
}

/// Returns the arguments before `--` that are not the value of an option in `values`.
pub(super) fn flags<'a>(args: &'a [Arg], values: &[&str]) -> Vec<&'a Arg> {
    walk(args, values).0
}

/// Returns whether the line asks for help, which runs nothing.
pub(super) fn helped(args: &[Arg], values: &[&str]) -> bool {
    flags(args, values)
        .into_iter()
        .filter_map(Arg::known)
        .any(|text| matches!(text, "--help" | "-help"))
}

/// Returns every word that is not an option, in order, as [`command`] reads them.
pub(crate) fn words<'a>(args: &'a [Arg], values: &[&str]) -> Vec<&'a Arg> {
    let mut found = Vec::new();
    let mut rest = args;
    while let Some((word, after)) = command(rest, values) {
        found.push(word);
        rest = after;
    }
    found
}

/// Returns a command in a list of the names a program has for it.
pub(super) fn is_one_of(arg: Option<&Arg>, names: &[&str]) -> bool {
    arg.and_then(Arg::known)
        .is_some_and(|text| names.contains(&text))
}

/// Returns whether an operand names more than one thing, or an unknown set of things.
///
/// Such an operand is dynamic, and not as one value: a substitution, a pipe's
/// input, a variable the shell splits into words.
/// - In a POSIX shell, that is an unquoted variable, and a quoted one that
///   holds an array (`"$@"`, `"${ids[@]}"`), since it expands to one word
///   per element.
/// - PowerShell passes an array to a program as one argument per element. So
///   a variable (not `$env:`) and a splat (`@ids`) are computed, and a quoted
///   one is a string.
/// - cmd expands `%VAR%` and `!VAR!` as text, so an unquoted one is several
///   words.
///
/// A quoted variable that a loop sets holds one item of what the loop walks.
/// Such a loop is a `for` or `read` in a POSIX shell, or a `foreach` or the
/// `$_` of a pipeline in PowerShell. So the variable names every one of them
/// and counts as computed.
///
/// The same goes for anything that holds an expansion in a command that
/// `repeated` says runs in a loop or a function body, in any shell. The
/// variable need not be the loop's own (`id="$c"`, `name=$(…)`, `shift`,
/// `%%i`), since the body runs again with other values.
pub(super) fn computed(arg: &Arg, unit: &Unit, split: &Split) -> bool {
    let shell = unit.shell;
    match arg {
        // The quotes are gone from a known word: a brace list in it was
        // written bare or quoted, and bare is the likelier.
        Arg::Known(text) => shell == Shell::Posix && brace_words(text),
        Arg::Input => true,
        // The null value is no word, and holds no list.
        Arg::Null => false,
        Arg::Unknown(_) | Arg::Template { .. } if unit.standing.repeated => true,
        Arg::Unknown(_) | Arg::Template { .. } => {
            let text = arg.text();
            // A word splits where an expansion in it is not quoted:
            // `app-"$ENV"` is one word, `app-$ENV` and `$ids` may be several.
            may_split(arg, shell)
                || text.contains("$(")
                || text.contains('`')
                || text.contains("<(")
                || match shell {
                    Shell::Posix => {
                        prefix_names(text)
                            || splits(text)
                            || names_variable(text, |name| split.is_looped(name))
                    }
                    Shell::PowerShell => {
                        text.starts_with('"')
                            && names_variable(text, |name| {
                                split.is_looped(name)
                                    || name == "_"
                                    || name.eq_ignore_ascii_case("psitem")
                            })
                    }
                    Shell::Cmd => false,
                }
        }
    }
}

/// Returns whether `text` holds `${!prefix@}`, the names of variables that start with `prefix`.
///
/// Quoted, it expands to one word per name, as `"$@"` does. But
/// `"${!prefix*}"` is one word.
fn prefix_names(text: &str) -> bool {
    text.match_indices("${!").any(|(at, _)| {
        let rest = &text[at + 3..];
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        end > 0 && rest[end..].starts_with("@}")
    })
}

/// Returns whether `text` reads a variable (`$name`, `${name}`, `${name:-x}`) that `is` accepts by
/// name.
fn names_variable(text: &str, is: impl Fn(&str) -> bool) -> bool {
    text.split('$').skip(1).any(|rest| {
        let rest = rest.strip_prefix('{').unwrap_or(rest);
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        rest.get(..end)
            .is_some_and(|name| !name.is_empty() && is(name))
    })
}

/// Returns whether a POSIX word splits into several words when it runs.
///
/// This is for a word that is not a dynamic variable. It splits when it holds
/// an unquoted `$`: `"$a"$b` splits at what `$b` holds, not at the quoted head.
/// It also splits with a brace list outside quotes (`web{1,2}`, `{a,b}`,
/// `x{1..3}`).
fn splits(text: &str) -> bool {
    let mut quote = None;
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        match (quote, c) {
            (Some(open), c) if c == open => quote = None,
            // Inside double quotes a backslash keeps the next character; a
            // variable there does not split.
            (Some('"') | None, '\\') => {
                chars.next();
            }
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            // `$'tab\t'` and `$"text"` are quotes, not expansions.
            (None, '$') if !matches!(chars.peek(), Some((_, '\'' | '"')) | None) => return true,
            (None, '{') if brace_words(text.get(at..).unwrap_or_default()) => return true,
            _ => {}
        }
    }
    false
}

/// Returns whether `text` holds a brace list (`{a,b}`) or a sequence (`{1..3}`).
///
/// The shell makes several words of such a word.
fn brace_words(text: &str) -> bool {
    brace_list(text)
        || match (text.find('{'), text.rfind('}')) {
            (Some(open), Some(close)) if open < close => text[open..close].contains(".."),
            _ => false,
        }
}

/// What a Go-style boolean flag (`-destroy`, `--destroy=false`) is given.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum GoFlagValue {
    On,
    Off,
    /// A dynamic value, or one the flag does not read.
    Unknown,
}

/// Returns what `arg` gives the flag `name`, or `None` when it is not that flag.
pub(super) fn given(arg: &Arg, name: &str) -> Option<GoFlagValue> {
    let text = written(arg).strip_prefix('-')?;
    let text = text.strip_prefix('-').unwrap_or(text);
    let value = if text == name {
        "true"
    } else {
        text.strip_prefix(name)?.strip_prefix('=')?
    };
    if arg.known().is_none() {
        return Some(GoFlagValue::Unknown);
    }
    Some(match value.to_ascii_lowercase().as_str() {
        "false" | "f" | "0" | "no" | "off" => GoFlagValue::Off,
        "true" | "t" | "1" | "client" | "server" => GoFlagValue::On,
        _ => GoFlagValue::Unknown,
    })
}

/// Returns whether a flag that makes a line destroy is turned on anywhere before `--`.
///
/// An example is `terraform apply -destroy`. It is not only the last one
/// written that counts. Go's flag package takes the word after an option that
/// takes a value as its value (`-backup -destroy=false`), so a later `=false`
/// may not be one. A dynamic value counts as on.
pub(super) fn turned_on(args: &[Arg], name: &str) -> bool {
    flags(args, &[])
        .into_iter()
        .filter_map(|arg| given(arg, name))
        .any(|given| given != GoFlagValue::Off)
}

/// Returns whether a flag that makes a line only rehearse is turned on.
///
/// Examples are `helm uninstall --dry-run` and `pulumi destroy --preview-only`.
/// The last one written counts. Only a value that is known to say yes counts,
/// since a dynamic value may be `false`.
pub(super) fn rehearsal(args: &[Arg], values: &[&str], name: &str) -> bool {
    flags(args, values)
        .into_iter()
        .filter_map(|arg| given(arg, name))
        .next_back()
        == Some(GoFlagValue::On)
}

/// Returns whether an object-store line only rehearses.
///
/// It does when `--dry-run` is the last one written, and turned on. `short`
/// is its one-letter name, as rclone's and s3cmd's `-n`.
/// written, and turned on.
pub(super) fn rehearsed(args: &[Arg], values: &[&str], short: Option<&str>) -> bool {
    flags(args, values)
        .into_iter()
        .filter_map(|arg| match (arg.known(), short) {
            (Some(text), Some(short)) if text == short => Some(GoFlagValue::On),
            _ => given(arg, "dry-run"),
        })
        .next_back()
        == Some(GoFlagValue::On)
}

/// Returns whether a kubectl line only rehearses.
///
/// It does when the last one written is `--dry-run=client` or `=server`. It
/// also does when it is bare, as older versions took it.
pub(super) fn dry_run(args: &[Arg]) -> bool {
    let mut on = false;
    for arg in flags(args, KUBECTL_VALUES) {
        let Some(text) = arg.known() else { continue };
        if text == "--dry-run" {
            on = true;
        } else if let Some(value) = text.strip_prefix("--dry-run=") {
            on = matches!(value, "client" | "server" | "true" | "unchanged");
        }
    }
    on
}

/// Returns what is written for an argument, expansions as they stand.
pub(super) fn written(arg: &Arg) -> &str {
    match arg {
        Arg::Known(text) | Arg::Unknown(text) | Arg::Template { text, .. } => text,
        Arg::Input => "",
        Arg::Null => "$null",
    }
}
