//! The rules about patches.
//!
//! `patch` changes the files its patch names, which the line does not show.
//! It changes them in the folder `-d` moves it to, or the one the line is
//! in. This is judged as a write into that folder, which may change a protected path
//! the folder holds. Given an original file (`patch x.c fix.diff`) or `-o`,
//! it writes that one file. The reject file (`-r`) and the backups a prefix
//! puts in a folder (`-B`, `-Y`) are written too. Which hunks fail, and so
//! what the reject file holds, is the patch's. A dry run, `--help` and
//! `--version` write nothing.

use super::{Checker, OptionArity};
use crate::path::{within, FOUND};
use crate::unit::{may_be_option, Arg, Unit};

impl Checker<'_> {
    /// Judges `patch`, in any shell.
    pub(super) fn judge_patch(&mut self, unit: &Unit) {
        let shell = unit.shell;
        let read = Patch::read(&unit.args);
        if read.dry || read.info {
            return;
        }
        let scope = unit.scope();
        // `-d` moves it before it reads anything, its files and `-o` too.
        let directory = read.directory.as_ref();
        // `-r -` keeps no reject file.
        if let Some(reject) = read.reject.as_ref().filter(|arg| arg.known() != Some("-")) {
            self.judge_content_write(shell, scope, &within(directory, reject, shell), "writes to");
        }
        // A backup is the prefix and then the file's name: a prefix with a
        // folder in it puts every backup in that folder.
        for prefix in &read.prefixes {
            let backup = match prefix {
                Arg::Known(text) => Arg::Known(format!("{text}{FOUND}")),
                other => other.clone(),
            };
            self.judge_content_write(
                shell,
                scope,
                &within(directory, &backup, shell),
                "writes to",
            );
        }
        if let Some(output) = &read.output {
            if output.known() != Some("-") {
                self.judge_content_write(
                    shell,
                    scope,
                    &within(directory, output, shell),
                    "writes to",
                );
            }
            return;
        }
        if let Some(original) = read.original {
            self.judge_content_write(
                shell,
                scope,
                &within(directory, &original, shell),
                "patches",
            );
            return;
        }
        // A dynamic argument may be `-d` and any folder.
        let folder = if may_be_option(&unit.args, shell, |_| true) {
            Arg::Unknown("the folder patch moves to".to_string())
        } else {
            directory
                .cloned()
                .unwrap_or_else(|| Arg::Known(".".to_string()))
        };
        self.judge_folder_write(shell, scope, &folder, "patches files in");
    }
}

/// What `patch`'s arguments say, as GNU and BSD patch read them.
#[derive(Debug, Default)]
struct Patch {
    /// Says whether `--dry-run`, or BSD's `--check`, is given, so nothing is written.
    dry: bool,
    /// Says whether `--help`, `--version` or `-v` is given, so it only prints text.
    info: bool,
    /// Holds where the hunks that fail go: `-r FILE` or `--reject-file=FILE`.
    reject: Option<Arg>,
    /// Holds what a backup's name starts with.
    ///
    /// The options are `-B`, `--prefix`, `-Y` and `--basename-prefix`.
    prefixes: Vec<Arg>,
    /// Holds the folder it works in: `-d DIR` or `--directory=DIR`.
    directory: Option<Arg>,
    /// Holds the one file it writes: `-o FILE` or `--output=FILE`.
    output: Option<Arg>,
    /// The first operand, the file it patches; a second is the patch.
    original: Option<Arg>,
}

/// Short options that take a value, joined (`-p1`, `-dsrc`) or as the next
/// argument.
const SHORT_VALUED: &str = "BDFVYdgioprxz";

