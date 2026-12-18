//! Tools that run their arguments as a command, and the files some write.
//!
//! They are tracers and runners (`strace`, `ltrace`, `script`, `ssh-agent`,
//! `chronic`), and `launchctl asuser`, `bsexec` and `submit`. They include
//! `wsl`, `lima`, `limactl shell` and `nsenter`. They also include the runners
//! that load secrets into the command's environment first (`aws-vault exec`,
//! `doppler run`, `op run`, `infisical run`, `direnv exec`, `dotenv`). The
//! tracers, `script` and `time` write their own output to files, read here too.

use super::option_readers::{
    after_assignments, after_getopt, after_options, after_options_by, getopt_script,
    getopt_subcommand, getopt_word, join, runs, shell_word, shell_words, WrapperWord,
};
use super::wrappers::{
    folder_option, getopt, running, Getopt, GetoptWord, ShortValue, Takes, ValuedOption,
};
use crate::launch::Launch;
use crate::located::Source;
use crate::unit::{Arg, Unit};
use crate::Shell;

mod guests;
mod script;
mod secrets;
mod trace;

pub(super) use guests::{lima, limactl, wsl};
pub(in crate::launch) use script::{outputs, script, ScriptOutput};
pub(super) use secrets::{aws_vault, direnv, dotenv, secrets_run};
pub(super) use trace::{ltrace, nsenter, strace};
use trace::{LTRACE_OPTIONS, STRACE_LONG, STRACE_SHORT};

/// The options of util-linux's `flock`, as `getopt_long` reads them.
///
/// It stops at the lock file, so a word after it is the command's own.
const FLOCK_OPTIONS: Getopt = Getopt {
    short: &[
        ('c', "command"),
        ('w', "timeout"),
        ('E', "conflict-exit-code"),
    ],
    long: &[
        ("shared", Takes::Nothing),
        ("exclusive", Takes::Nothing),
        ("unlock", Takes::Nothing),
        ("nb", Takes::Nothing),
        ("nonblock", Takes::Nothing),
        ("timeout", Takes::Value),
        ("wait", Takes::Value),
        ("conflict-exit-code", Takes::Value),
        ("no-fork", Takes::Nothing),
        ("close", Takes::Nothing),
        ("command", Takes::Value),
        ("verbose", Takes::Nothing),
        ("help", Takes::Nothing),
        ("version", Takes::Nothing),
    ],
};

/// How many dynamic words are read as possibly being flock's options.
///
/// Each is another reading. Past this, the line is `unknown`.
const FLOCK_UNKNOWNS: usize = 2;

/// Reads `flock [OPTIONS] FILE COMMAND…`.
///
/// It runs the command after the lock file with its own words.
///
/// With `flock [OPTIONS] FILE -c LINE` (or `-c LINE` among the options), it
/// hands a line to a shell. A `-c` is flock's only among its own options and
/// straight after the file. In the command's words it is the command's (`flock
/// f python3 -c …`, `flock f git -c a=b push`).
///
/// A dynamic word where the lock file would stand (`flock $OPTS f -c …`) may be
/// any of these. It may be the lock file, any options (a flag, an option and
/// its value), or none. Each reading is judged.
pub(super) fn flock(args: &[Arg]) -> Launch {
    let mut readings = Vec::new();
    flock_from(args, 0, 0, &mut readings);
    readings
        .into_iter()
        .reduce(|first, second| Launch::Either(Box::new(first), Box::new(second)))
        .unwrap_or(Launch::Itself)
}

/// Adds the readings of `args` from `from`, as options and then the lock file.
fn flock_from(args: &[Arg], from: usize, unknowns: usize, readings: &mut Vec<Launch>) {
    let rest = args.get(from..).unwrap_or_default();
    let file = after_options_by(rest, |text, next| getopt(text, next, &FLOCK_OPTIONS).word)
        .map(|at| at + from);
    let reading = file.map_or(Launch::Itself, |file| flock_reading(args, from, file));
    if !readings.contains(&reading) {
        readings.push(reading);
    }
    let Some(file) = file else { return };
    // The word where the lock file stands is dynamic. It may be options (and a
    // value), so the file is after it.
    if args[file].known().is_none() && file + 1 < args.len() {
        if unknowns >= FLOCK_UNKNOWNS {
            readings.push(Launch::Unread(args[file].clone()));
            return;
        }
        flock_from(args, file + 1, unknowns + 1, readings);
        if file + 2 < args.len() {
            flock_from(args, file + 2, unknowns + 1, readings);
        }
    }
}

