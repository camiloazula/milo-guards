//! Judging one act of the code, as the shell guard judges the same act.
//!
//! An act is a delete, a write, a move, a link, a change of mode or a read.
//! Each is judged against the place it lands.

use super::directories::PathUse;
use super::{
    glob, Act, Arg, Cwd, Finding, Judge, Place, Rule, Syntax, CHANGES_OWNER, CHANGES_PERMISSIONS,
    CONTENTS, DELETE_INSIDE, DOWNLOAD_FIRST, ENVIRONED, EVERYONE_CHANGES, HANDED, LOADS_OUTSIDE,
    LOST, MOVED_OFF, PARTIAL, RUNS_DOWNLOADED, SHARE_READ, UNPLACED_READ, UNREAD,
    WILDCARD_MATCHES_DOT, WRITES_OVER_DISK,
};

impl Judge {
    /// Judges one act.
    ///
    /// The value `cwd` says whether the folder the code is in is known.
    pub(super) fn perform(&mut self, act: Act, depth: usize, cwd: Cwd) {
        self.judged += 1;
        match act {
            Act::Remove(_)
            | Act::Write(_)
            | Act::Read(_)
            | Act::ReadTree(_)
            | Act::Opaque(_)
            | Act::Move { .. }
            | Act::Link { .. }
            | Act::Chmod { .. }
            | Act::Chown(_) => self.file_act(&act, cwd),
            Act::Chdir(path) => self.cd(&path),
            Act::In(dir, acts) => {
                let outer = self.here.clone();
                let cwd = after(cwd, std::slice::from_ref(&dir));
                self.cd(&dir);
                for act in acts {
                    self.perform(act, depth, cwd);
                }
                self.here = outer;
            }
            Act::Script(script) => self.script(&script, cwd),
            Act::Program(words) => self.program(&words, cwd),
            Act::Code(language, text) => {
                self.apply(language, &text, depth + 1, cwd, Syntax::Parses);
            }
            Act::Unread(code) => self.add(Rule::Unknown, UNREAD, Some(code)),
            Act::Downloaded(code) => {
                self.findings.push(Finding {
                    rule: Rule::RunDownloaded,
                    reason: RUNS_DOWNLOADED.to_string(),
                    target: Some(code.clone()),
                    instead: Some(DOWNLOAD_FIRST.to_string()),
                });
                self.add(Rule::Unknown, UNREAD, Some(code));
            }
            Act::Loads(code) => self.add(Rule::Unknown, LOADS_OUTSIDE, Some(code)),
            Act::Environment => {}
            Act::Started(acts) => {
                self.add(Rule::Unknown, ENVIRONED, None);
                for act in acts {
                    self.perform(act, depth, cwd);
                }
            }
        }
    }

    /// Judges an act on files from each folder the code may be in.
    ///
    /// The folders are the one the code is in, and each one a move that may
    /// have failed left it in.
    ///
    /// What that finds beyond what is found where the code is says so (`… if
    /// a cd before it failed or did not run`). The shell guard says it so
    /// for a unit after a `cd`.
    pub(super) fn file_act(&mut self, act: &Act, cwd: Cwd) {
        let before = self.findings.len();
        self.on_files(act, cwd, Doubts::Report);
        let mut mine: Vec<Finding> = self.findings[before..].to_vec();
        if matches!(act, Act::Write(_)) {
            self.written.append(&mut mine);
            mine.clone_from(&self.written);
        }
        let others = self.moved_off();
        if others.is_empty() {
            return;
        }
        let own = self.findings.len();
        let saved = self.here.clone();
        for folder in others {
            self.judged += 1;
            self.here.dir = folder;
            let from = self.findings.len();
            self.on_files(act, cwd, Doubts::Skip);
            for mut found in self.findings.split_off(from) {
                if mine.contains(&found) {
                    continue;
                }
                found.reason.push_str(MOVED_OFF);
                if !self.findings[own..].contains(&found) {
                    self.findings.push(found);
                }
            }
        }
        self.here = saved;
    }