/// The long options, each with whether it takes a value.
///
/// GNU patch takes any prefix that names one alone.
const LONG: [(&str, OptionArity); 42] = [
    ("backup", OptionArity::Flag),
    ("backup-if-mismatch", OptionArity::Flag),
    ("basename-prefix", OptionArity::Valued),
    ("batch", OptionArity::Flag),
    ("binary", OptionArity::Flag),
    ("check", OptionArity::Flag),
    ("context", OptionArity::Flag),
    ("debug", OptionArity::Valued),
    ("directory", OptionArity::Valued),
    ("dry-run", OptionArity::Flag),
    ("ed", OptionArity::Flag),
    ("follow-symlinks", OptionArity::Flag),
    ("force", OptionArity::Flag),
    ("forward", OptionArity::Flag),
    ("fuzz", OptionArity::Valued),
    ("get", OptionArity::Valued),
    ("help", OptionArity::Flag),
    ("ifdef", OptionArity::Valued),
    ("ignore-whitespace", OptionArity::Flag),
    ("input", OptionArity::Valued),
    ("merge", OptionArity::Flag),
    ("no-backup-if-mismatch", OptionArity::Flag),
    ("normal", OptionArity::Flag),
    ("output", OptionArity::Valued),
    ("posix", OptionArity::Flag),
    ("prefix", OptionArity::Valued),
    ("quiet", OptionArity::Flag),
    ("quoting-style", OptionArity::Valued),
    ("read-only", OptionArity::Valued),
    ("reject-file", OptionArity::Valued),
    ("reject-format", OptionArity::Valued),
    ("remove-empty-files", OptionArity::Flag),
    ("reverse", OptionArity::Flag),
    ("set-time", OptionArity::Flag),
    ("set-utc", OptionArity::Flag),
    ("silent", OptionArity::Flag),
    ("strip", OptionArity::Valued),
    ("suffix", OptionArity::Valued),
    ("unified", OptionArity::Flag),
    ("verbose", OptionArity::Flag),
    ("version", OptionArity::Flag),
    ("version-control", OptionArity::Valued),
];

impl Patch {
    fn read(args: &[Arg]) -> Self {
        let mut patch = Self::default();
        let mut operands = Vec::new();
        let mut iter = args.iter();
        while let Some(arg) = iter.next() {
            let Some(text) = arg.known() else {
                operands.push(arg.clone());
                continue;
            };
            if text == "--" {
                operands.extend(iter.by_ref().cloned());
                break;
            }
            if let Some(long) = text.strip_prefix("--") {
                let (name, joined) = match long.split_once('=') {
                    Some((name, value)) => (name, Some(Arg::Known(value.to_string()))),
                    None => (long, None),
                };
                let Some((name, kind)) = long_option(name) else {
                    continue;
                };
                let value = if kind == OptionArity::Valued {
                    joined.or_else(|| iter.next().cloned())
                } else {
                    None
                };
                patch.set(name, value);
            } else if let Some(bundle) = text.strip_prefix('-').filter(|bundle| !bundle.is_empty())
            {
                for (at, short) in bundle.char_indices() {
                    if matches!(short, 'C' | 'v') {
                        patch.set_short(short, None);
                    }
                    if SHORT_VALUED.contains(short) {
                        let rest = &bundle[at + short.len_utf8()..];
                        let value = if rest.is_empty() {
                            iter.next().cloned()
                        } else {
                            Some(Arg::Known(rest.to_string()))
                        };
                        patch.set_short(short, value);
                        break;
                    }
                }
            } else {
                operands.push(arg.clone());
            }
        }
        patch.original = operands.into_iter().next();
        patch
    }

    fn set(&mut self, name: &str, value: Option<Arg>) {
        match name {
            "dry-run" | "check" => self.dry = true,
            "help" | "version" => self.info = true,
            "reject-file" => self.reject = value,
            "prefix" | "basename-prefix" => self.prefixes.extend(value),
            "directory" => self.directory = value,
            "output" => self.output = value,
            _ => {}
        }
    }

    fn set_short(&mut self, short: char, value: Option<Arg>) {
        match short {
            // BSD's `--check`; GNU patch refuses it, and runs nothing.
            'C' => self.dry = true,
            'v' => self.info = true,
            'r' => self.reject = value,
            'B' | 'Y' => self.prefixes.extend(value),
            'd' => self.directory = value,
            'o' => self.output = value,
            _ => {}
        }
    }
}

/// Returns the long option `name` names, with whether it takes a value.
///
/// `name` may be written out, or be a prefix of one option alone.
fn long_option(name: &str) -> Option<(&'static str, OptionArity)> {
    if let Some(&(full, kind)) = LONG.iter().find(|(full, _)| *full == name) {
        return Some((full, kind));
    }
    let mut prefixed = LONG.iter().filter(|(full, _)| full.starts_with(name));
    match (prefixed.next(), prefixed.next()) {
        (Some(&(full, kind)), None) if !name.is_empty() => Some((full, kind)),
        _ => None,
    }
}