/// Returns what `args` run, for one placing of the options and the lock file.
///
/// The options start at `from`, and the lock file is the word at `file`.
fn flock_reading(args: &[Arg], from: usize, file: usize) -> Launch {
    let mut at = from;
    while let Some(text) = args.get(at).and_then(Arg::known).filter(|_| at < file) {
        if text == "--" || !text.starts_with('-') {
            at += 1;
            continue;
        }
        let read = getopt(text, args.get(at + 1), &FLOCK_OPTIONS);
        if let Some(ValuedOption {
            name: "command",
            value: line,
        }) = read.valued
        {
            return line.map_or(Launch::Itself, |line| {
                Launch::Script(Shell::Posix, line, Source::NONE)
            });
        }
        at += if matches!(read.word, WrapperWord::Value) {
            2
        } else {
            1
        };
    }
    if matches!(
        args.get(file + 1).and_then(Arg::known),
        Some("-c" | "--command")
    ) {
        return args.get(file + 2).map_or(Launch::Itself, |line| {
            Launch::Script(Shell::Posix, line.clone(), Source::NONE)
        });
    }
    runs(args, Some(file + 1))
}

/// Lists `cargo`'s own options that take a value, before its command.
const CARGO_VALUES: [&str; 5] = ["-C", "--color", "--config", "-Z", "--explain"];

/// Reads `cargo COMMAND`, which runs the command after cargo's own options.
///
/// The command is the first word past an optional `+toolchain` and cargo's own
/// options. A dynamic one is any of cargo's, or a program it finds by that
/// name.
pub(super) fn cargo(args: &[Arg]) -> Launch {
    let skip = usize::from(
        args.first()
            .and_then(Arg::known)
            .is_some_and(|word| word.starts_with('+')),
    );
    let rest = args.get(skip..).unwrap_or_default();
    match after_options(rest, &CARGO_VALUES).and_then(|at| rest.get(at)) {
        Some(word) if word.known().is_none() => Launch::Unread(word.clone()),
        _ => Launch::Itself,
    }
}

/// The options of GNU `time`, which also takes a shorter start of a long one.
///
/// Of them, `-a`, `-p`, `-q` and `-v` take no value. The `-o` of the BSDs and
/// macOS is the same.
pub(super) const TIME_OPTIONS: Getopt = Getopt {
    short: &[('f', "format"), ('o', "output")],
    long: &[
        ("append", Takes::Nothing),
        ("format", Takes::Value),
        ("help", Takes::Nothing),
        ("output", Takes::Value),
        ("portability", Takes::Nothing),
        ("quiet", Takes::Nothing),
        ("verbose", Takes::Nothing),
        ("version", Takes::Nothing),
    ],
};

/// Reads `ssh-agent`, which runs the program after its options.
///
/// The agent's socket is in the program's environment.
pub(super) fn ssh_agent(args: &[Arg]) -> Launch {
    runs(args, after_getopt(args, "aEOPt", &[]))
}

/// Reads `chronic` (moreutils), which runs the program after its flags.
///
/// It shows the program's output only when it fails.
pub(super) fn chronic(args: &[Arg]) -> Launch {
    runs(args, after_options(args, &[]))
}

/// Reads `launchctl asuser UID cmd…` and `launchctl bsexec PID cmd…`, which run
/// a program.
///
/// With `launchctl submit … -- cmd…` it starts one as a job. There `-p` names
/// the program, whose arguments follow the `--`, its own name first.
pub(super) fn launchctl(unit: &Unit) -> Launch {
    let args = &unit.args;
    match args.first().and_then(Arg::known) {
        Some("asuser" | "bsexec") => runs(args, Some(2)),
        Some("submit") => {
            let Some(dash) = args.iter().position(|arg| arg.known() == Some("--")) else {
                return Launch::Itself;
            };
            let own = &args[1..dash];
            let program = own
                .iter()
                .position(|arg| arg.known() == Some("-p"))
                .and_then(|at| own.get(at + 1));
            match program {
                Some(program) if dash + 1 < args.len() => {
                    let mut run = running(unit, "launchctl", dash + 1);
                    run.program = program.clone();
                    Launch::Replace(Box::new(run))
                }
                _ => runs(args, Some(dash + 1)),
            }
        }
        _ => Launch::Itself,
    }
}

