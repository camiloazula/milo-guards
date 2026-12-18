//! The aliases an `alias` command's words define, in POSIX shells and fish.
//!
//! The reader [`aliases`] reads `alias NAME=VALUE…`. The reader
//! [`fish_aliases`] also reads fish's `alias NAME BODY`. The reader
//! [`unread_alias`] finds a dynamic word, which leaves what the alias runs
//! unknown.

use crate::unit::Arg;

/// Returns the name and value of each alias `alias NAME=VALUE…` defines.
///
/// They come from every word that holds one, after a `--` that ends the
/// options.
pub(in crate::launch) fn aliases(args: &[Arg]) -> Vec<(&str, &str)> {
    let words = match args.split_first() {
        Some((first, rest)) if first.known() == Some("--") => rest,
        _ => args,
    };
    words
        .iter()
        .filter_map(Arg::known)
        .filter_map(|word| word.split_once('='))
        .filter(|(name, value)| !name.is_empty() && !name.starts_with('-') && !value.is_empty())
        .collect()
}

/// Returns the first dynamic word of an `alias`, after a `--` that ends the options.
///
/// Its name or its value may be anything, so what a call of the alias runs is
/// not read.
pub(in crate::launch) fn unread_alias(args: &[Arg]) -> Option<&Arg> {
    let words = match args.split_first() {
        Some((first, rest)) if first.known() == Some("--") => rest,
        _ => args,
    };
    words.iter().find(|word| word.known().is_none())
}

/// Returns what fish's `alias` defines.
///
/// It reads `alias NAME=BODY` and `alias NAME BODY`, after the options `-s` and
/// `--save` and the `--` that ends them. A first word with an `=`, or any
/// number of words but two, is read as the POSIX `alias` reads it, which reads
/// more than fish does.
pub(in crate::launch) fn fish_aliases(args: &[Arg]) -> Vec<(&str, &str)> {
    let mut words = args;
    while let Some((first, rest)) = words.split_first() {
        match first.known() {
            Some("-s" | "--save") => words = rest,
            Some("--") => {
                words = rest;
                break;
            }
            _ => break,
        }
    }
    if let [name, body] = words {
        if let (Some(name), Some(body)) = (name.known(), body.known()) {
            if !name.contains('=') {
                return if name.is_empty() || name.starts_with('-') {
                    Vec::new()
                } else {
                    vec![(name, body)]
                };
            }
        }
    }
    aliases(words)
}
