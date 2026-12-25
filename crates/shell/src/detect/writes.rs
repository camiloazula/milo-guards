//! The rules about what a line writes.
//!
//! They cover a write, a copy, `dd`, `New-Item`, and where a copy's sources
//! land.
//!
//! The files each program names as the ones it writes are read in
//! `programs/written_files.rs`.

use std::borrow::Cow;
use std::collections::HashSet;

use super::settings::Landing;
use super::{files, Checker};
use crate::path::{Access, Place, Replaces};
use crate::programs::downloaders::separators;
use crate::programs::written_files::landings_in_bound;
use crate::unit::{Arg, Scope, Unit};
use crate::{Rule, Shell};
use milo_guards_core::reasons::WRITES_OVER_DISK;
use milo_guards_core::spelling::glob;

/// The name a copied source lands as when the line shows none of its own.
///
/// The line shows none for a folder's contents (`.`, `..`), the home folder and
/// the root. The source may land as any name.
pub(super) const CONTENTS: &str = ".";

/// Returns what `place` says, when it is a protected place.
fn protected(place: Place) -> Option<Cow<'static, str>> {
    match place {
        Place::Protected(words) => Some(words),
        Place::Inside
        | Place::Temp { .. }
        | Place::Null
        | Place::Session(_)
        | Place::Workspace { .. }
        | Place::Home { .. }
        | Place::Top(_)
        | Place::Sensitive(..)
        | Place::Registry
        | Place::Disk
        | Place::Outside
        | Place::Unknown => None,
    }
}

/// How deep a copy goes into the folders it is given.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CopyDepth {
    /// It copies what it is given, and no folder's contents (`mv`, `ln`, `cp`).
    Top,
    /// It copies each folder and everything below it (`cp -r`).
    Recursive,
}

impl CopyDepth {
    /// Gives [`CopyDepth::Recursive`] when `recursive`, else [`CopyDepth::Top`].
    pub(super) fn recursive_if(recursive: bool) -> Self {
        if recursive {
            Self::Recursive
        } else {
            Self::Top
        }
    }
}

/// The files a copy writes into one destination, for
/// [`judge_copy_into`](Checker::judge_copy_into).
#[derive(Clone, Copy)]
pub(super) struct CopiedFiles<'a> {
    /// The names of the files, each once.
    pub(super) leaves: &'a [&'a str],
    /// Whether there are several files: a name given twice is two.
    pub(super) several: bool,
}

/// Returns whether `unit` is a cmdlet whose written files are read from its operands.
///
/// For these cmdlets,
/// [`written_by`](crate::programs::written_files::written_by) reads the files
/// from their operands. There a word in a list of paths is not told from a
/// value. A dynamic file one of them names may be any file.
pub(super) fn writes_by_cmdlet(unit: &Unit) -> bool {
    matches!(
        unit.key().as_deref(),
        Some("set-content" | "add-content" | "out-file" | "tee-object" | "new-item")
    )
}

/// The words of a reason for a write.
///
/// They say what it does, and what it does it to.
#[derive(Clone, Copy)]
struct WriteWords<'a> {
    /// What the program does (`writes to`, `truncates`).
    verb: &'a str,
    /// What it does it to (`a file`, `a folder`).
    what: &'a str,
}

