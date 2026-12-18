//! Where the code is, and where each path it names lands from there.
//!
//! The code is in one directory. A move that may have failed may have left it
//! in others.

use super::{
    Arg, Cow, Dir, Flavour, Here, Judge, Place, Resolver, Spelling, CMD_SPECIAL, MAX_ACT_BYTES,
    MAX_ELSEWHERE, MAX_JOINED, WILDCARD_MATCHES_DOT,
};

/// How an act uses a path, which decides where the path lands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PathUse {
    /// The act writes into the file at the path.
    WriteInto,
    /// The act touches the path as an item.
    ///
    /// It reads the path, links to it, or changes its mode.
    Item,
}

impl Judge {
    pub(super) fn windows(&self) -> bool {
        self.flavour == Flavour::Windows
    }

    /// Whether `text`, a path as the code spells it, is rooted.
    ///
    /// A rooted path does not count from where the code is. It is absolute, a
    /// drive's, a share's, or in a home directory.
    pub(super) fn rooted(&self, text: &str) -> bool {
        if text.starts_with('~') || text.starts_with(self.flavour.separators()) {
            return true;
        }
        let mut chars = text.chars();
        self.windows()
            && chars.next().is_some_and(|c| c.is_ascii_alphabetic())
            && chars.next() == Some(':')
    }

    /// Returns the path `text` from where the code starts.
    ///
    /// The code is in the directory `dir`.
    ///
    /// It is `None` in these cases, and the path is then dynamic:
    ///
    /// - it counts from a dynamic directory;
    /// - it is longer than [`MAX_JOINED`];
    /// - the act being judged has joined [`MAX_ACT_BYTES`].
    pub(super) fn joined_from(&self, dir: &Dir, text: &str) -> Option<String> {
        let joined = if self.rooted(text) {
            text.to_string()
        } else {
            match dir {
                Dir::Start => text.to_string(),
                Dir::At(dir) => format!("{}/{text}", dir.trim_end_matches(['/', '\\'])),
                Dir::Unknown => return None,
            }
        };
        let spent = self.act_bytes.get() + joined.len();
        if joined.len() > MAX_JOINED || spent > MAX_ACT_BYTES {
            return None;
        }
        self.act_bytes.set(spent);
        self.joined_bytes
            .set(self.joined_bytes.get() + joined.len());
        Some(joined)
    }

    pub(super) fn joined(&self, text: &str) -> Option<String> {
        self.joined_from(&self.here.dir, text)
    }

    /// Returns the text of a path the code gives whole, from where the code
    /// starts.
    pub(super) fn known(&self, arg: &Arg) -> Option<String> {
        self.joined(arg.known()?)
    }

