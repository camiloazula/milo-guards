//! Whether reading a path can reach a secret below it.

use std::borrow::Cow;

use super::matching::{picks, same_name, Reach};
use super::places::NameRules;
use super::windows::known_when_run;
use super::{
    above, below, Cut, Depth, Flavour, Holding, Loc, NamedPlace, Resolver, Root, Spelling,
};
use crate::spelling::glob::Dotglob;
use crate::{Place, Sensitivity};

/// A secret place, as [`Resolver::reaches_at`] looks for it.
struct SecretAt<'a> {
    /// Where it is.
    loc: &'a Loc,
    /// Whether it is a folder, which a pattern may go below.
    is_folder: bool,
}

impl Resolver {
    /// Whether reading what `path` names can reach a secret below it.
    ///
    /// The secret is a [`Sensitivity::Secret`] place, core's own or one the
    /// caller named in `Paths::secrets`, that [`place`](Self::place) does not
    /// say. A path that is itself a secret, or inside one, is `place`'s to say.
    /// This is for a folder read with everything below it, and for a pattern. Only a folder the
    /// caller named has something below its name for a pattern to go into.
    ///
    /// With `deep`, what the path names is read with everything below it, as a
    /// recursive search or a listing of every name does. So a folder holding a
    /// secret reaches it, and so does a pattern that picks a folder holding
    /// one. Without `deep` only what the path names is read. A folder is not
    /// opened. A pattern reaches a secret only when it picks the secret itself,
    /// or goes below it.
    ///
    /// A pattern is read as the shell reads it, with `hidden` for a shell whose
    /// wildcards match a leading dot (`dotglob`); Windows wildcards always do.
    /// A dynamic path may reach any secret, so it does.
    #[must_use]
    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "public API: the two bools stay for semver"
    )]
    pub fn reaches_secret(
        &self,
        path: Spelling<'_>,
        flavour: Flavour,
        hidden: bool,
        deep: bool,
    ) -> bool {
        let dotglob = Dotglob::from(hidden);
        let depth = Depth::from(deep);
        let long = self.plain(path, flavour);
        let path = long.as_deref().map_or(path, Spelling::Plain);
        if self.elsewhere(path, flavour) || known_when_run(path, flavour) {
            return true;
        }
        let text = path.text();
        self.cuts(path, text, flavour).into_iter().any(|cut| {
            let Some(cut) = cut else {
                return true;
            };
            let tail = cut.tail.clone().unwrap_or_default();
            if self.reaches_at(&cut.loc, &tail, flavour, dotglob, depth) {
                return true;
            }
            // A folder read all the way down that holds a mount's folder reads
            // each drive in it.
            if depth.is_deep() && cut.tail.is_none() && self.holds_drives(&cut.loc, path, flavour) {
                let drives = self
                    .letters
                    .iter()
                    .map(|&letter| Loc::of_root(Root::Drive(letter)));
                if drives
                    .into_iter()
                    .any(|drive| self.reaches_at(&drive, &[], flavour, dotglob, Depth::Deep))
                {
                    return true;
                }
            }
            self.picked_reaches(path, &cut, flavour, dotglob, depth)
        })
    }

    /// Whether `folder`, where `path` lands, is or holds a drive mount's
    /// folder.
    ///
    /// The folder is read as a drive mount there (see
    /// [`mapping`](Self::mapping)).
    pub(super) fn holds_drives(&self, folder: &Loc, path: Spelling<'_>, flavour: Flavour) -> bool {
        self.landing
            && self
                .mapping(path, flavour)
                .is_some_and(|root| folder.root.same(&root))
            && self.tree.holds_mount(folder, &self.budget)
    }

    /// Whether a pattern reaches a secret through a drive in a mount it can
    /// pick.
    ///
    /// It reaches what the drive's path lands on, or what the rest of the
    /// pattern reaches there.
    pub(super) fn picked_reaches(
        &self,
        path: Spelling<'_>,
        cut: &Cut,
        flavour: Flavour,
        dotglob: Dotglob,
        deep: Depth,
    ) -> bool {
        self.picked(path, cut, flavour, dotglob)
            .into_iter()
            .any(|reading| match reading {
                // The drive's path itself is a secret: `place` says it of the
                // pattern's own path, and of this one nothing does.
                Some((loc, None)) => {
                    self.secret_at(&loc.clone().firm()).is_some()
                        || self.reaches_at(&loc, &[], flavour, dotglob, deep)
                }
                Some((loc, Some(tail))) => self.reaches_at(&loc, &tail, flavour, dotglob, deep),
                None => true,
            })
    }

    /// Whether reading from `loc` with the pattern's parts `tail` reaches a
    /// secret (see `reaches_secret`).
    ///
    /// The `loc` is the folder before a pattern's first wildcard part, or the
    /// whole path. The `tail` is empty for a plain path.
    pub(super) fn reaches_at(
        &self,
        loc: &Loc,
        tail: &[String],
        flavour: Flavour,
        dotglob: Dotglob,
        deep: Depth,
    ) -> bool {
        let stripped = loc.stripped();
        let folder = stripped.as_ref().unwrap_or(loc);
        // Each secret: core's own are read as folders, the caller's as it
        // says.
        let secrets = || {
            self.secrets
                .iter()
                .map(|secret| SecretAt {
                    loc: &secret.loc,
                    is_folder: secret.is_folder,
                })
                .chain(
                    self.sensitive
                        .iter()
                        .filter(|place| place.kind == Sensitivity::Secret)
                        .map(|place| SecretAt {
                            loc: &place.loc,
                            is_folder: true,
                        }),
                )
        };
        if secrets().any(|secret| below(folder, secret.loc)) {
            return true;
        }
        let holds_homes = deep.is_deep() && self.holds_homes(folder);
        if tail.is_empty() {
            return holds_homes
                || (deep.is_deep() && secrets().any(|secret| above(folder, secret.loc)));
        }
        let windows = folder.windows();
        let dotglob = dotglob.on(flavour);
        let tail: Vec<&str> = tail.iter().map(String::as_str).collect();
        holds_homes
            || secrets().any(
                |SecretAt {
                     loc: entry,
                     is_folder,
                 }| {
                    above(folder, entry) && {
                        let names = &entry.parts[folder.parts.len()..];
                        let matches = self.matcher();
                        let reach = if deep.is_deep() {
                            Reach::OrAFolderAbove
                        } else {
                            Reach::AllNames
                        };
                        picks(&tail, names, reach, is_folder, &|part, name| {
                            matches(part, name, flavour, dotglob, windows)
                        })
                    }
                },
            )
    }

    /// Returns the words of a key or a credential `loc` is, or is under.
    ///
    /// It is one the caller named, or one core knows of.
    pub(super) fn secret_at(&self, loc: &Loc) -> Option<Cow<'static, str>> {
        self.named_at(loc).or_else(|| {
            self.sensitive_at(loc)
                .filter(|(_, kind)| *kind == Sensitivity::Secret)
                .map(|(words, _)| words)
        })
    }

    /// Whether `folder` is, or holds, another user's home directory.
    ///
    /// The root user's counts too. Their own secrets are in it.
    pub(super) fn holds_homes(&self, folder: &Loc) -> bool {
        self.root_homes.iter().any(|home| above(folder, home))
            || self.neighbours.iter().any(|homes| {
                let shorter = folder.parts.len().min(homes.parts.len());
                folder.parts.len() <= homes.parts.len() + 1
                    && folder.root.same(&homes.root)
                    && folder.parts[..shorter]
                        .iter()
                        .zip(&homes.parts)
                        .all(|(spelled, name)| same_name(spelled, name, folder.windows()))
            })
    }

    /// Returns the words of a protected path that a pattern can pick, by name.
    ///
    /// The argument `folder` is where the pattern starts, the folder before
    /// its first wildcard part. Then `tail` is the pattern's parts from
    /// there. And `place` is what the pattern would be without the protected
    /// paths.
    ///
    /// The pattern's parts are matched against the path's names below
    /// `folder`, one for one. A pattern that reaches the path itself, or goes
    /// below it, picks it, and wins over any place but the workspace or a
    /// temporary folder itself. One that stops at a folder holding the path
    /// picks that folder, which counts only where the place is harmless and
    /// the path is not only being written into (`holding`).
    pub(super) fn picks_protected(
        &self,
        folder: &Loc,
        tail: Option<&[String]>,
        matching: NameRules,
        place: &Place,
        holding: Holding,
    ) -> Option<Cow<'static, str>> {
        let NameRules { flavour, dotglob } = matching;
        let tail = tail?;
        if matches!(
            place,
            Place::Workspace { exact: true }
                | Place::Temp { exact: true }
                | Place::Protected(_)
                | Place::Disk
                | Place::Registry
                | Place::Unknown
        ) {
            return None;
        }
        let dotglob = dotglob.on(flavour);
        let folders = holding.is_judged() && place.harmless();
        self.protected.iter().find_map(|protected| {
            let NamedPlace {
                loc: path,
                words,
                is_folder,
            } = protected;
            if !above(folder, path) {
                return None;
            }
            let names = &path.parts[folder.parts.len()..];
            let windows = path.windows();
            let matches = self.matcher();
            let reach = |reach: Reach| {
                let tail: Vec<&str> = tail.iter().map(String::as_str).collect();
                picks(&tail, names, reach, *is_folder, &|part, name| {
                    matches(part, name, flavour, dotglob, windows)
                })
            };
            (reach(Reach::AllNames) || (folders && reach(Reach::OrAFolderAbove)))
                .then_some(words.clone())
        })
    }
}
