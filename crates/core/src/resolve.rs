//! Where a path argument resolves, by its spelling alone.
//!
//! It reads POSIX paths (`/home/me`) and Windows ones (`C:\Users\me`,
//! `\\server\share`), whatever the host. Windows paths compare without case,
//! as Windows does. Nothing reads the file system. So a symlink is judged by
//! its own name, unless the caller names it (`Paths::links`, see `land`).
//! And a POSIX spelling of a Windows drive is judged by its own, unless the
//! caller names the mount (`Paths::drive_mounts`, see `mount`).

use crate::Sensitivity;

mod build;
mod device;
mod holds;
mod judge;
mod kernel;
mod land;
mod matching;
mod mount;
mod named;
mod picks;
mod places;
mod queries;
mod reaches;
mod render;
mod sensitive;
mod severity;
mod startup;
mod tables;
mod windows;
#[cfg(any(feature = "__testing", test))]
mod work;

use std::borrow::Cow;
use std::sync::Arc;

pub(crate) use land::{Prepared, MOST_LINKS, MOST_PARTS};
#[cfg(any(feature = "__testing", test))]
pub(crate) use land::{MOST_BUILD, MOST_HOPS, MOST_ROUNDS, MOST_TARGET, PART_BYTES};
pub(crate) use mount::folder_parts;
#[cfg(any(feature = "__testing", test))]
pub(crate) use mount::MOST_WORK;
use mount::{Budget, Mounts};

pub use device::{device, network, parts};
#[cfg(any(feature = "__testing", test))]
pub(crate) use matching::MOST_CLIMBING;
use matching::{fold, is_globstar, same_fold, same_name};
pub use windows::verbatim;
use windows::{short_name, windows_root};
pub(crate) use windows::{windows_name, WhichPart};

/// What macOS links to the root: see [`Loc::firm`].
const MAC_LINKS: [&[&str]; 3] = [
    &["System", "Volumes", "Data"],
    &["Volumes", "Macintosh HD"],
    &["Volumes", "Macintosh HD - Data"],
];

/// How a path is spelled: its separators, and whether it can name a drive.
///
/// It also says whether it can name a share. It follows the system the path
/// will be used on, not the host the guard runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Flavour {
    /// `/` separates, a file name may hold `:` and `\`, and names compare
    /// with case.
    Posix,
    /// `/` and `\` separate, and names compare without case.
    ///
    /// A path can start with a drive letter (`C:`) or a share
    /// (`\\server\share`).
    Windows,
}

impl Flavour {
    /// Returns the characters a path is split at.
    #[must_use]
    pub fn separators(self) -> &'static [char] {
        match self {
            Self::Posix => &['/'],
            Self::Windows => &['/', '\\'],
        }
    }
}

/// What a walk does with a `..` in a path.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Dots {
    /// It climbs to the folder above, as a path's text reads.
    Applied,
    /// It stays where it was written, as the system opens a path.
    ///
    /// What it names depends on the link before it.
    Kept,
}

/// A path as the caller spells it out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Spelling<'a> {
    /// A path as written: absolute, or relative to the working directory.
    Plain(&'a str),
    /// The part of a path below the home directory (`.ssh/id_rsa` for
    /// `~/.ssh/id_rsa`).
    ///
    /// However it starts, it is read from the home directory.
    Home(&'a str),
}

impl<'a> Spelling<'a> {
    fn text(self) -> &'a str {
        match self {
            Self::Plain(text) | Self::Home(text) => text,
        }
    }

    fn with(self, text: &'a str) -> Self {
        match self {
            Self::Plain(_) => Self::Plain(text),
            Self::Home(_) => Self::Home(text),
        }
    }
}

/// A path as a root and its parts, `.` and `..` already applied.
#[derive(Debug, Clone)]
struct Loc {
    root: Root,
    parts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Root {
    /// `/`.
    Unix,
    /// `C:`, upper case.
    Drive(char),
    /// `\\server\share`, lower case.
    Unc(String),
}

impl Root {
    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Unix, Self::Unix) => true,
            (Self::Drive(a), Self::Drive(b)) => a == b,
            (Self::Unc(a), Self::Unc(b)) => a == b,
            _ => false,
        }
    }
}

