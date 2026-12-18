//! The files the line writes, kept by name or by pattern.
//!
//! A script the line runs is matched against them.

use milo_guards_core::spelling::glob;
use milo_guards_core::Flavour;

use super::{separators, Checker};
use crate::unit::Arg;
use crate::Shell;

/// The most distinct patterns the line is read for.
///
/// Each script the line runs is matched against every one of them, and
/// PowerShell tries a name with each of the executable extensions. So the
/// work of a line grows with the patterns it writes by and the scripts it
/// runs. Past this many, the line is read as writing any file.
pub(super) const MAX_PATTERNS: usize = 8;

/// The longest file name part of a pattern the line is read for.
///
/// Matching costs the length of the pattern times the length of the name. A
/// longer one is read as writing any file.
const MAX_PATTERN_LEN: usize = 64;

/// The longest name of a script that is matched against the patterns.
///
/// The reason is the same. No file has a longer one, but the guard does not
/// rely on that. A run of a longer one is read as of a file the pattern may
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
    /// The shell that wrote it, which says how it is read.
    shell: Shell,
}

/// `path` as the folder it is in and its file name.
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
    /// Note a file the line writes, from `dir`.
    pub(super) fn note_written(&mut self, dir: Option<&Arg>, target: &Arg, shell: Shell) {
        if let Some(key) = self.resolver.file_key(dir, target, shell) {
            self.written.insert(key);
        } else if self.resolver.unplaced(dir, target, shell) {
            self.unplaced_write = true;
        } else if let Arg::Known(text) = target {
            // A pattern writes every file it matches: a script of that
            // name is one the line may write.
            if glob::has_wildcard(text) {
                let (folder, name) = split_name(text, shell);
                // A folder that cannot be placed (a pattern in it too) is
                // any folder.
                let folder = self.resolver.file_key(dir, &Arg::Known(folder), shell);
                self.note_written_pattern(WrittenPattern {
                    folder,
                    name: name.to_string(),
                    shell,
                });
            }
        }
    }

    /// Note a file the line writes from a folder it may not have.
    ///
    /// That is the folder when a later run is read (see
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
            self.note_written_pattern(WrittenPattern {
                folder: None,
                name: name.to_string(),
                shell,
            });
        } else {
            self.unsure_names.insert(name.to_lowercase());
        }
    }

    /// Note a pattern the line writes by.
    ///
    /// The same pattern again adds nothing. Too many, or one too long to match
    /// cheaply, is any file.
    pub(super) fn note_written_pattern(&mut self, pattern: WrittenPattern) {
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

    /// Whether the line may write the script's file other than by a readable name.
    ///
    /// `script` is named from `dir`. The line may write it in one of three ways:
    /// - it writes any file (see [`Self::anywhere`]);
    /// - it writes a file of its name from a folder it may not have (see
    ///   [`Self::unsure_names`]);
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
        if self.anywhere {
            return true;
        }
        let (folder, name) = split_name(script, shell);
        if self.unsure_names.contains(&name.to_lowercase()) {
            return true;
        }
        if self.patterns.is_empty() {
            return false;
        }
        if name.len() > MAX_NAME_LEN {
            return true;
        }
        let folder = self.resolver.file_key(dir, &Arg::Known(folder), shell);
        self.patterns.iter().any(|pattern| {
            let flavour = if pattern.shell == Shell::Posix {
                Flavour::Posix
            } else {
                Flavour::Windows
            };
            (pattern.folder.is_none() || folder.is_none() || pattern.folder == folder)
                && glob::matches(&pattern.name, name, flavour, true)
        })
    }
}
