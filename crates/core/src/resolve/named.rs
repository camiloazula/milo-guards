//! The protected and secret names a path spells, by the name alone.

use std::borrow::Cow;

use super::device::device;
use super::matching::named_matches;
use super::windows::{drive, known_when_run, without_stream};
use super::windows::{windows_name, WhichPart};
use super::{below, respell, Flavour, Loc, NamedPlace, Resolver, Spelling};
use crate::spelling::glob::Dotglob;
use crate::{Place, Sensitivity};

impl Resolver {
    /// Returns the words of a protected path a program can reach in a dynamic
    /// folder.
    ///
    /// The program changes files in that folder.
    ///
    /// It can reach any of them, so these are the first one's. `None` when no
    /// path is protected.
    #[must_use]
    pub fn any_protected(&self) -> Option<Cow<'static, str>> {
        self.protected
            .first()
            .map(|protected| protected.words.clone())
    }

    /// Returns the caller's words for a protected path that `path` is or is
    /// under.
    ///
    /// The `path` is read literally, as [`named_secret`](Self::named_secret)
    /// reads it. A file API takes one literal path. So `app/[id]/x.json` is the
    /// protected file of that name. The method [`place`](Self::place) reads it
    /// as a pattern. The answer is `None` for a path no protected path is at, a
    /// device, and a dynamic path.
    ///
    /// ```
    /// use milo_guards_core::{Flavour, Paths, Protected, Resolver, Spelling};
    ///
    /// let paths = Paths::new("/home/me/work/app", "/home/me", ["/home/me/work/app"])
    ///     .with_protected([Protected::file("/home/me/work/app/app/[id]/x.json", "the routes")]);
    /// let resolver = Resolver::new(&paths);
    /// let at = |path| resolver.named_protected(Spelling::Plain(path), Flavour::Posix);
    /// assert_eq!(at("app/[id]/x.json").as_deref(), Some("the routes"));
    /// assert_eq!(at("app/i/x.json"), None);
    /// ```
    #[must_use]
    pub fn named_protected(
        &self,
        path: Spelling<'_>,
        flavour: Flavour,
    ) -> Option<Cow<'static, str>> {
        if self.protected.is_empty() {
            return None;
        }
        self.literal(path, flavour).iter().find_map(|loc| {
            self.protected
                .iter()
                .find(|protected| below(loc, &protected.loc))
                .map(|protected| protected.words.clone())
        })
    }

    /// Returns every location `path` names, read literally.
    ///
    /// A wildcard is a character of the name. The locations are each place it
    /// lands (see [`landings`](Self::landings)). It is empty for a device and a
    /// dynamic path.
    pub(super) fn literal(&self, path: Spelling<'_>, flavour: Flavour) -> Vec<Loc> {
        if matches!(path, Spelling::Plain(text) if device(text, flavour).is_some()) {
            return Vec::new();
        }
        let long = self.plain(path, flavour);
        let path = long.as_deref().map_or(path, Spelling::Plain);
        let streamless = without_stream(path, flavour);
        let path = streamless
            .as_deref()
            .map_or(path, |text| respell(path, text));
        if self.elsewhere(path, flavour) || known_when_run(path, flavour) {
            return Vec::new();
        }
        self.locations(path, flavour)
            .into_iter()
            .flatten()
            .collect()
    }

    /// Returns the same as [`named_secret`](Self::named_secret), for a pattern
    /// too.
    pub(super) fn named_literally(
        &self,
        path: Spelling<'_>,
        flavour: Flavour,
    ) -> Option<Cow<'static, str>> {
        if self.secrets.is_empty() {
            return None;
        }
        self.literal(path, flavour)
            .iter()
            .find_map(|loc| self.named_at(loc))
    }

    /// Returns the caller's words for a named secret that `path` is, or is
    /// under.
    ///
    /// The secrets are `Paths::secrets`. It answers whatever
    /// [`place`](Self::place) answers for the path.
    ///
    /// `place` answers `Sensitive` with [`Sensitivity::Secret`] for such a
    /// path, unless the caller also named it protected. Then it answers
    /// `Protected`, so a write or a delete keeps the protected finding. A
    /// guard that judges a read asks this where `place` is `Protected`, so
    /// the read keeps the secret's. A guard may also ask it first, to give a
    /// read the caller's words where it has words of its own (a name that
    /// looks like a secret).
    ///
    /// A key or a credential of core's own under a path the caller protects
    /// is `Protected` to `place` too, for the same reason. An example is
    /// `~/.ssh/id_rsa`, with `~/.ssh` protected. This gives its words (`your
    /// SSH keys`), so a read of it is a read of the key.
    ///
    /// The path is read literally: a wildcard is a character of the name. So
    /// `app/[id]/secret.json` is the secret named at that path. And `.e*` is a
    /// file named `.e*`, not the `.env` it can pick. What a pattern can pick is
    /// [`picks_secret`](Self::picks_secret)'s to say. It is `None` for a path
    /// the caller named no secret at, a device and a dynamic path.
    ///
    /// ```
    /// use milo_guards_core::{Flavour, Paths, Place, Protected, Resolver, Secret, Spelling};
    ///
    /// let paths = Paths::new("/home/me/work/app", "/home/me", ["/home/me/work/app"])
    ///     .with_protected([Protected::file("/home/me/work/app/.env", "the agent's settings")])
    ///     .with_secrets([Secret::file("/home/me/work/app/.env", "the project's environment file")]);
    /// let resolver = Resolver::new(&paths);
    /// let env = Spelling::Plain(".env");
    /// assert_eq!(resolver.place(env, Flavour::Posix), Place::Protected("the agent's settings".into()));
    /// assert_eq!(
    ///     resolver.named_secret(env, Flavour::Posix).as_deref(),
    ///     Some("the project's environment file")
    /// );
    /// assert_eq!(resolver.named_secret(Spelling::Plain("src/main.rs"), Flavour::Posix), None);
    /// ```
    #[must_use]
    pub fn named_secret(&self, path: Spelling<'_>, flavour: Flavour) -> Option<Cow<'static, str>> {
        self.named_literally(path, flavour)
            .or_else(|| self.protected_secret(path, flavour))
    }

    /// Returns the words of core's own key or credential that `path` is.
    ///
    /// The path is under a protected path.
    ///
    /// The `path` is read literally. The words are what `judge` would call it
    /// were it not protected (see [`named_secret`](Self::named_secret)).
    pub(super) fn protected_secret(
        &self,
        path: Spelling<'_>,
        flavour: Flavour,
    ) -> Option<Cow<'static, str>> {
        if self.protected.is_empty() {
            return None;
        }
        self.literal(path, flavour).iter().find_map(|loc| {
            let stripped = loc.stripped();
            let strip = stripped.as_ref().unwrap_or(loc);
            if !self.protected.iter().any(|file| below(strip, &file.loc)) {
                return None;
            }
            match self.judge_plain(loc, strip, flavour) {
                Place::Sensitive(words, Sensitivity::Secret) => Some(words),
                Place::Sensitive(_, Sensitivity::Startup | Sensitivity::History)
                | Place::Inside
                | Place::Temp { .. }
                | Place::Null
                | Place::Session(_)
                | Place::Workspace { .. }
                | Place::Home { .. }
                | Place::Top(_)
                | Place::Protected(_)
                | Place::Registry
                | Place::Disk
                | Place::Outside
                | Place::Unknown => None,
            }
        })
    }

    /// Returns the caller's words for a secret it named that `rest` can name.
    ///
    /// `rest` is a relative path written from a dynamic folder (after `cd
    /// "$x"`). It can name:
    ///
    /// - a secret whose last names `rest` spells or, for a pattern, can pick,
    ///   part for part. `token.json` and `deploy/token.json` both name
    ///   `/home/me/work/repo/deploy/token.json`;
    /// - a named folder `rest` goes below: `keys/signing.pem` for a folder
    ///   `keys`.
    ///
    /// The folder may be anywhere, so the name is not read from it. A name that
    /// does not spell the named path's own last name is not counted
    /// (`signing.pem` alone, for a folder `keys`). The folder would have to be
    /// that folder, which every name could be. The `.` and `..` parts are
    /// applied first. A `..` above the first name is dropped, since the folder
    /// it climbs to is dynamic too. The answer is `None` for a path with a
    /// root, a drive or a `~`, and when no secret is named.
    ///
    /// ```
    /// use milo_guards_core::{Flavour, Paths, Resolver, Secret};
    ///
    /// let paths = Paths::new("/home/me/work/repo", "/home/me", ["/home/me/work/repo"])
    ///     .with_secrets([Secret::file("/home/me/work/repo/deploy/token.json", "the deploy token")]);
    /// let resolver = Resolver::new(&paths);
    /// let named = |rest| resolver.named_secret_in_unknown_folder(rest, Flavour::Posix, false);
    /// assert_eq!(named("token.json").as_deref(), Some("the deploy token"));
    /// assert_eq!(named("deploy/tok*").as_deref(), Some("the deploy token"));
    /// assert_eq!(named("deploy/other.json"), None);
    /// ```
    ///
    /// `hidden` is the dotglob setting, as for [`place_hidden`](Self::place_hidden).
    #[must_use]
    pub fn named_secret_in_unknown_folder(
        &self,
        rest: &str,
        flavour: Flavour,
        hidden: bool,
    ) -> Option<Cow<'static, str>> {
        let dotglob = Dotglob::from(hidden);
        if self.secrets.is_empty()
            || rest.is_empty()
            || rest.starts_with(flavour.separators())
            || rest.starts_with('~')
            || (flavour == Flavour::Windows && drive(rest).is_some())
        {
            return None;
        }
        // `.` and `..` applied. A `..` above the first name climbs out of a
        // dynamic folder, into another one.
        let written: Vec<&str> = rest.split(flavour.separators()).collect();
        let mut names: Vec<&str> = Vec::new();
        for (at, part) in written.iter().enumerate() {
            let part = match flavour {
                Flavour::Windows => windows_name(part, WhichPart::of_index(at, written.len())),
                Flavour::Posix => part,
            };
            match part {
                "" | "." => {}
                ".." => {
                    names.pop();
                }
                part => names.push(part),
            }
        }
        if names.is_empty() {
            return None;
        }
        let dotglob = dotglob.on(flavour);
        self.secrets.iter().find_map(|secret| {
            let NamedPlace {
                loc: entry,
                words,
                is_folder,
            } = secret;
            let windows = entry.windows();
            let spells = |k: usize| {
                let ends = &entry.parts[entry.parts.len() - k..];
                names[..k]
                    .iter()
                    .zip(ends)
                    .all(|(part, name)| named_matches(part, name, flavour, dotglob, windows))
            };
            (1..=names.len().min(entry.parts.len()))
                .any(|k| (k == names.len() || *is_folder) && spells(k))
                .then_some(words.clone())
        })
    }
}