/// Why a wrapper's command is not read after an option the guard does not know.
///
/// The option may take the word after it. So where the command starts, or what
/// it is, is not known.
pub(super) const UNKNOWN_OPTION: &str = "runs a command after an option that cannot be read";

/// Returns the index of the first word of `args`, from `at`, that is no option.
///
/// `read` gives how many words each option takes, itself among them. A `--`
/// ends the options. It is `Err` with the index of an option that `read` does
/// not know (`None`).
pub(super) fn after_known(
    args: &[Arg],
    mut at: usize,
    read: impl Fn(&str) -> Option<usize>,
) -> Result<usize, usize> {
    while let Some(arg) = args.get(at) {
        match arg.known() {
            Some("--") => return Ok(at + 1),
            Some(text) if text.len() > 1 && text.starts_with('-') => match read(text) {
                Some(taken) => at += taken,
                None => return Err(at),
            },
            _ => return Ok(at),
        }
    }
    Ok(at)
}

/// Why a wrapper's command is not read after a dynamic word.
///
/// The word stands where its options or its subcommand do. It may be the
/// option, or the subcommand, that runs a command.
pub(super) const UNKNOWN_WORD: &str = "runs a command after a word only known when it runs";

/// Whether one of `words` is among `args` from `at`.
pub(super) fn follows(args: &[Arg], at: usize, words: &[&str]) -> bool {
    args.get(at..)
        .unwrap_or_default()
        .iter()
        .any(|arg| arg.known().is_some_and(|text| words.contains(&text)))
}

/// Returns what a program does when given an unknown option before its subcommand.
///
/// The option is one the guard does not know, and it may take the
/// subcommand as its value. When one of the `subcommands` that run a command
/// follows, from `at`, that command is not read. Otherwise the program is
/// judged itself.
pub(super) fn unknown_before(args: &[Arg], at: usize, subcommands: &[&str]) -> Launch {
    if follows(args, at, subcommands) {
        Launch::Opaque(UNKNOWN_OPTION)
    } else {
        Launch::Itself
    }
}

/// Returns what a program does when a dynamic word stands for its subcommand.
///
/// When one of `words`, which follow the subcommand that runs a command,
/// follows from `at`, the word may be that subcommand. Then the command is
/// not read. Otherwise the program is judged itself.
pub(super) fn unknown_subcommand(args: &[Arg], at: usize, words: &[&str]) -> Launch {
    if follows(args, at, words) {
        Launch::Opaque(UNKNOWN_WORD)
    } else {
        Launch::Itself
    }
}

/// Returns how many words the option `text` takes, itself among them, as cobra reads it.
///
/// This is for a Go program built on cobra:
/// - `--name=value` and `-xVALUE` take one;
/// - a long option of `long_values` or a short one of `short_values` takes
///   two, at the end of its word;
/// - one of `long_flags` or `short_flags` takes one, short flags in a
///   bundle.
///
/// `None` for one the guard does not know.
pub(super) fn cobra_option(
    text: &str,
    short_values: &str,
    short_flags: &str,
    long_values: &[&str],
    long_flags: &[&str],
) -> Option<usize> {
    if let Some(long) = text.strip_prefix("--") {
        let (name, value) = long
            .split_once('=')
            .map_or((long, None), |(name, value)| (name, Some(value)));
        let valued = long_values.contains(&name);
        return if !valued && !long_flags.contains(&name) {
            None
        } else if valued && value.is_none() {
            Some(2)
        } else {
            Some(1)
        };
    }
    let bundle = text.strip_prefix('-')?;
    for (at, letter) in bundle.char_indices() {
        if short_values.contains(letter) {
            return Some(if at + letter.len_utf8() == bundle.len() {
                2
            } else {
                1
            });
        }
        if !short_flags.contains(letter) {
            return None;
        }
    }
    Some(1)
}
