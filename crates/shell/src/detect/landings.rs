//! Where a path lands, as the rules ask it.
//!
//! A path is read from the folder a `cd` moved to. It may be a place written
//! into, or a folder that may hold a protected path.

use std::borrow::Cow;

use super::Checker;
use crate::path::{Access, Place, Replaces};
use crate::unit::{Arg, Importing, Scope};
use crate::{Rule, Shell};

/// Returns whether `place` is beyond the workspace.
///
/// A place beyond it is the home folder, a top-level or system folder, a folder holding
/// the workspace, or anywhere else outside it. It is not the workspace
/// itself. It is not a sensitive or protected path, which may sit inside it.
/// It is not a place that is dynamic either.
pub(super) fn beyond_workspace(place: Place) -> bool {
    matches!(
        place,
        Place::Outside | Place::Home { .. } | Place::Top(_) | Place::Workspace { exact: false }
    )
}

impl Checker<'_> {
    /// Returns whether inline Python that imports runs in a workspace folder.
    ///
    /// The folder is the one the line had moved to, or the working folder when
    /// it had not. Code in a function body or a loop runs again after any `cd` of
    /// the line. So the folder is not known when the line has one.
    pub(super) fn imports_in_workspace(&self, code: &Importing) -> bool {
        // A project a variable names in another case than a POSIX machine
        // reads is none there.
        if code.windows_only && code.shell == Shell::Posix && !self.resolver.windows_machine() {
            return true;
        }
        // Code in a body that runs later is given the environment the whole
        // line sets, not the one before it.
        if code.runs.late && self.split.environment_set_later() {
            return false;
        }
        if !code.folder {
            return true;
        }
        let moved = Arg::Unknown("where the line moves to".to_string());
        let dir = if code.runs.repeated && self.split.ever_moves() {
            Some(&moved)
        } else {
            code.dir.as_deref()
        };
        // `.` holds no wildcard, so no dotglob reading applies to it.
        let hidden = false;
        matches!(
            self.resolver.place(
                Scope {
                    dir,
                    dotglob: hidden
                },
                &Arg::Known(".".to_string()),
                code.shell,
                Access::Item
            ),
            Place::Inside | Place::Workspace { exact: true }
        )
    }

    /// Returns where `arg` lands, run from `dir` where a `cd` moved.
    pub(super) fn landing_of(
        &self,
        shell: Shell,
        scope: Scope<'_>,
        arg: &Arg,
        access: Access,
    ) -> Place {
        self.resolver.place(scope, arg, shell, access)
    }

    /// Returns the caller's words for a protected path reachable from `folder`.
    ///
    /// The program picks the files it changes in `folder` itself: the files a
    /// patch names, an archive holds, a recursive copy brings. The path is one
    /// the folder is, is under or holds. This applies only where the folder's
    /// own place is the agent's, the workspace or a temporary folder itself
    /// included. A place that is already risky keeps its own words.
    pub(super) fn protected_words_in(
        &self,
        shell: Shell,
        scope: Scope<'_>,
        folder: &Arg,
    ) -> Option<Cow<'static, str>> {
        match self.landing_of(shell, scope, folder, Access::Item) {
            Place::Protected(words) => Some(words),
            Place::Inside
            | Place::Temp { .. }
            | Place::Null
            | Place::Session(_)
            | Place::Workspace { exact: true } => {
                self.resolver
                    .holds_protected(scope.dir, folder, shell, scope.dotglob)
            }
            Place::Workspace { exact: false }
            | Place::Home { .. }
            | Place::Top(_)
            | Place::Sensitive(..)
            | Place::Registry
            | Place::Disk
            | Place::Outside
            | Place::Unknown => None,
        }
    }

    /// Judges a program that changes files in `folder` the line does not name.
    ///
    /// Examples are a patch and an archive. When the folder can hold a protected
    /// path, the program may change it. A dynamic folder can hold any.
    pub(super) fn judge_changes_in(&mut self, shell: Shell, scope: Scope<'_>, folder: &Arg) {
        let words = match self.landing_of(shell, scope, folder, Access::Item) {
            Place::Unknown => self.resolver.any_protected(),
            Place::Inside
            | Place::Temp { .. }
            | Place::Null
            | Place::Session(_)
            | Place::Workspace { .. }
            | Place::Home { .. }
            | Place::Top(_)
            | Place::Sensitive(..)
            | Place::Protected(_)
            | Place::Registry
            | Place::Disk
            | Place::Outside => self.protected_words_in(shell, scope, folder),
        };
        if let Some(words) = words {
            self.add_finding_once(Rule::Overwrite, format!("may change {words}"), folder);
        }
    }

    /// Returns where a path something is written into lands, as [`Self::landing_of`] does.
    pub(super) fn write_landing_of(
        &self,
        shell: Shell,
        scope: Scope<'_>,
        arg: &Arg,
        access: Access,
    ) -> Place {
        self.resolver.place_into(scope, arg, shell, access)
    }

    /// Returns the words of the startup file a write to `arg` lands on, if any.
    ///
    /// A tool runs that file on its own. The write runs from `dir`, where a
    /// `cd` moved. With `below`, it is also a file that a recursive copy to
    /// `arg` can replace.
    pub(super) fn startup_file_words(
        &self,
        shell: Shell,
        scope: Scope<'_>,
        arg: &Arg,
        replaces: Replaces,
    ) -> Option<Cow<'static, str>> {
        self.resolver.startup(
            &self.resolver.within(scope.dir, arg, shell),
            shell,
            scope.dotglob,
            replaces,
        )
    }

    /// Judges a folder made at `target` as a write.
    ///
    /// An empty folder is no code, though. So one on the list of what a tool
    /// runs on its own is not a finding (`mkdir -p .github/workflows`). What
    /// is written into it is.
    pub(super) fn judge_make_folder(
        &mut self,
        shell: Shell,
        scope: Scope<'_>,
        target: &Arg,
        access: Access,
    ) {
        if self
            .startup_file_words(shell, scope, target, Replaces::Itself)
            .is_none()
        {
            self.judge_write_as(shell, scope, target, "creates", access);
        }
    }
}
