//! Reading a wrapper's options, to find where its arguments start.
//!
//! The readers here tell what an option is. They also read the values of the
//! options a program reads as `getopt` does.

use crate::launch::Launch;
use crate::located::Source;
pub(crate) use crate::unit::after_options;
use crate::unit::{Arg, OptionArgs, OptionSpec, Unit};
use crate::Shell;

/// The multi-call firewall programs, which run the program they name.
pub(in crate::launch) const MULTI_CALL: [&str; 3] =
    ["xtables-nft-multi", "xtables-legacy-multi", "xtables-multi"];

/// Reads the program a multi-call firewall program runs.
///
/// It also takes its own short names:
///
/// - `main4` for `iptables`
/// - `main6` for `ip6tables`
/// - `restore4`, `restore6`, `save4` and `save6` for their `-restore` and
///   `-save`
pub(in crate::launch) fn applet(unit: &mut Unit) {
    let program = match unit.key().as_deref() {
        Some("main4") => "iptables",
        Some("main6") => "ip6tables",
        Some("restore4") => "iptables-restore",
        Some("restore6") => "ip6tables-restore",
        Some("save4") => "iptables-save",
        Some("save6") => "ip6tables-save",
        _ => return,
    };
    unit.program = Arg::Known(program.to_string());
}

pub(crate) fn runs(args: &[Arg], start: Option<usize>) -> Launch {
    start
        .filter(|start| *start < args.len())
        .map_or(Launch::Itself, Launch::Runs)
}

/// Returns the index of the first argument from `start` that is not a `NAME=value`
/// word.
///
/// The `sudo` program sets those in the environment of the program after them
/// (`sudo TF_CLI_ARGS=-destroy terraform apply`).
pub(super) fn after_assignments(args: &[Arg], start: usize) -> usize {
    let mut at = start;
    while args.get(at).is_some_and(|arg| {
        arg.text()
            .trim_start_matches(['"', '\''])
            .split_once('=')
            .is_some_and(|(name, _)| {
                name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                    && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            })
    }) {
        at += 1;
    }
    at
}

/// What a word that starts with a dash is, among a wrapper's options.
pub(crate) enum WrapperWord {
    /// An option that takes nothing more.
    Flag,
    /// An option that takes the next argument as its value.
    Value,
    /// Not an option at all.
    ///
    /// The wrapper reads it as the program (or an operand), whatever it looks
    /// like.
    Operand,
}

/// Returns where the program starts for a wrapper with its own option rule.
///
/// It reads as [`after_options`] does.
///
/// `read` is given each word that starts with a dash, and the word after it.
pub(crate) fn after_options_by(
    args: &[Arg],
    read: impl Fn(&str, Option<&Arg>) -> WrapperWord,
) -> Option<usize> {
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        match arg.known() {
            Some("--") => return (at + 1 < args.len()).then_some(at + 1),
            Some(text) if text.len() > 1 && text.starts_with('-') => {
                at += match read(text, args.get(at + 1)) {
                    WrapperWord::Flag => 1,
                    WrapperWord::Value => 2,
                    WrapperWord::Operand => return Some(at),
                };
            }
            _ => return Some(at),
        }
    }
    None
}

/// Returns where the program starts for an option reader like `getopt`.
///
/// It reads as [`after_options`] does.
///
/// Short letters come in a bundle. A letter of `short` takes the rest of the
/// bundle or, at its end, the next word (`-fo log`). A long option of `long`
/// takes the next word unless its value follows `=`.
pub(crate) fn after_getopt(args: &[Arg], short: &str, long: &[&str]) -> Option<usize> {
    OptionArgs::read(args, OptionSpec::getopt(short, long)).first_operand()
}

/// Returns what the option `text` is among options read as [`after_getopt`] reads
/// them.
pub(crate) fn getopt_word(text: &str, short: &str, long: &[&str]) -> WrapperWord {
    if let Some(name) = text.strip_prefix("--") {
        return if long.contains(&name) {
            WrapperWord::Value
        } else {
            WrapperWord::Flag
        };
    }
    let bundle = text.strip_prefix('-').unwrap_or(text);
    for (at, letter) in bundle.char_indices() {
        if short.contains(letter) {
            return if at + letter.len_utf8() == bundle.len() {
                WrapperWord::Value
            } else {
                WrapperWord::Flag
            };
        }
    }
    WrapperWord::Flag
}

