//! Yes-or-no questions about a path: links, shares, own names and the most serious place.

use std::borrow::Cow;

use super::device::{device, network};
use super::land::Held;
use super::severity::Severity;
use super::windows::{disk_share, known_when_run, share_of};
use super::{Flavour, Loc, Resolver, Root, Spelling};
use crate::spelling::glob::Dotglob;
use crate::{Place, Sensitivity, TopKind};

impl Resolver {
    /// Whether some place `path` may land cannot be told.
    ///
    /// It cannot be told when the path goes through more links than any system
    /// follows, or through a link that cannot be read or placed. Nor can it
    /// when it goes past the work one resolver may spend. A guard that lets
    /// through a read of a dynamic place says this one is not safe. The caller
    /// said a link is on its way. Not API: a question the guards ask of the
    /// links, which may change in any release.
    // Not API: a question the guards ask of the links, which may change in
    // any release.
    #[doc(hidden)]
    #[must_use]
    pub fn lost(&self, path: Spelling<'_>, flavour: Flavour) -> bool {
        if self.links.is_none()
            || matches!(path, Spelling::Plain(text) if device(text, flavour).is_some())
        {
            return false;
        }
        let long = self.plain(path, flavour);
        let path = long.as_deref().map_or(path, Spelling::Plain);
        if self.elsewhere(path, flavour) || known_when_run(path, flavour) {
            return false;
        }
        let text = path.text();
        // Each landing, and for a pattern each link it can pick.
        self.cuts(path, text, flavour).iter().any(|cut| match cut {
            None => true,
            Some(cut) => self
                .picked(path, cut, flavour, Dotglob::On)
                .iter()
                .any(Option::is_none),
        })
    }

    /// Whether `path`, read literally, goes through a link the caller named.
    ///
    /// Read literally, a wildcard is a character of a name. A link may be
    /// named `[x]`, so a path that spells such a name is the one path through
    /// it.
    // Not API: a question the guards ask of the links, which may change in
    // any release.
    #[doc(hidden)]
    #[must_use]
    pub fn through_link(&self, path: Spelling<'_>, flavour: Flavour) -> bool {
        self.links.is_some()
            && self
                .landings(path, flavour)
                .iter()
                .flatten()
                .any(|landed| landed.hopped)
    }

    /// Whether `share` is one of the caller's own.
    ///
    /// The share is written `server/share`, in lower case. It is the caller's
    /// own when its working directory, home directory, a workspace folder, a
    /// protected path or a secret it names is on it. A path spelled from it is
    /// the caller's own place, not a disk that may be this machine's.
    pub(super) fn on_callers_share(&self, share: &str) -> bool {
        let on = |loc: &Loc| matches!(&loc.root, Root::Unc(own) if own == share);
        on(&self.cwd)
            || on(&self.spelled_home)
            || on(&self.home)
            || self
                .workspaces
                .iter()
                .any(|workspace| on(&workspace.loc) || on(&workspace.spelled))
            || self
                .protected
                .iter()
                .chain(&self.secrets)
                .any(|named| on(&named.loc))
    }

    /// Whether `path` is spelled from an administrative share off the caller's
    /// paths.
    ///
    /// Examples are `\\host\C$` and `\\host\ADMIN$`. The caller's own paths are
    /// not on the share.
    ///
    /// Such a share is read as the disk it may be. So a place of the caller's
    /// own that the disk has is not where the share is. The share is outside,
    /// whatever the disk holds.
    // Not API: a question the guards ask of the shares, which may change in
    // any release.
    #[doc(hidden)]
    #[must_use]
    pub fn on_foreign_disk_share(&self, path: Spelling<'_>, flavour: Flavour) -> bool {
        let Spelling::Plain(text) = path else {
            return false;
        };
        flavour == Flavour::Windows
            && disk_share(text)
            && share_of(text).is_some_and(|(share, _)| !self.on_callers_share(&share))
    }

    /// Whether a link the caller named takes `path` to another machine.
    ///
    /// The spelling of `path` does not say so.
    ///
    /// The other machine is a share (`\\server\share`). This asks where the
    /// path lands, never a name a link lends it. Reading it offers the user's
    /// login to the server, as reading the share by its own name does.
    // Not API: a question the guards ask of the links, which may change in
    // any release.
    #[doc(hidden)]
    #[must_use]
    pub fn lands_on_share(&self, path: Spelling<'_>, flavour: Flavour) -> bool {
        if self.links.is_none() || network(path.text(), flavour) {
            return false;
        }
        if matches!(path, Spelling::Plain(text) if device(text, flavour).is_some()) {
            return false;
        }
        let long = self.plain(path, flavour);
        let path = long.as_deref().map_or(path, Spelling::Plain);
        if self.elsewhere(path, flavour) || known_when_run(path, flavour) {
            return false;
        }
        self.landings(path, flavour)
            .iter()
            .flatten()
            .any(|landed| matches!(landed.loc.root, Root::Unc(_)))
    }

