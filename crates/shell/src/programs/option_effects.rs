//! Whether a program's options make it read or change: a [`RawEffect`].
//!
//! It reads the options of a wrapper program (`env`, `nice`, `sudo`) and of
//! a program with options that write. The split records what a wrapper's
//! options do, and the `effect` answer reads the rest.

use crate::arg::{dashed, has_flag, Arg};

/// What one unit, one option or one finding's rule does, before any reach.
///
/// The tables give it for programs and their options, and `rule_effect` for
/// a finding's rule. It is the answer before a line that only reads is given
/// its reach (see `Effect`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RawEffect {
    Reads,
    Changes,
    Unknown,
}

/// Returns what the options of a wrapper do.
///
/// The arguments `own` are the ones before the program it runs. A wrapper is
/// let through by `effect`'s `WRAPPERS` only when every option it is given is one of
/// these. An option the guard does not know could do anything: `sudo -e`
/// edits a file, and `env -P` changes where programs are found. Even a
/// known one may write: `time -o FILE` writes a file.
pub(crate) fn wrapper(key: &str, own: &[Arg]) -> RawEffect {
    match wrapper_options(key) {
        Some(spec) => options(own, &spec),
        None => RawEffect::Reads,
    }
}

/// Returns the options the wrapper `key` takes, one row for each wrapper.
///
/// It is `None` for a program that is no wrapper.
fn wrapper_options(key: &str) -> Option<EffectOptions> {
    let none = EffectOptions::default();
    let spec = match key {
        "sudo" | "doas" | "gsudo" | "pkexec" => EffectOptions {
            flags: "nHSk",
            valued: "ug",
            longs: &["non-interactive", "set-home", "stdin", "reset-timestamp"],
            valued_longs: &["user", "group"],
            ..none
        },
        // Assignments are bare words, and are recorded as variables set. The
        // options `-C` and `--chdir` move the program to another folder.
        // `judge` follows that and this does not. So they are not read, and
        // the line is `Unknown`.
        "env" => EffectOptions {
            flags: "i0",
            valued: "u",
            longs: &["ignore-environment", "null"],
            valued_longs: &["unset"],
            ..none
        },
        "nice" => EffectOptions {
            flags: "0123456789",
            valued: "n",
            valued_longs: &["adjustment"],
            ..none
        },
        "ionice" => EffectOptions {
            flags: "t",
            valued: "cn",
            longs: &["ignore"],
            valued_longs: &["class", "classdata"],
            ..none
        },
        // GNU and BSD `time` write their report to a file with `-o`, and
        // so does GNU's as Homebrew names it.
        "time" | "gtime" => EffectOptions {
            flags: "pvla",
            valued: "f",
            writes: "o",
            longs: &["portability", "verbose", "append"],
            valued_longs: &["format"],
            write_longs: &["output"],
        },
        "timeout" | "gtimeout" => EffectOptions {
            flags: "v",
            valued: "sk",
            longs: &["preserve-status", "foreground", "verbose"],
            valued_longs: &["signal", "kill-after"],
            ..none
        },
        "stdbuf" => EffectOptions {
            valued: "ioe",
            valued_longs: &["input", "output", "error"],
            ..none
        },
        "xargs" => EffectOptions {
            flags: "0rtxpo",
            valued: "nPLsdEeRSIJil",
            longs: &[
                "null",
                "no-run-if-empty",
                "verbose",
                "exit",
                "open-tty",
                "interactive",
                "show-limits",
            ],
            valued_longs: &[
                "max-args",
                "max-procs",
                "max-lines",
                "max-chars",
                "delimiter",
                "eof",
                "replace",
                "process-slot-var",
            ],
            ..none
        },
        "command" => EffectOptions { flags: "p", ..none },
        _ => return None,
    };
    Some(spec)
}

/// The options of a wrapper.
///
/// Short letters may stand alone, take a value, or write. Long names are the
/// same. A value follows an option as the rest of its bundle (`-n5`), after
/// `=`, or as the next argument.
#[derive(Default)]
pub(super) struct EffectOptions {
    pub(super) flags: &'static str,
    pub(super) valued: &'static str,
    pub(super) writes: &'static str,
    pub(super) longs: &'static [&'static str],
    pub(super) valued_longs: &'static [&'static str],
    pub(super) write_longs: &'static [&'static str],
}