impl Loc {
    /// Returns the location of `root` itself, with no parts below it.
    fn of_root(root: Root) -> Self {
        Self {
            root,
            parts: Vec::new(),
        }
    }

    fn windows(&self) -> bool {
        !matches!(self.root, Root::Unix)
    }

    /// Whether `self` is `other` or a folder holding it.
    fn holds(&self, other: &Self) -> bool {
        let windows = self.windows();
        self.root.same(&other.root)
            && self.parts.len() <= other.parts.len()
            && self.parts.iter().zip(&other.parts).all(|(a, b)| {
                if windows {
                    a.eq_ignore_ascii_case(b)
                } else {
                    a == b
                }
            })
    }

    fn is(&self, other: &Self) -> bool {
        self.parts.len() == other.parts.len() && self.holds(other)
    }

    /// Returns a string that is the same for two paths that name the same file.
    ///
    /// It is for matching a script a line both writes and runs.
    fn key(&self) -> String {
        let root = match &self.root {
            Root::Unix => "/".to_string(),
            Root::Drive(letter) => format!("{letter}:"),
            Root::Unc(share) => format!("//{share}"),
        };
        let parts = if self.windows() {
            self.parts
                .iter()
                .map(|part| part.to_ascii_lowercase())
                .collect::<Vec<_>>()
                .join("/")
        } else {
            self.parts.join("/")
        };
        format!("{root}|{parts}")
    }

    /// Returns the path as text, as the system it is on writes it.
    ///
    /// Examples are `/a/b`, `C:\a\b` and `\\server\share\a`.
    fn render(&self) -> String {
        let (root, separator) = match &self.root {
            Root::Unix => ("/".to_string(), "/"),
            Root::Drive(letter) => (format!("{letter}:\\"), "\\"),
            Root::Unc(share) => (format!("\\\\{}\\", share.replace('/', "\\")), "\\"),
        };
        let text = format!("{root}{}", self.parts.join(separator));
        // A share with nothing below it is written without a closing
        // separator; a drive and the root keep theirs.
        if matches!(self.root, Root::Unc(_)) && self.parts.is_empty() {
            text.trim_end_matches('\\').to_string()
        } else {
            text
        }
    }

    fn join(&self, parts: &[&str]) -> Self {
        let mut joined = self.clone();
        joined
            .parts
            .extend(parts.iter().map(|part| (*part).to_string()));
        joined
    }

    /// Applies `rest`, split at the separators of `flavour`, to this location.
    fn walk(self, rest: &str, flavour: Flavour) -> Self {
        self.walk_dots(rest, flavour, Dots::Applied)
    }

    /// Applies `rest` like [`walk`](Self::walk), but with [`Dots::Kept`] a
    /// `..` is not applied.
    ///
    /// The `..` stays in the parts where it was written. What it names depends
    /// on the link before it, which only the disk can say. Above the root
    /// there is nothing to climb to, so a `..` there is dropped either way.
    fn walk_dots(mut self, rest: &str, flavour: Flavour, dots: Dots) -> Self {
        let names: Vec<&str> = rest.split(flavour.separators()).collect();
        for (at, part) in names.iter().enumerate() {
            let part = if flavour == Flavour::Windows {
                windows_name(part, WhichPart::of_index(at, names.len()))
            } else {
                part
            };
            match part {
                "" | "." => {}
                ".." if dots == Dots::Kept && !self.parts.is_empty() => {
                    self.parts.push("..".to_string());
                }
                ".." => {
                    self.parts.pop();
                }
                part => self.parts.push(part.to_string()),
            }
        }
        self
    }

    /// Returns an absolute directory as the caller passed it.
    fn absolute(text: &str) -> Self {
        if let Some((root, rest)) = windows_root(text) {
            return Self::of_root(root).walk(rest, Flavour::Windows);
        }
        Self::of_root(Root::Unix).walk(text, Flavour::Posix)
    }

