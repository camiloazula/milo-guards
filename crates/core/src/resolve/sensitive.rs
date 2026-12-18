//! Whether the working directory is clear, and which sensitive place a location is.

use std::borrow::Cow;

use super::matching::same_name;
use super::tables::SENSITIVE;
use super::{above, below, lead, CwdClear, Flavour, Loc, Resolver};
use crate::Sensitivity;

impl Resolver {
    /// Whether a path written from the working directory stays in the
    /// workspace.
    ///
    /// It can only land in the agent's own workspace.
    ///
    /// The path has nothing in it that climbs (no `..`), no `~`, no drive and
    /// no variable. It can only land in the working directory's folder. That
    /// folder is in a workspace folder that holds no key, startup file or
    /// other sensitive place, and is not under `/dev` or `/proc`. Such a path
    /// is not a secret. A guard that asks of many paths may skip resolving
    /// it.
    #[must_use]
    pub fn cwd_is_clear(&self) -> bool {
        self.cwd_clear == CwdClear::Clear
    }

    /// As [`cwd_is_clear`](Self::cwd_is_clear), with no secret named in
    /// `Paths::secrets`.
    ///
    /// It says whether a plain path from the working directory can land on no
    /// key of core's own. Then the secrets the caller names are the only ones
    /// it can be. Some guards skip resolving such a path when the working
    /// directory is clear. When only this is true, they look it up among the
    /// named secrets instead.
    #[must_use]
    pub fn cwd_is_clear_but_for_named(&self) -> bool {
        self.cwd_clear != CwdClear::No
    }

    /// How `path`s are spelled on the machine these directories describe.
    ///
    /// It is `Windows` when the home directory is a Windows path, and `Posix`
    /// otherwise. That is the way [`new`](Self::new) tells the two apart.
    #[must_use]
    pub fn flavour(&self) -> Flavour {
        if self.spelled_home.windows() {
            Flavour::Windows
        } else {
            Flavour::Posix
        }
    }

    /// Whether a sensitive place can lie inside `folder`.
    ///
    /// It can when the folder is, or holds, a sensitive place of this home
    /// directory, another user's home directory, or the root user's. Names
    /// compare as `sensitive_at` does.
    pub(super) fn holds_sensitive(&self, folder: &Loc) -> bool {
        self.sensitive.iter().any(|entry| above(folder, &entry.loc))
            || self.root_homes.iter().any(|home| above(folder, home))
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

    /// The words and the [`Sensitivity`] of the sensitive place `loc` is, or
    /// is under.
    ///
    /// The place is below this home directory, or below the same place in
    /// another user's home directory. That is a sibling folder of this one,
    /// or the root user's. Or it is one of the system's own secrets. Names
    /// compare without case on every host, and by their Windows short names
    /// on Windows.
    pub(super) fn sensitive_at(&self, loc: &Loc) -> Option<(Cow<'static, str>, Sensitivity)> {
        let windows = loc.windows();
        if let Some(place) = self.sensitive.iter().find(|file| below(loc, &file.loc)) {
            return Some((place.words.clone(), place.kind));
        }
        let tail = |home: &Loc, skip: usize| {
            let at = home.parts.len() + skip;
            (loc.parts.len() > at && lead(loc, home)).then(|| &loc.parts[at..])
        };
        let homes = self
            .neighbours
            .iter()
            .filter_map(|folder| tail(folder, 1))
            .chain(self.root_homes.iter().filter_map(|home| tail(home, 0)));
        for tail in homes {
            let hit = SENSITIVE.iter().find(|(entry, ..)| {
                entry.len() <= tail.len()
                    && tail
                        .iter()
                        .zip(*entry)
                        .all(|(spelled, name)| same_name(spelled, name, windows))
            });
            if let Some((_, words, kind)) = hit {
                return Some((Cow::Borrowed(*words), *kind));
            }
        }
        None
    }
}