/// Returns what a wrapper's own options do, as the spec gives.
///
/// It is `Changes` when a writing option is given. It is `Unknown` when an
/// option the spec does not name is given, or a dynamic one.
pub(super) fn options(own: &[Arg], spec: &EffectOptions) -> RawEffect {
    let (mut changes, mut unknown) = (false, false);
    let mut iter = own.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else {
            unknown = true;
            continue;
        };
        if text == "--" {
            break;
        }
        if let Some(long) = text.strip_prefix("--") {
            let (name, value) = long
                .split_once('=')
                .map_or((long, false), |(name, _)| (name, true));
            if spec.write_longs.contains(&name) {
                changes = true;
                if !value {
                    unknown |= iter.next().is_some_and(dashed);
                }
            } else if spec.valued_longs.contains(&name) {
                if !value {
                    unknown |= iter.next().is_some_and(dashed);
                }
            } else if !spec.longs.contains(&name) {
                unknown = true;
            }
        } else if let Some(bundle) = text.strip_prefix('-') {
            for (at, letter) in bundle.char_indices() {
                let value = at + letter.len_utf8() < bundle.len();
                if spec.writes.contains(letter) {
                    changes = true;
                } else if !spec.valued.contains(letter) && !spec.flags.contains(letter) {
                    unknown = true;
                    break;
                }
                if spec.writes.contains(letter) || spec.valued.contains(letter) {
                    if !value {
                        unknown |= iter.next().is_some_and(dashed);
                    }
                    break;
                }
            }
        }
    }
    if changes {
        RawEffect::Changes
    } else if unknown {
        RawEffect::Unknown
    } else {
        RawEffect::Reads
    }
}

/// Returns the long options of a program that takes any unambiguous prefix of one.
///
/// GNU `sort`, `file` and `less` do. An option counts as reading only when
/// it is exactly one of `reads`. A prefix of a writing option is a write.
/// Anything else is not known, a prefix of a program-running one included.
/// Names compare without case, as `less` does.
pub(super) fn abbreviated(args: &[Arg], reads: &[&str], writes: &[&str]) -> RawEffect {
    let (mut changes, mut unknown) = (false, false);
    for text in args.iter().filter_map(Arg::known) {
        if text == "--" {
            break;
        }
        let Some(long) = text.strip_prefix("--") else {
            continue;
        };
        let name = long.split('=').next().unwrap_or_default();
        let lower = name.to_ascii_lowercase();
        let prefix_of = |full: &&str| !lower.is_empty() && full.starts_with(&lower);
        if reads.contains(&name) {
        } else if writes.iter().any(prefix_of) {
            changes = true;
        } else {
            // Any other option, a program-running one (`--compress-program`)
            // by prefix included, is not one the guard has named.
            unknown = true;
        }
    }
    if changes {
        RawEffect::Changes
    } else if unknown {
        RawEffect::Unknown
    } else {
        RawEffect::Reads
    }
}

/// Returns both the long options by prefix and the short ones for a program.
pub(crate) fn gnu(args: &[Arg], shorts: &[char], reads: &[&str], writes: &[&str]) -> RawEffect {
    let short = shorts
        .iter()
        .any(|&letter| has_flag(args, Some(letter), None));
    let long = abbreviated(args, reads, writes);
    if short || long == RawEffect::Changes {
        RawEffect::Changes
    } else if long == RawEffect::Unknown {
        RawEffect::Unknown
    } else {
        RawEffect::Reads
    }
}

/// Programs that change the machine whatever their flags: the files, the
/// processes, the system.
pub(crate) const WRITERS: [&str; 29] = [
    "rm", "rmdir", "unlink", "shred", "mkdir", "touch", "mv", "cp", "ln", "install", "chmod",
    "chown", "chgrp", "tee", "dd", "truncate", "mkfifo", "mktemp", "patch", "kill", "pkill",
    "killall", "shutdown", "reboot", "rimraf", "del", "del-cli", "premove", "rmrf",
];

/// Package managers and build tools: they write whatever subcommand they
/// are given.
pub(crate) const TOOLS: [&str; 33] = [
    "cargo", "rustc", "rustup", "npm", "npx", "yarn", "pnpm", "bun", "pip", "pip3", "pipx", "uv",
    "poetry", "gem", "bundle", "go", "make", "cmake", "ninja", "gradle", "mvn", "brew", "apt",
    "apt-get", "dpkg", "dnf", "yum", "pacman", "winget", "choco", "scoop", "msbuild", "dotnet",
];

/// A flag as [`has_flag`] takes it: a short letter, a long name, or both.
pub(super) type Flag = (Option<char>, Option<&'static str>);

pub(super) fn given(args: &[Arg], flags: &[Flag]) -> bool {
    flags
        .iter()
        .any(|&(short, long)| has_flag(args, short, long))
}

/// Returns a reader some of whose flags write or run something.
///
/// A dynamic argument is judged with the places the program opens (see
/// `effect`'s `operands`), where it is not a value or a pattern.
pub(crate) fn guarded(args: &[Arg], writes: &[Flag], runs: &[Flag]) -> RawEffect {
    if given(args, writes) {
        RawEffect::Changes
    } else if given(args, runs) {
        RawEffect::Unknown
    } else {
        RawEffect::Reads
    }
}
