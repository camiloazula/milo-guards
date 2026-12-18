//! Judging one location: which place it is.
//!
//! It is judged from the home, the protected paths and the system.

use std::borrow::Cow;

use super::matching::{named_matches, pattern_matches, same_fold};
use super::severity::Severity;
use super::windows::{drive, share_root, short_git, unc};
use super::{above, below, Dots, Flavour, Holding, Loc, Resolver, Root, Spelling};
use crate::spelling::glob::Dotglob;
use crate::{Place, Sensitivity, TopKind};

impl Resolver {
    /// Returns where the drive mounts are read for `path`.
    ///
    /// - On a POSIX machine every POSIX path is on its root, the working
    ///   directory's included.
    /// - On Windows only a POSIX path written from `/` (a Git Bash line's)
    ///   has one: the root a `/` is read on there.
    /// - A Windows spelling has none.
    pub(super) fn mapping(&self, path: Spelling<'_>, flavour: Flavour) -> Option<Root> {
        if !self.cwd.windows() {
            return Some(Root::Unix);
        }
        match path {
            Spelling::Plain(text) if flavour == Flavour::Posix && text.starts_with('/') => {
                Some(self.cwd.root.clone())
            }
            _ => None,
        }
    }

    /// Returns the location a path names, with its `..` applied or kept.
    ///
    /// A kept `..` stays where it was written (see [`Loc::walk_dots`]).
    pub(super) fn locate_dots(&self, path: Spelling<'_>, flavour: Flavour, dots: Dots) -> Loc {
        let separators = flavour.separators();
        let text = match path {
            Spelling::Home(rest) => {
                return self.spelled_home.clone().walk_dots(rest, flavour, dots)
            }
            Spelling::Plain(text) => text,
        };
        if flavour == Flavour::Windows {
            if let Some((letter, rest)) = drive(text) {
                // `C:x` is from the drive's own working directory, which is
                // the working directory when it is on that drive (`elsewhere`
                // says it is not).
                if !rest.starts_with(separators) {
                    return self.cwd.clone().walk_dots(rest, flavour, dots);
                }
                return Loc::of_root(Root::Drive(letter)).walk_dots(rest, flavour, dots);
            }
            if let Some((share, rest)) = unc(text) {
                // The caller's own share is the share it is spelled from; any
                // other administrative share may be this machine's disk.
                let root = if self.on_callers_share(&share) {
                    Root::Unc(share)
                } else {
                    share_root(share)
                };
                return Loc::of_root(root).walk_dots(rest, flavour, dots);
            }
        }
        if text.starts_with(separators) {
            let root = if self.cwd.windows() {
                self.cwd.root.clone()
            } else {
                Root::Unix
            };
            return Loc::of_root(root).walk_dots(text, flavour, dots);
        }
        self.cwd.clone().walk_dots(text, flavour, dots)
    }

    /// Returns how a pattern part is matched against a protected or a named
    /// path's name.
    ///
    /// It is [`named_matches`] where one may be a pattern spelled out. It is
    /// [`pattern_matches`] otherwise, which gives the same answer.
    pub(super) fn matcher(&self) -> fn(&str, &str, Flavour, Dotglob, bool) -> bool {
        if self.wild_names {
            named_matches
        } else {
            pattern_matches
        }
    }

