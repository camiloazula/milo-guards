//! Tracers and namespace tools that run a program.
//!
//! They are `strace`, `ltrace` and `nsenter`.

use super::{after_getopt, after_options_by, getopt, runs, Getopt, Launch, Takes, WrapperWord};
use crate::unit::Arg;

/// The short options of `strace` that take a value.
///
/// The long options whose value may follow as the next word are listed after
/// it.
pub(super) const STRACE_SHORT: &str = "abeEIoOpPsSuUX";

pub(super) const STRACE_LONG: &[&str] = &[
    "output",
    "trace",
    "trace-path",
    "signal",
    "status",
    "abbrev",
    "verbose",
    "raw",
    "read",
    "write",
    "fault",
    "inject",
    "kvm",
    "decode-pids",
    "string-limit",
    "columns",
    "attach",
    "user",
    "env",
    "summary-sort-by",
    "summary-columns",
    "argv0",
    "const-print-style",
    "detach-on",
];

/// Reads `strace`, which runs the program after its options, tracing it.
pub(crate) fn strace(args: &[Arg]) -> Launch {
    runs(args, after_getopt(args, STRACE_SHORT, STRACE_LONG))
}

/// The short options of `nsenter` that take a value.
///
/// The value is the rest of the bundle or the next word:
///
/// - the target process (`-t`)
/// - the socket (`-N`)
/// - the user and group ids (`-S`, `-G`)
pub(super) const NSENTER_VALUED: &str = "tNSG";

/// The short options of `nsenter` whose value is only the rest of the bundle.
///
/// The value is a namespace's file or a folder (`-m/proc/1/ns/mnt`, `-W/srv`).
/// With nothing after them they take the target's.
pub(super) const NSENTER_ATTACHED: &str = "muinpCUTrwW";

/// The long options of `nsenter` that take the next word as their value.
pub(super) const NSENTER_LONG: &[&str] = &["target", "net-socket", "setuid", "setgid"];

/// The long options of `nsenter` that take no value, or one only after `=`.
pub(super) const NSENTER_FLAGS: &[&str] = &[
    "all",
    "mount",
    "uts",
    "ipc",
    "net",
    "pid",
    "cgroup",
    "user",
    "time",
    "user-parent",
    "root",
    "wd",
    "wdns",
    "env",
    "no-fork",
    "preserve-credentials",
    "keep-caps",
    "join-cgroup",
    "follow-context",
    "help",
    "version",
];

/// The short options of `nsenter` that start the program in another working folder.
///
/// `-w` and `-W` move it to one, and `-r` to the target's root. Entering a
/// mount namespace (`-m`, or `-a`, every namespace) moves it to that
/// namespace's root, as the kernel does on `setns`.
pub(super) const NSENTER_MOVES: &str = "wWrma";

/// The long options of [`NSENTER_MOVES`].
pub(super) const NSENTER_MOVES_LONG: &[&str] = &["wd", "wdns", "root", "mount", "all"];

/// Whether `name`, a long `nsenter` option, is one of `options`.
///
/// `name` is written without its `=value`. It may be the full name, or a prefix
/// of it that is no option's full name, as `getopt_long` reads one.
pub(super) fn nsenter_long(name: &str, options: &[&str]) -> bool {
    let exact = |option: &&str| *option == name;
    if NSENTER_LONG.iter().chain(NSENTER_FLAGS).any(exact) {
        return options.iter().any(exact);
    }
    !name.is_empty() && options.iter().any(|option| option.starts_with(name))
}

/// Returns what an option of `nsenter` is, as its `getopt_long` reads it.
pub(super) fn nsenter_word(text: &str) -> WrapperWord {
    if let Some(name) = text.strip_prefix("--") {
        return if !name.contains('=') && nsenter_long(name, NSENTER_LONG) {
            WrapperWord::Value
        } else {
            WrapperWord::Flag
        };
    }
    let bundle = text.strip_prefix('-').unwrap_or(text);
    for (at, letter) in bundle.char_indices() {
        if NSENTER_ATTACHED.contains(letter) {
            return WrapperWord::Flag;
        }
        if NSENTER_VALUED.contains(letter) {
            return if at + letter.len_utf8() == bundle.len() {
                WrapperWord::Value
            } else {
                WrapperWord::Flag
            };
        }
    }
    WrapperWord::Flag
}

/// Whether an option of `nsenter` starts the program in another working
/// folder ([`NSENTER_MOVES`]).
pub(super) fn nsenter_moves(text: &str) -> bool {
    if let Some(name) = text.strip_prefix("--") {
        let name = name.split('=').next().unwrap_or(name);
        return nsenter_long(name, NSENTER_MOVES_LONG);
    }
    let bundle = text.strip_prefix('-').unwrap_or(text);
    for letter in bundle.chars() {
        if NSENTER_MOVES.contains(letter) {
            return true;
        }
        if NSENTER_ATTACHED.contains(letter) || NSENTER_VALUED.contains(letter) {
            return false;
        }
    }
    false
}

/// Reads `nsenter`, which runs the program in another process's namespaces.
///
/// The init process's namespaces are among them (`nsenter -t 1 -a`). The
/// options of [`NSENTER_MOVES`] start it in a folder of that process's. Or they
/// start it in one they are given inside its namespace, which the line does not
/// show. Where it runs is then dynamic.
pub(crate) fn nsenter(args: &[Arg]) -> Launch {
    let start = after_options_by(args, |text, _| nsenter_word(text));
    let launch = runs(args, start);
    let own = start
        .and_then(|start| args.get(..start))
        .unwrap_or_default();
    let moved = own
        .iter()
        .filter_map(Arg::known)
        .take_while(|text| *text != "--")
        .find(|text| text.starts_with('-') && nsenter_moves(text));
    match (moved, &launch) {
        (Some(option), Launch::Runs(_)) => {
            Launch::In(Arg::Unknown(option.to_string()), None, Box::new(launch))
        }
        _ => launch,
    }
}

/// The options of `ltrace` that take a value, as `getopt_long` reads them.
pub(super) const LTRACE_OPTIONS: Getopt = Getopt {
    short: &[
        ('a', "align"),
        ('A', "array"),
        ('D', "debug"),
        ('e', "expr"),
        ('F', "config"),
        ('l', "library"),
        ('n', "indent"),
        ('o', "output"),
        ('p', "pid"),
        ('s', "string"),
        ('u', "user"),
        ('w', "where"),
        ('x', "symbols"),
    ],
    long: &[
        ("align", Takes::Value),
        ("config", Takes::Value),
        ("debug", Takes::Value),
        ("demangle", Takes::Nothing),
        ("help", Takes::Nothing),
        ("indent", Takes::Value),
        ("library", Takes::Value),
        ("no-signals", Takes::Nothing),
        ("output", Takes::Value),
        ("version", Takes::Nothing),
        ("where", Takes::Value),
    ],
};

/// Reads `ltrace`, which runs the program after its options, tracing its
/// library calls.
pub(crate) fn ltrace(args: &[Arg]) -> Launch {
    runs(
        args,
        after_options_by(args, |text, next| getopt(text, next, &LTRACE_OPTIONS).word),
    )
}
