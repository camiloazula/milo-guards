//! Readers of a unit's arguments.
//!
//! They read its flags, the values of its options, its operands and its
//! switches.

use std::borrow::Cow;

use super::option_spec::{has_flag, OptionArgs, OptionSpec};
use super::Arg;
use crate::Shell;

/// Returns the text a program reads its options from, for a dynamic word.
///
/// For a template it is the template's text, which has no quotes. For any
/// other word it is the source as written (PowerShell's and cmd's
/// `"--pre=$X"`), as the program gets it. These are no part of it:
/// - the quote that opened the word;
/// - the quotes that close and open again (`"--out"put=%X%`);
/// - the backtick PowerShell escapes a letter with (``--out`put=$env:X``).
fn unknown_text(arg: &Arg) -> Option<Cow<'_, str>> {
    match arg {
        Arg::Unknown(text) => {
            let mut open = text.chars().next().filter(|c| matches!(c, '"' | '\''));
            let text = text.strip_prefix(['"', '\'']).unwrap_or(text);
            if !text.contains(['"', '\'', '`']) {
                return Some(Cow::Borrowed(text));
            }
            let mut read = String::with_capacity(text.len());
            let mut chars = text.chars().peekable();
            while let Some(c) = chars.next() {
                if open == Some(c) {
                    open = None;
                } else if open.is_none() && matches!(c, '"' | '\'') {
                    open = Some(c);
                } else if c == '`' && open != Some('\'') && escapes_letter(chars.peek().copied()) {
                    read.extend(chars.next());
                } else {
                    read.push(c);
                }
            }
            Some(Cow::Owned(read))
        }
        Arg::Template { text, .. } => Some(Cow::Borrowed(text)),
        _ => None,
    }
}

/// Whether the backtick before `next` in PowerShell is only that letter.
///
/// It is for any letter but the ones a backtick makes another character of
/// in a string in double quotes (`` `n ``, `` `t ``, `` `e ``). A program
/// that reads the word gets those as that other character.
fn escapes_letter(next: Option<char>) -> bool {
    next.is_some_and(|c| c.is_ascii_alphabetic() && !"abefnrtuv".contains(c))
}

/// Whether a dynamic word starts as an option.
///
/// An option starts with a dash and a letter or a digit (`-F$X`, `"-o$X"`,
/// `-4F$X`, as OpenSSH has `-4` and `-6`). The program reads such a word as
/// that option, with the value attached to it.
pub(crate) fn starts_as_option(arg: &Arg) -> bool {
    unknown_text(arg)
        .and_then(|text| {
            text.strip_prefix('-')
                .map(|bundle| bundle.starts_with(|c: char| c.is_ascii_alphanumeric()))
        })
        .unwrap_or(false)
}

/// Returns what a dynamic word holds after its first `before` bytes of text.
///
/// The answer is as written, with these rules:
/// - the quotes the word is written with, and the backslashes that escape
///   in it, do not count as text;
/// - a quote that closes right there is left out;
/// - so is the quote that opened the whole word.
///
/// So `"--pre=$X"` and `'-x'$X` have the value `$X`, and `-x"$X"` has `"$X"`.
pub(crate) fn written_after(arg: &Arg, before: usize) -> Arg {
    let source = arg.text();
    let mut open: Option<char> = None;
    let mut escaped = false;
    let mut seen = 0;
    let mut start = source.len();
    for (at, c) in source.char_indices() {
        if seen >= before && open != Some(c) {
            start = at;
            break;
        }
        if escaped {
            escaped = false;
            seen += c.len_utf8();
        } else if (c == '\\' && open != Some('\''))
            || (c == '`' && open != Some('\'') && escapes_letter(source[at + 1..].chars().next()))
        {
            escaped = true;
        } else if open == Some(c) {
            open = None;
        } else if open.is_none() && matches!(c, '"' | '\'') {
            open = Some(c);
        } else {
            seen += c.len_utf8();
        }
    }
    let value = source.get(start..).unwrap_or_default();
    Arg::Unknown(
        match open {
            Some(quote) => value.strip_suffix(quote).unwrap_or(value),
            None => value,
        }
        .to_string(),
    )
}

