//! How the archivers read their command line.
//!
//! This covers what `tar` and `zip` are asked to do, the commands they run
//! through a shell, and the `.git` folders a pattern of members reaches.
//!
//! What an archiver writes, unpacks or removes is judged in
//! `detect/archives.rs`, which reads the other archivers too.

pub(crate) mod tar;
pub(crate) mod zip;

use crate::arg::Arg;
use crate::Shell;
use milo_guards_core::spelling::glob;
use milo_guards_core::Flavour;
use tar::tar;
use zip::{readable, zip};

/// Returns the commands the archiver `key` runs through a shell, as its arguments give
/// them.
///
/// The options that give them are:
/// - `tar --to-command`, `-I` and `--use-compress-program`;
/// - `tar --checkpoint-action=exec=`, `-F`, `--info-script`,
///   `--new-volume-script` and `--rsh-command`;
/// - `zip -TT` (`--unzip-command`).
///
/// A dynamic one comes as it is.
pub(crate) fn commands(key: &str, args: &[Arg], shell: Shell) -> ArchiverCommands {
    match key {
        "tar" | "gtar" | "bsdtar" => {
            let tar = tar(args, shell, key);
            let moves = !tar.folders.is_empty();
            ArchiverCommands {
                commands: tar.commands,
                moves,
            }
        }
        "zip" => ArchiverCommands {
            commands: zip(args, shell).commands,
            moves: false,
        },
        _ => ArchiverCommands {
            commands: Vec::new(),
            moves: false,
        },
    }
}

/// The commands an archiver runs through a shell, and whether it moves first.
pub(crate) struct ArchiverCommands {
    /// The commands, each a line for the shell.
    pub(crate) commands: Vec<Arg>,
    /// Whether `tar` changes folder (`-C`) before it may run one.
    ///
    /// A filter or a checkpoint's command runs from where the `-C` before it
    /// left `tar`.
    pub(crate) moves: bool,
}

/// The members a packer deletes once it has packed them.
pub(crate) struct Removed {
    /// The members it deletes.
    pub(crate) members: Vec<Arg>,
    /// Whether only an argument that may be the deleting option deletes them.
    pub(crate) option_unsure: bool,
}

impl Removed {
    /// Returns no member removed.
    pub(crate) const NONE: Self = Self {
        members: Vec::new(),
        option_unsure: false,
    };
}

/// Whether `name`, a long option as written, is `full` or a long prefix of it.
///
/// The prefix has at least `least` letters. GNU tar and bsdtar take a unique
/// prefix.
pub(crate) fn long_option(name: &str, full: &str, least: usize) -> bool {
    name.len() >= least && full.starts_with(name)
}

/// Which names an archiver matches in every folder below the one it is given.
///
/// `.git` is among them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Recursion {
    /// None: a name is matched where it is.
    None,
    /// Those that hold a wildcard (`zip -r '*.pack'`, `7z a -r`).
    Patterns,
    /// Every name (`zip -R HEAD`).
    Every,
}

/// How an archiver compares a member's name with a name in the archive.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum NameCase {
    /// Case counts: `HEAD` is not `head`.
    Kept,
    /// Case is folded: `HEAD` is `head`, as 7-Zip compares.
    Folded,
}

/// Returns the `.git` folders whose entries the archiver may take by matching `members`.
///
/// This is when it matches the names of `members` in every folder below, as
/// `recursion` says. A name that can be one of the entries `.git` holds
/// (`HEAD`, `config`, `*.pack`, see [`glob::can_match_git_entry`]) finds
/// them. It finds them inside the `.git` of the folder the member names
/// (`src/*.pack` looks below `src`). `case` tells how names are compared:
/// 7-Zip folds case. On Windows a name always does.
pub(crate) fn git_reached(
    members: &[Arg],
    recursion: Recursion,
    shell: Shell,
    case: NameCase,
) -> Vec<Arg> {
    if recursion == Recursion::None {
        return Vec::new();
    }
    let separators: &[char] = if shell == Shell::Posix {
        &['/']
    } else {
        &['/', '\\']
    };
    let mut found = Vec::new();
    for member in members {
        let Some(text) = member.known() else {
            continue;
        };
        let at = text.rfind(separators).map_or(0, |at| at + 1);
        let name = &text[at..];
        if recursion == Recursion::Patterns && !glob::has_wildcard(name) {
            continue;
        }
        let reaches = match (shell, case) {
            (Shell::Posix, NameCase::Kept) => glob::can_match_git_entry(name, Flavour::Posix),
            (Shell::Posix, NameCase::Folded) => glob::can_match_git_entry_ignoring_case(name),
            _ => glob::can_match_git_entry(name, Flavour::Windows),
        };
        if reaches {
            let git = Arg::Known(format!("{}.git", &text[..at]));
            if !found.contains(&git) {
                found.push(git);
            }
        }
    }
    found
}

/// Whether an argument can be nothing but a switch, however it expands.
///
/// It is one when it is dynamic, and no letter of its start is plain text that
/// rules a switch out.
pub(crate) fn may_be_switch(arg: &Arg) -> bool {
    arg.known().is_none()
        && !readable(arg)
            .starts_with(|c: char| c.is_alphanumeric() || matches!(c, '.' | '/' | '~' | '\\' | '_'))
}