    /// Returns what macOS names the root and the data volume by.
    ///
    /// The data volume is also mounted at `/System/Volumes/Data`. The boot
    /// volume is linked at `/Volumes/<its name>`, and the data volume at
    /// `/Volumes/<its name> - Data`. So `/System/Volumes/Data/Users/me` and
    /// `/Volumes/Macintosh HD/Users/me` are `/Users/me`. The leading parts
    /// are dropped, as often as they come, however the path was spelled.
    /// Every path is made absolute first: `~` and `..` applied, the working
    /// directory prepended. Names compare as a Mac's file system does, by
    /// the widest fold (`/Syſtem/Volumes/Data` is `/System/Volumes/Data`
    /// there).
    ///
    /// Everything that fails closed when it matches too much looks a path up
    /// with the links dropped, on every system. These are the home directories,
    /// the secrets and protected paths. The workspace and the temporary folders
    /// do so only on a Mac, where they are links. Elsewhere the paths do not
    /// exist, and matching them would make a path that creates folders look
    /// inside the workspace.
    fn firm(mut self) -> Self {
        while let Some(link) = self.link() {
            self.parts.drain(..link);
        }
        self
    }

    /// Returns how many leading parts are one of the links.
    fn link(&self) -> Option<usize> {
        if !matches!(self.root, Root::Unix) {
            return None;
        }
        MAC_LINKS
            .iter()
            .find(|link| {
                link.len() <= self.parts.len()
                    && self
                        .parts
                        .iter()
                        .zip(**link)
                        .all(|(part, name)| same_fold(part, name))
            })
            .map(|link| link.len())
    }

    /// Returns this location with the links dropped, or `None` when it has
    /// none.
    fn stripped(&self) -> Option<Self> {
        self.link().map(|_| self.clone().firm())
    }

    /// Returns the other spelling a protected path or a named secret is looked
    /// up by.
    ///
    /// The path is already [`firm`](Self::firm).
    ///
    /// It is for one under `/tmp`, `/var` or `/etc`: the other side of the
    /// link a Mac makes from the root into `/private`. `/tmp/x` and
    /// `/private/tmp/x` are one file there. Each spelling is an entry of its
    /// own, so a path is judged as spelled. A pattern can pick either
    /// (`/private/*/x`, `/priv*/tmp/x`). Only those lookups read it, where
    /// matching too much fails closed. Core's own secrets are listed under
    /// both spellings, and a workspace or a temporary folder keeps its own.
    /// `None` for any other path.
    fn other_spelling(&self) -> Option<Self> {
        if !matches!(self.root, Root::Unix) {
            return None;
        }
        let linked = |name: &String| {
            name.len() == 3
                && ["tmp", "var", "etc"]
                    .iter()
                    .any(|linked| name.eq_ignore_ascii_case(linked))
        };
        match self.parts.as_slice() {
            [private, under, ..] if linked(under) && same_fold(private, "private") => Some(Self {
                root: Root::Unix,
                parts: self.parts[1..].to_vec(),
            }),
            [under, ..] if linked(under) => {
                let mut parts = Vec::with_capacity(self.parts.len() + 1);
                parts.push("private".to_string());
                parts.extend(self.parts.iter().cloned());
                Some(Self {
                    root: Root::Unix,
                    parts,
                })
            }
            _ => None,
        }
    }
}

/// Whether `home` is a Mac's home directory.
///
/// The path `home` is already [`firm`](Loc::firm). It is a Mac's when it is
/// under `/Users`, or it is the root user's, `/var/root` or
/// `/private/var/root`.
fn is_mac(home: &Loc) -> bool {
    matches!(home.root, Root::Unix)
        && match home.parts.iter().map(String::as_str).collect::<Vec<_>>()[..] {
            [users, ..] if users.eq_ignore_ascii_case("Users") => true,
            [var, root] => var.eq_ignore_ascii_case("var") && root.eq_ignore_ascii_case("root"),
            [private, var, root] => {
                private.eq_ignore_ascii_case("private")
                    && var.eq_ignore_ascii_case("var")
                    && root.eq_ignore_ascii_case("root")
            }
            _ => false,
        }
}