/// Returns the value of a long option, attached with `=` to a dynamic argument.
///
/// The function `long` tells which option is the one. An example is
/// `--pre="$X"`. The value is what is after the `=`, as written, and it is
/// dynamic too.
pub(crate) fn unknown_joined(arg: &Arg, long: impl Fn(&str) -> bool) -> Option<Arg> {
    let text = unknown_text(arg)?;
    let (name, _) = text.strip_prefix("--")?.split_once('=')?;
    long(&format!("--{name}")).then(|| written_after(arg, 2 + name.len() + 1))
}

/// Returns the value attached to the option `letter` in a bundle of short
/// options.
///
/// The end of the bundle is dynamic (`-x$CMD`, `-ix"$CMD"`). The value is what
/// follows the letter, as written, and it is dynamic too. A letter of `short`
/// before it takes the rest of the word as its value.
pub(crate) fn unknown_attached(
    arg: &Arg,
    letter: impl Fn(char) -> bool,
    short: &str,
) -> Option<Arg> {
    let text = unknown_text(arg)?;
    let bundle = text
        .strip_prefix('-')
        .filter(|bundle| !bundle.starts_with('-'))?;
    // What stands for an expansion hides every letter after it.
    for (index, found) in bundle
        .char_indices()
        .take_while(|(_, c)| !"$`%".contains(*c))
    {
        if letter(found) {
            return Some(written_after(arg, 1 + index + found.len_utf8()));
        }
        if short.contains(found) {
            return None;
        }
    }
    None
}

/// Returns the operands of a POSIX-style program, with its options read as `getopt` does.
///
/// It is as [`operands`] reads them, but:
/// - `short` holds the letters that take a value. The value is the rest of
///   the word, or the next word when the letter ends it (`-db 100 f`,
///   `-sf p f`).
/// - `valued` holds the names of the long options that take a value, as
///   their own word or after `=`.
/// - a long option is read by any prefix of its name that no other of `all`
///   starts with, as GNU programs read it.
pub(crate) fn operands_clustered<'a>(
    args: &'a [Arg],
    short: &str,
    valued: &[&str],
    all: &[&str],
) -> Vec<&'a Arg> {
    let spec = OptionSpec::new()
        .shorts(short)
        .longs(valued)
        .abbreviable(all);
    OptionArgs::read(args, spec).operands().collect()
}

/// Returns the long option of `all` that `name` names.
///
/// The `name` is written without its `--` and with no `=`. It names an option
/// exactly, or as a prefix of only that one option.
pub(crate) fn long_named<'a>(name: &str, all: &[&'a str]) -> Option<&'a str> {
    if let Some(exact) = all.iter().find(|full| **full == name) {
        return Some(exact);
    }
    let mut starts = all
        .iter()
        .filter(|full| !name.is_empty() && full.starts_with(name));
    let first = starts.next()?;
    starts.next().is_none().then_some(*first)
}

/// Whether `arg`, a dynamic value, may be several words when it runs.
///
/// Any of those words may be an option or another operand. A value may
/// split when it is:
/// - in a POSIX shell, an expansion outside quotes (`$f`, `x$f`, `$(…)`, a
///   backtick), which the shell splits;
/// - in a POSIX shell, a quoted expansion that is a list (`"$@"`,
///   `"${a[@]}"`, `"${!p@}"`);
/// - in PowerShell, a variable (not `$env:`), a splat (`@a`) or a
///   subexpression. These hand a program each item of an array as its own
///   argument.
/// - in cmd, a `%X%` or `!X!`, quoted or not. It is put in as text before
///   the program splits its own command line. So a value that holds a `"`
///   ends the quotes around it.
/// - what a pipeline hands a program (`xargs`).
///
/// A quoted expansion in a POSIX shell or PowerShell is one word (`"$f"`,
/// `"$(…)"`), and so is a known value.
pub(crate) fn may_split(arg: &Arg, shell: Shell) -> bool {
    let text = match arg {
        Arg::Known(_) | Arg::Null => return false,
        Arg::Input => return true,
        Arg::Unknown(text) => text.as_str(),
        Arg::Template { source, .. } => source,
    };
    match shell {
        Shell::Posix => {
            text.contains("$@")
                || text.contains("${@")
                || text.contains("[@]")
                || (text.contains("${!") && text.contains("@}"))
                || unquoted_expansion(text)
        }
        Shell::PowerShell => {
            text.starts_with('(')
                || text.starts_with("@(")
                || (text.starts_with('$')
                    && !text
                        .get(..5)
                        .is_some_and(|head| head.eq_ignore_ascii_case("$env:")))
                || (text.starts_with('@') && text.len() > 1)
        }
        Shell::Cmd => text.contains(['%', '!']),
    }
}

