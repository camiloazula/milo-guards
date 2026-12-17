//! What a pattern picks below a folder, by the names it can match.

use std::borrow::Cow;

use super::matching::{climbing, is_globstar, named_matches, pattern_matches, picks, same_name};
use super::tables::SENSITIVE;
use super::windows::known_when_run;
use super::{above, respell, Flavour, Loc, Resolver, Spelling};
use crate::spelling::glob::Dotglob;
use crate::spelling::glob::{self, Shape};
use crate::{Place, Sensitivity};

/// A user's name in another home directory: any part picks it.
const USER: &str = "\u{0}user";

impl Resolver {
    /// The words of a key or a credential that a pattern can pick.
    ///
    /// So `~/.s*/id_rsa` picks `~/.ssh/id_rsa`, and `/etc/sh*dow` the
    /// system's password hashes. And `~/.*` picks every dot file in the home
    /// directory, among them the secret ones. It is `None` for a path with
    /// no wildcard (judge it with [`place`](Self::place)), for one that is
    /// known only when it runs, and for one that picks no secret. The flag
    /// `hidden` says a wildcard may match a leading dot, as for
    /// [`place_hidden`](Self::place_hidden).
    ///
    /// A part is matched against the names of each secret place one for one,
    /// as for the protected paths. A pattern that stops at a folder that only
    /// holds a secret picks no secret, since it reads that folder's name.
    /// What counts as a secret is the same as for `place`:
    ///
    /// - the ones the caller named (`Paths::secrets`), whose words come
    ///   first, and of which only a folder has something below its name;
    /// - this home directory's;
    /// - another user's (`/home/*/.ssh`), and the root user's;
    /// - the system's own.
    #[must_use]
    pub fn picks_secret(
        &self,
        path: Spelling<'_>,
        flavour: Flavour,
        hidden: bool,
    ) -> Option<Cow<'static, str>> {
        let hidden = Dotglob::from(hidden);
        // A part that can match `..` is read as `.` and `..` too (see
        // `place_hidden`).
        self.picks_one(path, flavour, hidden).or_else(|| {
            climbing(path.text(), flavour).iter().find_map(|variant| {
                let variant = respell(path, variant);
                // A reading with no wildcard left (`../../.ssh/id_rsa`) is
                // one path, which a protected folder it is under places as
                // protected, hiding the key it is.
                self.picks_one(variant, flavour, hidden)
                    .or_else(|| self.protected_secret(variant, flavour))
            })
        })
    }

    pub(super) fn picks_one(
        &self,
        path: Spelling<'_>,
        flavour: Flavour,
        hidden: Dotglob,
    ) -> Option<Cow<'static, str>> {
        let long = self.plain(path, flavour);
        let path = long.as_deref().map_or(path, Spelling::Plain);
        let text = path.text();
        if !glob::has_wildcard(text)
            || self.elsewhere(path, flavour)
            || known_when_run(path, flavour)
        {
            return None;
        }
        for cut in self.cuts(path, text, flavour).into_iter().flatten() {
            let Some(tail) = cut.tail.as_deref() else {
                continue;
            };
            if let Some(words) = self.picks_at(&cut.loc, tail, flavour, hidden) {
                return Some(words.clone());
            }
            // Through a drive in a mount the pattern can pick: what it lands
            // on, or what the rest of the pattern picks there.
            let through = self
                .picked(path, &cut, flavour, hidden)
                .into_iter()
                .flatten()
                .find_map(|(loc, tail)| match tail {
                    Some(tail) => self.picks_at(&loc, &tail, flavour, hidden),
                    None => self.secret_at(&loc.firm()),
                });
            if through.is_some() {
                return through;
            }
        }
        None
    }

    /// The secret's words that the pattern parts `tail` pick from `loc`, the
    /// folder before its first wildcard part (see `picks_secret`).
    pub(super) fn picks_at(
        &self,
        loc: &Loc,
        tail: &[String],
        flavour: Flavour,
        hidden: Dotglob,
    ) -> Option<Cow<'static, str>> {
        let stripped = loc.stripped();
        let folder = stripped.as_ref().unwrap_or(loc);
        let tail: Vec<&str> = tail.iter().map(String::as_str).collect();
        let hidden = hidden.on(flavour);
        let windows = folder.windows();
        let matches = |part: &str, name: &str| {
            name == USER || pattern_matches(part, name, flavour, hidden, windows)
        };
        // The first part of the pattern must pick the first name below the
        // folder, or nothing below it is picked: the cheap test that keeps
        // the whole table from being walked for each pattern.
        let first = *tail.first()?;
        let starts = |name: &str| is_globstar(first) || matches(first, name);
        let reaches = |names: &[String]| picks(&tail, names, true, true, &matches);
        // The secrets the caller named, read as a protected path is: only a
        // folder has something below its name for the pattern to go into,
        // and a part also picks the name spelled out (see `named_matches`).
        if !self.secrets.is_empty() {
            let named =
                |part: &str, name: &str| named_matches(part, name, flavour, hidden, windows);
            if let Some(words) = self.picks_named_secret(folder, &tail, first, &named) {
                return Some(words);
            }
        }
        if let Some(words) = self.picks_own_sensitive(folder, &starts, &reaches) {
            return Some(words);
        }
        if let Some(words) = self.picks_in_other_homes(folder, windows, &starts, &reaches) {
            return Some(words);
        }
        None
    }

    /// The words of a secret the caller named that `tail` picks from
    /// `folder`, matching each part with `named`.
    fn picks_named_secret(
        &self,
        folder: &Loc,
        tail: &[&str],
        first: &str,
        named: &dyn Fn(&str, &str) -> bool,
    ) -> Option<Cow<'static, str>> {
        for (entry, words, is_folder) in &self.secrets {
            if !above(folder, entry) {
                continue;
            }
            let names = &entry.parts[folder.parts.len()..];
            // The cheap test core's own table has: the first part must
            // pick the first name.
            if names
                .first()
                .is_some_and(|name| !is_globstar(first) && !named(first, name))
            {
                continue;
            }
            if picks(tail, names, true, *is_folder, named) {
                return Some(words.clone());
            }
        }
        None
    }

    /// The words of this home directory's or the system's own secret place,
    /// by its full place, that the pattern picks from `folder`.
    fn picks_own_sensitive(
        &self,
        folder: &Loc,
        starts: &dyn Fn(&str) -> bool,
        reaches: &dyn Fn(&[String]) -> bool,
    ) -> Option<Cow<'static, str>> {
        for (entry, words, kind) in &self.sensitive {
            if *kind != Sensitivity::Secret || !above(folder, entry) {
                continue;
            }
            let names = &entry.parts[folder.parts.len()..];
            // A pattern in the secret folder itself goes below it.
            if names.is_empty() || (starts(&names[0]) && reaches(names)) {
                return Some(words.clone());
            }
        }
        None
    }

    /// The words of a secret place under another user's home directory or
    /// the root user's that the pattern picks from `folder`.
    ///
    /// Such a place is the folder holding the homes, a user's name, then
    /// the place.
    fn picks_in_other_homes(
        &self,
        folder: &Loc,
        windows: bool,
        starts: &dyn Fn(&str) -> bool,
        reaches: &dyn Fn(&[String]) -> bool,
    ) -> Option<Cow<'static, str>> {
        let homes = self
            .neighbours
            .iter()
            .map(|folder| (folder, true))
            .chain(self.root_homes.iter().map(|home| (home, false)));
        for (home, with_user) in homes {
            // The folder must lead into the home (and the user's name).
            let depth = home.parts.len() + usize::from(with_user);
            let lead_ok = folder.root.same(&home.root)
                && folder
                    .parts
                    .iter()
                    .take(depth)
                    .enumerate()
                    .all(|(at, spelled)| {
                        home.parts
                            .get(at)
                            .is_none_or(|name| same_name(spelled, name, windows))
                    });
            if !lead_ok {
                continue;
            }
            for (entry, words, kind) in &SENSITIVE {
                if *kind != Sensitivity::Secret {
                    continue;
                }
                // The names of home, user and place, from the folder down.
                let total = depth + entry.len();
                if folder.parts.len() > total {
                    continue;
                }
                let name_at = |at: usize| -> &str {
                    match at.checked_sub(home.parts.len()) {
                        None => &home.parts[at],
                        Some(0) if with_user => USER,
                        Some(rest) => entry[rest - usize::from(with_user)],
                    }
                };
                // What the folder spells beyond the home must be the place's.
                let spelled_ok = folder
                    .parts
                    .iter()
                    .enumerate()
                    .skip(depth)
                    .all(|(at, spelled)| same_name(spelled, name_at(at), windows));
                if !spelled_ok {
                    continue;
                }
                // A pattern in the secret folder itself goes below it.
                if folder.parts.len() == total {
                    return Some(Cow::Borrowed(*words));
                }
                if !starts(name_at(folder.parts.len())) {
                    continue;
                }
                let names: Vec<String> = (folder.parts.len()..total)
                    .map(|at| name_at(at).to_string())
                    .collect();
                if reaches(&names) {
                    return Some(Cow::Borrowed(*words));
                }
            }
        }
        None
    }

    /// Where a pattern lands, from the place of the folder before its first
    /// wildcard part and what the pattern can pick in it.
    pub(super) fn pattern_place(
        place: Place,
        text: &str,
        tail: Option<&[String]>,
        flavour: Flavour,
        hidden: Dotglob,
    ) -> Place {
        if matches!(place, Place::Inside | Place::Workspace { .. }) {
            match glob::shape(text, flavour) {
                // `.g*`, `*/.git`: can match hidden entries such as `.git`.
                Shape::Hidden => {
                    return Place::Sensitive(Cow::Borrowed(HIDDEN), Sensitivity::History);
                }
                // `*.log`, `*/*.o`: picks files inside the folder.
                Shape::Entries if place == (Place::Workspace { exact: true }) => {
                    // A PowerShell or cmd wildcard directly in the workspace
                    // folder can match the dot name `.git`, and reach what is
                    // in it; deeper down no `.git` is the model's to protect.
                    let hidden = hidden.on(flavour);
                    let reaches = tail.is_some_and(|tail| {
                        let tail: Vec<&str> = tail.iter().map(String::as_str).collect();
                        glob::reaches_git(&tail, flavour, hidden.is_on())
                    });
                    if reaches {
                        return Place::Sensitive(Cow::Borrowed(HIDDEN), Sensitivity::History);
                    }
                    return Place::Inside;
                }
                // `*`, `?*`, `*/*`: every entry, as much as the folder.
                Shape::Entries | Shape::All => {}
            }
        }
        // `/tmp/*.log`, `/tmp/build-*`: picks files inside a temporary
        // folder, which are temporary files; `/tmp/*` is still the folder.
        if place == (Place::Temp { exact: true }) && glob::shape(text, flavour) == Shape::Entries {
            return Place::Temp { exact: false };
        }
        place
    }
}

/// What a pattern that can match `.git` is called in a reason.
pub(super) const HIDDEN: &str = "a hidden file such as the repository's history";
