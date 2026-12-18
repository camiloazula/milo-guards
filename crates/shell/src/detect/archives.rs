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
//! `tar` and `zip` run through a shell
//! ([`commands`](crate::programs::archives::commands)) are read as lines of
//! their own when the line is split. How `tar` and `zip` read their
//! arguments is in `programs/archives/`.

mod packers;
mod unpackers;

use super::removes::DotNames;
use super::Checker;
use crate::programs::archives::tar::tar;
use crate::programs::archives::zip::{unzip, zip};
use crate::unit::{Arg, Unit};
use crate::{Rule, Shell};
use std::collections::HashSet;

use packers::{
    compress_archive, expand_archive, rar_removes, seven_zip, seven_zip_removes, seven_zip_written,
    PackedAndRemoved,
};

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
    pub(super) fn judge_archiver(&mut self, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        let archiving = archiving_of(key, args, shell);
        if archiving.unread {
            self.add_finding(
                Rule::Unknown,
                "takes arguments from a file the guard does not read",
                None,
            );
        }
        if let Some(unpack) = archiving.unpack {
            let before = self.found.len();
            if let Some(reason) = unpack.anywhere {
                self.add_finding(Rule::Overwrite, reason, None);
            }
            // A folder named again is judged once.
            let mut judged = HashSet::new();
            for folder in &unpack.folders {
                if judged.insert(folder) {
                    self.judge_folder_write(shell, unit.scope(), folder, unpack.verb);
                }
            }
            if archiving.may_unpack {
                self.hedge_as_unseen_option_since(before);
            }
        }
        // `-` is the program's output, which a redirect sends on.
        let before = self.found.len();
        let mut judged = HashSet::new();
        for archive in &archiving.written {
            if archive.known() != Some("-") && judged.insert(archive) {
                self.judge_content_write(shell, unit.scope(), archive, "writes to");
            }
        }
        if archiving.may_write {
            self.hedge_as_unseen_option_since(before);
        }
    }

    /// Notes the files a packer deletes once it has packed each one.
    ///
    /// The packers are `tar -c --remove-files`, `zip -m`, `7z a -sdel` and
    /// `rar m`.
    pub(super) fn judge_pack_and_remove(&mut self, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        let (removed, dot_names) = match key {
            "tar" | "gtar" | "bsdtar" => (
                PackedAndRemoved::from_pair(tar(args, unit.shell, key).removed()),
                DotNames::Skipped,
            ),
            "zip" => (
                PackedAndRemoved::from_pair(zip(args, unit.shell).removed(unit.shell)),
                DotNames::Matched,
            ),
            "7z" | "7za" | "7zr" | "7zz" => {
                (seven_zip_removes(args, unit.shell), DotNames::Matched)
            }
            "rar" => (
                PackedAndRemoved {
                    members: rar_removes(args),
                    by_unseen_option: false,
                },
                DotNames::Matched,
            ),
            _ => return,
        };
        let before = self.found.len();
        // `7z` and `rar` match a wildcard themselves, quoted or not, and so
        // does `zip` on Windows. On Unix, `zip` does so only for `-x`, `-i`,
        // `-R` and names inside the archive. So there `zip -m x.zip 'a*'`
        // deletes nothing. A line cannot show which shell's expansion a name
        // went through. So every member is judged with names that start with a
        // dot among the matches. That is a cautious choice, not how `zip`
        // behaves on Unix.
        self.judge_delete_matching(
            unit,
            &removed.members.iter().collect::<Vec<_>>(),
            "deletes",
            dot_names,
        );
        // Only an argument that may be the option removes them.
        if removed.by_unseen_option {
            self.hedge_as_unseen_option_since(before);
        }
    }
}

/// Returns what the archiver `key` given `args` unpacks and writes.
fn archiving_of(key: &str, args: &[Arg], shell: Shell) -> Archiving {
    match key {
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
            let written = seven_zip_written(args);
            Archiving {
                unpack: seven_zip(args).map(Unpack::filling),
                written: written.archives,
                may_write: written.by_dynamic_command,
                ..Archiving::default()
            }
        }
        "expand-archive" => Archiving::unpacking(Some(Unpack::filling(expand_archive(args)))),
        "compress-archive" => Archiving::writing(compress_archive(args)),
        _ => unpackers::archiving(key, args, shell),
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
    /// Whether it writes the archives only with a dynamic mode or command.
    ///
    /// An example is `7z "$c" x.7z`. Each write is then said as what it may do.
    may_write: bool,
    /// The same for the unpack (`atool "$m" a.zip`).
    may_unpack: bool,
}

impl Archiving {
    /// Returns an archiver that only unpacks, as `unpack` says.
    fn unpacking(unpack: Option<Unpack>) -> Self {
        Self {
            unpack,
            ..Self::default()
        }
    }

    /// Returns an archiver that only writes the archives `written`.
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
    /// The words of the reason for a write of each.
    ///
    /// They are `unpacks into`, or `copies into` for a copy of files into a
    /// folder (`cpio -p`, `pax -rw`).
    verb: &'static str,
    /// The reason when the archive's stored paths are kept or renamed.
    ///
    /// The paths may be kept as they are, absolute and with their `..`. They may
    /// also be renamed by a rule the line gives (`pax -s`). They land wherever
    /// those say.
    anywhere: Option<&'static str>,
}

/// The reason for an unpack that keeps the stored paths absolute.
const ABSOLUTE: &str = "unpacks to absolute paths only known when it runs";

impl Unpack {
    /// Returns an unpack into `folders`.
    fn filling(folders: Vec<Arg>) -> Self {
        Self {
            folders,
            verb: "unpacks into",
            anywhere: None,
        }
    }

    /// Returns the same, keeping the stored paths absolute when `absolute`.
    fn absolute(mut self, absolute: bool) -> Self {
        if absolute {
            self.anywhere = Some(ABSOLUTE);
        }
        self
    }
}
