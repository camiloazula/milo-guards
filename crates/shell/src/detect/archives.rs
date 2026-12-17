//! The rules about archives.
//!
//! One unpacked into a folder is a write into that folder, judged like the
//! destination of `cp`. With no folder given, it unpacks into the working
//! directory. The paths stored in the archive cannot be seen from the line
//! and are not read. The exception is when an option keeps them absolute
//! (`tar -P`), or the program does so by default (GNU `cpio -i`, `pax -r`).
//! Then they land anywhere.
//!
//! An archive written (`tar -cf x.tar`, `zip x.zip`, `cpio -o -F x`) is a
//! write of its file. The archivers other than `tar`, `zip`, `unzip`, `7z`,
//! `Expand-Archive` and `Compress-Archive` are read in [`unpackers`].
//!
//! One packed with an option that removes what it packs deletes the members
//! named on the line, judged like the operands of `rm`. Such options are
//! `tar --remove-files`, `zip -m`, `7z a -sdel` and `rar m`. The commands
//! `tar` and `zip` run through a shell ([`commands`]) are read as lines of
//! their own when the line is split.

mod unpackers;

use super::Checker;
use crate::unit::{Arg, Unit};
use crate::{Rule, Shell};
use milo_guards_core::spelling::glob;
use milo_guards_core::Flavour;
use std::collections::HashSet;

mod packers;
mod tar;
mod zip;

use packers::{
    compress_archive, expand_archive, rar_removes, seven_zip, seven_zip_removes, seven_zip_written,
};
use tar::tar;
use zip::{readable, unzip, zip};

impl Checker<'_> {
    /// What an archiver writes.
    ///
    /// - The folder that `tar -x`, `unzip`, `7z x`, `Expand-Archive` and the
    ///   unpackers of [`unpackers`] fill. Those are `cpio -i`, `ditto -x`,
    ///   `pax -r`, `unrar x`, `unar`, `jar x`, `aunpack` and
    ///   `python -m zipfile -e`.
    /// - The archive that `tar -c`, `zip`, `7z a`, `rar a`,
    ///   `Compress-Archive` and the archivers of [`unpackers`] write. Those
    ///   are `cpio -o`, `pax -w`, `jar c`, `ditto -c` and `apack`.
    pub(super) fn archive(&mut self, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        let archiving = match key {
            "tar" | "gtar" | "bsdtar" => {
                let tar = tar(args, shell, key);
                // `-P` keeps the leading `/` and the `..` of the paths
                // stored in the archive: they land wherever those say.
                let absolute = tar.unpacks && tar.absolute;
                let written = tar.written.clone();
                let may_write = tar.may_write;
                Archiving {
                    unpack: tar
                        .unpacks_into()
                        .map(|folders| Unpack::filling(folders).absolute(absolute)),
                    written,
                    may_write,
                    ..Archiving::default()
                }
            }
            "unzip" | "bsdunzip" => Archiving::unpacking(unzip(args).map(Unpack::filling)),
            "zip" => Archiving::writing(zip(args, shell).written),
            "7z" | "7za" | "7zr" | "7zz" => {
                let (written, may_write) = seven_zip_written(args);
                Archiving {
                    unpack: seven_zip(args).map(Unpack::filling),
                    written,
                    may_write,
                    ..Archiving::default()
                }
            }
            "expand-archive" => Archiving::unpacking(Some(Unpack::filling(expand_archive(args)))),
            "compress-archive" => Archiving::writing(compress_archive(args)),
            _ => unpackers::archiving(key, args, shell),
        };
        if archiving.unread {
            self.add(
                Rule::Unknown,
                "takes arguments from a file the guard does not read",
                None,
            );
        }
        if let Some(unpack) = archiving.unpack {
            let before = self.found.len();
            if let Some(reason) = unpack.anywhere {
                self.add(Rule::Overwrite, reason, None);
            }
            // A folder named again is judged once.
            let mut judged = HashSet::new();
            for folder in &unpack.folders {
                if judged.insert(folder) {
                    self.write_folder(shell, unit.scope(), folder, unpack.verb);
                }
            }
            if archiving.may_unpack {
                self.hedge(before);
            }
        }
        // `-` is the program's output, which a redirect sends on.
        let before = self.found.len();
        let mut judged = HashSet::new();
        for archive in &archiving.written {
            if archive.known() != Some("-") && judged.insert(archive) {
                self.write(shell, unit.scope(), archive, "writes to");
            }
        }
        if archiving.may_write {
            self.hedge(before);
        }
    }

    /// `tar -c --remove-files`, `zip -m`, `7z a -sdel`, `rar m`: the program
    /// deletes each file it packs once it has packed it.
    pub(super) fn pack_and_remove(&mut self, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        let ((members, unread), matched) = match key {
            "tar" | "gtar" | "bsdtar" => (tar(args, unit.shell, key).removed(), false),
            "zip" => (zip(args, unit.shell).removed(unit.shell), true),
            "7z" | "7za" | "7zr" | "7zz" => (seven_zip_removes(args, unit.shell), true),
            "rar" => ((rar_removes(args), false), true),
            _ => return,
        };
        let before = self.found.len();
        // `7z` and `rar` match a wildcard themselves, quoted or not, and so
        // does `zip` on Windows; `zip` on Unix does so only for `-x`, `-i`,
        // `-R` and names inside the archive, so `zip -m x.zip 'a*'` there
        // deletes nothing. A line cannot show which shell's expansion a name
        // went through, so every member is judged with names that start with
        // a dot among the matches: a cautious choice, not how `zip` behaves
        // on Unix.
        self.delete_matching(
            unit,
            &members.iter().collect::<Vec<_>>(),
            "deletes",
            matched,
        );
        // Only an argument that may be the option removes them.
        if unread {
            self.hedge(before);
        }
    }
}