    /// Whether `name` is the user whose home directory the caller gave.
    ///
    /// The user is the caller's when the home directory is a folder of that
    /// name: `me` for `/home/me`, `C:\Users\me` and `/Users/me`. Case does not
    /// count on a Mac and on Windows, where the system takes none. `~me` is the
    /// home directory itself, not another user's. Not API: a question the
    /// guards ask of the home directory, which may change in any release.
    // Not API: a question the guards ask of the home directory, which may
    // change in any release.
    #[doc(hidden)]
    #[must_use]
    pub fn is_own_name(&self, name: &str) -> bool {
        self.spelled_home.parts.last().is_some_and(|own| {
            if self.mac || self.spelled_home.windows() {
                own.eq_ignore_ascii_case(name)
            } else {
                own == name
            }
        })
    }

    /// The most serious of `places`, or [`Place::Outside`] when none is more
    /// than that.
    ///
    /// A path that may be in any of several folders lands where the most
    /// serious of them does. It never lands in the workspace's own place. Of
    /// two as serious as each other, the first wins.
    // Not API: the order places are told by, which may change in any release.
    #[doc(hidden)]
    #[must_use]
    pub fn most_serious_beyond(places: impl IntoIterator<Item = Place>) -> Place {
        places.into_iter().fold(Place::Outside, |best, place| {
            if Severity::of(&place) > Severity::of(&best) {
                place
            } else {
                best
            }
        })
    }

    /// Whether a link the caller named has a wildcard or a brace in its name.
    ///
    /// Examples are `[x]` and `{a,b}`.
    ///
    /// Then a word that spells that name is the one path through it, not a
    /// pattern.
    // Not API: a question the guards ask of the links, which may change in
    // any release.
    #[doc(hidden)]
    #[must_use]
    pub fn wild_links(&self) -> bool {
        self.links.as_ref().is_some_and(|links| links.tree().wild())
    }

    /// The words of what a named link at or below `path` lands on.
    ///
    /// It is for a tool that follows the links it meets.
    ///
    /// Such a tool is `grep -R`, `find -L`, `chown -RL` or `shutil.copytree`.
    /// What it lands on counts when it is any of:
    ///
    /// - a key or a credential, or a protected path;
    /// - the home directory, or a folder holding it;
    /// - the root of a disk, or a disk;
    /// - a dynamic place;
    /// - a place that, read all the way down, reaches a key.
    ///
    /// `None` when no link at or below it does. The guard asks no such thing
    /// for a tool that does not follow links (`grep -r`, `rm -rf`, `mv`,
    /// `chown -R`). What each folder holds is worked out once, when the tree
    /// is built. So this costs a lookup for each part of the path, whatever
    /// the number of links.
    // Not API: a question the guards ask of the links, which may change in
    // any release.
    #[doc(hidden)]
    #[must_use]
    pub fn linked_holder(&self, path: Spelling<'_>, flavour: Flavour) -> Option<Cow<'static, str>> {
        let links = self.links.as_ref()?.tree();
        let long = self.plain(path, flavour);
        let path = long.as_deref().map_or(path, Spelling::Plain);
        if self.elsewhere(path, flavour) || known_when_run(path, flavour) {
            return None;
        }
        let text = path.text();
        let mut found: Option<Held> = None;
        // A pattern holds what is below the folder it starts in: it may pick
        // the folder a link is in.
        for cut in self.cuts(path, text, flavour) {
            let Some(cut) = cut else {
                return Some(Cow::Borrowed(crate::place::UNKNOWN_WORDS));
            };
            if cut.lent {
                continue;
            }
            if let Some(held) = links.held(&cut.loc, &self.budget) {
                found = Some(match &found {
                    Some(known) => known.max(&held),
                    None => held,
                });
            }
        }
        let held = found?;
        let serious = matches!(
            &held.place,
            Place::Sensitive(_, Sensitivity::Secret)
                | Place::Protected(_)
                | Place::Home { .. }
                | Place::Top(TopKind::DiskRoot)
                | Place::Disk
                | Place::Unknown
        );
        (serious || held.reaches).then(|| held.place.into_words())
    }
}
