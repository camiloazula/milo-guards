//! The files the line writes, kept by name or by pattern.
//!
//! A script the line runs is matched against them. [`LineWrites`] is one of
//! the two groups of [`Checker`]'s fields. The `note_` methods of `Checker`
//! below write it, and [`Checker::may_write_by_pattern`] and the rule that
//! judges a run of a written file read it.

use milo_guards_core::spelling::glob;
use milo_guards_core::Flavour;

use std::collections::HashSet;

use super::{separators, Checker};
use crate::path::WILDCARD_MATCHES_DOT;
use crate::unit::Arg;
use crate::Shell;

/// The most distinct patterns the line is read for.
///
/// Each script the line runs is matched against every one of them, and
/// PowerShell tries a name with each of the executable extensions. So the
/// work of a line grows with the patterns it writes by and the scripts it
/// runs. Past this many, the line is taken as writing any file.
pub(super) const MAX_PATTERNS: usize = 8;

/// The longest file name part of a pattern the line is read for.
///
/// Matching costs the length of the pattern times the length of the name. A
/// longer one is taken as writing any file.
const MAX_PATTERN_LEN: usize = 64;

/// The longest name of a script that is matched against the patterns.
///
/// The reason is the same. No file has a longer one, but the guard does not
/// rely on that. A run of a longer one is taken as of a file the pattern may
/// match.
const MAX_NAME_LEN: usize = 255;

/// A pattern the line writes by (`Set-Content *.ps1 x`): every file it
/// matches is written.
#[derive(Clone, PartialEq)]
pub(super) struct WrittenPattern {
    /// The key of the folder it is in; `None` when that cannot be placed.
    folder: Option<String>,
    /// The file name part, which holds the wildcard.
    name: String,
    /// The shell that wrote it, which decides how it is read.
    shell: Shell,
}

/// Every file the line writes, by key, by pattern or by name only.
///
/// A checker starts empty, or with what the line that runs it wrote (see
/// [`Checker::inherit_writes_from`]).
#[derive(Clone, Default)]
pub(super) struct LineWrites {
    /// Every file the line writes, by [`ShellResolver::file_key`].
    ///
    /// They are written by redirects, downloads, copies, `tee` and `dd`.
    ///
    /// [`ShellResolver::file_key`]: crate::path::ShellResolver::file_key
    keys: HashSet<String>,
    /// Whether the line writes a file it cannot place.
    ///
    /// Its target is dynamic, or comes after a `cd` to a dynamic place. Such a
    /// file has no key, but may be a script the line runs.
    unplaced: bool,
    /// The file name part of each pattern the line writes by (`*.ps1`).
    ///
    /// Each comes with the shell that wrote it. Every file it matches is written.
    patterns: Vec<WrittenPattern>,
    /// The lower-case names of files the line writes that may be in several folders.
    ///
    /// When a `cd` before the write did not run, the file is in a folder the
    /// walk may no longer have (see [`Split::unsure_writes`]). So a script of
    /// that name, in any folder, may be it.
    ///
    /// [`Split::unsure_writes`]: crate::unit::Split::unsure_writes
    unsure_names: HashSet<String>,
    /// Whether the line writes a file that may be any file.
    ///
    /// It does when a write cmdlet takes a dynamic name. It also does when there
    /// are more patterns, or longer ones, than are read ([`MAX_PATTERNS`]). Any
    /// script the line runs may be it.
    anywhere: bool,
}

impl LineWrites {
    /// Notes that the line writes a file it cannot name, so any file.
    pub(super) fn note_any_file(&mut self) {
        self.anywhere = true;
    }

    /// Notes a pattern the line writes by.
    ///
    /// The same pattern again adds nothing. Too many, or one too long to match
    /// cheaply, is any file.
    fn note_pattern(&mut self, pattern: WrittenPattern) {
        if pattern.name.len() > MAX_PATTERN_LEN {
            self.anywhere = true;
        } else if !self.patterns.contains(&pattern) {
            if self.patterns.len() < MAX_PATTERNS {
                self.patterns.push(pattern);
            } else {
                self.anywhere = true;
            }
        }
    }

    /// Returns whether the line writes the file of `key`.
    pub(super) fn writes_key(&self, key: &str) -> bool {
        self.keys.contains(key)
    }

