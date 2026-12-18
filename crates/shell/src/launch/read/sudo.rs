//! Reads `sudo` and the programs read as it: `doas`, `gsudo`, `pkexec` and
//! `run0`.

use super::git::is_long as git_long;
use super::option_readers::{after_assignments, after_options_by, runs, WrapperWord};
use super::wrappers::{getopt, in_folder, Getopt, Takes, ValuedOption};
use crate::launch::Launch;
use crate::unit::Arg;

/// Reads `sudo`: its options, then the command.
///
/// The options are read as `getopt_long` reads them (`-nD DIR`, `--chd DIR`).
/// `-D DIR` (`--chdir`) starts the command in `DIR`.
pub(super) fn sudo(args: &[Arg]) -> Launch {
    // `sudo -e FILE…` (`--edit`) edits its operands as `sudoedit` does: it
    // runs no command of them.
    if sudo_edits(args).is_some() {
        return Launch::Itself;
    }
    let Some(start) = after_options_by(args, |text, next| getopt(text, next, &SUDO_OPTIONS).word)
        .filter(|start| *start < args.len())
    else {
        return Launch::Itself;
    };
    let own = &args[..start];
    let mut folder = None;
    let mut at = 0;
    while let Some(arg) = own.get(at) {
        at += match arg.known() {
            Some(text) if text.len() > 1 && text.starts_with('-') => {
                let read = getopt(text, own.get(at + 1), &SUDO_OPTIONS);
                if let Some(ValuedOption {
                    name: "chdir",
                    value,
                }) = read.valued
                {
                    folder = value;
                }
                if matches!(read.word, WrapperWord::Value) {
                    2
                } else {
                    1
                }
            }
            _ => 1,
        };
    }
    // The `NAME=value` words after its options set the program's
    // environment.
    in_folder(folder, runs(args, Some(after_assignments(args, start))))
}

/// Returns the files `sudo -e` edits, as `sudoedit` edits its operands.
///
/// The option may be `--edit`, or a bundle holding `e` too. The files are every
/// word after its options. It is `None` when it is not told to edit. Its
/// options are read as `getopt_long` reads them, up to the first operand.
pub(crate) fn sudo_edits(args: &[Arg]) -> Option<&[Arg]> {
    let start = after_options_by(args, |text, next| getopt(text, next, &SUDO_OPTIONS).word)
        .unwrap_or(args.len());
    let own = &args[..start];
    let mut edits = false;
    let mut at = 0;
    while let Some(arg) = own.get(at) {
        at += match arg.known() {
            Some(text) if text.len() > 1 && text.starts_with('-') => {
                let word = getopt(text, own.get(at + 1), &SUDO_OPTIONS).word;
                edits |= git_long(text, "edit")
                    || text.strip_prefix('-').is_some_and(|bundle| {
                        !bundle.starts_with('-')
                            && bundle
                                .chars()
                                .take_while(|letter| {
                                    !SUDO_OPTIONS.short.iter().any(|(s, _)| s == letter)
                                })
                                .any(|letter| letter == 'e')
                    });
                if matches!(word, WrapperWord::Value) {
                    2
                } else {
                    1
                }
            }
            _ => 1,
        };
    }
    edits.then(|| &args[start..])
}

/// Lists `sudo`'s options (sudo.ws, `sudo --help`).
pub(super) const SUDO_OPTIONS: Getopt = Getopt {
    short: &[
        ('C', "close-from"),
        ('D', "chdir"),
        ('g', "group"),
        ('h', "host"),
        ('p', "prompt"),
        ('R', "chroot"),
        ('r', "role"),
        ('T', "command-timeout"),
        ('t', "type"),
        ('U', "other-user"),
        ('u', "user"),
    ],
    long: &[
        ("askpass", Takes::Nothing),
        ("background", Takes::Nothing),
        ("bell", Takes::Nothing),
        ("chdir", Takes::Value),
        ("chroot", Takes::Value),
        ("close-from", Takes::Value),
        ("command-timeout", Takes::Value),
        ("edit", Takes::Nothing),
        ("group", Takes::Value),
        ("help", Takes::Nothing),
        ("host", Takes::Value),
        ("list", Takes::Nothing),
        ("login", Takes::Nothing),
        ("non-interactive", Takes::Nothing),
        ("other-user", Takes::Value),
        ("preserve-env", Takes::Nothing),
        ("preserve-groups", Takes::Nothing),
        ("prompt", Takes::Value),
        ("remove-timestamp", Takes::Nothing),
        ("reset-timestamp", Takes::Nothing),
        ("role", Takes::Value),
        ("set-home", Takes::Nothing),
        ("shell", Takes::Nothing),
        ("stdin", Takes::Nothing),
        ("type", Takes::Value),
        ("user", Takes::Value),
        ("validate", Takes::Nothing),
        ("version", Takes::Nothing),
    ],
};

/// The options of `doas`, `gsudo` and `pkexec` (read as `sudo`'s) that take
/// the next argument.
pub(super) const SUDO_VALUES: &[&str] = &[
    "-u",
    "-g",
    "-h",
    "-p",
    "-C",
    "-D",
    "-r",
    "-t",
    "-U",
    "-T",
    "-R",
    "--user",
    "--group",
    "--host",
    "--prompt",
    "--chdir",
    "--role",
    "--type",
    "--other-user",
    "--close-from",
    "--command-timeout",
];

/// The options of `run0`, systemd's own `sudo`, that take the next argument.
pub(super) const RUN0_VALUES: &[&str] = &[
    "-u",
    "-g",
    "-D",
    "--user",
    "--group",
    "--chdir",
    "--setenv",
    "--property",
    "--description",
    "--slice",
    "--unit",
    "--nice",
    "--machine",
];