    /// Judges what an act on files finds where the code is.
    ///
    /// The value `doubts` says whether a read of a path the guard cannot name
    /// is reported as `unknown`. It is reported once, from where the code is.
    pub(super) fn on_files(&mut self, act: &Act, cwd: Cwd, doubts: Doubts) {
        let report = doubts == Doubts::Report;
        match act {
            Act::Remove(path) => self.delete(path),
            Act::Write(path) => self.write(path),
            Act::Read(path) => {
                let doubt = read_doubt(path, cwd).filter(|_| report);
                self.read(path, ReadDepth::Path, doubt, doubts);
            }
            Act::ReadTree(path) => {
                let doubt = read_doubt(path, cwd).filter(|_| report);
                self.read(path, ReadDepth::Tree, doubt, doubts);
            }
            Act::Opaque(path) => {
                self.read(path, ReadDepth::Path, report.then_some(HANDED), doubts);
            }
            Act::Move { from, to } => {
                self.move_away(from);
                self.lands(from, to);
            }
            Act::Link { target, link } => {
                self.links_to(target);
                self.lands(target, link);
            }
            Act::Chmod { path, mode } => self.chmod(path, mode),
            Act::Chown(path) => self.permissions(path, CHANGES_OWNER),
            _ => {}
        }
    }

    /// Judges a delete of `path`, as `rm -rf PATH` is judged.
    pub(super) fn delete(&mut self, path: &Arg) {
        match self.place_name(path) {
            place if place.harmless() => {}
            Place::Disk => self.add_about(Rule::WipeDisk, "deletes a disk", path),
            place => {
                let reason = format!("deletes {}", place.words());
                let instead = beyond_workspace(place).then(|| DELETE_INSIDE.to_string());
                self.findings.push(Finding {
                    rule: Rule::Delete,
                    reason,
                    target: Some(path.text().to_string()),
                    instead,
                });
            }
        }
    }

    /// Judges what a move takes away from where it was.
    ///
    /// Anything beyond the workspace and its temporary files is lost there.
    pub(super) fn move_away(&mut self, from: &Arg) {
        match self.place_name(from) {
            place if place.harmless() => {}
            place => self.add_about(Rule::Delete, format!("moves {}", place.words()), from),
        }
    }

    /// Judges a write into the file `path`, as a redirect's is judged.
    pub(super) fn write(&mut self, path: &Arg) {
        match self.place(path, PathUse::WriteInto) {
            place if place.harmless() => {}
            Place::Workspace { exact: true } | Place::Temp { exact: true } => {}
            Place::Disk => self.add_about(Rule::WipeDisk, WRITES_OVER_DISK, path),
            Place::Outside => {
                self.add_about(
                    Rule::Overwrite,
                    "writes to a file outside the workspace",
                    path,
                );
            }
            Place::Unknown => {
                self.add_about(
                    Rule::Overwrite,
                    "writes to a file only known when it runs",
                    path,
                );
            }
            place => self.add_about(
                Rule::Overwrite,
                format!("writes to {}", place.words()),
                path,
            ),
        }
    }

    /// Judges what a move or a link of `source` to `destination` writes.
    ///
    /// It writes the destination, as a file. When the destination is a
    /// folder, it also writes the name the source lands at in it. That name
    /// may be a protected path or a file a tool runs on its own.
    pub(super) fn lands(&mut self, source: &Arg, destination: &Arg) {
        self.write(destination);
        let Some(text) = destination.known() else {
            return;
        };
        let separators = self.flavour.separators();
        let leaf = match source.known() {
            Some(text) => match text.trim_end_matches(separators).rsplit(separators).next() {
                None | Some("" | "." | ".." | "~") => CONTENTS.to_string(),
                Some(name) => name.to_string(),
            },
            None => "*".to_string(),
        };
        if leaf == CONTENTS {
            return;
        }
        let folder = text.trim_end_matches(separators);
        // A trailing separator, `.` and `..` can only be a folder.
        let folder_for_sure = text.ends_with(separators)
            || matches!(text.rsplit(separators).next(), Some("." | ".."));
        let landing = Arg::Known(format!("{folder}/{leaf}"));
        let target = destination.text().to_string();
        if let Place::Protected(words) = self.place(&landing, PathUse::WriteInto) {
            self.add(
                Rule::Overwrite,
                format!("writes to {words}"),
                Some(target.clone()),
            );
        }
        if folder_for_sure && !glob::has_wildcard(&leaf) {
            let words = self.known(&landing).and_then(|text| {
                let text = self.normal(&text);
                let spelling = self.spelling(&text)?;
                self.resolver
                    .startup(spelling, self.flavour, WILDCARD_MATCHES_DOT)
            });
            if let Some(words) = words {
                self.add(Rule::Overwrite, format!("writes to {words}"), Some(target));
            }
        }
    }

    /// Judges a link to `target`, where a later write or delete of the link
    /// lands.
    pub(super) fn links_to(&mut self, target: &Arg) {
        let place = self.place(target, PathUse::Item);
        if !place.harmless() && !matches!(place, Place::Workspace { exact: true }) {
            self.add_about(
                Rule::Overwrite,
                format!("links to {}", place.words()),
                target,
            );
        }
    }