/// How a path is touched, for what a write to it can be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Writes {
    /// Not written: a read, a delete, or anything else.
    No,
    /// Written: only the place itself.
    To,
    /// Written, and anything below it can be replaced (a recursive copy).
    Below,
}

/// How a harmless folder that holds a protected path is judged.
///
/// It is judged as that path for a read of the folder or a delete of it. For
/// a write into the folder, only a path the protected one is under is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Holding {
    /// The folder is judged as the protected path it holds.
    Judged,
    /// The folder is judged by where it is.
    Ignored,
}

impl Holding {
    fn is_judged(self) -> bool {
        self == Self::Judged
    }
}

/// Whether a path that ends at a link goes through it or is the link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Follow {
    /// Read through the link: a read, a write.
    Through,
    /// The link itself: a delete, a move.
    Link,
}

/// How much of what a path names is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Depth {
    /// Everything below it too (a recursive search, a listing of every name).
    Deep,
    /// Only what the path names: a folder is not opened.
    Shallow,
}

impl From<bool> for Depth {
    fn from(deep: bool) -> Self {
        if deep {
            Self::Deep
        } else {
            Self::Shallow
        }
    }
}

impl Depth {
    fn is_deep(self) -> bool {
        self == Self::Deep
    }
}

/// How a path is touched, for judging it.
#[derive(Debug, Clone, Copy)]
struct Touch {
    holding: Holding,
    writes: Writes,
    follow: Follow,
}

/// A workspace folder, and whether it is itself inside something sensitive.
///
/// An example is a workspace in `~/.docker/x`. There the folder's own paths
/// stay the agent's.
#[derive(Debug, Clone)]
struct Workspace {
    /// Where it lands (see `mount`), which paths are compared with.
    loc: Loc,
    /// As the caller spelled it, which is what a guard is handed back.
    spelled: Loc,
    in_sensitive: bool,
    /// Whether a sensitive place can be inside it.
    ///
    /// It can when the workspace is the home directory, or a folder holding
    /// one. Only then is a path in it looked up in the sensitive places.
    holds_sensitive: bool,
}

/// A path cut at its first wildcard part (see [`Resolver::cuts`]).
#[derive(Debug, Clone)]
struct Cut {
    /// Where the path lands, up to its first wildcard part.
    loc: Loc,
    /// The text of each part from the first wildcard part on, for a pattern.
    tail: Option<Vec<String>>,
    /// Whether a link the caller named moved it.
    moved: bool,
    /// The link a path with no wildcard ends at, if any (see `land`).
    itself: Option<Loc>,
    /// Whether it is a name a link lends the place (see `Landed::lent`).
    ///
    /// Such a name counts only for what it means by name.
    lent: bool,
}

/// Whether a path written from the working directory can be a secret (see
/// [`Resolver::cwd_is_clear`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CwdClear {
    /// No: the workspace it is in holds no secret.
    Clear,
    /// Only one the caller named: it holds no secret of core's own.
    ButForNamed,
    /// It may hold any secret, core's own or one the caller named.
    No,
}

/// A sensitive place as the resolver keeps it.
#[derive(Debug, Clone)]
struct SensitivePlace {
    /// Where it is.
    loc: Loc,
    /// What it is, in a few words.
    words: Cow<'static, str>,
    /// How sensitive it is.
    kind: Sensitivity,
}

/// A path the caller named, protected or a secret, as the resolver keeps it.
#[derive(Debug, Clone)]
struct NamedPlace {
    /// Where it is.
    loc: Loc,
    /// What it is, in a few words.
    words: Cow<'static, str>,
    /// Whether it is a folder.
    is_folder: bool,
}