    /// Returns a path's text as the resolver reads it.
    ///
    /// On Windows, the NT prefix `\??\` is the object namespace a file API
    /// opens the rest in, as `\\?\` is. So `\??\C:\x` is `C:\x`,
    /// `\??\PhysicalDrive0` a disk, and `\??\UNC\…` a share, which the
    /// resolver places.
    pub(super) fn normal<'t>(&self, text: &'t str) -> Cow<'t, str> {
        if self.windows() {
            if let Some(rest) = text
                .strip_prefix("\\??\\")
                .or_else(|| text.strip_prefix("/??/"))
            {
                return Cow::Owned(format!("\\\\?\\{rest}"));
            }
        }
        Cow::Borrowed(text)
    }

    /// Returns a path's spelling as the resolver takes it.
    ///
    /// The text is already read as the resolver reads it ([`Self::normal`]).
    /// Here `~` and `~/…` are the home directory, as a shell reads them and as
    /// the reader gives them. The caller's own home directory spelled with its
    /// name (`~me/x`) is the home directory too. It is `None` for another
    /// user's home directory (`~alice`), which the spelling does not place.
    pub(super) fn spelling<'t>(&self, text: &'t str) -> Option<Spelling<'t>> {
        match text.strip_prefix('~') {
            Some(rest) if rest.is_empty() || rest.starts_with(self.flavour.separators()) => {
                Some(Spelling::Home(rest))
            }
            Some(user) => {
                let (name, _) = user
                    .split_once(self.flavour.separators())
                    .unwrap_or((user, ""));
                (self.homes(text).is_some() && self.resolver.is_own_name(name))
                    .then(|| Spelling::Home(&user[name.len()..]))
            }
            None => Some(Spelling::Plain(text)),
        }
    }

    /// Returns where the path `text` lands, used as `path_use` says.
    pub(super) fn place_of(&self, text: &str, path_use: PathUse) -> Place {
        let place = |spelling: Spelling<'_>| match path_use {
            PathUse::WriteInto => {
                self.resolver
                    .place_into(spelling, self.flavour, WILDCARD_MATCHES_DOT)
            }
            PathUse::Item => self.resolver.place(spelling, self.flavour),
        };
        let text = self.normal(text);
        match self.spelling(&text) {
            Some(spelling) => place(spelling),
            None => self.other_home(&text, place),
        }
    }

    /// Returns where `arg` lands, for an act on the name itself (a delete, a
    /// move).
    ///
    /// A path that ends at a link the caller named is the link, not what it
    /// points to. It is what the link points to when a trailing separator
    /// goes through the link.
    pub(super) fn place_name(&self, arg: &Arg) -> Place {
        let Some(text) = self.known(arg) else {
            return Place::Unknown;
        };
        if text.ends_with(['/', '\\']) {
            return self.place_of(&text, PathUse::Item);
        }
        let text = self.normal(&text);
        let place = |spelling: Spelling<'_>| {
            self.resolver
                .place_name(spelling, self.flavour, WILDCARD_MATCHES_DOT)
        };
        match self.spelling(&text) {
            Some(spelling) => place(spelling),
            None => self.other_home(&text, place),
        }
    }

    /// Returns where `text`, another user's home directory (`~alice/x`), lands.
    ///
    /// It is the place it is at the most serious of the folders it may be
    /// (see [`Self::homes`]), as `place` gives each. If none is more than
    /// that, it is a path beyond the workspace, since the home of another
    /// user is never the workspace's own. It is `Unknown` for a word that is
    /// not one.
    pub(super) fn other_home(&self, text: &str, place: impl Fn(Spelling<'_>) -> Place) -> Place {
        let Some(homes) = self.homes(text) else {
            return Place::Unknown;
        };
        Resolver::most_serious_beyond(homes.iter().map(|home| place(Spelling::Plain(home))))
    }

    /// Returns where `arg` lands, used as `path_use` says.
    pub(super) fn place(&self, arg: &Arg, path_use: PathUse) -> Place {
        match self.known(arg) {
            Some(text) => self.place_of(&text, path_use),
            None => Place::Unknown,
        }
    }

    /// Returns `dir` after a move to `target`.
    ///
    /// A directory spelled longer than [`MAX_JOINED`] is dynamic.
    pub(super) fn moved(&self, dir: &Dir, target: &Arg) -> Dir {
        let moved = match target.known() {
            Some(text) if self.rooted(text) => text.to_string(),
            Some(text) => match dir {
                Dir::Start => text.to_string(),
                Dir::At(dir) => format!("{}/{text}", dir.trim_end_matches(['/', '\\'])),
                Dir::Unknown => return Dir::Unknown,
            },
            None => return Dir::Unknown,
        };
        if moved.len() > MAX_JOINED {
            Dir::Unknown
        } else {
            Dir::At(moved)
        }
    }

    /// Notes that the code moves to `target`.
    ///
    /// The move may fail, since a `chdir` raises an error the code may catch.
    /// It then leaves the code where it was, or in any folder an earlier such
    /// move left it in. Those folders are kept as the shell guard keeps them
    /// for a `cd`: each once and not the one it moved to, at most
    /// [`MAX_ELSEWHERE`]. Past that, and from then on, the code is anywhere.
    ///
    /// A move that only goes up does not fail to the shell guard. In code it
    /// never comes here, since a `..` makes the code anywhere already (see
    /// [`Self::places`]).
    pub(super) fn cd(&mut self, target: &Arg) {
        let dir = self.moved(&self.here.dir, target);
        let mut folders: Vec<Dir> = self
            .here
            .stayed
            .iter()
            .map(|folder| self.moved(folder, target))
            .collect();
        folders.push(self.here.dir.clone());
        folders.extend(self.here.stayed.iter().cloned());
        let mut stayed: Vec<Dir> = Vec::new();
        for folder in folders {
            if folder != dir && !stayed.contains(&folder) {
                stayed.push(folder);
            }
        }
        let mut adrift = self.here.adrift;
        if adrift || stayed.len() > MAX_ELSEWHERE {
            adrift = true;
            stayed.clear();
        }
        self.here = Here {
            dir,
            stayed,
            adrift,
        };
    }

    /// Returns the folders a move that may have failed left the code in, each
    /// once.
    ///
    /// The folder the code is in is left out. Once there were too many to keep,
    /// one dynamic folder is there instead.
    pub(super) fn moved_off(&self) -> Vec<Dir> {
        let mut folders: Vec<Dir> = Vec::new();
        for folder in &self.here.stayed {
            if *folder != self.here.dir && !folders.contains(folder) {
                folders.push(folder.clone());
            }
        }
        if self.here.adrift && self.here.dir != Dir::Unknown && !folders.contains(&Dir::Unknown) {
            folders.push(Dir::Unknown);
        }
        folders
    }
}

/// Returns the word `text` as Windows joins it into a command line.
///
/// This is how `list2cmdline` joins one word of a list.
///
/// It is as it is, or double-quoted when it holds a space or a tab or is
/// empty. It is `None` when:
///
/// - cmd, which may read the joined line, reads a character of it as its
///   own ([`CMD_SPECIAL`]);
/// - it holds a control character;
/// - it is quoted and ends in a backslash, which the C runtime reads as
///   escaping the quote.
pub(super) fn windows_joined(text: &str) -> Option<String> {
    if text.contains(CMD_SPECIAL) || text.chars().any(char::is_control) {
        return None;
    }
    if text.is_empty() {
        return Some("\"\"".to_string());
    }
    if !text.contains([' ', '\t']) {
        return Some(text.to_string());
    }
    (!text.ends_with('\\')).then(|| format!("\"{text}\""))
}

/// Returns the name a Windows path names, with streams and trailing spaces cut.
///
/// Windows takes off the streams, and the spaces and dots that end a part.
///
/// So `id_rsa::$DATA` is `id_rsa`, and `.ssh \id_rsa` is `.ssh\id_rsa`. It
/// is `None` when there is nothing to take off.
pub(super) fn without_streams(text: &str) -> Option<String> {
    let mut changed = false;
    let parts: Vec<&str> = text
        .split(['/', '\\'])
        .map(|part| {
            let drive = part.len() == 2 && part.ends_with(':');
            let name = if drive {
                part
            } else {
                part.split(':').next().unwrap_or(part)
            };
            let name = if matches!(name, "." | "..") {
                name
            } else {
                name.trim_end_matches([' ', '.'])
            };
            changed |= name.len() != part.len();
            name
        })
        .collect();
    changed.then(|| parts.join("\\"))
}