/// What an archiver writes, as far as its arguments show.
#[derive(Default)]
struct Archiving {
    /// Where it unpacks, if it does.
    unpack: Option<Unpack>,
    /// The archives it writes, each as written.
    written: Vec<Arg>,
    /// Whether it takes arguments from a file the line does not show
    /// (`jar @opts`).
    unread: bool,
    /// Whether it writes the archives only with a mode or command only
    /// known when it runs (`7z "$c" x.7z`): each write is said as what it
    /// may do.
    may_write: bool,
    /// The same for the unpack (`atool "$m" a.zip`).
    may_unpack: bool,
}

impl Archiving {
    /// An archiver that only unpacks, as `unpack` says.
    fn unpacking(unpack: Option<Unpack>) -> Self {
        Self {
            unpack,
            ..Self::default()
        }
    }

    /// An archiver that only writes the archives `written`.
    fn writing(written: Vec<Arg>) -> Self {
        Self {
            written,
            ..Self::default()
        }
    }
}

/// Where an unpacker writes, as far as its arguments show.
struct Unpack {
    /// The folders it fills, each as written (`.` for the working
    /// directory).
    folders: Vec<Arg>,
    /// The words of the reason for a write of each: `unpacks into`, or
    /// `copies into` for a copy of files into a folder (`cpio -p`, `pax
    /// -rw`).
    verb: &'static str,
    /// The reason when the paths stored in the archive are kept as they are,
    /// absolute and with their `..`, or renamed by a rule the line gives
    /// (`pax -s`): they land wherever those say.
    anywhere: Option<&'static str>,
}

/// The reason for an unpack that keeps the stored paths absolute.
const ABSOLUTE: &str = "unpacks to absolute paths only known when it runs";

impl Unpack {
    /// An unpack into `folders`.
    fn filling(folders: Vec<Arg>) -> Self {
        Self {
            folders,
            verb: "unpacks into",
            anywhere: None,
        }
    }

    /// The same, keeping the stored paths absolute when `absolute`.
    fn absolute(mut self, absolute: bool) -> Self {
        if absolute {
            self.anywhere = Some(ABSOLUTE);
        }
        self
    }
}

/// The commands the archiver `key` runs through a shell, as its arguments
/// give them: `tar --to-command`, `-I` and `--use-compress-program`,
/// `--checkpoint-action=exec=`, `-F`, `--info-script`,
/// `--new-volume-script` and `--rsh-command`, and `zip -TT`
/// (`--unzip-command`). One only known when it runs comes as it is. With
/// them, whether `tar` changes folder (`-C`) before it may run one: a
/// filter or a checkpoint's command runs from where the `-C` before it left
/// `tar`.
pub(crate) fn commands(key: &str, args: &[Arg], shell: Shell) -> (Vec<Arg>, bool) {
    match key {
        "tar" | "gtar" | "bsdtar" => {
            let tar = tar(args, shell, key);
            let moves = !tar.folders.is_empty();
            (tar.commands, moves)
        }
        "zip" => (zip(args, shell).commands, false),
        _ => (Vec::new(), false),
    }
}

/// Whether `name`, a long option as written, is `full` or a prefix of it of
/// at least `least` letters: GNU tar and bsdtar take a unique prefix.
fn long_option(name: &str, full: &str, least: usize) -> bool {
    name.len() >= least && full.starts_with(name)
}

/// Which names an archiver matches in every folder below the one it is given,
/// `.git` among them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Recursion {
    /// None: a name is matched where it is.
    None,
    /// Those that hold a wildcard (`zip -r '*.pack'`, `7z a -r`).
    Patterns,
    /// Every name (`zip -R HEAD`).
    Every,
}

/// The `.git` folders whose entries the archiver may take by matching `members`.
///
/// This is when it matches the names of `members` in every folder below, as
/// `recursion` says. A name that can be one of the entries `.git` holds
/// (`HEAD`, `config`, `*.pack`, see [`glob::can_match_git_entry`]) finds
/// them. It finds them inside the `.git` of the folder the member names
/// (`src/*.pack` looks below `src`). `fold` compares without case, as 7-Zip
/// does. On Windows a name always does.
fn git_reached(members: &[Arg], recursion: Recursion, shell: Shell, fold: bool) -> Vec<Arg> {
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
        let reaches = match (shell, fold) {
            (Shell::Posix, false) => glob::can_match_git_entry(name, Flavour::Posix),
            (Shell::Posix, true) => glob::can_match_git_entry_ignoring_case(name),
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

/// Whether an argument can be nothing but a switch, however it expands: it
/// is only known when it runs and no letter of its start is plain text that
/// rules a switch out.
fn may_be_switch(arg: &Arg) -> bool {
    arg.known().is_none()
        && !readable(arg)
            .starts_with(|c: char| c.is_alphanumeric() || matches!(c, '.' | '/' | '~' | '\\' | '_'))
}