/// Whether a POSIX word holds a `$` or a backtick outside quotes.
///
/// Such an expansion is one the shell splits into words. `$'…'` and `$"…"` are
/// quotes.
fn unquoted_expansion(text: &str) -> bool {
    let mut quote = None;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(open), c) if c == open => quote = None,
            // A backslash keeps the next character, outside quotes and
            // inside double ones.
            (Some('"') | None, '\\') => {
                chars.next();
            }
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '$') if !matches!(chars.peek(), Some('\'' | '"') | None) => return true,
            (None, '`') => return true,
            _ => {}
        }
    }
    false
}

/// Returns the start of an unknown argument, when that start makes it an option.
///
/// The argument is dynamic, and is one word. Its start is its text up to the
/// first expansion, quotes taken off. It counts when it starts with `-`, or
/// with `/` (a switch) in cmd: `"-$F"`, `-"$F"`, `"--remove-$X"`.
///
/// In a POSIX shell the start also takes in:
/// - the start of the value a default or an alternate writes out, which is what
///   the word is when the variable is unset or empty (`"${X:---force}"`,
///   `"${X:+--force}"`).
/// - the text of an ANSI-C or locale quote, which the reader keeps as dynamic
///   (`$'--force'`, `$"-f"`).
///
/// An escape that starts an ANSI-C quote may be any character, a `-` among
/// them. So it gives the empty start: any option.
///
/// `None` when the word starts with what an expansion holds (`"$F"`). A rule
/// takes that as a value.
pub(crate) fn option_start(arg: &Arg, shell: Shell) -> Option<String> {
    let start = unknown_start(arg, shell)?;
    let dashes: &[char] = if shell == Shell::Cmd {
        &['-', '/']
    } else {
        &['-']
    };
    (start.is_empty() || start.starts_with(dashes)).then_some(start)
}

/// Returns the text a dynamic argument is sure to start with.
///
/// It may be any text (see [`option_start`]): `+` for `"+$B"`. The answer is
/// `None` for a known value, and when nothing is written before the first
/// expansion.
pub(crate) fn unknown_start(arg: &Arg, shell: Shell) -> Option<String> {
    let text = match arg {
        Arg::Unknown(text) => text.as_str(),
        Arg::Template { source, .. } => source,
        Arg::Known(_) | Arg::Null | Arg::Input => return None,
    };
    match shell {
        Shell::Posix => posix_start(text),
        Shell::PowerShell => Some(literal_start(text, '`', &['$', '@', '('])),
        Shell::Cmd => Some(literal_start(text, '^', &['%', '!'])),
    }
}

/// Returns the text of a dynamic word that is an option, as written.
///
/// It is an option when it starts with a dash. It is one too when it is all
/// in one pair of double quotes and starts with a dash inside them
/// (`"--env=$X"`). Quotes are left in the rest. `None` for any other word.
/// Whether the word may be several is for [`may_split`] to say.
pub(crate) fn written_option(arg: &Arg) -> Option<&str> {
    if arg.known().is_some() {
        return None;
    }
    let text = arg.text();
    let text = text
        .strip_prefix('"')
        .and_then(|inner| inner.strip_suffix('"'))
        .filter(|inner| !inner.contains('"'))
        .unwrap_or(text);
    (text.len() > 1 && text.starts_with('-')).then_some(text)
}

