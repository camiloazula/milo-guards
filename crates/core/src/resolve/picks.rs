//! What a pattern picks below a folder, by the names it can match.

use std::borrow::Cow;

use super::matching::{
    climbing, is_globstar, named_matches, pattern_matches, picks, same_name, Reach,
};
use super::tables::SENSITIVE;
use super::windows::known_when_run;
use super::{above, respell, Flavour, Loc, NamedPlace, Resolver, SensitivePlace, Spelling};
use crate::spelling::glob::Dotglob;
use crate::spelling::glob::{self, Shape};
use crate::{Place, Sensitivity};

/// A user's name in another home directory: any part picks it.
const USER: &str = "\u{0}user";

impl Resolver {
    /// Returns the words of a key or a credential that a pattern can pick.
    ///
    /// So `~/.s*/id_rsa` picks `~/.ssh/id_rsa`, and `/etc/sh*dow` the system's
    /// password hashes. And `~/.*` picks every dot file in the home directory,
    /// among them the secret ones. It is `None` for a path with no wildcard
    /// (judge it with [`place`](Self::place)), for a dynamic one, and for one
    /// that picks no secret. The flag `hidden` is the dotglob setting: a wildcard may match a
    /// leading dot, as for [`place_hidden`](Self::place_hidden).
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
        self.picks_secret_dotglob(path, flavour, Dotglob::from(hidden))
    }

    /// Answers [`picks_secret`](Self::picks_secret) with the leading-dot rule given.
    ///
    /// A pattern matches hidden names when `dotglob` is [`Dotglob::On`].
    pub(super) fn picks_secret_dotglob(
        &self,
        path: Spelling<'_>,
        flavour: Flavour,
        dotglob: Dotglob,
    ) -> Option<Cow<'static, str>> {
        // A part that can match `..` is read as `.` and `..` too (see
        // `place_hidden`).
        self.picks_one(path, flavour, dotglob).or_else(|| {
            climbing(path.text(), flavour).iter().find_map(|variant| {
                let variant = respell(path, variant);
                // A reading with no wildcard left (`../../.ssh/id_rsa`) is
                // one path, which a protected folder it is under places as
                // protected, hiding the key it is.
                self.picks_one(variant, flavour, dotglob)
                    .or_else(|| self.protected_secret(variant, flavour))
            })
        })
    }

    pub(super) fn picks_one(
        &self,
        path: Spelling<'_>,
        flavour: Flavour,
        dotglob: Dotglob,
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
            if let Some(words) = self.picks_at(&cut.loc, tail, flavour, dotglob) {
                return Some(words.clone());
            }
            // Through a drive in a mount the pattern can pick: what it lands
            // on, or what the rest of the pattern picks there.
            let through = self
                .picked(path, &cut, flavour, dotglob)
                .into_iter()
                .flatten()
                .find_map(|(loc, tail)| match tail {
                    Some(tail) => self.picks_at(&loc, &tail, flavour, dotglob),
                    None => self.secret_at(&loc.firm()),
                });
            if through.is_some() {
                return through;
            }
        }
        None
    }

    /// Returns the secret's words that the pattern parts `tail` pick from
    /// `loc`.
    ///
    /// The location `loc` is the folder before the first wildcard part (see
    /// `picks_secret`).
    pub(super) fn picks_at(
        &self,
        loc: &Loc,
        tail: &[String],
        flavour: Flavour,
        dotglob: Dotglob,
    ) -> Option<Cow<'static, str>> {
        let stripped = loc.stripped();
        let folder = stripped.as_ref().unwrap_or(loc);
        let tail: Vec<&str> = tail.iter().map(String::as_str).collect();
        let dotglob = dotglob.on(flavour);
        let windows = folder.windows();
        let matches = |part: &str, name: &str| {
            name == USER || pattern_matches(part, name, flavour, dotglob, windows)
        };
        // The first part of the pattern must pick the first name below the
        // folder, or nothing below it is picked. This cheap test keeps the
        // whole table from being walked for each pattern.
        let first = *tail.first()?;
        let starts = |name: &str| is_globstar(first) || matches(first, name);
        // Core's own secret places are folders: a pattern may go below one.
        let last_is_folder = true;
        let reaches =
            |names: &[String]| picks(&tail, names, Reach::AllNames, last_is_folder, &matches);
        // The secrets the caller named, read as a protected path is. Only a
        // folder has something below its name for the pattern to go into. A
        // part also picks the name spelled out (see `named_matches`).
        if !self.secrets.is_empty() {
            let named =
                |part: &str, name: &str| named_matches(part, name, flavour, dotglob, windows);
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

    /// Returns the words of a named secret that `tail` picks from `folder`.
    ///
    /// Each part is matched with `named`.
    fn picks_named_secret(
        &self,
        folder: &Loc,
        tail: &[&str],
        first: &str,
        named: &dyn Fn(&str, &str) -> bool,
    ) -> Option<Cow<'static, str>> {
        for NamedPlace {
            loc: entry,
            words,
            is_folder,
        } in &self.secrets
        {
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
            if picks(tail, names, Reach::AllNames, *is_folder, named) {
                return Some(words.clone());
            }
        }
        None
    }

    /// Returns the words of this home's or the system's own secret the pattern
    /// picks.
    ///
    /// The pattern picks it from `folder`. The secret place is known by its
    /// full place.
    fn picks_own_sensitive(
        &self,
        folder: &Loc,
        starts: &dyn Fn(&str) -> bool,
        reaches: &dyn Fn(&[String]) -> bool,
    ) -> Option<Cow<'static, str>> {
        for SensitivePlace {
            loc: entry,
            words,
            kind,
        } in &self.sensitive
        {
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

    /// Returns the words of a secret in another user's home the pattern picks
    /// from `folder`.
    ///
    /// The home may also be the root user's.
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
            .map(OtherHome::Holder)
            .chain(self.root_homes.iter().map(OtherHome::Root));
        for home in homes {
            if !home.leads_from(folder, windows) {
                continue;
            }
            for (entry, words, kind) in &SENSITIVE {
                if *kind != Sensitivity::Secret {
                    continue;
                }
                let Some(names) = home.names_below(folder, entry, windows) else {
                    continue;
                };
                // A pattern in the secret folder itself goes below it.
                let Some(first) = names.first() else {
                    return Some(Cow::Borrowed(*words));
                };
                if !starts(first) {
                    continue;
                }
                let names: Vec<String> = names.iter().map(|name| (*name).to_string()).collect();
                if reaches(&names) {
                    return Some(Cow::Borrowed(*words));
                }
            }
        }
        None
    }

    /// Returns where a pattern lands, from its folder's place and what it can
    /// pick there.
    ///
    /// The folder is the one before its first wildcard part.
    pub(super) fn pattern_place(
        place: Place,
        text: &str,
        tail: Option<&[String]>,
        flavour: Flavour,
        dotglob: Dotglob,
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
                    // in it. Deeper down, no `.git` is the model's to protect.
                    let dotglob = dotglob.on(flavour);
                    let reaches = tail.is_some_and(|tail| {
                        let tail: Vec<&str> = tail.iter().map(String::as_str).collect();
                        glob::reaches_git(&tail, flavour, dotglob.is_on())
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
pub(super) const HIDDEN: &str = "a dotglob file such as the repository's history";

/// A place other users' secrets are under, for
/// [`Resolver::picks_in_other_homes`].
#[derive(Clone, Copy)]
enum OtherHome<'a> {
    /// A folder whose entries are users' home directories.
    ///
    /// A user's name comes below it, then the place.
    Holder(&'a Loc),
    /// The root user's home directory: the place comes right below it.
    Root(&'a Loc),
}

impl<'a> OtherHome<'a> {
    /// Returns the folder.
    fn loc(self) -> &'a Loc {
        match self {
            Self::Holder(loc) | Self::Root(loc) => loc,
        }
    }

    /// Returns how many parts lead into the home.
    ///
    /// They are the folder's, and the user's name below a holder.
    fn depth(self) -> usize {
        match self {
            Self::Holder(loc) => loc.parts.len() + 1,
            Self::Root(loc) => loc.parts.len(),
        }
    }

    /// Whether `folder` leads into the home.
    ///
    /// Every part it has, up to the home's depth, must be the home's. Any name
    /// stands for the user's.
    fn leads_from(self, folder: &Loc, windows: bool) -> bool {
        let home = self.loc();
        folder.root.same(&home.root)
            && folder
                .parts
                .iter()
                .take(self.depth())
                .enumerate()
                .all(|(at, spelled)| {
                    home.parts
                        .get(at)
                        .is_none_or(|name| same_name(spelled, name, windows))
                })
    }

    /// Returns the name at `at` of the path from the root to the place `entry`.
    ///
    /// The place is under this home. The names are the home's, then a user's,
    /// then the place's.
    fn name_at(self, at: usize, entry: &[&'static str]) -> &'a str {
        let home = self.loc();
        match (self, at.checked_sub(home.parts.len())) {
            (_, None) => &home.parts[at],
            (Self::Holder(_), Some(0)) => USER,
            (Self::Holder(_), Some(rest)) => entry[rest - 1],
            (Self::Root(_), Some(rest)) => entry[rest],
        }
    }

    /// Returns the names from `folder` down to the place `entry` under this
    /// home.
    ///
    /// It is `None` when the folder is below the place, or when what it
    /// spells beyond the home is not the place's. It is empty when the
    /// folder is the place.
    fn names_below(
        self,
        folder: &Loc,
        entry: &[&'static str],
        windows: bool,
    ) -> Option<Vec<&'a str>> {
        let depth = self.depth();
        let total = depth + entry.len();
        if folder.parts.len() > total {
            return None;
        }
        let spelled_ok = folder
            .parts
            .iter()
            .enumerate()
            .skip(depth)
            .all(|(at, spelled)| same_name(spelled, self.name_at(at, entry), windows));
        spelled_ok.then(|| {
            (folder.parts.len()..total)
                .map(|at| self.name_at(at, entry))
                .collect()
        })
    }
}