/// Judges paths against the caller's directories.
#[derive(Debug, Clone)]
pub struct Resolver {
    /// The working directory as the caller spelled it.
    ///
    /// A path is walked from it, and lands where `mount` says.
    cwd: Loc,
    /// Whether this is a Mac: see [`Loc::firm`].
    mac: bool,
    /// The home directory where it lands, which paths are compared with.
    home: Loc,
    /// The home directory as the caller spelled it.
    ///
    /// A `~` path is walked from it, and it says how the machine spells its
    /// paths.
    spelled_home: Loc,
    /// Where the user's Windows home directory lands, on a machine whose own is
    /// not.
    ///
    /// That machine is WSL. The folder is a home directory too.
    windows_home: Option<Loc>,
    /// The folders drives are mounted in (see `mount`).
    tree: Mounts,
    /// The links the caller has resolved (see `land`), when it names any.
    links: Option<Arc<Prepared>>,
    /// Whether any mount or link is named.
    ///
    /// Without one, a path lands where its spelling says, as it always has.
    landing: bool,
    /// The work this resolver's walks may still spend (see `mount`).
    budget: Budget,
    /// The drives a pattern in a mount is read as picking.
    ///
    /// They are where a Windows home and the system keep what core knows of.
    letters: Vec<char>,
    /// On Windows, each drive mount's folder, on the root a POSIX `/` is read
    /// on.
    ///
    /// A relative POSIX path that climbs above its drive's root is in it. Git
    /// Bash's `..` from `C:\` is `/`.
    mounts: Vec<Loc>,
    workspaces: Vec<Workspace>,
    temps: Vec<Loc>,
    /// What is sensitive under this home directory, and the system's own
    /// secrets.
    ///
    /// The system's secrets are kept by their full place.
    sensitive: Vec<SensitivePlace>,
    /// The folders whose entries are users' home directories.
    ///
    /// They are the one holding this home directory, and the places systems
    /// keep them (`/home`, `/Users`, `C:\Users`), whatever this user's own home
    /// is.
    neighbours: Vec<Loc>,
    /// The root user's home directory.
    root_homes: Vec<Loc>,
    /// Each protected path.
    protected: Vec<NamedPlace>,
    /// Each path the caller named a secret (`Paths::secrets`).
    secrets: Vec<NamedPlace>,
    system: Vec<Loc>,
    /// Whether the working directory is in a clear workspace folder.
    ///
    /// A clear folder holds no sensitive place, and is not the kernel's. See
    /// [`Resolver::cwd_is_clear`] and [`Resolver::cwd_is_clear_but_for_named`].
    cwd_clear: CwdClear,
    /// Whether a protected or a named path holds a wildcard character.
    ///
    /// A wildcard character is a `[`, a `*` or a `?`.
    ///
    /// A pattern part spelled out may be such a name (see
    /// [`named_matches`]). Without one a part is read as a pattern only,
    /// which gives the same answer.
    wild_names: bool,
}

/// Returns the path `text` as `path` is spelled, from another text.
fn respell<'b>(path: Spelling<'_>, text: &'b str) -> Spelling<'b> {
    match path {
        Spelling::Plain(_) => Spelling::Plain(text),
        Spelling::Home(_) => Spelling::Home(text),
    }
}

/// Whether `spelled` is a protected path or under it.
fn below(spelled: &Loc, protected: &Loc) -> bool {
    protected.parts.len() <= spelled.parts.len() && lead(spelled, protected)
}

/// Whether `spelled` is a protected path or a folder holding it.
fn above(spelled: &Loc, protected: &Loc) -> bool {
    spelled.parts.len() <= protected.parts.len() && lead(spelled, protected)
}

/// Whether the parts of the shorter of the two name the same as the other's.
fn lead(spelled: &Loc, protected: &Loc) -> bool {
    let windows = spelled.windows();
    spelled.root.same(&protected.root)
        && spelled
            .parts
            .iter()
            .zip(&protected.parts)
            .all(|(spelled, name)| same_name(spelled, name, windows))
}

#[cfg(test)]
mod tests;