/// Returns the start of a POSIX word up to its first expansion, quotes taken off.
///
/// See [`option_start`]. It is `None` when nothing is written before the
/// expansion and no default writes it out.
fn posix_start(text: &str) -> Option<String> {
    let mut start = String::new();
    let mut quote: Option<char> = None;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some('\''), '\'') | (Some('"'), '"') => quote = None,
            (Some('\''), c) => start.push(c),
            (None, '\'' | '"') => quote = Some(c),
            (None, '\\') => start.extend(chars.next()),
            // Inside double quotes a backslash keeps only `$`, a backtick,
            // `"` and itself.
            (_, '\\') => match chars.next() {
                Some(next @ ('$' | '`' | '"' | '\\')) => start.push(next),
                Some(next) => {
                    start.push('\\');
                    start.push(next);
                }
                None => start.push('\\'),
            },
            (_, '$') => match chars.peek() {
                // ANSI-C quoting: its text, up to an escape.
                Some('\'') if quote.is_none() => {
                    chars.next();
                    loop {
                        match chars.next() {
                            Some('\'') | None => break,
                            Some('\\') => return Some(start),
                            Some(c) => start.push(c),
                        }
                    }
                }
                // Locale quoting reads as double quotes.
                Some('"') if quote.is_none() => {
                    chars.next();
                    quote = Some('"');
                }
                Some('{') if start.is_empty() => {
                    chars.next();
                    return default_start(&braced(&mut chars));
                }
                _ => break,
            },
            (_, '`') => break,
            (_, c) => start.push(c),
        }
    }
    (!start.is_empty()).then_some(start)
}

/// Returns what a `${…}` holds, read from `chars` up to its closing `}`.
///
/// The reading starts after its `{`.
fn braced(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> String {
    let mut depth = 1;
    chars
        .by_ref()
        .take_while(|&c| {
            match c {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            depth > 0
        })
        .collect()
}

/// Returns the start of the value a `${NAME:-word}` writes out.
///
/// The same holds for `${NAME-word}`, `${NAME:=word}` and `${NAME:+word}`. The
/// `inner` text is what is between the braces.
fn default_start(inner: &str) -> Option<String> {
    let name = inner
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(inner.len());
    if name == 0 {
        return None;
    }
    let rest = &inner[name..];
    let rest = rest.strip_prefix(':').unwrap_or(rest);
    let word = rest.strip_prefix(['-', '=', '+'])?;
    posix_start(word)
}

/// Returns the start of a PowerShell or cmd word up to its first expansion.
///
/// Quotes are taken off, and `escape` keeps the character after it. See
/// [`option_start`].
fn literal_start(text: &str, escape: char, expansions: &[char]) -> String {
    let mut start = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' | '\'' => {}
            c if c == escape => start.extend(chars.next()),
            c if expansions.contains(&c) => break,
            c => start.push(c),
        }
    }
    start
}

/// Whether an unknown argument before `--` may be an option `could` takes.
///
/// The argument is dynamic. `could` is given the start of its text (see
/// [`option_start`]). One that may split into words when it runs (see
/// [`may_split`]) may be any option.
pub(crate) fn may_be_option(args: &[Arg], shell: Shell, could: impl Fn(&str) -> bool) -> bool {
    args.iter()
        .take_while(|arg| arg.known() != Some("--"))
        .any(|arg| {
            may_split(arg, shell) || option_start(arg, shell).is_some_and(|start| could(&start))
        })
}

/// Whether a dynamic argument before `--` may be any option.
///
/// See [`may_be_option`].
///
/// A rule that looks for an option that destroys takes it as given.
pub(crate) fn unread_option(args: &[Arg], shell: Shell) -> bool {
    may_be_option(args, shell, |_| true)
}

/// Whether the POSIX-style option `-short` or `--long` may start with `start`.
///
/// See [`option_start`]. A `-` and a bundle of letters may go on with
/// `short`. A `--` may go on with the letters of `long` or a prefix of them,
/// which a program that takes an abbreviation reads as `long`. The empty
/// start and `-` alone, which a second `-` may follow, may be any option.
pub(crate) fn could_be(start: &str, short: Option<char>, long: Option<&str>) -> bool {
    if start.is_empty() || start == "-" {
        return short.is_some() || long.is_some();
    }
    if let Some(name) = start.strip_prefix("--") {
        return long.is_some_and(|long| {
            long.starts_with(name)
                || name
                    .strip_prefix(long)
                    .is_some_and(|rest| rest.starts_with('='))
        });
    }
    start
        .strip_prefix('-')
        .is_some_and(|bundle| short.is_some() && bundle.chars().all(|c| c.is_ascii_alphanumeric()))
}

