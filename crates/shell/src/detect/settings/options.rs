//! Reading the options of a program the way `getopt` does.
//!
//! This reads the long options and their prefixes, the short options in a
//! bundle, and which of them take a value.

use super::literal_start;
use crate::unit::OptionValue;
use crate::unit::{Arg, OptionArgs, OptionSpec};

/// The first operand of a command.
pub(super) enum FirstOperand {
    /// There is none.
    Missing,
    /// It is dynamic.
    Unknown,
    /// Its text, in lower case.
    Is(String),
}

/// Returns the first of `operands`.
pub(super) fn first_word(operands: &[&Arg]) -> FirstOperand {
    match operands.first() {
        None => FirstOperand::Missing,
        Some(arg) => arg.known().map_or(FirstOperand::Unknown, |text| {
            FirstOperand::Is(text.to_ascii_lowercase())
        }),
    }
}

/// Returns the long options of `args` as written, without their `=value`, up to `--`.
pub(super) fn long_names(args: &[Arg]) -> impl Iterator<Item = &str> {
    args.iter()
        .filter_map(Arg::known)
        .take_while(|text| *text != "--")
        .filter_map(|text| text.strip_prefix("--"))
        .map(|name| name.split('=').next().unwrap_or(name))
}

/// Returns whether `name`, a long option as written, is `full` or a prefix of it.
///
/// The prefix has at least `least` letters. Programs that read their options
/// with `getopt_long` take a unique prefix.
pub(super) fn is_option(name: &str, full: &str, least: usize) -> bool {
    name.len() >= least && full.starts_with(name)
}

/// Returns whether `text`, an argument as written, is the long option `full`.
///
/// A prefix of it of at least `least` letters counts too, with or without
/// its `=value`.
pub(super) fn is_long_of(text: &str, full: &str, least: usize) -> bool {
    text.strip_prefix("--")
        .map(|name| name.split('=').next().unwrap_or(name))
        .is_some_and(|name| is_option(name, full, least))
}

/// Returns whether `args` give the long option `full`.
///
/// A prefix of it of at least `least` letters counts too.
pub(super) fn has_long(args: &[Arg], full: &str, least: usize) -> bool {
    long_names(args).any(|name| is_option(name, full, least))
}

/// What a short option was given.
pub(super) enum ShortOptionValue<'a> {
    /// Nothing: it is last, or takes no value.
    Nothing,
    /// The rest of its bundle (`-Fall`).
    Attached(&'a str),
    /// The next argument (`-F all`).
    Next(&'a Arg),
}

/// Returns the short options of `args` as `getopt` reads them.
///
/// Each letter of a bundle is read in order. A letter in `takes_value` takes
/// the rest of the bundle, or else the next argument, as its value, and that
/// ends the bundle. Options end at `--`.
pub(super) fn short_options<'a>(
    args: &'a [Arg],
    takes_value: &str,
) -> Vec<(char, ShortOptionValue<'a>)> {
    OptionArgs::read(args, OptionSpec::new().shorts(takes_value))
        .short_options()
        .into_iter()
        .map(|(letter, value)| {
            let given = match value {
                None => ShortOptionValue::Nothing,
                Some(OptionValue::Attached(rest)) => ShortOptionValue::Attached(rest),
                Some(OptionValue::Next(next)) => ShortOptionValue::Next(next),
            };
            (letter, given)
        })
        .collect()
}

/// The arguments of a program that reads them with `getopt_long`, told apart.
///
/// `shorts` are the short options that take a value, and `longs` the long
/// ones. A long one may be abbreviated. An abbreviation that fits two
/// options is an error to the program, so it changes nothing.
pub(super) struct GetoptArgs<'a> {
    /// The arguments that are not options.
    pub(super) operands: Vec<&'a Arg>,
    /// The long options given as options, as written and without their `=value`.
    ///
    /// An argument that is another option's value is not one.
    pub(super) longs: Vec<&'a str>,
    /// Whether a dynamic argument is not an option's value.
    ///
    /// Such an argument may be an option itself.
    pub(super) unknown: bool,
}

/// Walks `args` the way `getopt_long` does.
pub(super) fn getopt_walk<'a>(args: &'a [Arg], shorts: &str, longs: &[&str]) -> GetoptArgs<'a> {
    let spec = OptionSpec::new()
        .shorts(shorts)
        .longs(longs)
        .abbreviable(longs);
    let parsed = OptionArgs::read(args, spec);
    let unknown = parsed.unknown_words().any(may_be_option);
    GetoptArgs {
        operands: parsed.operands().collect(),
        longs: parsed.long_names().collect(),
        unknown,
    }
}

/// Returns whether `text`, an option as written, takes the next argument as its value.
///
/// This is for a program that reads its options with `getopt_long`. It does
/// for a long one in `longs`, or a prefix of it, without `=`. It does for a
/// bundle whose first letter in `shorts` that takes a value is its last.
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

/// Returns whether `args` hold a dynamic argument that may be an option.
///
/// Such an argument stands before `--` and is not the value of the option
/// before it. Its known start is empty or a `-` ([`may_be_option`]). `valued`
/// says whether a known option, as written, takes the next argument as its
/// value. One written with `=` (`--zone=public`) holds its value, and never
/// takes the next. Such an argument may be the option that turns a protection
/// off (`spctl $x`, `iptables $flag`). So a program that reads one is changed
/// in a dynamic way.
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

/// Returns whether a dynamic argument may be an option.
///
/// It may when what it starts with for certain is nothing, or a `-`
/// (`app-$name` is not one). What a pipeline passes on (`xargs`) may be
/// anything.
pub(super) fn may_be_option(arg: &Arg) -> bool {
    let start = literal_start(arg);
    matches!(arg, Arg::Input) || start.is_empty() || start.starts_with('-')
}

/// Returns the arguments that are not options, for a program that reads them with `getopt_long`.
pub(super) fn getopt_operands<'a>(args: &'a [Arg], shorts: &str, longs: &[&str]) -> Vec<&'a Arg> {
    getopt_walk(args, shorts, longs).operands
}