    /// Returns whether a script the guard cannot place may be one the line writes.
    ///
    /// It may when the line writes any file by key, or one it cannot place.
    pub(super) fn may_hold_unplaced_script(&self) -> bool {
        !self.keys.is_empty() || self.unplaced
    }

    /// Returns whether the line may write a file called `name`, other than by its key.
    ///
    /// `folder_key` gives the key of the file's folder. It is asked only when a
    /// pattern must be matched.
    fn may_write_named(&self, name: &str, folder_key: impl FnOnce() -> Option<String>) -> bool {
        if self.anywhere || self.unsure_names.contains(&name.to_lowercase()) {
            return true;
        }
        if self.patterns.is_empty() {
            return false;
        }
        if name.len() > MAX_NAME_LEN {
            return true;
        }
        let folder = folder_key();
        self.patterns.iter().any(|pattern| {
            let flavour = if pattern.shell == Shell::Posix {
                Flavour::Posix
            } else {
                Flavour::Windows
            };
            (pattern.folder.is_none() || folder.is_none() || pattern.folder == folder)
                && glob::matches(&pattern.name, name, flavour, WILDCARD_MATCHES_DOT)
        })
    }

    /// Adds what `other`, the writes of another line this one runs, holds.
    pub(super) fn take(&mut self, other: LineWrites) {
        self.keys.extend(other.keys);
        self.unplaced |= other.unplaced;
        for pattern in other.patterns {
            self.note_pattern(pattern);
        }
        self.unsure_names.extend(other.unsure_names);
        self.anywhere |= other.anywhere;
    }
}

/// Returns `path` as the folder it is in and its file name.
///
/// The folder is the working folder, `.`, when it has no separator.
fn split_name(path: &str, shell: Shell) -> (String, &str) {
    match path.rsplit_once(separators(shell)) {
        Some(("", name)) => ("/".to_string(), name),
        Some((folder, name)) => (folder.to_string(), name),
        None => (".".to_string(), path),
    }
}

impl Checker<'_> {
    /// Notes a file the line writes, from `dir`.
    pub(super) fn note_written(&mut self, dir: Option<&Arg>, target: &Arg, shell: Shell) {
        if let Some(key) = self.resolver.file_key(dir, target, shell) {
            self.line_writes.keys.insert(key);
        } else if self.resolver.unplaced(dir, target, shell) {
            self.line_writes.unplaced = true;
        } else if let Arg::Known(text) = target {
            // A pattern writes every file it matches: a script of that
            // name is one the line may write.
            if glob::has_wildcard(text) {
                let (folder, name) = split_name(text, shell);
                // A folder that cannot be placed (a pattern in it too) is
                // any folder.
                let folder = self.resolver.file_key(dir, &Arg::Known(folder), shell);
                self.line_writes.note_pattern(WrittenPattern {
                    folder,
                    name: name.to_string(),
                    shell,
                });
            }
        }
    }

    /// Notes a file the line writes from a folder it may not have.
    ///
    /// The folder is the one the line is in when a later run is read (see
    /// [`Split::unsure_writes`]). A script of that name, in any folder, may be
    /// that file.
    pub(super) fn note_written_anywhere(&mut self, target: &Arg, shell: Shell) {
        let Arg::Known(text) = target else {
            return;
        };
        let (_, name) = split_name(text, shell);
        if name.is_empty() {
            return;
        }
        if glob::has_wildcard(name) {
            self.line_writes.note_pattern(WrittenPattern {
                folder: None,
                name: name.to_string(),
                shell,
            });
        } else {
            self.line_writes.unsure_names.insert(name.to_lowercase());
        }
    }

    /// Returns whether the line may write the script's file other than by a readable name.
    ///
    /// `script` is named from `dir`. The line may write it in one of three ways:
    /// - it writes any file;
    /// - it writes a file of its name from a folder it may not have;
    /// - it writes by a pattern whose folder is the script's and whose name
    ///   matches its name.
    ///
    /// Each call costs a bounded amount: at most [`MAX_PATTERNS`] matches of
    /// at most [`MAX_PATTERN_LEN`] bytes against a name of at most
    /// [`MAX_NAME_LEN`].
    pub(super) fn may_write_by_pattern(
        &self,
        dir: Option<&Arg>,
        script: &str,
        shell: Shell,
    ) -> bool {
        let (folder, name) = split_name(script, shell);
        self.line_writes.may_write_named(name, || {
            self.resolver.file_key(dir, &Arg::Known(folder), shell)
        })
    }
}