/// How an option is given: written out, maybe, or not at all.
///
/// It is given maybe when a dynamic argument may be it (see [`may_be_option`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flagged {
    Absent,
    Unread,
    Written,
}

impl Flagged {
    /// Returns `Written` when `written`, else `Absent`.
    pub(crate) fn written(written: bool) -> Self {
        if written {
            Self::Written
        } else {
            Self::Absent
        }
    }

    /// Returns `Unread` when this is `Absent` and `unread` is set, else this.
    pub(crate) fn or_unread(self, unread: bool) -> Self {
        if self == Self::Absent && unread {
            Self::Unread
        } else {
            self
        }
    }
}

/// Returns how the POSIX-style option `-short` or `--long` is given.
///
/// It is written out ([`has_flag`]). Or it may be given by a dynamic argument
/// before `--` (see [`may_be_option`] and [`could_be`]).
pub(crate) fn flagged(
    args: &[Arg],
    shell: Shell,
    short: Option<char>,
    long: Option<&str>,
) -> Flagged {
    Flagged::written(has_flag(args, short, long)).or_unread(may_be_option(args, shell, |start| {
        could_be(start, short, long)
    }))
}

/// Returns the arguments that are not POSIX-style options.
///
/// They are everything after `--`, and what does not start with `-` before
/// it. The `takes_value` list names the options whose next argument is their
/// value, not an operand.
pub(crate) fn operands<'a>(args: &'a [Arg], takes_value: &[&str]) -> Vec<&'a Arg> {
    operands_where(args, takes_value, |_| false)
}

/// Returns the operands, as [`operands`] does, with some option values in
/// `takes_value`.
///
/// A value is among them when it may split into words when it runs.
///
/// An example is `shred -n $N f` (see [`may_split`]). A word after the first
/// is an operand.
pub(crate) fn operands_split<'a>(
    args: &'a [Arg],
    takes_value: &[&str],
    shell: Shell,
) -> Vec<&'a Arg> {
    operands_where(args, takes_value, |value| may_split(value, shell))
}

/// Returns the operands as [`operands`] reads them, with some option values.
///
/// Each value of an option in `takes_value` that `counts` takes is one more.
fn operands_where<'a>(
    args: &'a [Arg],
    takes_value: &[&str],
    counts: impl Fn(&Arg) -> bool,
) -> Vec<&'a Arg> {
    let mut operands = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.known() {
            Some("--") => {
                operands.extend(iter);
                break;
            }
            Some(text) if text.len() > 1 && text.starts_with('-') => {
                if takes_value.contains(&text) {
                    operands.extend(iter.next().filter(|value| counts(value)));
                }
            }
            _ => operands.push(arg),
        }
    }
    operands
}

/// Whether a `/X`-style switch is given, without case, also inside a run
/// like `/s/q`.
pub(crate) fn has_switch(args: &[Arg], name: &str) -> bool {
    args.iter().filter_map(Arg::known).any(|text| {
        text.starts_with('/')
            && text.split('/').skip(1).any(|switch| {
                switch
                    .split(':')
                    .next()
                    .is_some_and(|switch| switch.eq_ignore_ascii_case(name))
            })
    })
}

/// Whether `text` is a `/X`-style switch, not a path.
///
/// A switch is a slash and a switch name (`/q`, `/-y`, `/?`, `/mir`), or a run
/// of short ones (`/s/q`). Each may have a `:value` (`/a:-d`, `/R:3`,
/// `/a:h/s/q`). A name is letters, digits, `-`, `+` and `?`. In a run each is
/// at most [`RUN_NAME`] characters, so `/evil/share/x` is a path with
/// folders.
///
/// Anything else is a path, which can only be judged more strictly than a
/// switch. That includes:
/// - a text that starts with two separators (`//server/share`, `//?/C:/x`,
///   `/\server`);
/// - one core reads as a share or a device (`/dev/sda`);
/// - one with a `\` or a `.` in it;
/// - a switch whose value starts with a drive or runs on into a path
///   (`/x:C:/Windows`, `/x://evil/s`). Its value is a path, and the
///   argument is judged as one.
pub(crate) fn is_switch(text: &str) -> bool {
    switch_names(text).is_some()
}

