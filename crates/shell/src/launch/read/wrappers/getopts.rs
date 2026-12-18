//! Options read as `getopt` reads them.
//!
//! This file also finds the folder a wrapper's option starts the program in.

use super::{Launch, WrapperWord};
use crate::unit::Arg;

/// How a program that reads its options as GNU `getopt_long` does reads them.
///
/// It holds the short options that take a value, each with the name of the
/// long one it stands for. It also holds the long options, each with what it
/// takes.
pub(crate) struct Getopt {
    pub(in crate::launch) short: &'static [(char, &'static str)],
    pub(in crate::launch) long: &'static [(&'static str, Takes)],
}

/// Whether a long option takes a value.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Takes {
    /// The option takes a value, after `=` or in the next word.
    Value,
    /// The option takes no value.
    Nothing,
}

/// Lists `env`'s options (GNU coreutils, and BSD's `-C` and `-S`).
///
/// BSD's `-P altpath` and FreeBSD's `-L` and `-U user[/class]` also take a
/// value; they have no long form, so they stand under names no long option has.
pub(super) const ENV_OPTIONS: Getopt = Getopt {
    short: &[
        ('a', "argv0"),
        ('C', "chdir"),
        ('L', "bsd-login-class"),
        ('P', "bsd-altpath"),
        ('S', "split-string"),
        ('U', "bsd-user-class"),
        ('u', "unset"),
    ],
    long: &[
        ("argv0", Takes::Value),
        ("block-signal", Takes::Nothing),
        ("chdir", Takes::Value),
        ("debug", Takes::Nothing),
        ("default-signal", Takes::Nothing),
        ("help", Takes::Nothing),
        ("ignore-environment", Takes::Nothing),
        ("ignore-signal", Takes::Nothing),
        ("list-signal-handling", Takes::Nothing),
        ("null", Takes::Nothing),
        ("split-string", Takes::Value),
        ("unset", Takes::Value),
        ("version", Takes::Nothing),
    ],
};

/// What [`getopt`] reads in one word that starts with a dash.
pub(crate) struct GetoptWord {
    /// Whether the word takes the word after it too.
    pub(crate) word: WrapperWord,
    /// The option in the word that takes a value, when there is one.
    pub(crate) valued: Option<ValuedOption>,
}

impl GetoptWord {
    /// A word of options that take no value.
    const FLAGS: Self = Self {
        word: WrapperWord::Flag,
        valued: None,
    };

    /// Returns a word that ends with the option `name` and its `value` attached.
    fn attached(name: &'static str, value: &str) -> Self {
        Self {
            word: WrapperWord::Flag,
            valued: Some(ValuedOption {
                name,
                value: Some(Arg::Known(value.to_string())),
            }),
        }
    }

    /// Returns a word that ends with the option `name`, whose value is `next`.
    fn takes_next(name: &'static str, next: Option<&Arg>) -> Self {
        Self {
            word: WrapperWord::Value,
            valued: Some(ValuedOption {
                name,
                value: next.cloned(),
            }),
        }
    }
}

/// An option that takes a value, by its long name, with that value.
pub(crate) struct ValuedOption {
    /// The option's long name.
    pub(crate) name: &'static str,
    /// Its value, or `None` when the value is the next word and there is
    /// none.
    pub(crate) value: Option<Arg>,
}

/// Returns how the program that `spec` describes reads a word that starts with a dash.
///
/// The word is `text`, and `next` is the word after it.
///
/// A bundle of short options ends at the first that takes a value. The rest of
/// the word is the value (`-iCDIR`), or the next word when there is none. A
/// long option is named by any prefix of it that no other starts with. Its
/// value comes after `=` or in the next word.
pub(crate) fn getopt(text: &str, next: Option<&Arg>, spec: &Getopt) -> GetoptWord {
    if let Some(long) = text.strip_prefix("--") {
        let (name, joined) = match long.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (long, None),
        };
        let mut prefixed = spec.long.iter().filter(|(full, _)| full.starts_with(name));
        let found = spec
            .long
            .iter()
            .find(|(full, _)| *full == name)
            .or_else(|| prefixed.next().filter(|_| prefixed.next().is_none()));
        return match (found, joined) {
            (Some(&(full, Takes::Value)), Some(value)) if !name.is_empty() => {
                GetoptWord::attached(full, value)
            }
            (Some(&(full, Takes::Value)), None) if !name.is_empty() => {
                GetoptWord::takes_next(full, next)
            }
            _ => GetoptWord::FLAGS,
        };
    }
    let bundle = text.strip_prefix('-').unwrap_or(text);
    for (at, c) in bundle.char_indices() {
        if let Some(&(_, name)) = spec.short.iter().find(|(short, _)| *short == c) {
            let rest = &bundle[at + c.len_utf8()..];
            return if rest.is_empty() {
                GetoptWord::takes_next(name, next)
            } else {
                GetoptWord::attached(name, rest)
            };
        }
    }
    GetoptWord::FLAGS
}

/// Returns `launch`, started in `folder` when there is one (see
/// [`Launch::In`]).
pub(crate) fn in_folder(folder: Option<Arg>, launch: Launch) -> Launch {
    match folder {
        Some(folder) => Launch::In(folder, None, Box::new(launch)),
        None => launch,
    }
}

/// Where a command's options may stand among its operands.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum OptionPlaces {
    /// Among the operands, up to a `--`.
    ///
    /// GNU `getopt` and a fish function's `argparse` take them so.
    Anywhere,
    /// Before the first, as fish's builtin `set` reads them.
    BeforeOperands,
}

/// How a short option of [`folder_option`] may be given its value.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ShortValue {
    /// As the next word only: `-C DIR`.
    NextWord,
    /// As the next word, or joined to it: `-C DIR` and `-CDIR`.
    JoinedToo,
}

/// Returns the folder the last of the options `names` gives among `args`.
///
/// `args` are a wrapper's own options before what it runs. Each other
/// option is read as `read` says (see [`WrapperWord`]). The forms are `--dir DIR`
/// and `--dir=DIR` for a long name, `-C DIR` for a short one, and also
/// `-CDIR` when `short` says so. The words that do not start with a dash (a
/// subcommand, `exec`) are passed over.
pub(crate) fn folder_option(
    args: &[Arg],
    names: &[&str],
    short: ShortValue,
    read: impl Fn(&str, Option<&Arg>) -> WrapperWord,
) -> Option<Arg> {
    let mut folder = None;
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        let Some(text) = arg.known() else {
            at += 1;
            continue;
        };
        if text == "--" {
            break;
        }
        if names.contains(&text) {
            folder = args.get(at + 1).cloned();
            at += 2;
            continue;
        }
        let attached = names.iter().find_map(|name| {
            if name.starts_with("--") {
                text.strip_prefix(name)?.strip_prefix('=')
            } else if short == ShortValue::JoinedToo && name.len() == 2 {
                text.strip_prefix(name).filter(|rest| !rest.is_empty())
            } else {
                None
            }
        });
        if let Some(value) = attached {
            folder = Some(Arg::Known(value.to_string()));
            at += 1;
            continue;
        }
        at += if text.len() > 1 && text.starts_with('-') {
            match read(text, args.get(at + 1)) {
                WrapperWord::Flag | WrapperWord::Operand => 1,
                WrapperWord::Value => 2,
            }
        } else {
            1
        };
    }
    folder
}
