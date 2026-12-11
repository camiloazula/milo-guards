//! Reading the options of a program the way `getopt` does: the long options and their prefixes,
//! the short options in a bundle, and which take a value.

use super::literal_start;
use crate::unit::Arg;

/// The first operand of a command.
pub(super) enum Word {
    /// There is none.
    Missing,
    /// It is only known when the line runs.
    Unknown,
    /// Its text, in lower case.
    Is(String),
}

/// The first of `operands`.
pub(super) fn first_word(operands: &[&Arg]) -> Word {
    match operands.first() {
        None => Word::Missing,
        Some(arg) => arg
            .known()
            .map_or(Word::Unknown, |text| Word::Is(text.to_ascii_lowercase())),
    }
}

/// The long options of `args` as written, without their `=value`, up to
/// `--`.
pub(super) fn long_names(args: &[Arg]) -> impl Iterator<Item = &str> {
    args.iter()
        .filter_map(Arg::known)
        .take_while(|text| *text != "--")
        .filter_map(|text| text.strip_prefix("--"))
        .map(|name| name.split('=').next().unwrap_or(name))
}

/// Whether `name`, a long option as written, is `full` or a prefix of it of
/// at least `least` letters: programs that read their options with
/// `getopt_long` take a unique prefix.
pub(super) fn is_option(name: &str, full: &str, least: usize) -> bool {
    name.len() >= least && full.starts_with(name)
}

/// Whether `text`, an argument as written, is the long option `full`, or a
/// prefix of it of at least `least` letters, with or without its `=value`.
pub(super) fn is_long_of(text: &str, full: &str, least: usize) -> bool {
    text.strip_prefix("--")
        .map(|name| name.split('=').next().unwrap_or(name))
        .is_some_and(|name| is_option(name, full, least))
}

/// Whether `args` give the long option `full`, or a prefix of it of at least
/// `least` letters.
pub(super) fn has_long(args: &[Arg], full: &str, least: usize) -> bool {
    long_names(args).any(|name| is_option(name, full, least))
}

/// What a short option was given.
pub(super) enum Given<'a> {
    /// Nothing: it is last, or takes no value.
    Nothing,
    /// The rest of its bundle (`-Fall`).
    Attached(&'a str),
    /// The next argument (`-F all`).
    Next(&'a Arg),
}

/// The short options of `args` as `getopt` reads them: each letter of a
/// bundle in order, and for a letter in `takes_value` the rest of the bundle
/// or else the next argument as its value, which ends the bundle. Options
/// end at `--`.
pub(super) fn short_options<'a>(args: &'a [Arg], takes_value: &str) -> Vec<(char, Given<'a>)> {
    let mut found = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else { continue };
        if text == "--" {
            break;
        }
        let Some(bundle) = text
            .strip_prefix('-')
            .filter(|bundle| !bundle.starts_with('-'))
        else {
            continue;
        };
        for (at, letter) in bundle.char_indices() {
            if !takes_value.contains(letter) {
                found.push((letter, Given::Nothing));
                continue;
            }
            let rest = &bundle[at + letter.len_utf8()..];
            let given = if rest.is_empty() {
                iter.next().map_or(Given::Nothing, Given::Next)
            } else {
                Given::Attached(rest)
            };
            found.push((letter, given));
            break;
        }
    }
    found
}

/// The arguments of a program that reads them with `getopt_long`, told
/// apart: `shorts` are the short options that take a value, `longs` the long
/// ones, which may be abbreviated (an abbreviation that fits two options is
/// an error to the program, so it changes nothing).
pub(super) struct Walk<'a> {
    /// The arguments that are not options.
    pub(super) operands: Vec<&'a Arg>,
    /// The long options given as options, as written and without their
    /// `=value`: an argument that is another option's value is not one.
    pub(super) longs: Vec<&'a str>,
    /// Whether an argument only known when it runs is not an option's
    /// value: it may be an option itself.
    pub(super) unknown: bool,
}

/// Walks `args` the way `getopt_long` does.
pub(super) fn getopt_walk<'a>(args: &'a [Arg], shorts: &str, longs: &[&str]) -> Walk<'a> {
    let mut walk = Walk {
        operands: Vec::new(),
        longs: Vec::new(),
        unknown: false,
    };
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.known() {
            Some("--") => {
                walk.operands.extend(iter);
                break;
            }
            Some(text) if text.len() > 1 && text.starts_with('-') => {
                if let Some(name) = text.strip_prefix("--") {
                    walk.longs.push(name.split('=').next().unwrap_or(name));
                }
                if takes_value(text, shorts, longs) {
                    iter.next();
                }
            }
            Some(_) => walk.operands.push(arg),
            None => {
                walk.unknown |= may_be_option(arg);
                walk.operands.push(arg);
            }
        }
    }
    walk
}

/// Whether `text`, an option as written, takes the next argument as its
/// value, to a program that reads its options with `getopt_long`: a long
/// one in `longs` (or a prefix of it) without `=`, or a bundle whose first
/// letter in `shorts` that takes a value is its last.
pub(super) fn takes_value(text: &str, shorts: &str, longs: &[&str]) -> bool {
    match text.strip_prefix("--") {
        Some(name) => !name.contains('=') && longs.iter().any(|full| is_option(name, full, 1)),
        None => text
            .get(1..)
            .unwrap_or_default()
            .char_indices()
            .find(|(_, letter)| shorts.contains(*letter))
            .is_some_and(|(at, letter)| at + letter.len_utf8() == text.len() - 1),
    }
}

/// Whether `args` hold an argument only known when it runs that may be an
/// option: one before `--` that is not the value of the option before it,
/// and whose known start is empty or a `-` ([`may_be_option`]). `valued`
/// says whether a known option, as written, takes the next argument as its
/// value; one written with `=` (`--zone=public`) holds its value, and never
/// takes the next. Such an argument may be the option that turns a
/// protection off (`spctl $x`, `iptables $flag`), so a program that reads
/// one is changed in a way only known when it runs.
pub(super) fn unknown_option(args: &[Arg], valued: impl Fn(&str) -> bool) -> bool {
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.known() {
            Some("--") => return false,
            Some(text) => {
                if text.len() > 1 && text.starts_with('-') && !text.contains('=') && valued(text) {
                    iter.next();
                }
            }
            None if may_be_option(arg) => return true,
            None => {}
        }
    }
    false
}

/// Whether an argument only known when it runs may be an option: what it
/// starts with for certain is nothing, or a `-` (`app-$name` is not one).
/// What a pipeline hands on (`xargs`) may be anything.
pub(super) fn may_be_option(arg: &Arg) -> bool {
    let start = literal_start(arg);
    matches!(arg, Arg::Input) || start.is_empty() || start.starts_with('-')
}

/// The arguments that are not options, for a program that reads them with
/// `getopt_long`.
pub(super) fn getopt_operands<'a>(args: &'a [Arg], shorts: &str, longs: &[&str]) -> Vec<&'a Arg> {
    getopt_walk(args, shorts, longs).operands
}