/// Returns the names of the switches `text` is, in order.
///
/// An example: `/a:h/s/q` is `a`, `s` and `q`. The answer is `Some` when `text`
/// is a switch by [`is_switch`], and `None` for a path.
pub(crate) fn switch_names(text: &str) -> Option<Vec<&str>> {
    use milo_guards_core::{spelling, Flavour};
    let body = text.strip_prefix('/')?;
    if body.is_empty()
        || body.starts_with(['/', '\\'])
        || text.contains(['\\', '.'])
        || spelling::network(text, Flavour::Windows)
        || spelling::device(text, Flavour::Windows).is_some()
    {
        return None;
    }
    let drive = |value: &str| {
        let mut chars = value.chars();
        chars.next().is_some_and(|c| c.is_ascii_alphabetic()) && chars.next() == Some(':')
    };
    let parts: Vec<&str> = body.split('/').collect();
    let run = parts.len() > 1;
    parts
        .into_iter()
        .map(|part| {
            let (name, value) = match part.split_once(':') {
                Some((name, value)) => (name, Some(value)),
                None => (part, None),
            };
            let named = !name.is_empty()
                && (!run || name.chars().count() <= RUN_NAME)
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '+' | '?'));
            (named && !value.is_some_and(drive)).then_some(name)
        })
        .collect()
}

/// The longest name of a switch written in a run of several.
///
/// Examples of a run are `/s/q` and `/mir/np`. A longer part makes the text a
/// path with folders.
const RUN_NAME: usize = 3;

/// Returns the value of a `/NAME:value` switch whose name is one of `names`.
///
/// Names match without case (`/LOG:C:\x.txt`, `/exclude:list.txt`). The value
/// is a path, which [`is_switch`] leaves to be judged as one.
pub(crate) fn switch_value<'a>(text: &'a str, names: &[&str]) -> Option<&'a str> {
    let (name, value) = text.strip_prefix('/')?.split_once(':')?;
    names
        .iter()
        .any(|known| name.eq_ignore_ascii_case(known))
        .then_some(value)
}

/// Returns the arguments that are not `/X`-style switches.
pub(crate) fn plain(args: &[Arg]) -> Vec<&Arg> {
    args.iter()
        .filter(|arg| !arg.known().is_some_and(is_switch))
        .collect()
}

/// An argument read for its flag: its known start, and whether more follows.
#[derive(Clone, Copy)]
pub(crate) struct FlagShape<'a> {
    /// What is known of the argument up to its first expansion.
    pub(crate) head: &'a str,
    /// Whether a dynamic part follows the head.
    pub(crate) dynamic_tail: bool,
}

/// Returns one argument read for its flag (see [`FlagShape`]).
///
/// It is `None` for an argument with no known start.
pub(crate) fn shape(arg: &Arg) -> Option<FlagShape<'_>> {
    match arg {
        Arg::Known(text) => Some(FlagShape {
            head: text,
            dynamic_tail: false,
        }),
        Arg::Template { text, .. } => {
            let opaque = text.find(crate::arg::OPAQUE).unwrap_or(text.len());
            Some(FlagShape {
                head: &text[..opaque],
                dynamic_tail: true,
            })
        }
        Arg::Unknown(_) | Arg::Input | Arg::Null => None,
    }
}

/// Whether a word an option would take as its value starts with `-`.
///
/// Then a mislisted option could swallow a real one, so such a line is
/// `Unknown`. A number (`head -n -5`) and a lone `-` are values.
pub(crate) fn dashed(arg: &Arg) -> bool {
    shape(arg).is_some_and(|FlagShape { head, .. }| {
        head.starts_with('-') && head != "-" && !head[1..].chars().all(|c| c.is_ascii_digit())
    })
}