    pub(super) fn chmod(&mut self, path: &Arg, mode: &Arg) {
        let everyone = mode.known().is_some_and(|mode| {
            matches!(mode, "777" | "0777" | "666" | "0666" | "a=rwx" | "o=rwx")
                || mode.split(',').any(|clause| {
                    clause.contains('+')
                        && (clause.starts_with('a') || clause.starts_with('o'))
                        && clause.contains('w')
                })
        });
        if everyone {
            self.add_about(Rule::Permissions, EVERYONE_CHANGES, path);
        }
        self.permissions(path, CHANGES_PERMISSIONS);
    }

    pub(super) fn permissions(&mut self, path: &Arg, verb: &str) {
        match self.place(path, PathUse::Item) {
            place if place.harmless() => {}
            Place::Workspace { exact: true } => {}
            place => self.add_about(Rule::Permissions, format!("{verb} {}", place.words()), path),
        }
    }

    /// Judges a read of `path`, or of the folder `path` and everything below
    /// it.
    ///
    /// A key it names is `read_secret`. Otherwise, a path the guard cannot
    /// name or place is `unknown`. The reason is the `doubt` it carries, or
    /// [`PARTIAL`] when it cannot be placed. The value `doubts` says whether
    /// to report a path it cannot place.
    pub(super) fn read(
        &mut self,
        path: &Arg,
        depth: ReadDepth,
        doubt: Option<&str>,
        doubts: Doubts,
    ) {
        if let Some(words) = self.secret(path) {
            self.add_about(Rule::ReadSecret, format!("reads {words}"), path);
            return;
        }
        if depth == ReadDepth::Tree {
            if let Some(words) = self.holder(path) {
                self.add_about(
                    Rule::ReadSecret,
                    format!("reads {words}, and the keys in it"),
                    path,
                );
                return;
            }
        }
        // A share of another machine, which is offered the user's Windows
        // login, holds what the server gives: the guard cannot say.
        if self.windows()
            && path
                .known()
                .is_some_and(|text| milo_guards_core::spelling::network(text, self.flavour))
        {
            self.add_about(Rule::Unknown, SHARE_READ, path);
            return;
        }
        if let Some(doubt) = doubt {
            self.add_about(Rule::Unknown, doubt, path);
        } else if self.lost(path) {
            self.add_about(Rule::Unknown, LOST, path);
        } else if doubts == Doubts::Report
            && path.known().is_some()
            && self.place(path, PathUse::Item) == Place::Unknown
        {
            self.add_about(Rule::Unknown, PARTIAL, path);
        }
    }
}

/// Whether `place` is beyond the workspace.
///
/// Beyond it means the home directory, a top-level or system folder, a folder
/// holding the workspace, or anywhere else outside it.
pub(super) fn beyond_workspace(place: Place) -> bool {
    matches!(
        place,
        Place::Outside | Place::Home { .. } | Place::Top(_) | Place::Workspace { exact: false }
    )
}

/// Whether the folder the code is in is known after the moves `dirs`.
///
/// The value `cwd` says whether it was known before them. Each move then
/// counts so:
///
/// - an absolute folder makes it known;
/// - one below where it was, or above it (`..`), leaves it as it was;
/// - a dynamic one makes it dynamic.
pub(super) fn after(cwd: Cwd, dirs: &[Arg]) -> Cwd {
    dirs.iter().fold(cwd, |state, dir| match dir.known() {
        Some(text) if text.starts_with(['/', '~']) => Cwd::Known,
        Some(_) => state,
        None => Cwd::Dynamic,
    })
}

/// Returns why a read of `path` is `unknown`, if it is.
///
/// The path may be dynamic, or known in part. Or it counts from a dynamic
/// folder (`cwd`). A key it names is reported as `read_secret` instead.
pub(super) fn read_doubt(path: &Arg, cwd: Cwd) -> Option<&'static str> {
    match path.known() {
        None => Some(PARTIAL),
        Some(text) if cwd == Cwd::Dynamic && !text.starts_with(['/', '~']) => Some(UNPLACED_READ),
        Some(_) => None,
    }
}

/// How much of a path a read takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ReadDepth {
    /// The path itself.
    Path,
    /// The folder at the path and everything below it.
    Tree,
}

/// Whether a read of a path the guard cannot name or place is reported.
///
/// It is reported as `unknown` once, from the folder the code is in. A
/// judging from a folder a failed move may have left the code in skips it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Doubts {
    /// Report the read as `unknown`.
    Report,
    /// Leave the read unreported.
    Skip,
}