impl Checker<'_> {
    pub(super) fn judge_content_write(
        &mut self,
        shell: Shell,
        scope: Scope<'_>,
        target: &Arg,
        verb: &str,
    ) {
        self.judge_write_as(shell, scope, target, verb, Access::Content);
    }

    /// Judges a write into a folder, as an archive unpacked into it makes.
    ///
    /// What it writes there is what the archive holds. That may be a protected
    /// path the folder holds.
    pub(super) fn judge_folder_write(
        &mut self,
        shell: Shell,
        scope: Scope<'_>,
        target: &Arg,
        verb: &str,
    ) {
        let before = self.found.len();
        self.judge_write_to(
            shell,
            scope,
            target,
            WriteWords {
                verb,
                what: "a folder",
            },
            Access::Content,
        );
        if self.found.len() == before {
            self.judge_changes_in(shell, scope, target);
        }
    }

    /// Judges a write of `target`, by how it reaches it (see [`Access`]).
    pub(super) fn judge_write_as(
        &mut self,
        shell: Shell,
        scope: Scope<'_>,
        target: &Arg,
        verb: &str,
        access: Access,
    ) {
        self.judge_write_to(
            shell,
            scope,
            target,
            WriteWords {
                verb,
                what: "a file",
            },
            access,
        );
    }

    /// Judges a write to `target`, by how it reaches it (see [`Access`]).
    ///
    /// `target` is a `what` in the words of a reason.
    fn judge_write_to(
        &mut self,
        shell: Shell,
        scope: Scope<'_>,
        target: &Arg,
        words: WriteWords<'_>,
        access: Access,
    ) {
        let WriteWords { verb, what } = words;
        self.judge_settings_file(shell, scope.dir, target);
        match self.write_landing_of(shell, scope, target, access) {
            Place::Inside | Place::Temp { .. } | Place::Null | Place::Session(_) => {}
            Place::Workspace { exact: true } => {}
            Place::Disk => self.add_finding(Rule::WipeDisk, WRITES_OVER_DISK, Some(target)),
            Place::Registry => {
                self.add_finding(Rule::SystemSettings, "changes the registry", Some(target));
            }
            Place::Outside => self.add_finding(
                Rule::Overwrite,
                format!("{verb} {what} outside the workspace"),
                Some(target),
            ),
            // Below a dynamic folder, a key or a startup file of the home
            // directory, which that folder may be, is named.
            Place::Unknown if self.judge_if_write_in_home(shell, scope, target) => {}
            Place::Unknown => self.add_finding(
                Rule::Overwrite,
                format!("{verb} {what} only known when it runs"),
                Some(target),
            ),
            place @ (Place::Workspace { exact: false }
            | Place::Home { .. }
            | Place::Top(_)
            | Place::Sensitive(..)
            | Place::Protected(_)) => self.add_finding(
                Rule::Overwrite,
                format!("{verb} {}", place.words()),
                Some(target),
            ),
        }
    }

    /// Judges a copy, move or link of files named `leaves` to `destination`.
    ///
    /// The destination is a file or a folder the files go into, and a line
    /// cannot say which, so both are read. It is written as a file. Each file
    /// also lands at its own name in it, which is judged as the path it
    /// replaces (a wildcard name is a pattern). A recursive copy can replace
    /// anything below the folder it copies into. So there, a folder that
    /// holds a protected path is not safe to copy into.
    pub(super) fn judge_copy_to(
        &mut self,
        shell: Shell,
        scope: Scope<'_>,
        leaves: &[String],
        destination: &Arg,
        depth: CopyDepth,
    ) {
        self.judge_copy_to_each(
            shell,
            scope,
            leaves,
            std::slice::from_ref(destination),
            depth,
        );
    }

    /// Runs [`judge_copy_to`](Self::judge_copy_to) for each of `destinations`.
    ///
    /// A copy that does not know which operand is the destination has many.
    /// The names of the files are made distinct once, not once for each
    /// destination. So the work is the names plus the destinations, not their
    /// product. The pairs of a different destination and a name are bound
    /// ([`files::MAX_ITEM_PAIRS`]), as `Copy-Item`'s are.
    pub(super) fn judge_copy_to_each(
        &mut self,
        shell: Shell,
        scope: Scope<'_>,
        leaves: &[String],
        destinations: &[Arg],
        depth: CopyDepth,
    ) {
        let mut seen = HashSet::new();
        let distinct: Vec<&str> = leaves
            .iter()
            .map(String::as_str)
            .filter(|leaf| seen.insert(*leaf))
            .collect();
        // Each destination is read with each name, so the work is their
        // product: past a bound the line is not read pair by pair.
        if destinations.len() > 1 {
            let places: HashSet<&Arg> = destinations.iter().collect();
            if places.len().saturating_mul(distinct.len()) > files::MAX_ITEM_PAIRS {
                self.add_finding(Rule::Unreadable, "names too many paths to read", None);
                return;
            }
        }
        for destination in destinations {
            self.judge_copy_into(
                shell,
                scope,
                CopiedFiles {
                    leaves: &distinct,
                    several: leaves.len() > 1,
                },
                destination,
                depth,
            );
        }
    }

    /// Judges the write a copy makes to `destination` itself.
    ///
    /// It judges it before the files the copy puts in it.
    fn judge_copy_destination(
        &mut self,
        shell: Shell,
        scope: Scope<'_>,
        destination: &Arg,
        recursive: bool,
    ) {
        // The workspace or a temporary folder itself holds what is below it
        // too (`cp -r tmpl/. .`).
        let words = recursive
            .then(|| self.protected_words_in(shell, scope, destination))
            .flatten();
        match words {
            Some(words) => {
                self.add_finding_once(Rule::Overwrite, format!("writes to {words}"), destination);
            }
            None => self.judge_write_as(shell, scope, destination, "writes to", Access::Item),
        }
        // A recursive copy can replace anything below a folder that holds a
        // file a tool runs on its own (`cp -r x .github`).
        if recursive {
            if let Some(words) = self.startup_file_words(shell, scope, destination, Replaces::Below)
            {
                self.add_finding_once(Rule::Overwrite, format!("writes to {words}"), destination);
            }
        }
    }

    /// Runs [`judge_copy_to`](Self::judge_copy_to) with the names of the files, each once.
    pub(super) fn judge_copy_into(
        &mut self,
        shell: Shell,
        scope: Scope<'_>,
        files: CopiedFiles<'_>,
        destination: &Arg,
        depth: CopyDepth,
    ) {
        let CopiedFiles { leaves, several } = files;
        let recursive = depth == CopyDepth::Recursive;
        self.judge_copy_destination(shell, scope, destination, recursive);
        let Some(text) = destination.known() else {
            return;
        };
        let separators = separators(shell);
        let folder = text.trim_end_matches(separators);
        let folder_for_sure = several || surely_folder(text, separators);
        // A copy into the root (`/`) lands in it.
        let into = if folder.is_empty() {
            text.get(..1).unwrap_or_default()
        } else {
            folder
        };
        let landing = Landing {
            folder: into,
            leaves,
            recursive,
        };
        self.judge_settings_landing(shell, scope.dir, landing, destination);
        // Each name is placed with the whole folder in front of it, so the work
        // is the names times the folder. Past a bound the line is not read name
        // by name.
        if !landings_in_bound(folder, leaves) {
            self.add_finding(Rule::Unreadable, "names too many paths to read", None);
            return;
        }
        // What a folder's contents replace is read with the folder.
        for &leaf in leaves.iter().filter(|leaf| **leaf != CONTENTS) {
            let landing = Arg::Known(format!("{folder}/{leaf}"));
            let place = if recursive {
                self.landing_of(shell, scope, &landing, Access::Item)
            } else {
                self.write_landing_of(shell, scope, &landing, Access::Item)
            };
            if let Some(words) = protected(place) {
                self.add_finding_once(Rule::Overwrite, format!("writes to {words}"), destination);
            }
            // The file lands at its own name, which can be one a tool runs on
            // its own (`cp lefthook.yml sub/`). Only a destination that is a
            // folder for certain is read here. A destination that may be a file
            // as well as a folder (`cp .envrc .envrc.bak`) is not taken as a
            // folder. Nor is a source that is a pattern taken as a name.
            let started = self
                .startup_file_words(
                    shell,
                    scope,
                    &landing,
                    if recursive {
                        Replaces::Below
                    } else {
                        Replaces::Itself
                    },
                )
                .filter(|_| folder_for_sure && !glob::has_wildcard(leaf));
            if let Some(words) = started {
                self.add_finding_once(Rule::Overwrite, format!("writes to {words}"), destination);
            }
        }
    }

    /// Runs [`add_finding`](Self::add_finding), unless the same finding is already there.
    pub(super) fn add_finding_once(&mut self, rule: Rule, reason: String, target: &Arg) {
        let target_text = target.text().to_string();
        let seen = self.found.iter().any(|found| {
            found.rule == rule
                && found.reason == reason
                && found.target.as_deref() == Some(target_text.as_str())
        });
        if !seen {
            self.add_finding(rule, reason, Some(target));
        }
    }
}

/// Returns whether a copy's destination `text` can only be a folder.
///
/// It can when it has a trailing separator or is `.` or `..`. Several sources make
/// one a folder too, and `-t` is made one by `sources_and_destination`.
fn surely_folder(text: &str, separators: &[char]) -> bool {
    text.ends_with(separators) || matches!(text.rsplit(separators).next(), Some("." | ".."))
}
