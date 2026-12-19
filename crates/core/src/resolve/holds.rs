//! Whether a folder holds a protected path, and the workspace a path is in.

use std::borrow::Cow;

use super::device::device;
use super::matching::{climbing, picks, Reach};
use super::windows::known_when_run;
use super::{above, below, respell, Flavour, Loc, NamedPlace, Resolver, Spelling};
use crate::spelling::glob::Dotglob;
use crate::spelling::glob::{self};
use std::path::PathBuf;

impl Resolver {
    /// Returns the workspace folder `path` is in, or is, as an absolute path.
    ///
    /// When folders nest it is the deepest. It is the top of the work tree a
    /// program such as `git am` changes when it runs anywhere below it. It is
    /// `None` when `path` is in no workspace folder. It is `None` too when it
    /// is not one definite place on a disk: a device, a wildcard, a path on
    /// another drive's own working folder.
    #[must_use]
    pub fn workspace_of(&self, path: Spelling<'_>, flavour: Flavour) -> Option<PathBuf> {
        let device = matches!(path, Spelling::Plain(text) if device(text, flavour).is_some());
        let long = self.plain(path, flavour);
        let path = long.as_deref().map_or(path, Spelling::Plain);
        if device || glob::has_wildcard(path.text()) || self.elsewhere(path, flavour) {
            return None;
        }
        let loc = self.locate(path, flavour)?;
        self.workspaces
            .iter()
            .filter(|workspace| below(&loc, &workspace.loc))
            .max_by_key(|workspace| workspace.loc.parts.len())
            .map(|workspace| PathBuf::from(workspace.spelled.render()))
    }

    /// Returns the caller's words for a protected path a program can reach
    /// below `path`.
    ///
    /// The program changes files below `path` that the line does not name.
    ///
    /// Those files are the ones a search finds there, the ones a patch or an
    /// archive names, and what a recursive copy brings. The protected path is
    /// one `path` is, is under, or holds, whatever else `path` is. That
    /// includes the workspace itself, a temporary folder and the home
    /// directory, where [`place`](Self::place) says only that. A verdict that
    /// is already risky keeps its own words there, and what to say is the
    /// guard's.
    ///
    /// A pattern is read as for `place`. It holds one when it can pick the path
    /// or a folder that holds it, or go below a protected folder. It is `None`
    /// when no protected path is there. It is also `None` for a dynamic path,
    /// which `place` says.
    ///
    /// `hidden` is the dotglob setting, as for [`place_hidden`](Self::place_hidden).
    #[must_use]
    pub fn holds_protected(
        &self,
        path: Spelling<'_>,
        flavour: Flavour,
        hidden: bool,
    ) -> Option<Cow<'static, str>> {
        let dotglob = Dotglob::from(hidden);
        self.holds_where(path, flavour, dotglob, None)
    }

    /// Answers [`holds_protected`](Self::holds_protected) for the files a search picks below `path`.
    ///
    /// The search picks them by name.
    ///
    /// Some protected files below `path` (not `path` itself) are not counted.
    /// Those are files whose name `acts_on` says the search never acts on. A
    /// protected folder is counted, whatever its name, since what it holds may
    /// have any name. So is a file on Windows, which a pattern may also pick by
    /// its short name.
    ///
    /// `hidden` is the dotglob setting, as for [`place_hidden`](Self::place_hidden).
    #[must_use]
    pub fn holds_protected_picked(
        &self,
        path: Spelling<'_>,
        flavour: Flavour,
        hidden: bool,
        acts_on: &dyn Fn(&str) -> bool,
    ) -> Option<Cow<'static, str>> {
        let dotglob = Dotglob::from(hidden);
        self.holds_where(path, flavour, dotglob, Some(acts_on))
    }

    pub(super) fn holds_where(
        &self,
        path: Spelling<'_>,
        flavour: Flavour,
        dotglob: Dotglob,
        acts_on: Option<&dyn Fn(&str) -> bool>,
    ) -> Option<Cow<'static, str>> {
        // A part that can match `..` is read as `.` and `..` too (see
        // `place_hidden`).
        self.holds_one(path, flavour, dotglob, acts_on).or_else(|| {
            climbing(path.text(), flavour).iter().find_map(|variant| {
                self.holds_one(respell(path, variant), flavour, dotglob, acts_on)
            })
        })
    }

    pub(super) fn holds_one(
        &self,
        path: Spelling<'_>,
        flavour: Flavour,
        dotglob: Dotglob,
        acts_on: Option<&dyn Fn(&str) -> bool>,
    ) -> Option<Cow<'static, str>> {
        if self.protected.is_empty()
            || matches!(path, Spelling::Plain(text) if device(text, flavour).is_some())
        {
            return None;
        }
        let long = self.plain(path, flavour);
        let path = long.as_deref().map_or(path, Spelling::Plain);
        let text = path.text();
        if self.elsewhere(path, flavour) || known_when_run(path, flavour) {
            return None;
        }
        let dotglob = dotglob.on(flavour);
        // Each place the path lands, and for a pattern each drive in a mount
        // it can pick.
        self.cuts(path, text, flavour)
            .into_iter()
            .flatten()
            .find_map(|cut| {
                self.holds_at(&cut.loc, cut.tail.as_deref(), flavour, dotglob, acts_on)
                    .or_else(|| {
                        self.picked(path, &cut, flavour, dotglob)
                            .into_iter()
                            .flatten()
                            .find_map(|(loc, tail)| {
                                self.holds_at(&loc, tail.as_deref(), flavour, dotglob, acts_on)
                            })
                    })
            })
    }

    /// Runs [`holds_protected`](Self::holds_protected) for one place a path lands.
    ///
    /// The path is cut at its first wildcard part.
    pub(super) fn holds_at(
        &self,
        loc: &Loc,
        tail: Option<&[String]>,
        flavour: Flavour,
        dotglob: Dotglob,
        acts_on: Option<&dyn Fn(&str) -> bool>,
    ) -> Option<Cow<'static, str>> {
        let stripped = loc.stripped();
        let folder = stripped.as_ref().unwrap_or(loc);
        let tail: Option<Vec<&str>> = tail.map(|tail| tail.iter().map(String::as_str).collect());
        self.protected.iter().find_map(|named| {
            let NamedPlace {
                loc: protected,
                words,
                is_folder,
            } = named;
            if below(folder, protected) {
                return Some(words.clone());
            }
            if !above(folder, protected) {
                return None;
            }
            // A search that never acts on the file's name does not
            // reach it.
            let unpicked = acts_on.is_some_and(|acts_on| {
                !*is_folder
                    && !protected.windows()
                    && protected.parts.len() > folder.parts.len()
                    && protected.parts.last().is_some_and(|name| !acts_on(name))
            });
            if unpicked {
                return None;
            }
            let Some(tail) = tail.as_deref() else {
                return Some(words.clone());
            };
            let names = &protected.parts[folder.parts.len()..];
            let windows = protected.windows();
            let matches = self.matcher();
            picks(
                tail,
                names,
                Reach::OrAFolderAbove,
                *is_folder,
                &|part, name| matches(part, name, flavour, dotglob, windows),
            )
            .then_some(words.clone())
        })
    }
}