    /// Returns the caller's words for the named secret that `loc` is, or is
    /// under.
    ///
    /// The location `loc` is also read as [`Loc::other_spelling`] spells it.
    pub(super) fn named_at(&self, loc: &Loc) -> Option<Cow<'static, str>> {
        self.secrets
            .iter()
            .find(|secret| below(loc, &secret.loc))
            .map(|secret| secret.words.clone())
    }

    /// Returns where a path lands.
    ///
    /// A protected path, or one under it, is `Protected` before anything
    /// else but the home directory itself. Right after it, a secret the
    /// caller named, or a path under it, is `Sensitive` as a key is. A
    /// verdict that would otherwise be harmless is `Protected` too when the
    /// path holds a protected one (`holding`). So a delete of the folder is a
    /// delete of it. A verdict that is already risky keeps its own place and
    /// words.
    pub(super) fn judge(&self, loc: &Loc, flavour: Flavour, holding: Holding) -> Place {
        if loc.parts.is_empty() {
            return Place::Top(TopKind::DiskRoot);
        }
        // The home directory, or a folder holding it. A name that is the
        // home directory's without case (a Mac's file system ignores it too)
        // or by its Windows short name is the same folder.
        let stripped = loc.stripped();
        let strip = stripped.as_ref().unwrap_or(loc);
        if strip.parts.is_empty() {
            return Place::Top(TopKind::DiskRoot);
        }
        if above(strip, &self.home) {
            return Place::Home {
                exact: strip.parts.len() == self.home.parts.len(),
            };
        }
        // The Windows home, on a machine whose own is not one (WSL).
        if let Some(home) = self.windows_home.as_ref().filter(|home| above(strip, home)) {
            return Place::Home {
                exact: strip.parts.len() == home.parts.len(),
            };
        }
        if let Some(protected) = self.protected.iter().find(|file| below(strip, &file.loc)) {
            return Place::Protected(protected.words.clone());
        }
        // A secret the caller named wins over the workspace, a temporary
        // folder and the places core knows, as a protected path does.
        if let Some(words) = self.named_at(strip) {
            return Place::Sensitive(words, Sensitivity::Secret);
        }
        let place = self.judge_plain(loc, strip, flavour);
        if holding.is_judged() && place.harmless() {
            if let Some(protected) = self.protected.iter().find(|file| above(strip, &file.loc)) {
                return Place::Protected(protected.words.clone());
            }
        }
        // A folder that is, or holds, a mount's folder holds each drive in
        // it: what is in it, read or sent whole, is what is on the drives.
        // The workspace too: a folder of it may be a drive.
        let drive = Place::Top(TopKind::DiskRoot);
        if holding.is_judged()
            && (Severity::of(&drive) >= Severity::of(&place)
                || matches!(place, Place::Workspace { .. }))
            && self.landing
            && (matches!(loc.root, Root::Unix) || loc.root.same(&self.cwd.root))
            && self.tree.holds_mount(loc, &self.budget)
        {
            return drive;
        }
        place
    }

    /// Judges a plain location, given as `spelled` and as `strip`.
    ///
    /// The location `spelled` is as spelled, and `strip` is the same with a
    /// Mac's links dropped.
    ///
    /// The workspace and the temporary folders are matched by the spelling on
    /// any system but a Mac, the secrets always by the stripped.
    pub(super) fn judge_plain(&self, spelled: &Loc, strip: &Loc, flavour: Flavour) -> Place {
        let loc = if self.mac { strip } else { spelled };
        for workspace in &self.workspaces {
            let folder = &workspace.loc;
            if loc.holds(folder) {
                return Place::Workspace {
                    exact: loc.is(folder),
                };
            }
            if folder.holds(loc) {
                let first = &loc.parts[folder.parts.len()];
                let history =
                    same_fold(first, ".git") || (flavour == Flavour::Windows && short_git(first));
                if history {
                    return Place::Sensitive(
                        "the repository's history".into(),
                        Sensitivity::History,
                    );
                }
                // A workspace that holds a key's folder (the home directory
                // is the workspace) does not make the key the agent's; one
                // inside such a folder keeps its own paths.
                if workspace.holds_sensitive && !workspace.in_sensitive {
                    if let Some((words, kind)) = self.sensitive_at(strip) {
                        return Place::Sensitive(words, kind);
                    }
                }
                return Place::Inside;
            }
        }
        if let Some((words, kind)) = self.sensitive_at(strip) {
            return Place::Sensitive(words, kind);
        }
        if let Some(temp) = self.temps.iter().find(|temp| temp.holds(loc)) {
            return Place::Temp {
                exact: temp.is(loc),
            };
        }
        if self.system.iter().any(|folder| folder.holds(loc)) {
            return Place::Top(TopKind::System);
        }
        if loc.parts.len() == 1 {
            return Place::Top(TopKind::TopLevel);
        }
        Place::Outside
    }
}