/// Returns the commands a `getopt`-style program runs through a shell.
///
/// They are the value of every option `letter` or `--name` before a `--`. The
/// letter may be in a bundle (`-qc CMD`) or attached (`-cCMD`), and the name
/// may be `--name=value`. Each one is read, so that neither the first nor the
/// last can hide another. The other options that take a value are `short` and
/// `long`, and their values are skipped. It is `None` when no such option is
/// given.
pub(crate) fn getopt_script(
    args: &[Arg],
    letter: Option<char>,
    name: &str,
    short: &str,
    long: &[&str],
    shell: Shell,
) -> Option<Launch> {
    let mut shorts = short.to_string();
    shorts.extend(letter);
    let longs = [long, &[name]].concat();
    let spec = OptionSpec::new().shorts(&shorts).longs(&longs);
    let letter = letter.map(String::from).unwrap_or_default();
    let values = OptionArgs::read(args, spec).values(&letter, &[name]);
    each_script(shell, values)
}

/// Returns the shell scripts `values` are, each one read: `None` when there is none.
pub(crate) fn each_script(shell: Shell, values: Vec<Arg>) -> Option<Launch> {
    values
        .into_iter()
        .map(|script| Launch::Script(shell, script, Source::NONE))
        .reduce(|first, second| Launch::Either(Box::new(first), Box::new(second)))
}

/// Returns the index after the subcommand `word`, when it follows the options.
///
/// It must be the first word after the options of the program. The options are
/// read as [`after_getopt`] reads them. It is `None` when that word is another
/// one, or there is none. See [`listed_subcommand`] for a subcommand among
/// several, with the options a table lists.
pub(crate) fn getopt_subcommand(
    args: &[Arg],
    word: &str,
    short: &str,
    long: &[&str],
) -> Option<usize> {
    let at = after_getopt(args, short, long)?;
    (args.get(at)?.known()? == word).then_some(at + 1)
}

/// Returns `text` as one word of a POSIX shell line.
///
/// It is as it is when the shell would read it so, and in single quotes
/// otherwise. A quoted `~` names the home directory to the guard as much as a
/// bare one, as every other path it reads. So quoting never hides one.
pub(crate) fn shell_word(text: &str) -> String {
    let plain = !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_./~:=@%+,-".contains(c));
    if plain {
        text.to_string()
    } else {
        format!("'{}'", text.replace('\'', "'\\''"))
    }
}

/// Returns arguments made into a POSIX shell line that runs them as they are.
///
/// Each is one word ([`shell_word`]). The line is unknown when any of them is.
pub(crate) fn shell_words(args: &[Arg]) -> Arg {
    let line = args
        .iter()
        .map(|arg| {
            arg.known()
                .map_or_else(|| arg.text().to_string(), shell_word)
        })
        .collect::<Vec<_>>()
        .join(" ");
    if args.iter().all(|arg| arg.known().is_some()) {
        Arg::Known(line)
    } else {
        Arg::Unknown(line)
    }
}

/// Returns arguments joined back into a line, then read again.
///
/// This is how `eval`, `cmd /c` and `powershell -Command` join them: with
/// spaces. The line is unknown when any part is.
pub(crate) fn join(args: &[Arg]) -> Arg {
    let line = args.iter().map(Arg::text).collect::<Vec<_>>().join(" ");
    if args.iter().all(|arg| arg.known().is_some()) {
        Arg::Known(line)
    } else {
        Arg::Unknown(line)
    }
}

/// Whether `key` runs its command through the user's own shell.
///
/// These are `su -c`, `script -c` and GNU `parallel`. That shell may be fish,
/// whatever shell's code names it (`bash -c 'script -c "set -U x 1"'`).
pub(in crate::launch) fn runs_users_shell(key: &str) -> bool {
    matches!(key, "su" | "script" | "parallel")
}
