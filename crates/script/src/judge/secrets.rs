//! Whether a path the code reads is a key or a credential, or holds one.
//!
//! It checks core's secrets, the ones the caller named, and what a link lands
//! on.

use super::directories::{without_streams, PathUse};
use super::{
    Arg, Cow, Dir, Judge, Place, Sensitivity, Spelling, TopKind, A_DISK_AND_ITS_KEYS,
    WILDCARD_MATCHES_DOT,
};

impl Judge {
    /// Returns the words of the key or credential a read of `arg` reads.
    ///
    /// A path known only in part reads in the folder it is known to be in.
    pub(super) fn secret(&self, arg: &Arg) -> Option<Cow<'static, str>> {
        let text = match arg {
            Arg::Known(text) => text,
            Arg::Below { folder, .. } => folder,
            Arg::Unknown(_) => return None,
        };
        // Python and JavaScript do not expand a `~`: `open('~/x')` opens
        // `./~/x`. The path is read as the home directory's too
        // (`os.path.expanduser` gives the same text), so each is judged.
        self.secret_of(text).or_else(|| {
            text.starts_with('~')
                .then(|| self.secret_of(&format!("./{text}")))
                .flatten()
        })
    }

    /// Returns the words of the key or credential a read of the path `text`
    /// reads.
    pub(super) fn secret_of(&self, text: &str) -> Option<Cow<'static, str>> {
        // From a dynamic directory, a name may be one in the home directory,
        // which that directory may be. Or it may be one the caller named,
        // wherever it is.
        if self.here.dir == Dir::Unknown && !self.rooted(text) {
            return self.secret_in_unknown_folder(text);
        }
        // A path past the join bounds is read as from a dynamic folder.
        let Some(joined) = self.joined(text) else {
            return if self.rooted(text) {
                None
            } else {
                self.secret_in_unknown_folder(text)
            };
        };
        let joined = self.normal(&joined);
        // Another user's home directory, wherever a system keeps one.
        if let Some(homes) = self.homes(&joined) {
            return homes
                .iter()
                .find_map(|home| self.secret_at(Spelling::Plain(home), home));
        }
        self.secret_at(self.spelling(&joined)?, &joined)
    }

    /// Returns the key or credential a relative `text` names from a dynamic
    /// folder.
    ///
    /// It may be one in the home directory, which that folder may be. Or it
    /// may be one the caller named, wherever it is.
    pub(super) fn secret_in_unknown_folder(&self, text: &str) -> Option<Cow<'static, str>> {
        let climbs = text
            .split(self.flavour.separators())
            .any(|part| part == "..");
        let home = (!climbs).then(|| self.secret_at(Spelling::Home(text), text));
        home.flatten().or_else(|| {
            self.resolver
                .named_secret_in_unknown_folder(text, self.flavour, WILDCARD_MATCHES_DOT)
        })
    }

    /// Returns the paths `~alice/rest` can be, as the shell guard reads it.
    ///
    /// It can be the user's home directory under the folders systems keep
    /// them in (`/home`, `/Users`, `C:\Users`), or the root user's (`/root`,
    /// `/var/root`). It is `None` for a path that is not in another user's
    /// home directory.
    pub(super) fn homes(&self, text: &str) -> Option<Vec<String>> {
        let user = text.strip_prefix('~')?;
        let (name, rest) = user
            .split_once(self.flavour.separators())
            .unwrap_or((user, ""));
        if name.is_empty()
            || name == "-"
            || !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
        {
            return None;
        }
        let folders = if self.windows() {
            vec![format!(r"C:\Users\{name}")]
        } else {
            let mut folders = vec![format!("/home/{name}"), format!("/Users/{name}")];
            if name == "root" {
                folders.extend(["/root".to_string(), "/var/root".to_string()]);
            }
            folders
        };
        Some(
            folders
                .into_iter()
                .map(|folder| format!("{folder}/{rest}"))
                .collect(),
        )
    }

    /// Returns the words of the key or credential at `spelling` (spelled
    /// `text`).
    pub(super) fn secret_at(
        &self,
        spelling: Spelling<'_>,
        text: &str,
    ) -> Option<Cow<'static, str>> {
        let place = self.resolver.place(spelling, self.flavour);
        match place {
            Place::Sensitive(words, Sensitivity::Secret) => return Some(words),
            Place::Disk => return Some(Cow::Borrowed(A_DISK_AND_ITS_KEYS)),
            // A path the caller named both protected and secret is protected
            // to core; a read of it reads the secret.
            Place::Protected(_) => {
                if let Some(words) = self.resolver.named_secret(spelling, self.flavour) {
                    return Some(words);
                }
            }
            // A Windows name the spelling does not settle is read for the file
            // it is a name of. Such a name is a stream such as `id_rsa::$DATA`,
            // or a part that ends in a space or a dot.
            Place::Unknown | Place::Outside if self.windows() => {
                if let Some(named) = without_streams(text) {
                    let words = self
                        .spelling(&named)
                        .and_then(|spelling| self.secret_at(spelling, &named));
                    if words.is_some() {
                        return words;
                    }
                }
            }
            Place::Unknown
            | Place::Outside
            | Place::Inside
            | Place::Temp { .. }
            | Place::Null
            | Place::Session(_)
            | Place::Workspace { .. }
            | Place::Home { .. }
            | Place::Top(_)
            | Place::Sensitive(..)
            | Place::Registry => {}
        }
        self.resolver
            .picks_secret(spelling, self.flavour, WILDCARD_MATCHES_DOT)
            .or_else(|| {
                // What the kernel serves is not in the workspace, a temporary
                // folder or the home directory.
                if matches!(place, Place::Top(_) | Place::Outside | Place::Null) {
                    self.resolver
                        .kernel(spelling, self.flavour)
                        .map(Cow::Borrowed)
                } else {
                    None
                }
            })
    }

    /// Returns the words of the home folder, or one holding it, that `arg`
    /// reads deep.
    ///
    /// The read is of `arg` and everything below it.
    pub(super) fn holder(&self, arg: &Arg) -> Option<Cow<'static, str>> {
        let holds = |place: Place| {
            matches!(place, Place::Home { .. } | Place::Top(TopKind::DiskRoot))
                .then(|| place.into_words())
        };
        // Another user's home directory, wherever a system keeps one.
        if let Some(homes) = self.known(arg).and_then(|text| self.homes(&text)) {
            return homes
                .iter()
                .find_map(|home| holds(self.place_of(home, PathUse::Item)));
        }
        holds(self.place(arg, PathUse::Item)).or_else(|| {
            // A folder that holds a link the caller named holds what the
            // link lands on, for a reader that follows the links it meets.
            let known = self.known(arg)?;
            let text = self.normal(&known).into_owned();
            let spelling = self.spelling(&text)?;
            self.resolver.linked_holder(spelling, self.flavour)
        })
    }

    /// Whether `arg` is lost: the resolver cannot follow it.
    ///
    /// It goes through more links than any system follows, through a link the
    /// caller could not read, or past the work one call may spend.
    pub(super) fn lost(&self, arg: &Arg) -> bool {
        let Some(text) = self.known(arg) else {
            return false;
        };
        let text = self.normal(&text);
        self.spelling(&text)
            .is_some_and(|spelling| self.resolver.lost(spelling, self.flavour))
    }
}
