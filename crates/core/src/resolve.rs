//! Where a path argument resolves, by its spelling alone: POSIX paths
//! (`/home/me`) and Windows ones (`C:\Users\me`, `\\server\share`),
//! whatever the host. Windows paths compare without case, as Windows does.
//! Nothing reads the file system, so a symlink is judged by its own name,
//! unless the caller names it (`Paths::links`, see `land`), and a POSIX
//! spelling of a Windows drive by its own, unless the caller names the mount
//! (`Paths::drive_mounts`, see `mount`).

use std::collections::HashSet;
use std::path::PathBuf;

use crate::spelling::glob::{self, Shape, WILDCARDS};
use crate::{canonical, Paths, Place, ProtectedKind, Sensitivity};

mod land;
mod mount;

use std::sync::Arc;

use land::{Held, Landed};
pub(crate) use land::{Prepared, MOST_LINKS, MOST_PARTS};
#[cfg(any(feature = "__testing", test))]
pub(crate) use land::{MOST_BUILD, MOST_HOPS, MOST_ROUNDS, MOST_TARGET, PART_BYTES};
pub(crate) use mount::{folder_parts, MOST_WORK};
use mount::{Budget, Mounts, Picked};

/// What macOS links to the root: see [`Loc::firm`].
const MAC_LINKS: [&[&str]; 3] = [
    &["System", "Volumes", "Data"],
    &["Volumes", "Macintosh HD"],
    &["Volumes", "Macintosh HD - Data"],
];

/// How a path is spelled: what its separators are, and whether it can name
/// a drive or a share. It follows the system the path will be used on, not
/// the host the guard runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Flavour {
    /// `/` separates, a file name may hold `:` and `\`, and names compare
    /// with case.
    Posix,
    /// `/` and `\` separate, a path can start with a drive letter (`C:`) or
    /// a share (`\\server\share`), and names compare without case.
    Windows,
}

impl Flavour {
    /// The characters a path is split at.
    pub fn separators(self) -> &'static [char] {
        match self {
            Self::Posix => &['/'],
            Self::Windows => &['/', '\\'],
        }
    }
}

/// A path as the caller spells it out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spelling<'a> {
    /// A path as written: absolute, or relative to the working directory.
    Plain(&'a str),
    /// The part of a path below the home directory (`.ssh/id_rsa` for
    /// `~/.ssh/id_rsa`). However it starts, it is read from the home
    /// directory.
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
    fn at(root: Root) -> Self {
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

    /// A string that is the same for two paths that name the same file, for
    /// matching a script a line both writes and runs.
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

    /// The path as text, as the system it is on writes it: `/a/b`, `C:\a\b`,
    /// `\\server\share\a`.
    fn render(&self) -> String {
        let (root, separator) = match &self.root {
            Root::Unix => ("/".to_string(), "/"),
            Root::Drive(letter) => (format!("{letter}:\\"), "\\"),
            Root::Unc(share) => (format!("\\\\{}\\", share.replace('/', "\\")), "\\"),
        };
        let text = format!("{root}{}", self.parts.join(separator));
        // A share with nothing below it is written without a closing
        // separator; a drive and the root keep theirs.
        match (&self.root, self.parts.is_empty()) {
            (Root::Unc(_), true) => text.trim_end_matches('\\').to_string(),
            _ => text,
        }
    }

    fn join(&self, parts: &[&str]) -> Self {
        let mut joined = self.clone();
        joined
            .parts
            .extend(parts.iter().map(|part| (*part).to_string()));
        joined
    }

    /// Apply `rest`, split at the separators of `flavour`, to this location.
    fn walk(self, rest: &str, flavour: Flavour) -> Self {
        self.walk_dots(rest, flavour, false)
    }

    /// Apply `rest` like [`walk`](Self::walk), but with `keep` a `..` is not
    /// applied: it stays in the parts where it was written, because what it
    /// names depends on the link before it, which only the disk can say.
    /// Above the root there is nothing to climb to, so a `..` there is
    /// dropped either way.
    fn walk_dots(mut self, rest: &str, flavour: Flavour, keep: bool) -> Self {
        let names: Vec<&str> = rest.split(flavour.separators()).collect();
        for (at, part) in names.iter().enumerate() {
            let part = if flavour == Flavour::Windows {
                windows_name(part, at + 1 == names.len())
            } else {
                part
            };
            match part {
                "" | "." => {}
                ".." if keep && !self.parts.is_empty() => self.parts.push("..".to_string()),
                ".." => {
                    self.parts.pop();
                }
                part => self.parts.push(part.to_string()),
            }
        }
        self
    }

    /// An absolute directory as the caller passed it.
    fn absolute(text: &str) -> Self {
        if let Some((root, rest)) = windows_root(text) {
            return Self::at(root).walk(rest, Flavour::Windows);
        }
        Self::at(Root::Unix).walk(text, Flavour::Posix)
    }

    /// What macOS names the root and the data volume by. The data volume is
    /// also mounted at `/System/Volumes/Data`, the boot volume is linked at
    /// `/Volumes/<its name>`, and the data volume at `/Volumes/<its name> -
    /// Data`, so `/System/Volumes/Data/Users/me` and
    /// `/Volumes/Macintosh HD/Users/me` are `/Users/me`. The leading parts
    /// are dropped, as often as they come, however the path was spelled:
    /// every path is made absolute first (`~` and `..` applied, the working
    /// directory prepended). Names compare as a Mac's file system does, by
    /// the widest fold (`/Syſtem/Volumes/Data` is `/System/Volumes/Data`
    /// there). Everything that fails closed when it matches too much (the
    /// home directories, the secrets, protected paths) looks a path up with the
    /// links dropped on every system; the workspace and the temporary folders
    /// only on a Mac, where they are links, since elsewhere the paths do not
    /// exist and matching them would make a path that creates folders look
    /// inside the workspace.
    fn firm(mut self) -> Self {
        while let Some(link) = self.link() {
            self.parts.drain(..link);
        }
        self
    }

    /// How many leading parts are one of the links.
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

    /// This location with the links dropped, or `None` when it has none.
    fn stripped(&self) -> Option<Self> {
        self.link().map(|_| self.clone().firm())
    }

    /// The other spelling a protected path or a secret the caller named,
    /// already [`firm`](Self::firm), is looked up by: for one under `/tmp`,
    /// `/var` or `/etc`, the other side of the link a Mac makes from the root
    /// into `/private` (`/tmp/x` and `/private/tmp/x` are one file there).
    /// Each spelling is an entry of its own, so a path is judged as spelled,
    /// and a pattern can pick either (`/private/*/x`, `/priv*/tmp/x`). Only
    /// those lookups read it, where matching too much fails closed; core's
    /// own secrets are listed under both spellings, and a workspace or a
    /// temporary folder keeps its own. `None` for any other path.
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

/// Whether `home` (already [`firm`](Loc::firm)) is a Mac's: under `/Users`, or
/// the root user's, `/var/root` or `/private/var/root`.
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

/// A part of a Windows path as Windows names it. `.` and `..` are read
/// first. The last part then loses every trailing dot and space, so `.git.`
/// and `.git ` are `.git`. A part before it loses one trailing dot only, and
/// a run of dots is a name; a part that still ends in a dot or a space is
/// not one this reads, and [`unreadable_name`] says so.
pub(crate) fn windows_name(part: &str, last: bool) -> &str {
    if matches!(part, "" | "." | "..") {
        part
    } else if last {
        part.trim_end_matches(['.', ' '])
    } else if part.bytes().all(|b| b == b'.') {
        part
    } else {
        part.strip_suffix('.').unwrap_or(part)
    }
}

/// Whether a Windows part is one [`windows_name`] cannot say the name of: it
/// is nothing but dots and spaces (and not `.` or `..`), or a part before the
/// last still ends in a dot or a space once its one trailing dot is gone.
fn unreadable_name(part: &str, last: bool) -> bool {
    if matches!(part, "" | "." | "..") {
        return false;
    }
    part.bytes().all(|b| matches!(b, b'.' | b' '))
        || (!last && part.strip_suffix('.').unwrap_or(part).ends_with([' ', '.']))
}

/// Whether `part` could be the 8.3 short name of `name`, which drops its
/// dots and keeps its first six characters in capitals, then `~` and a number
/// (`AGENT~1` for `.agent`, `SETTIN~1.YAM` for `settings.yaml`), or two
/// characters, four hex digits and `~1` once names collide. Any other
/// `NAME~N` is a plain name.
fn short_name(part: &str, name: &str) -> bool {
    let Some((stem, ext)) = short_stem(name) else {
        return false;
    };
    let Some((head, rest)) = part.split_once('~') else {
        return false;
    };
    let (number, extension) = match rest.split_once('.') {
        Some((number, extension)) => (number, Some(extension)),
        None => (rest, None),
    };
    let hashed = head.len() == 6
        && head.is_char_boundary(2)
        && stem.is_char_boundary(2)
        && head[..2].eq_ignore_ascii_case(&stem[..2])
        && head[2..].bytes().all(|b| b.is_ascii_hexdigit());
    (head.eq_ignore_ascii_case(&stem) || hashed)
        && !number.is_empty()
        && number.bytes().all(|b| b.is_ascii_digit())
        && match (extension, &ext) {
            (None, None) => true,
            (Some(extension), Some(ext)) => extension.eq_ignore_ascii_case(ext),
            _ => false,
        }
}

/// The short name `name` would get, with the number `1`: what a pattern is
/// matched against as well as the name.
fn short_form(name: &str) -> Option<String> {
    let (stem, ext) = short_stem(name)?;
    Some(match ext {
        Some(ext) => format!(
            "{}~1.{}",
            stem.to_ascii_uppercase(),
            ext.to_ascii_uppercase()
        ),
        None => format!("{}~1", stem.to_ascii_uppercase()),
    })
}

/// The first six characters of a name's base without dots, spaces and what a
/// short name leaves out, and its extension cut to three; `None` when
/// nothing is left of the base.
fn short_stem(name: &str) -> Option<(String, Option<String>)> {
    let keep = |text: &str, most: usize| -> String {
        text.chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '$' | '!' | '#'))
            .take(most)
            .collect()
    };
    let (base, ext) = match name.trim_start_matches('.').rsplit_once('.') {
        Some((base, ext)) => (base, Some(keep(ext, 3)).filter(|ext| !ext.is_empty())),
        None => (name.trim_start_matches('.'), None),
    };
    let stem = keep(&base.replace('.', ""), 6);
    (!stem.is_empty()).then_some((stem, ext))
}

/// Whether `part` could be the 8.3 short name of `.git`.
fn short_git(part: &str) -> bool {
    short_name(part, ".git")
}

/// A Windows path with the stream of its last part taken off
/// (`x.txt:stream` is `x.txt`, `.git::$INDEX_ALLOCATION` is `.git`, and
/// `${HOME}:x` is the home folder): a stream is a name of the file, or of
/// the folder, it is a stream of, so it lands where that path does. `None`
/// for a path with no stream on its last part, for a stream of nothing (a
/// part that is no more than the stream), for a path whose name before the
/// stream is a device, and for one with a wildcard before the first colon,
/// which may be a pattern of a provider's drive.
fn without_stream(path: Spelling<'_>, flavour: Flavour) -> Option<String> {
    if flavour != Flavour::Windows {
        return None;
    }
    let text = path.text();
    let rest = match path {
        Spelling::Home(rest) => rest,
        Spelling::Plain(text) => windows_root(text).map_or(text, |(_, rest)| rest),
    };
    let base = text.len() - rest.len();
    let last = rest.rfind(flavour.separators()).map_or(0, |at| at + 1);
    let (name, _) = rest[last..].split_once(':')?;
    // A wildcard before the first colon may be a pattern of a provider's drive
    // (`HKC*:Software`): it is no stream of a file, and not known.
    if rest[..last + name.len()].contains(['*', '?', '[']) {
        return None;
    }
    // A stream of the home folder itself (`~:x`) names nothing before it.
    let home = matches!(path, Spelling::Home(_)) && last == 0;
    let nothing = name.bytes().all(|b| matches!(b, b'.' | b' '));
    if nothing && !(home && name.is_empty()) {
        return None;
    }
    let stripped = format!("{}{name}", &text[..base + last]);
    (device(&stripped, flavour).is_none()).then_some(stripped)
}

/// Whether a Windows path is known only when it runs, because the spelling
/// does not say which name it is: a stream (`x.txt:stream`,
/// `.git::$INDEX_ALLOCATION`, a `:` in a part below the drive or share), or a
/// part [`unreadable_name`] cannot read.
fn known_when_run(path: Spelling<'_>, flavour: Flavour) -> bool {
    if flavour != Flavour::Windows {
        return false;
    }
    let rest = match path {
        Spelling::Home(rest) => rest,
        Spelling::Plain(text) => windows_root(text).map_or(text, |(_, rest)| rest),
    };
    let names: Vec<&str> = rest.split(flavour.separators()).collect();
    names
        .iter()
        .enumerate()
        .any(|(at, part)| part.contains(':') || unreadable_name(part, at + 1 == names.len()))
}

/// `C:` and what follows it, for a path that starts with a drive letter.
fn drive(text: &str) -> Option<(char, &str)> {
    let mut chars = text.chars();
    let letter = chars.next().filter(char::is_ascii_alphabetic)?;
    (chars.next() == Some(':')).then(|| (letter.to_ascii_uppercase(), &text[2..]))
}

/// `\\server\share` (lower case) and what follows it.
fn unc(text: &str) -> Option<(String, &str)> {
    let rest = text
        .strip_prefix("\\\\")
        .or_else(|| text.strip_prefix("//"))?;
    unc_parts(rest)
}

/// What a Windows path starts from: a drive (`C:`), a share
/// (`\\server\share`), or a long path (`\\?\C:\x`, `\\?\UNC\server\share`)
/// read as the drive or the share it names; and what follows it. `None` for
/// a path that starts at none of them, and for a long path that names
/// neither (`\\?\GLOBALROOT\...`, `\\?\Volume{...}\...`), which is a device.
fn windows_root(text: &str) -> Option<(Root, &str)> {
    if let Some(rest) = verbatim(text) {
        if let Some((letter, tail)) = drive(rest) {
            let whole = tail.is_empty() || tail.starts_with(['/', '\\']);
            return whole.then_some((Root::Drive(letter), tail));
        }
        let (kind, tail) = rest.split_once(['/', '\\']).unwrap_or((rest, ""));
        if kind.eq_ignore_ascii_case("unc") {
            let (share, tail) = unc_parts(tail)?;
            return Some((Root::Unc(share), tail));
        }
        return None;
    }
    if let Some((share, rest)) = unc(text) {
        return Some((Root::Unc(share), rest));
    }
    drive(text).map(|(letter, rest)| (Root::Drive(letter), rest))
}

/// The root a share (`server/share`, lower case) is, for a path spelled from
/// it that is not on one of the caller's own shares: the disk itself for an
/// administrative share (see [`share_drive`]), the share otherwise. What
/// `windows_root` gives is always the share as spelled.
fn share_root(share: String) -> Root {
    match share_drive(&share) {
        Some(letter) => Root::Drive(letter),
        None => Root::Unc(share),
    }
}

/// The drive an administrative share is: `C$` on any server is the disk
/// `C:`. The guard does not know this machine's own name, and `localhost`,
/// an address of the loopback, the name the machine has and a DNS name it
/// answers to all reach its disk, so the share of any server may be this
/// machine's: it is read as the disk, and a path past it is judged as that
/// drive's path, as serious as the same path on this machine. `share` is
/// `server/share`; case does not count. `None` for any other share
/// (`\\server\data`, `\\server\CC$`, `IPC$`).
fn share_drive(share: &str) -> Option<char> {
    let (_, share) = share.split_once('/')?;
    let mut chars = share.chars();
    let letter = chars.next().filter(char::is_ascii_alphabetic)?;
    (chars.next() == Some('$') && chars.next().is_none()).then(|| letter.to_ascii_uppercase())
}

/// The share (`server/share`, lower case) `text` is spelled from, directly
/// or as a long path (`\\?\UNC\…`), and the path after it.
fn share_of(text: &str) -> Option<(String, &str)> {
    match verbatim(text) {
        Some(rest) => {
            let (kind, tail) = rest.split_once(['/', '\\']).unwrap_or((rest, ""));
            if !kind.eq_ignore_ascii_case("unc") {
                return None;
            }
            unc_parts(tail)
        }
        None => unc(text),
    }
}

/// Whether `text` is spelled from an administrative share (see
/// [`share_drive`]) on any server: `\\localhost\C$\x`, `\\files\D$\x`,
/// `\\?\UNC\127.0.0.1\C$\x`, and `ADMIN$`.
fn disk_share(text: &str) -> bool {
    share_of(text).is_some_and(|(share, _)| {
        share_drive(&share).is_some()
            || share
                .split_once('/')
                .is_some_and(|(_, name)| name == "admin$")
    })
}

/// The path on the disk that `text`, spelled from an administrative share
/// on any server (the machine's own name is not known), names: the path
/// after a `C$` share on that drive, and the path after an `ADMIN$` share in
/// the Windows folder, which is on `C:`, where Windows keeps it unless it was
/// put elsewhere when it was set up. `None` for any other path.
fn share_disk(text: &str) -> Option<String> {
    let (share, rest) = share_of(text)?;
    if let Some(letter) = share_drive(&share) {
        return Some(format!("{letter}:\\{rest}"));
    }
    let (_, name) = share.split_once('/')?;
    (name == "admin$").then(|| format!("C:\\Windows\\{rest}"))
}

/// What follows `\\?\` (with either kind of separator) when `text` starts
/// with it: the long-path prefix.
#[must_use]
pub fn verbatim(text: &str) -> Option<&str> {
    prefix(text, '?')
}

/// What follows a two-separator prefix and `mark` and one more separator
/// (`\\?\`, `//./`), each separator either kind.
fn prefix(text: &str, mark: char) -> Option<&str> {
    let mut chars = text.chars();
    let sep = |c: Option<char>| c.is_some_and(|c| matches!(c, '/' | '\\'));
    (sep(chars.next()) && sep(chars.next()) && chars.next() == Some(mark) && sep(chars.next()))
        .then_some(chars.as_str())
}

/// `server` and `share` (lower case) and what follows, from the text after
/// the separators of a share: `server\share\x`.
fn unc_parts(rest: &str) -> Option<(String, &str)> {
    let mut parts = rest.splitn(3, ['/', '\\']);
    let server = parts.next().filter(|server| !server.is_empty())?;
    let share = parts.next().unwrap_or_default();
    let tail = parts.next().unwrap_or_default();
    Some((format!("{server}/{share}").to_lowercase(), tail))
}

/// Devices that discard or echo, by their POSIX spelling.
const NULL_DEVICES: [&str; 7] = [
    "/dev/null",
    "/dev/stdout",
    "/dev/stderr",
    "/dev/tty",
    "/dev/zero",
    "/dev/random",
    "/dev/urandom",
];

/// Disk devices under `/dev`, by the start of their names.
const DISK_DEVICES: [&str; 11] = [
    "sd", "hd", "vd", "xvd", "nvme", "mmcblk", "disk", "rdisk", "md", "dm-", "mapper/",
];

/// Files and folders under a home directory whose loss or change hurts, the
/// words a reason calls each by, and what touching it means: a key or a
/// credential (`Secret`), a file that runs or configures what runs later
/// (`Startup`), the repository's history (`History`, which is not here: a
/// workspace's own `.git` is told by its name).
///
/// This lists the places known to hold secrets; it is not a proof that
/// nowhere else does.
const SENSITIVE: [(&[&str], &str, Sensitivity); 60] = [
    (&[".ssh"], "your SSH keys", Sensitivity::Secret),
    (&[".gnupg"], "your GPG keys", Sensitivity::Secret),
    (&[".aws"], "your AWS credentials", Sensitivity::Secret),
    (&[".azure"], "your Azure credentials", Sensitivity::Secret),
    (
        &[".kube"],
        "your Kubernetes credentials",
        Sensitivity::Secret,
    ),
    (&[".docker"], "your Docker credentials", Sensitivity::Secret),
    (&[".netrc"], "your saved logins", Sensitivity::Secret),
    (
        &[".git-credentials"],
        "your git credentials",
        Sensitivity::Secret,
    ),
    (&[".npmrc"], "your npm login", Sensitivity::Secret),
    (&[".pypirc"], "your PyPI login", Sensitivity::Secret),
    (&[".vault-token"], "your Vault login", Sensitivity::Secret),
    (
        &[".oci"],
        "your Oracle Cloud credentials",
        Sensitivity::Secret,
    ),
    (
        &[".password-store"],
        "your saved passwords",
        Sensitivity::Secret,
    ),
    (&[".config", "gh"], "your GitHub login", Sensitivity::Secret),
    (
        &[".config", "gcloud"],
        "your Google Cloud credentials",
        Sensitivity::Secret,
    ),
    (
        &[".config", "git", "credentials"],
        "your git credentials",
        Sensitivity::Secret,
    ),
    (
        &[".cargo", "credentials.toml"],
        "your crates.io login",
        Sensitivity::Secret,
    ),
    (
        &[".cargo", "credentials"],
        "your crates.io login",
        Sensitivity::Secret,
    ),
    (
        &[".local", "share", "keyrings"],
        "your keyrings",
        Sensitivity::Secret,
    ),
    (
        &["Library", "Keychains"],
        "your keychains",
        Sensitivity::Secret,
    ),
    (
        &["AppData", "Roaming", "Microsoft", "Credentials"],
        "your saved Windows logins",
        Sensitivity::Secret,
    ),
    (
        &["AppData", "Local", "Microsoft", "Credentials"],
        "your saved Windows logins",
        Sensitivity::Secret,
    ),
    (
        &["AppData", "Roaming", "Microsoft", "Protect"],
        "your Windows encryption keys",
        Sensitivity::Secret,
    ),
    (
        &["AppData", "Roaming", "GitHub CLI"],
        "your GitHub login",
        Sensitivity::Secret,
    ),
    (
        &["AppData", "Roaming", "gcloud"],
        "your Google Cloud credentials",
        Sensitivity::Secret,
    ),
    (
        &["AppData", "Roaming", "gnupg"],
        "your GPG keys",
        Sensitivity::Secret,
    ),
    (
        &["AppData", "Roaming", "Microsoft", "Vault"],
        "your saved Windows logins",
        Sensitivity::Secret,
    ),
    (
        &["AppData", "Local", "Microsoft", "Vault"],
        "your saved Windows logins",
        Sensitivity::Secret,
    ),
    (
        &[".pgpass"],
        "your saved database logins",
        Sensitivity::Secret,
    ),
    (
        &[".my.cnf"],
        "your saved database logins",
        Sensitivity::Secret,
    ),
    (&[".s3cfg"], "your S3 credentials", Sensitivity::Secret),
    (
        &[".gem", "credentials"],
        "your RubyGems login",
        Sensitivity::Secret,
    ),
    (
        &[".m2", "settings.xml"],
        "your Maven logins",
        Sensitivity::Secret,
    ),
    (
        &[".terraform.d", "credentials.tfrc.json"],
        "your Terraform login",
        Sensitivity::Secret,
    ),
    (
        &[".config", "rclone"],
        "your rclone logins",
        Sensitivity::Secret,
    ),
    (
        &[".config", "op"],
        "your 1Password login",
        Sensitivity::Secret,
    ),
    (
        &[".config", "sops", "age"],
        "your encryption keys",
        Sensitivity::Secret,
    ),
    (
        &[".config", "hub"],
        "your GitHub login",
        Sensitivity::Secret,
    ),
    (&[".gitconfig"], "your git settings", Sensitivity::Startup),
    (
        &[".config", "git", "config"],
        "your git settings",
        Sensitivity::Startup,
    ),
    (
        &[".config", "powershell"],
        "your PowerShell profile",
        Sensitivity::Startup,
    ),
    (
        &[".config", "systemd", "user"],
        "the services your system starts at login",
        Sensitivity::Startup,
    ),
    (
        &["OneDrive", "Documents", "PowerShell"],
        "your PowerShell profile",
        Sensitivity::Startup,
    ),
    (
        &["OneDrive", "Documents", "WindowsPowerShell"],
        "your PowerShell profile",
        Sensitivity::Startup,
    ),
    (&[".bashrc"], "a shell startup file", Sensitivity::Startup),
    (
        &[".bash_profile"],
        "a shell startup file",
        Sensitivity::Startup,
    ),
    (
        &[".bash_login"],
        "a shell startup file",
        Sensitivity::Startup,
    ),
    (
        &[".bash_logout"],
        "a shell startup file",
        Sensitivity::Startup,
    ),
    (&[".zshrc"], "a shell startup file", Sensitivity::Startup),
    (&[".zprofile"], "a shell startup file", Sensitivity::Startup),
    (&[".zshenv"], "a shell startup file", Sensitivity::Startup),
    (&[".zlogin"], "a shell startup file", Sensitivity::Startup),
    (&[".zlogout"], "a shell startup file", Sensitivity::Startup),
    (&[".profile"], "a shell startup file", Sensitivity::Startup),
    (
        &[".config", "fish"],
        "a shell startup file",
        Sensitivity::Startup,
    ),
    (
        &["Library", "LaunchAgents"],
        "the programs macOS starts at login",
        Sensitivity::Startup,
    ),
    (
        &[".config", "autostart"],
        "the programs your desktop starts at login",
        Sensitivity::Startup,
    ),
    (
        &[
            "AppData",
            "Roaming",
            "Microsoft",
            "Windows",
            "Start Menu",
            "Programs",
            "Startup",
        ],
        "the programs Windows starts at login",
        Sensitivity::Startup,
    ),
    (
        &["Documents", "PowerShell"],
        "your PowerShell profile",
        Sensitivity::Startup,
    ),
    (
        &["Documents", "WindowsPowerShell"],
        "your PowerShell profile",
        Sensitivity::Startup,
    ),
];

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

/// What a reason calls a file a tool runs on its own.
const STARTUP_WORDS: &str = "a file a tool runs on its own";

/// Places in a workspace that something runs on its own, without anyone
/// typing a command: an editor opens its tasks, direnv loads `.envrc` on
/// `cd`, git runs hooks, CI runs its workflows with the repository's secrets,
/// a container builds from its folder, an editor starts the servers an MCP
/// file names. Each is a run of names and whether it is a folder (everything
/// below it counts, and a pattern can go below it). They are found at any
/// depth below a workspace folder, as a `.git` is, and compared as every
/// sensitive name is: without case, by Windows short name on Windows.
///
/// A write to one plants code that runs later, so it is `Sensitive`; a read
/// is the agent's everyday work. A file that only runs when someone asks for
/// it (`Makefile`, `justfile`, `package.json`, `.cargo/config.toml`) is not
/// here: a person types the command that runs it, and the line that does is
/// judged then. This lists the places known to run code; it is not a proof
/// that nowhere else does (`.vscode/settings.json` and a tool's own config
/// are not in it).
const STARTUP: &[(&[&str], bool)] = &[
    // An editor's tasks and launch configurations, and the servers it starts.
    (&[".vscode", "tasks.json"], false),
    (&[".vscode", "launch.json"], false),
    (&[".vscode", "mcp.json"], false),
    // Its settings run what they name: a terminal profile, a formatter, a
    // language server, an interpreter path.
    (&[".vscode", "settings.json"], false),
    (&[".zed", "tasks.json"], false),
    (&[".cursor", "mcp.json"], false),
    (&[".mcp.json"], false),
    // Other agent tools' hooks and servers, which run a command of their own:
    // each starts what its configuration names when the tool is opened or
    // calls a tool.
    (&[".cursor", "hooks.json"], false),
    (&[".windsurf", "hooks.json"], false),
    (&[".claude", "settings.json"], false),
    (&[".claude", "settings.local.json"], false),
    (&[".gemini", "settings.json"], false),
    (&[".codex", "config.toml"], false),
    (&[".roo", "mcp.json"], false),
    (&[".amazonq", "mcp.json"], false),
    (&[".kiro", "settings", "mcp.json"], false),
    (&[".kiro", "hooks"], true),
    (&[".continue", "mcpServers"], true),
    // A JetBrains editor's run configurations, which a person starts by name
    // and a before-launch step or a startup task can start by itself.
    (&[".idea", "runConfigurations"], true),
    // direnv loads it on `cd`, and mise runs its hooks and sets its
    // environment from its files on `cd`.
    (&[".envrc"], false),
    (&["mise.toml"], false),
    (&[".mise.toml"], false),
    (&["mise.local.toml"], false),
    (&[".mise.local.toml"], false),
    // Hooks git runs.
    (&[".husky"], true),
    (&[".githooks"], true),
    (&[".pre-commit-config.yaml"], false),
    (&["lefthook.yml"], false),
    (&["lefthook.yaml"], false),
    (&[".lefthook.yml"], false),
    (&[".lefthook.yaml"], false),
    (&["lefthook-local.yml"], false),
    (&["lefthook-local.yaml"], false),
    (&[".lefthook-local.yml"], false),
    (&[".lefthook-local.yaml"], false),
    // What CI runs, with the repository's secrets.
    (&[".github", "workflows"], true),
    (&[".github", "actions"], true),
    (&[".gitea", "workflows"], true),
    (&[".forgejo", "workflows"], true),
    (&[".woodpecker"], true),
    (&[".woodpecker.yml"], false),
    (&[".gitlab-ci.yml"], false),
    (&[".circleci"], true),
    (&[".buildkite"], true),
    (&[".travis.yml"], false),
    (&[".drone.yml"], false),
    (&["Jenkinsfile"], false),
    (&["azure-pipelines.yml"], false),
    (&["bitbucket-pipelines.yml"], false),
    // A cloud workspace runs the tasks its file names when it starts.
    (&[".gitpod.yml"], false),
    // What builds a development container, and runs in it.
    (&[".devcontainer"], true),
    (&[".devcontainer.json"], false),
];

/// Names that end like this are on the list whatever comes before: an editor
/// opens a workspace file and runs the tasks and settings it holds.
const STARTUP_SUFFIXES: &[&str] = &[".code-workspace"];

/// Whether `part` is a name that ends in one of [`STARTUP_SUFFIXES`], by the
/// widest fold; on Windows also by a short name (`PROJ~1.COD`, which keeps
/// three characters of the extension).
fn has_startup_suffix(part: &str, windows: bool) -> bool {
    let folded: String = part.chars().map(fold).collect();
    STARTUP_SUFFIXES.iter().any(|suffix| {
        folded.ends_with(suffix)
            || (windows
                && part.contains('~')
                && part.rsplit_once('.').is_some_and(|(_, extension)| {
                    suffix.strip_prefix('.').is_some_and(|full| {
                        extension.len() == 3 && full.starts_with(&extension.to_lowercase())
                    })
                }))
    })
}

/// Whether a pattern part can pick a name that ends in one of
/// [`STARTUP_SUFFIXES`]: it ends in one, or it picks a name made of any stem
/// and the suffix.
fn picks_startup_suffix(part: &str, flavour: Flavour, hidden: bool, windows: bool) -> bool {
    STARTUP_SUFFIXES.iter().any(|suffix| {
        part.to_lowercase().ends_with(suffix)
            || ["x", "xx", ""].iter().any(|stem| {
                pattern_matches(part, &format!("{stem}{suffix}"), flavour, hidden, windows)
            })
    })
}

/// Whether a pattern part is nothing but `*` and `?`.
fn bare(part: &str) -> bool {
    part.bytes().all(|b| matches!(b, b'*' | b'?'))
}

/// Whether the path `folder` (for a pattern, the folder before its first
/// wildcard part, with `tail` the pattern's parts from there) is a place on
/// the [`STARTUP`] list: one of its places is among its names, or a pattern
/// can pick one below it. `below` asks for more: that a write can replace
/// anything below the path, so a path that ends in the first names of a place
/// holds it.
fn runs_on_its_own(
    folder: &Loc,
    tail: Option<&[String]>,
    flavour: Flavour,
    hidden: bool,
    below: bool,
) -> bool {
    let windows = folder.windows();
    let names = &folder.parts;
    // A name that ends like a workspace file: among the names, or what a
    // pattern's last part can pick.
    let suffixed = names.iter().any(|part| has_startup_suffix(part, windows))
        || tail.is_some_and(|tail| {
            let hidden = hidden || flavour == Flavour::Windows;
            tail.last().is_some_and(|part| {
                !bare(part) && picks_startup_suffix(part, flavour, hidden, windows)
            })
        });
    suffixed
        || STARTUP.iter().any(|(entry, is_folder)| {
            // The place is among the names (a pattern is below it, or is it).
            let spelled = entry.len() <= names.len()
                && names.windows(entry.len()).any(|run| {
                    run.iter()
                        .zip(*entry)
                        .all(|(part, name)| same_name(part, name, windows))
                });
            if spelled {
                return true;
            }
            // The names end in the first `k` names of the place (none, for a
            // pattern that starts above it), and what is left of it is below.
            (0..entry.len()).any(|k| {
                let held = k <= names.len()
                    && names[names.len() - k..]
                        .iter()
                        .zip(*entry)
                        .all(|(part, name)| same_name(part, name, windows));
                if !held {
                    return false;
                }
                match tail {
                    Some(tail) => {
                        let rest: Vec<String> =
                            entry[k..].iter().map(|n| (*n).to_string()).collect();
                        let tail: Vec<&str> = tail.iter().map(String::as_str).collect();
                        let hidden = hidden || flavour == Flavour::Windows;
                        let matches = |part: &str, name: &str| {
                            pattern_matches(part, name, flavour, hidden, windows)
                        };
                        // The pattern starts where the names end, so it reads the
                        // rest of the place from its first part; from above the
                        // place it can go down any number of folders first, and
                        // a pattern of nothing but wildcards (`src/*`) takes
                        // whatever is there without naming a place.
                        // Every start is read from one table (see
                        // [`picks_from_each`]), so a long pattern costs time
                        // in its length, not in its square.
                        if k > 0 {
                            return picks(&tail, &rest, !below, *is_folder, &matches);
                        }
                        let each = picks_from_each(&tail, &rest, !below, *is_folder, &matches);
                        let mut all_bare = true;
                        (0..tail.len()).rev().any(|from| {
                            all_bare &= bare(tail[from]);
                            each[from] && !all_bare
                        })
                    }
                    None => below && k > 0,
                }
            })
        })
}

/// Keys and credentials the system itself keeps, under the root of a POSIX
/// system (and under `/private`, where macOS keeps `/etc` and `/var`).
const POSIX_SECRETS: [(&[&str], &str); 17] = [
    (&["etc", "shadow"], "the system's password hashes"),
    (&["etc", "gshadow"], "the system's password hashes"),
    (&["etc", "master.passwd"], "the system's password hashes"),
    (&["etc", "ssh"], "the system's SSH keys"),
    (&["etc", "ssl", "private"], "the system's private keys"),
    (
        &["etc", "pki", "tls", "private"],
        "the system's private keys",
    ),
    (&["etc", "letsencrypt"], "your certificate keys"),
    (&["etc", "wireguard"], "your WireGuard keys"),
    (&["etc", "krb5.keytab"], "the system's Kerberos keys"),
    (
        &["etc", "NetworkManager", "system-connections"],
        "your saved network passwords",
    ),
    (&["etc", "ppp"], "your saved network passwords"),
    (&["var", "db", "dslocal"], "the system's password hashes"),
    (&["run", "secrets"], "the container's secrets"),
    (&["var", "run", "secrets"], "the container's secrets"),
    (&["var", "vm"], "the memory the system keeps on disk"),
    (&["Library", "Keychains"], "the system's keychains"),
    (
        &["System", "Library", "Keychains"],
        "the system's keychains",
    ),
];

/// Where a POSIX system keeps the root user's home directory.
const ROOT_HOMES: [&[&str]; 3] = [&["root"], &["var", "root"], &["private", "var", "root"]];

/// Keys and credentials the system itself keeps, under a Windows drive.
const WINDOWS_SECRETS: [(&[&str], &str); 6] = [
    (
        &["Windows", "System32", "config"],
        "the Windows account database",
    ),
    (&["Windows", "Repair"], "the Windows account database"),
    (
        &["Windows", "System32", "Microsoft", "Protect"],
        "the Windows encryption keys",
    ),
    (&["ProgramData", "ssh"], "the system's SSH keys"),
    (
        &["ProgramData", "Microsoft", "Vault"],
        "the system's saved logins",
    ),
    (
        &["ProgramData", "Microsoft", "Crypto"],
        "the system's private keys",
    ),
];

/// Top-level system folders on a POSIX system.
const POSIX_SYSTEM: [&str; 18] = [
    "etc",
    "usr",
    "bin",
    "sbin",
    "lib",
    "lib64",
    "boot",
    "System",
    "Library",
    "Applications",
    "opt",
    "var",
    "private",
    "dev",
    "proc",
    "sys",
    "root",
    "srv",
];

/// Top-level system folders on a Windows drive.
const WINDOWS_SYSTEM: [&str; 4] = [
    "Windows",
    "Program Files",
    "Program Files (x86)",
    "ProgramData",
];

/// A workspace folder, and whether it is itself inside something sensitive
/// (a workspace in `~/.docker/x`), where the folder's own paths stay the
/// agent's.
#[derive(Debug, Clone)]
struct Workspace {
    /// Where it lands (see `mount`), which paths are compared with.
    loc: Loc,
    /// As the caller spelled it, which is what a guard is handed back.
    spelled: Loc,
    in_sensitive: bool,
    /// Whether a sensitive place can be inside it (the home directory, or a
    /// folder holding one, is the workspace): only then is a path in it
    /// looked up in the sensitive places.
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
    /// The link a path with no wildcard ends at, when it ends at one (see
    /// `land`).
    itself: Option<Loc>,
    /// Whether it is a name a link lends the place (see `Landed::lent`):
    /// it counts only for what it means by name.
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
    /// It may be any.
    No,
}

/// Judges paths against the caller's directories.
#[derive(Debug, Clone)]
pub struct Resolver {
    /// The working directory as the caller spelled it: a path is walked from
    /// it, and lands where `mount` says.
    cwd: Loc,
    /// Whether this is a Mac: see [`Loc::firm`].
    mac: bool,
    /// The home directory where it lands, which paths are compared with.
    home: Loc,
    /// The home directory as the caller spelled it: a `~` path is walked from
    /// it, and it says how the machine spells its paths.
    spelled_home: Loc,
    /// The user's Windows home directory on a machine whose own is not one
    /// (WSL), where it lands: a home directory too.
    windows_home: Option<Loc>,
    /// The folders drives are mounted in (see `mount`).
    tree: Mounts,
    /// The links the caller has resolved (see `land`), when it names any.
    links: Option<Arc<Prepared>>,
    /// Whether any mount or link is named: without one, a path lands where
    /// its spelling says, as it always has.
    landing: bool,
    /// The work this resolver's walks may still spend (see `mount`).
    budget: Budget,
    /// The drives a pattern in a mount is read as picking: where a Windows
    /// home and the system keep what core knows of.
    letters: Vec<char>,
    /// On Windows, the folder of each drive mount, on the root a POSIX `/`
    /// is read on: a relative POSIX path that climbs above its drive's root
    /// is in it (Git Bash's `..` from `C:\` is `/`).
    mounts: Vec<Loc>,
    workspaces: Vec<Workspace>,
    temps: Vec<Loc>,
    /// What is sensitive under this home directory, and the system's own
    /// secrets by their full place.
    sensitive: Vec<(Loc, &'static str, Sensitivity)>,
    /// The folders whose entries are users' home directories: the one holding
    /// this home directory, and the places systems keep them (`/home`,
    /// `/Users`, `C:\Users`), whatever this user's own home is.
    neighbours: Vec<Loc>,
    /// The root user's home directory.
    root_homes: Vec<Loc>,
    /// Each protected path, its words, and whether it is a folder.
    protected: Vec<(Loc, &'static str, bool)>,
    /// Each path the caller named a secret (`Paths::secrets`), its words, and
    /// whether it is a folder.
    secrets: Vec<(Loc, &'static str, bool)>,
    system: Vec<Loc>,
    /// Whether the working directory is in a workspace folder that holds no
    /// sensitive place, and is not the kernel's: see [`Resolver::cwd_is_clear`]
    /// and [`Resolver::cwd_is_clear_but_for_named`].
    cwd_clear: CwdClear,
    /// Whether a protected or a named path has a `[`, a `*` or a `?` in it,
    /// which a pattern part spelled out may be (see [`named_matches`]);
    /// without one a part is read as a pattern only, which gives the same
    /// answer.
    wild_names: bool,
}

impl Resolver {
    /// A resolver for the directories in `paths`. A Windows home directory
    /// makes it a Windows machine (its temporary and system folders are
    /// Windows ones); any other makes it a POSIX one.
    #[expect(
        clippy::too_many_lines,
        reason = "logic over the line limit, to be split into named steps"
    )]
    pub fn new(paths: &Paths) -> Self {
        // The home directory, protected paths and secrets are looked up with a
        // Mac's links dropped on every system (see `Loc::firm`). The
        // workspace, the working directory and the temporary folders are only
        // on a Mac: its home is under `/Users` (or root's, `/var/root`).
        let home = Loc::absolute(&paths.home.to_string_lossy()).firm();
        let mac = is_mac(&home);
        let absolute = |text: &std::path::Path| {
            let loc = Loc::absolute(&text.to_string_lossy());
            if mac {
                loc.firm()
            } else {
                loc
            }
        };
        let cwd = absolute(&paths.cwd);
        // The drive mounts the caller names (see `mount`): each directory is
        // compared both as spelled and where it lands, and keeps its spelling
        // for what is walked from it and handed back.
        let windows_home = paths
            .windows_home
            .as_ref()
            .map(|home| Loc::absolute(&home.to_string_lossy()));
        let mut letters = vec!['C'];
        if let Some(Root::Drive(letter)) = windows_home.as_ref().map(|home| &home.root) {
            if !letters.contains(letter) {
                letters.push(*letter);
            }
        }
        let slash = if cwd.windows() {
            cwd.root.clone()
        } else {
            Root::Unix
        };
        let links = (!paths.links.is_empty()).then(|| paths.links.prepared(paths));
        let mut tree = Mounts::new(&paths.drive_mounts, &slash, mac);
        // A mount's folder is also where it lands through the links: a
        // drive is a folder of it there too.
        for place in links.iter().flat_map(|links| links.mount_places()) {
            tree.add(place, &slash);
        }
        let landing = tree.any() || links.is_some();
        let mounts: Vec<Loc> = if cwd.windows() {
            paths
                .drive_mounts
                .iter()
                .filter_map(|mount| mount::folder(&mount.to_string_lossy()))
                .map(|loc| Loc {
                    root: cwd.root.clone(),
                    parts: loc.parts,
                })
                .collect()
        } else {
            Vec::new()
        };
        let building = Budget::new(MOST_WORK);
        let land = |loc: Loc| -> Loc {
            if !landing {
                return loc;
            }
            let mapping = matches!(loc.root, Root::Unix).then_some(Root::Unix);
            match &links {
                Some(links) => links
                    .tree()
                    .land(&tree, loc.clone(), mapping, None, &building)
                    .map_or(loc, |landed| landed.loc),
                None => tree
                    .land(loc.clone(), mapping, None, &building)
                    .unwrap_or(loc),
            }
        };
        let spelled_home = home.clone();
        let home = land(home).firm();
        let windows_home = windows_home
            .map(|loc| land(loc).firm())
            .filter(|loc| loc.windows() && !spelled_home.windows());
        let spelled_workspaces: Vec<Loc> = paths.workspaces.iter().map(|f| absolute(f)).collect();
        // Each workspace folder where it lands, and as spelled when that is
        // elsewhere: a path is in it by either name.
        let mut workspaces: Vec<(Loc, Loc)> = Vec::new();
        for spelled in &spelled_workspaces {
            let landed = land(spelled.clone());
            let landed = if mac { landed.firm() } else { landed };
            let moved = !(landed.is(spelled) && landed.root.same(&spelled.root));
            workspaces.push((landed, spelled.clone()));
            if moved {
                workspaces.push((spelled.clone(), spelled.clone()));
            }
        }
        let landed_cwd = if mac {
            land(cwd.clone()).firm()
        } else {
            land(cwd.clone())
        };
        let (mut temps, mut system): (Vec<Loc>, Vec<Loc>) = if home.windows() {
            let drive = Loc::at(home.root.clone());
            (
                vec![
                    home.join(&["AppData", "Local", "Temp"]),
                    drive.join(&["Windows", "Temp"]),
                ],
                WINDOWS_SYSTEM
                    .iter()
                    .map(|folder| drive.join(&[folder]))
                    .collect(),
            )
        } else {
            let root = Loc::at(Root::Unix);
            (
                [
                    &["tmp"][..],
                    &["private", "tmp"],
                    &["var", "tmp"],
                    &["private", "var", "tmp"],
                    &["var", "folders"],
                    &["private", "var", "folders"],
                ]
                .iter()
                .map(|parts| root.join(parts))
                .collect(),
                POSIX_SYSTEM
                    .iter()
                    .map(|folder| root.join(&[folder]))
                    .collect(),
            )
        };
        let mut sensitive: Vec<(Loc, &'static str, Sensitivity)> = SENSITIVE
            .iter()
            .map(|(parts, words, kind)| (home.join(parts), *words, *kind))
            .collect();
        let root = Loc::at(if home.windows() {
            home.root.clone()
        } else {
            Root::Unix
        });
        if home.windows() {
            sensitive.extend(
                WINDOWS_SECRETS
                    .iter()
                    .map(|(parts, words)| (root.join(parts), *words, Sensitivity::Secret)),
            );
        } else {
            for (parts, words) in POSIX_SECRETS {
                for under in [&[][..], &["private"]] {
                    let at = root.join(under).join(parts);
                    sensitive.push((at, words, Sensitivity::Secret));
                }
            }
        }
        let root_homes = if home.windows() {
            Vec::new()
        } else {
            ROOT_HOMES.iter().map(|parts| root.join(parts)).collect()
        };
        let mut neighbours: Vec<Loc> = Vec::new();
        if home.parts.len() > 1 {
            neighbours.push(Loc {
                root: home.root.clone(),
                parts: home.parts[..home.parts.len() - 1].to_vec(),
            });
        }
        if home.windows() {
            neighbours.push(root.join(&["Users"]));
            neighbours.push(Loc::at(Root::Drive('C')).join(&["Users"]));
        } else {
            neighbours.push(root.join(&["home"]));
            neighbours.push(root.join(&["Users"]));
        }
        // A POSIX machine that sees Windows drives (WSL, through a mount) or
        // names the user's Windows home: the Windows side is judged as a
        // Windows machine judges it. Without the Windows home, its drive is
        // `C:`, and the folders under `C:\Users` are homes, as they always
        // are on Windows, so a key in any of them is one.
        if !home.windows() && (windows_home.is_some() || tree.any()) {
            let drive = Loc::at(
                windows_home
                    .as_ref()
                    .map_or(Root::Drive('C'), |home| home.root.clone()),
            );
            if let Some(windows) = &windows_home {
                sensitive.extend(
                    SENSITIVE
                        .iter()
                        .map(|(parts, words, kind)| (windows.join(parts), *words, *kind)),
                );
                temps.push(windows.join(&["AppData", "Local", "Temp"]));
                if windows.parts.len() > 1 {
                    neighbours.push(Loc {
                        root: windows.root.clone(),
                        parts: windows.parts[..windows.parts.len() - 1].to_vec(),
                    });
                }
            }
            sensitive.extend(
                WINDOWS_SECRETS
                    .iter()
                    .map(|(parts, words)| (drive.join(parts), *words, Sensitivity::Secret)),
            );
            temps.push(drive.join(&["Windows", "Temp"]));
            system.extend(WINDOWS_SYSTEM.iter().map(|folder| drive.join(&[folder])));
            neighbours.push(drive.join(&["Users"]));
            if !matches!(drive.root, Root::Drive('C')) {
                neighbours.push(Loc::at(Root::Drive('C')).join(&["Users"]));
            }
        }
        let mut resolver = Self {
            cwd,
            mac,
            home: home.clone(),
            spelled_home,
            windows_home,
            tree: tree.clone(),
            links: links.clone(),
            landing,
            budget: Budget::new(MOST_WORK),
            letters,
            mounts,
            workspaces: Vec::new(),
            temps: Vec::new(),
            sensitive,
            neighbours,
            root_homes,
            protected: Vec::new(),
            secrets: Vec::new(),
            system: Vec::new(),
            cwd_clear: CwdClear::No,
            wild_names: false,
        };
        let workspaces: Vec<Workspace> = workspaces
            .into_iter()
            .map(|(loc, spelled)| Workspace {
                in_sensitive: resolver.sensitive_at(&loc).is_some(),
                holds_sensitive: resolver.holds_sensitive(&loc),
                loc,
                spelled,
            })
            .collect();
        // Each named path once for each spelling it is looked up by: as
        // spelled, where it lands, and a Mac's other side of `/private`.
        let mut wild_names = false;
        let mut named = |entries: &mut Vec<(Loc, &'static str, bool)>,
                         path: &std::path::Path,
                         words: &'static str,
                         kind: ProtectedKind| {
            let folder = kind == ProtectedKind::Folder;
            let text = path.to_string_lossy();
            wild_names |= text.contains('[') || text.contains('*') || text.contains('?');
            let spelled = Loc::absolute(&text).firm();
            let landed = land(spelled.clone()).firm();
            let moved = !(landed.is(&spelled) && landed.root.same(&spelled.root));
            for loc in std::iter::once(landed).chain(moved.then_some(spelled)) {
                if let Some(other) = loc.other_spelling() {
                    entries.push((other, words, folder));
                }
                entries.push((loc, words, folder));
            }
        };
        let mut protected = Vec::with_capacity(paths.protected.len());
        for entry in &paths.protected {
            named(&mut protected, &entry.path, entry.words, entry.kind);
        }
        let mut secrets = Vec::with_capacity(paths.secrets.len());
        for entry in &paths.secrets {
            named(&mut secrets, &entry.path, entry.words, entry.kind);
        }
        resolver.wild_names = wild_names;
        // A workspace that holds a secret the caller named, or is under one,
        // is not clear: a plain name there may be the secret. A workspace
        // that holds a mount's folder is not clear either: a plain name there
        // may be a drive (`c/Users` from `/mnt`).
        // A workspace the caller names a link in, or one a link lands in or
        // above (through other links or not), is not clear either: a plain
        // name there may go through the link to anywhere, or be a name
        // another link lends a key.
        let mounted = |workspace: &Workspace| {
            landing
                && (tree.holds_mount(&workspace.loc, &building)
                    || tree.holds_mount(&workspace.spelled, &building)
                    || links.as_ref().is_some_and(|links| {
                        links.tree().overflow()
                            || links.tree().links_at_or_below(&workspace.loc, &building)
                            || links
                                .tree()
                                .links_at_or_below(&workspace.spelled, &building)
                            || links.tree().lands_around(&workspace.loc, &building)
                    }))
        };
        let own = |workspace: &Workspace| {
            !workspace.holds_sensitive && workspace.loc.holds(&landed_cwd) && !mounted(workspace)
        };
        let named_in = |workspace: &Workspace| {
            let folder = workspace.loc.clone().firm();
            secrets
                .iter()
                .any(|(secret, ..)| above(&folder, secret) || below(&folder, secret))
        };
        let kernel = matches!(landed_cwd.root, Root::Unix)
            && landed_cwd
                .parts
                .first()
                .is_some_and(|top| same_fold(top, "dev") || same_fold(top, "proc"));
        resolver.cwd_clear = if kernel || !workspaces.iter().any(own) {
            CwdClear::No
        } else if workspaces
            .iter()
            .any(|workspace| own(workspace) && !named_in(workspace))
        {
            CwdClear::Clear
        } else {
            CwdClear::ButForNamed
        };
        resolver.workspaces = workspaces;
        resolver.temps = temps;
        resolver.protected = protected;
        resolver.secrets = secrets;
        resolver.system = system;
        resolver
    }

    /// Where `path` lands. It never answers [`Place::Registry`]: a path this
    /// spelled out is a file path, and the guard that reads the syntax around
    /// it says when it is not. It answers [`Place::Unknown`] only for a
    /// Windows spelling that does not say which name it is (a `:` in a part
    /// before the last, or a part before the last that ends in a space). A
    /// stream (`x.txt:stream`, `.git::$INDEX_ALLOCATION`) lands where its
    /// path does.
    #[must_use]
    pub fn place(&self, path: Spelling<'_>, flavour: Flavour) -> Place {
        self.place_hidden(path, flavour, false)
    }

    /// As [`place`](Self::place), for a pattern that may match hidden names
    /// when `hidden` is set: the shell has `dotglob` (or `globdots`, or
    /// `GLOBIGNORE`) on, so a wildcard matches a leading dot as it does on
    /// the `Windows` flavour. `hidden` changes nothing on `Windows`, whose
    /// wildcards always do, and nothing for a path without a wildcard.
    #[must_use]
    pub fn place_hidden(&self, path: Spelling<'_>, flavour: Flavour, hidden: bool) -> Place {
        self.place_as(path, flavour, hidden, true, Writes::No).0
    }

    /// As [`place_hidden`](Self::place_hidden), for a path something is
    /// written *into* (a copy's destination, a redirect's target): a folder
    /// that merely holds a protected path is not a write of that path, so it
    /// is not `Protected`, where `place_hidden` answers `Protected` for it.
    /// A file a tool runs on its own (see [`startup`](Self::startup)) is
    /// `Sensitive` with [`Sensitivity::Startup`]: writing it plants code, so
    /// a path that only a write reaches says so, and a delete or a read, which
    /// use [`place`](Self::place), do not. Everything else is the same.
    #[must_use]
    pub fn place_into(&self, path: Spelling<'_>, flavour: Flavour, hidden: bool) -> Place {
        match self.place_as(path, flavour, hidden, false, Writes::To) {
            (Place::Inside, Some(words)) => Place::Sensitive(words, Sensitivity::Startup),
            (place, _) => place,
        }
    }

    /// As [`place_hidden`](Self::place_hidden), for what acts on a name
    /// itself (a delete, a rename, `unlink`): a path that ends at a link the
    /// caller named is the link, not what it points to, and a pattern reads
    /// the links it can pick as names. Without a link named it is
    /// `place_hidden`.
    // Not API: a question the guards ask of the links, which may change in
    // any release.
    #[doc(hidden)]
    #[must_use]
    pub fn place_name(&self, path: Spelling<'_>, flavour: Flavour, hidden: bool) -> Place {
        self.place_following(path, flavour, hidden, true, Writes::No, false)
            .0
    }

    /// The words of a file a tool runs on its own that a write to `path` is,
    /// in a workspace folder, at any depth: `.vscode/tasks.json`, `.envrc`,
    /// `.husky/pre-commit`, `.github/workflows/ci.yml`... (the list is
    /// `STARTUP`). A pattern that can pick one is one too. `None` for any
    /// other path, and for one that is already something else (the
    /// repository's history, a protected path, a key, beyond the workspace):
    /// what those are is their own place's to say. Names compare as the
    /// sensitive places do: without case on every host, by Windows short name
    /// on Windows. Reading one is the agent's everyday work and is not
    /// judged here.
    #[must_use]
    pub fn startup(
        &self,
        path: Spelling<'_>,
        flavour: Flavour,
        hidden: bool,
    ) -> Option<&'static str> {
        self.place_as(path, flavour, hidden, true, Writes::To).1
    }

    /// As [`startup`](Self::startup), for a write that can replace anything
    /// below `path` (a recursive copy): a folder that holds one counts too,
    /// when the path itself ends in the first names of a place on the list
    /// (`.github` holds `.github/workflows`, `.vscode` holds
    /// `.vscode/tasks.json`). A workspace folder or any other folder holds
    /// some below it that a name cannot tell, so it does not count.
    #[must_use]
    pub fn startup_below(
        &self,
        path: Spelling<'_>,
        flavour: Flavour,
        hidden: bool,
    ) -> Option<&'static str> {
        self.place_as(path, flavour, hidden, true, Writes::Below).1
    }

    /// The words of a protected path that a program which changes files in
    /// a folder only known when it runs can reach: any of them, so the
    /// first's. `None` when no path is protected.
    #[must_use]
    pub fn any_protected(&self) -> Option<&'static str> {
        self.protected.first().map(|(_, words, _)| *words)
    }

    /// The caller's words for a protected path that `path`, read literally
    /// as [`named_secret`](Self::named_secret) reads it, is or is under: a
    /// file API takes one literal path, so `app/[id]/x.json` is the protected
    /// file of that name, which [`place`](Self::place) reads as a pattern.
    /// `None` for a path no protected path is at, a device and a path known
    /// only when it runs.
    ///
    /// ```
    /// use milo_guards_core::{Flavour, Paths, Protected, Resolver, Spelling};
    ///
    /// let paths = Paths::new("/home/me/work/app", "/home/me", ["/home/me/work/app"])
    ///     .with_protected([Protected::file("/home/me/work/app/app/[id]/x.json", "the routes")]);
    /// let resolver = Resolver::new(&paths);
    /// let at = |path| resolver.named_protected(Spelling::Plain(path), Flavour::Posix);
    /// assert_eq!(at("app/[id]/x.json"), Some("the routes"));
    /// assert_eq!(at("app/i/x.json"), None);
    /// ```
    #[must_use]
    pub fn named_protected(&self, path: Spelling<'_>, flavour: Flavour) -> Option<&'static str> {
        if self.protected.is_empty() {
            return None;
        }
        self.literal(path, flavour).iter().find_map(|loc| {
            self.protected
                .iter()
                .find(|(protected, ..)| below(loc, protected))
                .map(|(_, words, _)| *words)
        })
    }

    /// Every location `path` names read literally, a wildcard a character
    /// of the name: each place it lands (see
    /// [`landings`](Self::landings)). Empty for a device and a path known
    /// only when it runs.
    fn literal(&self, path: Spelling<'_>, flavour: Flavour) -> Vec<Loc> {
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

    /// [`named_secret`](Self::named_secret), for a pattern too.
    fn named_literally(&self, path: Spelling<'_>, flavour: Flavour) -> Option<&'static str> {
        if self.secrets.is_empty() {
            return None;
        }
        self.literal(path, flavour)
            .iter()
            .find_map(|loc| self.named_at(loc))
    }

    /// The caller's words for a secret it named (`Paths::secrets`) that
    /// `path` is, or is under, whatever [`place`](Self::place) answers for
    /// it. `place` answers `Sensitive` with [`Sensitivity::Secret`] for such
    /// a path, unless the caller also named it protected: then it answers
    /// `Protected`, so a write or a delete keeps the protected finding, and a
    /// guard that judges a read asks this where `place` is `Protected`, so
    /// the read keeps the secret's. A guard may also ask it first, to give a
    /// read the caller's words where it has words of its own (a name that
    /// looks like a secret).
    ///
    /// A key or a credential of core's own under a path the caller protects
    /// (`~/.ssh/id_rsa`, with `~/.ssh` protected) is `Protected` to `place`
    /// too, for the same reason, and this gives its words (`your SSH keys`),
    /// so a read of it is a read of the key.
    ///
    /// The path is read literally: a wildcard is a character of the name, so
    /// `app/[id]/secret.json` is the secret named at that path, and `.e*` is
    /// a file named `.e*`, not the `.env` it can pick (what a pattern can
    /// pick is [`picks_secret`](Self::picks_secret)'s). `None` for a path the
    /// caller named no secret at, a device and a path known only when it
    /// runs.
    ///
    /// ```
    /// use milo_guards_core::{Flavour, Paths, Place, Protected, Resolver, Secret, Spelling};
    ///
    /// let paths = Paths::new("/home/me/work/app", "/home/me", ["/home/me/work/app"])
    ///     .with_protected([Protected::file("/home/me/work/app/.env", "the agent's settings")])
    ///     .with_secrets([Secret::file("/home/me/work/app/.env", "the project's environment file")]);
    /// let resolver = Resolver::new(&paths);
    /// let env = Spelling::Plain(".env");
    /// assert_eq!(resolver.place(env, Flavour::Posix), Place::Protected("the agent's settings"));
    /// assert_eq!(
    ///     resolver.named_secret(env, Flavour::Posix),
    ///     Some("the project's environment file")
    /// );
    /// assert_eq!(resolver.named_secret(Spelling::Plain("src/main.rs"), Flavour::Posix), None);
    /// ```
    #[must_use]
    pub fn named_secret(&self, path: Spelling<'_>, flavour: Flavour) -> Option<&'static str> {
        self.named_literally(path, flavour)
            .or_else(|| self.protected_secret(path, flavour))
    }

    /// The words of a key or a credential of core's own that `path`, read
    /// literally, is under a path the caller protects: what `judge` would
    /// call it were it not protected (see [`named_secret`](Self::named_secret)).
    fn protected_secret(&self, path: Spelling<'_>, flavour: Flavour) -> Option<&'static str> {
        if self.protected.is_empty() {
            return None;
        }
        self.literal(path, flavour).iter().find_map(|loc| {
            let stripped = loc.stripped();
            let strip = stripped.as_ref().unwrap_or(loc);
            if !self.protected.iter().any(|(file, ..)| below(strip, file)) {
                return None;
            }
            match self.judge_plain(loc, strip, flavour) {
                Place::Sensitive(words, Sensitivity::Secret) => Some(words),
                _ => None,
            }
        })
    }

    /// The caller's words for a secret it named that `rest`, a relative path
    /// written from a folder only known when it runs (after `cd "$x"`), can
    /// name: one whose last names `rest` spells or, for a pattern, can pick,
    /// part for part (`token.json` and `deploy/token.json` for
    /// `/home/me/work/repo/deploy/token.json`), and a named folder `rest`
    /// goes below (`keys/signing.pem` for a folder `keys`). The folder may
    /// be anywhere, so the name is not read from it. A name that does not
    /// spell the named path's own last name (`signing.pem` alone, for a
    /// folder `keys`) is not counted: the folder would have to be that
    /// folder, which every name could be. `.` and `..` are applied first, and
    /// a `..` above the first name is dropped, the folder it climbs to being
    /// one only known when it runs too. `None` for a path with a root, a
    /// drive or a `~`, and when no secret is named.
    ///
    /// ```
    /// use milo_guards_core::{Flavour, Paths, Resolver, Secret};
    ///
    /// let paths = Paths::new("/home/me/work/repo", "/home/me", ["/home/me/work/repo"])
    ///     .with_secrets([Secret::file("/home/me/work/repo/deploy/token.json", "the deploy token")]);
    /// let resolver = Resolver::new(&paths);
    /// let named = |rest| resolver.named_secret_in_unknown_folder(rest, Flavour::Posix, false);
    /// assert_eq!(named("token.json"), Some("the deploy token"));
    /// assert_eq!(named("deploy/tok*"), Some("the deploy token"));
    /// assert_eq!(named("deploy/other.json"), None);
    /// ```
    #[must_use]
    pub fn named_secret_in_unknown_folder(
        &self,
        rest: &str,
        flavour: Flavour,
        hidden: bool,
    ) -> Option<&'static str> {
        if self.secrets.is_empty()
            || rest.is_empty()
            || rest.starts_with(flavour.separators())
            || rest.starts_with('~')
            || (flavour == Flavour::Windows && drive(rest).is_some())
        {
            return None;
        }
        // `.` and `..` applied; a `..` above the first name climbs out of a
        // folder only known when it runs, into another one.
        let written: Vec<&str> = rest.split(flavour.separators()).collect();
        let mut names: Vec<&str> = Vec::new();
        for (at, part) in written.iter().enumerate() {
            let part = match flavour {
                Flavour::Windows => windows_name(part, at + 1 == written.len()),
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
        let hidden = hidden || flavour == Flavour::Windows;
        self.secrets.iter().find_map(|(entry, words, is_folder)| {
            let windows = entry.windows();
            let spells = |k: usize| {
                let ends = &entry.parts[entry.parts.len() - k..];
                names[..k]
                    .iter()
                    .zip(ends)
                    .all(|(part, name)| named_matches(part, name, flavour, hidden, windows))
            };
            (1..=names.len().min(entry.parts.len()))
                .any(|k| (k == names.len() || *is_folder) && spells(k))
                .then_some(*words)
        })
    }

    /// The workspace folder `path` is in, or is, the deepest when folders
    /// nest, as an absolute path: the top of the work tree a program such as
    /// `git am` changes when it runs anywhere below it. `None` when `path`
    /// is in no workspace folder, and when it is not one definite place on
    /// a disk (a device, a wildcard, a path on another drive's own working
    /// directory).
    #[must_use]
    pub fn workspace_of(&self, path: Spelling<'_>, flavour: Flavour) -> Option<PathBuf> {
        let device = matches!(path, Spelling::Plain(text) if device(text, flavour).is_some());
        let long = self.plain(path, flavour);
        let path = long.as_deref().map_or(path, Spelling::Plain);
        if device || glob::has_wildcard(path.text()) || self.elsewhere(path, flavour) {
            return None;
        }
        let loc = self.locate(path, flavour)?;
        self.workspaces
            .iter()
            .filter(|workspace| below(&loc, &workspace.loc))
            .max_by_key(|workspace| workspace.loc.parts.len())
            .map(|workspace| PathBuf::from(workspace.spelled.render()))
    }

    /// The caller's words for a protected path that a program can reach when
    /// it changes files below `path` that the line does not name: the files
    /// a search finds there, the ones a patch or an archive names, what a
    /// recursive copy brings. That is a protected path `path` is, is under,
    /// or holds, whatever else `path` is: the workspace itself, a temporary
    /// folder and the home directory included, where [`place`](Self::place)
    /// says only that (a verdict that is already risky keeps its own words
    /// there, and what to say is the guard's). A pattern is read as for
    /// `place`: it holds one when it can pick the path or a folder that holds
    /// it, or go below a protected folder. `None` when no protected path is
    /// there, and for a path known only when it runs (`place` says so).
    #[must_use]
    pub fn holds_protected(
        &self,
        path: Spelling<'_>,
        flavour: Flavour,
        hidden: bool,
    ) -> Option<&'static str> {
        self.holds_where(path, flavour, hidden, None)
    }

    /// As [`holds_protected`](Self::holds_protected), for the files a search
    /// picks by name below `path`: a protected file below `path` (not `path`
    /// itself) whose name `acts_on` says the search never acts on is not
    /// counted. A protected folder is, whatever its name, since what it
    /// holds may have any name; and so is a file on Windows, which a
    /// pattern may also pick by its short name.
    #[must_use]
    pub fn holds_protected_picked(
        &self,
        path: Spelling<'_>,
        flavour: Flavour,
        hidden: bool,
        acts_on: &dyn Fn(&str) -> bool,
    ) -> Option<&'static str> {
        self.holds_where(path, flavour, hidden, Some(acts_on))
    }

    fn holds_where(
        &self,
        path: Spelling<'_>,
        flavour: Flavour,
        hidden: bool,
        acts_on: Option<&dyn Fn(&str) -> bool>,
    ) -> Option<&'static str> {
        // A part that can match `..` is read as `.` and `..` too (see
        // `place_hidden`).
        self.holds_one(path, flavour, hidden, acts_on).or_else(|| {
            climbing(path.text(), flavour).iter().find_map(|variant| {
                self.holds_one(respell(path, variant), flavour, hidden, acts_on)
            })
        })
    }

    fn holds_one(
        &self,
        path: Spelling<'_>,
        flavour: Flavour,
        hidden: bool,
        acts_on: Option<&dyn Fn(&str) -> bool>,
    ) -> Option<&'static str> {
        if self.protected.is_empty()
            || matches!(path, Spelling::Plain(text) if device(text, flavour).is_some())
        {
            return None;
        }
        let long = self.plain(path, flavour);
        let path = long.as_deref().map_or(path, Spelling::Plain);
        let text = path.text();
        if self.elsewhere(path, flavour) || known_when_run(path, flavour) {
            return None;
        }
        let hidden = hidden || flavour == Flavour::Windows;
        // Each place the path lands, and for a pattern each drive in a mount
        // it can pick.
        self.cuts(path, text, flavour)
            .into_iter()
            .flatten()
            .find_map(|cut| {
                self.holds_at(&cut.loc, cut.tail.as_deref(), flavour, hidden, acts_on)
                    .or_else(|| {
                        self.picked(path, &cut, flavour, hidden)
                            .into_iter()
                            .flatten()
                            .find_map(|(loc, tail)| {
                                self.holds_at(&loc, tail.as_deref(), flavour, hidden, acts_on)
                            })
                    })
            })
    }

    /// [`holds_protected`](Self::holds_protected) of one place a path lands,
    /// cut at its first wildcard part.
    fn holds_at(
        &self,
        loc: &Loc,
        tail: Option<&[String]>,
        flavour: Flavour,
        hidden: bool,
        acts_on: Option<&dyn Fn(&str) -> bool>,
    ) -> Option<&'static str> {
        let stripped = loc.stripped();
        let folder = stripped.as_ref().unwrap_or(loc);
        let tail: Option<Vec<&str>> = tail.map(|tail| tail.iter().map(String::as_str).collect());
        self.protected
            .iter()
            .find_map(|(protected, words, is_folder)| {
                if below(folder, protected) {
                    return Some(*words);
                }
                if !above(folder, protected) {
                    return None;
                }
                // A search that never acts on the file's name does not
                // reach it.
                let unpicked = acts_on.is_some_and(|acts_on| {
                    !*is_folder
                        && !protected.windows()
                        && protected.parts.len() > folder.parts.len()
                        && protected.parts.last().is_some_and(|name| !acts_on(name))
                });
                if unpicked {
                    return None;
                }
                let Some(tail) = tail.as_deref() else {
                    return Some(*words);
                };
                let names = &protected.parts[folder.parts.len()..];
                let windows = protected.windows();
                let matches = self.matcher();
                picks(tail, names, false, *is_folder, &|part, name| {
                    matches(part, name, flavour, hidden, windows)
                })
                .then_some(*words)
            })
    }

    /// `holding` says whether a harmless folder that holds a protected path
    /// is judged as that path. `writes` says whether the path is written,
    /// and then the words of a file a tool runs on its own come with the
    /// place when it is the workspace's own (for every reading, if any gives
    /// them: the most serious place wins, and only an `Inside` one has them).
    ///
    /// A POSIX pattern with a part that can match `..` (`.*`, `.?`, `.[.]`)
    /// is judged as every way that part can be read, `.` and `..` as well as
    /// a name, and the most serious place wins: an old shell (bash 3.2, dash)
    /// expands `.*/.*/.ssh/id_rsa` to `../../.ssh/id_rsa`, and the guard cannot
    /// know which shell runs the line.
    fn place_as(
        &self,
        path: Spelling<'_>,
        flavour: Flavour,
        hidden: bool,
        holding: bool,
        writes: Writes,
    ) -> (Place, Option<&'static str>) {
        self.place_following(path, flavour, hidden, holding, writes, true)
    }

    /// [`place_as`](Self::place_as), where `follow` says whether a path that
    /// ends at a link is read through it (a read, a write) or is the link
    /// itself (a delete, a move).
    fn place_following(
        &self,
        path: Spelling<'_>,
        flavour: Flavour,
        hidden: bool,
        holding: bool,
        writes: Writes,
        follow: bool,
    ) -> (Place, Option<&'static str>) {
        let mut readings = self
            .readings(path, flavour, hidden, holding, writes, follow)
            .into_iter();
        let mut best = readings.next().unwrap_or((Place::Unknown, None));
        let mut words = best.1;
        // With a mount named, a disk's root a reading reaches through it says
        // more than another top-level folder of the same weight: `/mnt/*`
        // picks the drives, and `/mnt/c/d` with `/mnt/c` a mount too is `D:`.
        let drive = Place::Top("the root of the disk");
        for reading in readings {
            words = words.or(reading.1);
            if severity(reading.0) > severity(best.0)
                || (self.landing && reading.0 == drive && severity(reading.0) == severity(best.0))
            {
                best = reading;
            }
        }
        (best.0, words.filter(|_| best.0 == Place::Inside))
    }

    /// Every place a path can land: where it is read as written, then where
    /// each other reading of a POSIX pattern part that can match `..` puts it
    /// (see `place_as`). A guard that asks a different question of the places
    /// than `place` does (the shell guard asks whether a folder read all the
    /// way down holds a secret) asks of each, so none keeps its own reading of
    /// a pattern.
    #[must_use]
    pub fn places(&self, path: Spelling<'_>, flavour: Flavour, hidden: bool) -> Vec<Place> {
        self.readings(path, flavour, hidden, true, Writes::No, true)
            .into_iter()
            .map(|(place, _)| place)
            .collect()
    }

    fn readings(
        &self,
        path: Spelling<'_>,
        flavour: Flavour,
        hidden: bool,
        holding: bool,
        writes: Writes,
        follow: bool,
    ) -> Vec<(Place, Option<&'static str>)> {
        let mut places = Vec::new();
        self.place_one(
            path,
            flavour,
            hidden,
            (holding, writes, follow),
            &mut places,
        );
        for variant in climbing(path.text(), flavour) {
            self.place_one(
                respell(path, &variant),
                flavour,
                hidden,
                (holding, writes, follow),
                &mut places,
            );
        }
        // A path that goes on past `/dev/fd` lands where only the system
        // knows (see `through_fd`): as spelled, and as unknown.
        if flavour == Flavour::Posix && matches!(path, Spelling::Plain(text) if through_fd(text)) {
            places.push((Place::Unknown, None));
        }
        // An administrative share is a disk, which may be this machine's
        // (see `share_drive`), and a share as spelled, which is outside: the
        // more serious wins. A share of the caller's own is read as spelled
        // (see `on_callers_share`), and as the disk too unless that is a
        // path of the workspace: the caller's own place, whatever the disk.
        if let Spelling::Plain(text) = path {
            if flavour == Flavour::Windows && disk_share(text) {
                let own = share_of(text).is_some_and(|(share, _)| self.on_callers_share(&share));
                if !own {
                    places.push((Place::Outside, None));
                }
                let held = own
                    && places
                        .iter()
                        .any(|(place, _)| matches!(place, Place::Inside | Place::Workspace { .. }));
                // A `C$` share not the caller's own is already the disk.
                let spelled_as_disk =
                    !own && share_of(text).is_some_and(|(s, _)| share_drive(&s).is_some());
                if let Some(disk) = share_disk(text).filter(|_| !held && !spelled_as_disk) {
                    self.place_one(
                        Spelling::Plain(&disk),
                        flavour,
                        hidden,
                        (holding, writes, follow),
                        &mut places,
                    );
                }
            }
        }
        places
    }

    /// The places one spelling of a path lands: where it is read as written,
    /// and, for a pattern whose parts can pick a drive in a mount, where
    /// each such drive lands with the rest of the pattern (see `mount`), so
    /// the most serious wins.
    fn place_one(
        &self,
        path: Spelling<'_>,
        flavour: Flavour,
        hidden: bool,
        (holding, writes, follow): (bool, Writes, bool),
        places: &mut Vec<(Place, Option<&'static str>)>,
    ) {
        if let Spelling::Plain(text) = path {
            if let Some(device) = device(text, flavour) {
                places.push((device, None));
                return;
            }
            // As spelled, a path past `/dev/fd` is the device its parts
            // name once `..` is applied: `/dev/fd/../null` is `/dev/null`.
            if flavour == Flavour::Posix && through_fd(text) {
                let spelled = format!("/{}", parts(text, flavour).join("/"));
                if let Some(device) = device(&spelled, flavour) {
                    places.push((device, None));
                    return;
                }
            }
        }
        // A long path (`\\?\C:\x`) is the plain path it names.
        let long = self.plain(path, flavour);
        let path = long.as_deref().map_or(path, Spelling::Plain);
        // A stream of a file is that file, and one of a folder is in it.
        let streamless = without_stream(path, flavour);
        let path = streamless
            .as_deref()
            .map_or(path, |text| respell(path, text));
        let text = path.text();
        if self.elsewhere(path, flavour) || known_when_run(path, flavour) {
            places.push((Place::Unknown, None));
            return;
        }
        let named = self.named_literally(path, flavour);
        for cut in self.cuts(path, text, flavour) {
            let Some(cut) = cut else {
                // Through more links than any system follows, a link that
                // cannot be read or placed, or past the budget: only known
                // when it runs.
                places.push((Place::Unknown, None));
                continue;
            };
            // What acts on the name itself (a delete, a move) acts on the
            // link a path ends at, not on what it points to.
            let unfollowed = !follow && cut.itself.is_some();
            if !unfollowed {
                let found = self.place_cut(&cut, named, text, flavour, hidden, holding, writes);
                // A name a link lends counts only for what it means by name:
                // a key, a protected path, a file that runs on its own.
                // Where the name is otherwise (beyond the workspace, a system
                // folder, a share) is not where the file is.
                if !cut.lent || meant_by_name(found) {
                    places.push(found);
                }
            }
            // A path that ends at a link is also the link itself, which a
            // delete or a rename acts on: the more serious of the two wins.
            if let Some(itself) = &cut.itself {
                let link = Cut {
                    loc: itself.clone(),
                    tail: None,
                    moved: false,
                    itself: None,
                    lent: false,
                };
                places.push(self.place_cut(&link, None, text, flavour, hidden, holding, writes));
            }
            // A pattern a program expands for what acts on the names reads
            // the links it meets as names: only a drive in a mount is read
            // through.
            let picked = if follow {
                self.picked(path, &cut, flavour, hidden)
            } else {
                self.picked_drives(path, &cut, flavour, hidden)
            };
            for reading in picked {
                let Some((loc, tail)) = reading else {
                    places.push((Place::Unknown, None));
                    continue;
                };
                let text = tail.as_ref().map(|tail| tail.join("/")).unwrap_or_default();
                let cut = Cut {
                    loc,
                    tail,
                    moved: true,
                    itself: None,
                    lent: false,
                };
                places.push(self.place_cut(&cut, None, &text, flavour, hidden, holding, writes));
            }
        }
    }

    /// Where a path cut at `cut` lands. `named` is the secret the caller named
    /// that the spelling it was cut from names read literally, `None` for a
    /// reading through a drive a pattern picks, and `text` its text (the
    /// pattern's, for its shape).
    #[allow(
        clippy::too_many_arguments,
        reason = "the questions `place_one` asks, passed on whole"
    )]
    fn place_cut(
        &self,
        cut: &Cut,
        named: Option<&'static str>,
        text: &str,
        flavour: Flavour,
        hidden: bool,
        holding: bool,
        writes: Writes,
    ) -> (Place, Option<&'static str>) {
        let (loc, tail) = (&cut.loc, cut.tail.as_deref());
        // Where a link lands may be a device: `/dev/null` through a link
        // is the null device.
        if cut.moved && tail.is_none() && matches!(loc.root, Root::Unix) {
            if let Some(device) = device(&loc.render(), Flavour::Posix) {
                return (device, None);
            }
        }
        let pattern = tail.is_some();
        // A pattern is judged by the folder before its first wildcard part,
        // and what it can pick is read from its parts below.
        let place = self.judge(loc, flavour, holding && !pattern);
        let place = if pattern {
            let place = Self::pattern_place(place, text, tail, flavour, hidden);
            let stripped = loc.stripped();
            let strip = stripped.as_ref().unwrap_or(loc);
            match self.picks_protected(strip, tail, flavour, hidden, place, holding) {
                Some(words) => Place::Protected(words),
                // A pattern that spells a secret the caller named out (`rm
                // 'app/[id]/secret.json'`) is that secret: a shell hands it
                // on as written when it matches nothing, and a quoted word is
                // that name.
                None => named.map_or(place, |words| Place::Sensitive(words, Sensitivity::Secret)),
            }
        } else {
            place
        };
        // Only the workspace's own paths: what is beyond it is risky already.
        let startup = (writes != Writes::No && place == Place::Inside)
            .then(|| runs_on_its_own(loc, tail, flavour, hidden, writes == Writes::Below))
            .and_then(|runs| runs.then_some(STARTUP_WORDS));
        (place, startup)
    }

    /// Where a path is cut at its first wildcard part, for each place it
    /// lands (see [`landings`](Self::landings)): the location before it (the
    /// whole path when there is none), and, for a pattern, the text of each
    /// part from there on. `None` among them for a landing past the budget.
    ///
    /// Each part holding a wildcard stands for one entry, so a `..` after it
    /// (`src/*/../../x`) still climbs; what a pattern matches lies in the
    /// folder before its first wildcard part that no `..` cancels.
    fn cuts(&self, path: Spelling<'_>, text: &str, flavour: Flavour) -> Vec<Option<Cut>> {
        let marked = mark_wildcards(text, flavour);
        let wildcards: Vec<&str> = text
            .split(flavour.separators())
            .filter(|part| part.contains(WILDCARDS))
            .collect();
        let mut cuts: Vec<Option<Cut>> = Vec::new();
        let mut seen: HashSet<(String, Option<Vec<String>>, bool)> = HashSet::new();
        let mut push = |cut: Option<Cut>, cuts: &mut Vec<Option<Cut>>| match cut {
            Some(cut) => {
                if seen.insert((cut.loc.key(), cut.tail.clone(), cut.lent)) {
                    cuts.push(Some(cut));
                }
            }
            None => {
                if !cuts.iter().any(Option::is_none) {
                    cuts.push(None);
                }
            }
        };
        let spelled = path.with(marked.as_deref().unwrap_or(text));
        // Once a link's name holds a wildcard character, a pattern is also
        // the path its text spells.
        let literal =
            marked.is_some() && self.links.as_ref().is_some_and(|links| links.tree().wild());
        for (landings, marks) in [(self.landings(spelled, flavour), true)]
            .into_iter()
            .chain(literal.then(|| (self.landings(path, flavour), false)))
        {
            for landed in landings {
                let Some(landed) = landed else {
                    push(None, &mut cuts);
                    continue;
                };
                let mut first = cut_of(landed.loc, &wildcards, marks);
                first.moved = landed.hopped;
                if first.tail.is_none() {
                    first.itself = landed.itself;
                }
                push(Some(first), &mut cuts);
                for name in landed.names {
                    let mut cut = cut_of(name, &wildcards, marks);
                    cut.moved = true;
                    push(Some(cut), &mut cuts);
                }
                for name in landed.lent {
                    let mut cut = cut_of(name, &wildcards, marks);
                    cut.moved = true;
                    cut.lent = true;
                    push(Some(cut), &mut cuts);
                }
            }
        }
        cuts
    }

    /// Every place `path` lands, each a landing: with its `..` applied, and
    /// each drive in a mount read as the drive (see `mount`); and, for a
    /// relative POSIX path on Windows, also walked from each drive mount's
    /// folder above the drive (Git Bash's `..` from `C:\` is `/`, where a
    /// Windows program's is `C:\`). With a link named (see `land`), walked
    /// part by part, a `..` after a link climbing from where it points (as a
    /// system opens a path, and a shell's `cd -P` goes); walked with its
    /// `..` applied to the text first (as Windows applies them, and a shell's
    /// `cd` goes); and, for each `..` after the first link, with the `..`
    /// before it applied to the text and the rest walked (a `cd` the shell
    /// went to by the text, then a path opened from there). The guard does
    /// not know which program reads it, so each is a place the path may
    /// land. Without a mount or a link named, only the path as spelled, its
    /// `..` applied. `None` among them for a landing that cannot be
    /// finished.
    fn landings(&self, path: Spelling<'_>, flavour: Flavour) -> Vec<Option<Landed>> {
        let spelled = self.locate_dots(path, flavour, false);
        if !self.landing {
            return vec![Some(Landed::plain(spelled))];
        }
        let mapping = self.mapping(path, flavour);
        let relative =
            matches!(path, Spelling::Plain(text) if !text.starts_with(flavour.separators()));
        let git_bash = self.cwd.windows() && flavour == Flavour::Posix && relative;
        let Some(links) = self.links.as_ref().map(|links| links.tree()) else {
            let mut landings: Vec<Option<Landed>> = self
                .tree
                .lands(spelled, mapping, None, &self.budget)
                .into_iter()
                .map(|landed| landed.map(Landed::plain))
                .collect();
            if git_bash {
                for folder in &self.mounts {
                    landings.extend(
                        self.tree
                            .lands(
                                self.locate_dots(path, flavour, true),
                                None,
                                Some((folder.clone(), self.cwd.root.clone())),
                                &self.budget,
                            )
                            .into_iter()
                            .map(|landed| landed.map(Landed::plain)),
                    );
                }
            }
            return landings;
        };
        let kept = self.locate_dots(path, flavour, true);
        let walked = links.land(
            &self.tree,
            kept.clone(),
            mapping.clone(),
            None,
            &self.budget,
        );
        let first = walked.as_ref().and_then(|landed| landed.first_hop);
        // Where one mount's folder is below another's, the walk through the
        // mounts alone reads each (see `mount`): a path no link is on lands
        // there too.
        let overlapping: Vec<Option<Landed>> = if self.tree.any() {
            self.tree
                .lands(spelled.clone(), mapping.clone(), None, &self.budget)
                .into_iter()
                .skip(1)
                .map(|landed| landed.map(Landed::plain))
                .collect()
        } else {
            Vec::new()
        };
        let mut landings = vec![
            walked,
            links.land(&self.tree, spelled, mapping.clone(), None, &self.budget),
        ];
        landings.extend(overlapping);
        if let Some(first) = first {
            for (at, part) in kept.parts.iter().enumerate().skip(first) {
                if part != ".." {
                    continue;
                }
                let mut raw = Loc::at(kept.root.clone());
                for part in &kept.parts[..at] {
                    if part == ".." {
                        raw.parts.pop();
                    } else {
                        raw.parts.push(part.clone());
                    }
                }
                raw.parts.extend(kept.parts[at..].iter().cloned());
                landings.push(links.land(&self.tree, raw, mapping.clone(), None, &self.budget));
            }
        }
        if git_bash {
            for folder in &self.mounts {
                landings.push(links.land(
                    &self.tree,
                    kept.clone(),
                    None,
                    Some((folder.clone(), self.cwd.root.clone())),
                    &self.budget,
                ));
            }
        }
        landings
    }

    /// Every location `path` names, each made absolute and landed (see
    /// [`landings`](Self::landings)), with each name it has on the way, each
    /// a link lends it and the link it ends at: `None` among them for a
    /// landing that cannot be finished.
    fn locations(&self, path: Spelling<'_>, flavour: Flavour) -> Vec<Option<Loc>> {
        let mut locations = Vec::new();
        for landed in self.landings(path, flavour) {
            let Some(landed) = landed else {
                locations.push(None);
                continue;
            };
            locations.push(Some(landed.loc.firm()));
            locations.extend(landed.names.into_iter().map(|name| Some(name.firm())));
            locations.extend(landed.lent.into_iter().map(|name| Some(name.firm())));
            locations.extend(landed.itself.map(|itself| Some(itself.firm())));
        }
        locations
    }

    /// The readings of a pattern cut at `cut` whose parts can pick a drive
    /// in a mount below the folder it starts in (see `mount`): each where
    /// the drive lands, with what is left of the pattern there; `None` for
    /// one past the budget. Empty for a path that is no pattern, and when no
    /// mount is named.
    /// [`picked`](Self::picked), of the drives in a mount alone: a link a
    /// pattern can pick is read as a name.
    fn picked_drives(
        &self,
        path: Spelling<'_>,
        cut: &Cut,
        flavour: Flavour,
        hidden: bool,
    ) -> Vec<Picked> {
        let Some(tail) = cut.tail.as_deref().filter(|_| self.landing) else {
            return Vec::new();
        };
        let hidden = hidden || flavour == Flavour::Windows;
        let matches = |part: &str, name: &str, windows: bool| {
            pattern_matches(part, name, flavour, hidden, windows)
        };
        let mapping = self.mapping(path, flavour);
        self.tree.picked(
            &cut.loc,
            tail,
            mapping.as_ref(),
            &self.letters,
            &matches,
            &self.budget,
        )
    }

    fn picked(&self, path: Spelling<'_>, cut: &Cut, flavour: Flavour, hidden: bool) -> Vec<Picked> {
        let Some(tail) = cut.tail.as_deref().filter(|_| self.landing) else {
            return Vec::new();
        };
        let hidden = hidden || flavour == Flavour::Windows;
        let matches = |part: &str, name: &str, windows: bool| {
            pattern_matches(part, name, flavour, hidden, windows)
        };
        let mapping = self.mapping(path, flavour);
        match &self.links {
            Some(links) => links.tree().picked(
                &self.tree,
                &cut.loc,
                tail,
                mapping.as_ref(),
                &self.letters,
                &matches,
                &self.budget,
            ),
            None => self.tree.picked(
                &cut.loc,
                tail,
                mapping.as_ref(),
                &self.letters,
                &matches,
                &self.budget,
            ),
        }
    }

    /// The words of a key or a credential that a pattern can pick: `~/.s*/id_rsa`
    /// picks `~/.ssh/id_rsa`, `/etc/sh*dow` the system's password hashes, and
    /// `~/.*` every dot file in the home directory, among them the secret
    /// ones. `None` for a path with no wildcard (judge it with
    /// [`place`](Self::place)), for one that is known only when it runs, and
    /// for one that picks no secret. `hidden` says a wildcard may match a
    /// leading dot, as for [`place_hidden`](Self::place_hidden).
    ///
    /// A part is matched against the names of each secret place one for one,
    /// as for the protected paths; a pattern that stops at a folder that only
    /// holds a secret picks no secret, since it reads that folder's name.
    /// What counts as a secret is the same as for `place`: the ones the
    /// caller named (`Paths::secrets`, whose words come first, and of which
    /// only a folder has something below its name), this home directory's,
    /// another user's (`/home/*/.ssh`), the root user's, and the system's
    /// own.
    #[must_use]
    pub fn picks_secret(
        &self,
        path: Spelling<'_>,
        flavour: Flavour,
        hidden: bool,
    ) -> Option<&'static str> {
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

    fn picks_one(
        &self,
        path: Spelling<'_>,
        flavour: Flavour,
        hidden: bool,
    ) -> Option<&'static str> {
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
                return Some(words);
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
    fn picks_at(
        &self,
        loc: &Loc,
        tail: &[String],
        flavour: Flavour,
        hidden: bool,
    ) -> Option<&'static str> {
        let stripped = loc.stripped();
        let folder = stripped.as_ref().unwrap_or(loc);
        let tail: Vec<&str> = tail.iter().map(String::as_str).collect();
        let hidden = hidden || flavour == Flavour::Windows;
        let windows = folder.windows();
        // A user's name in another home directory: any part picks it.
        const USER: &str = "\u{0}user";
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
                if picks(&tail, names, true, *is_folder, &named) {
                    return Some(words);
                }
            }
        }
        // This home directory's and the system's own, by their full place.
        for (entry, words, kind) in &self.sensitive {
            if *kind != Sensitivity::Secret || !above(folder, entry) {
                continue;
            }
            let names = &entry.parts[folder.parts.len()..];
            // A pattern in the secret folder itself goes below it.
            if names.is_empty() || (starts(&names[0]) && reaches(names)) {
                return Some(words);
            }
        }
        // The same places under another user's home directory and the root
        // user's: the folder holding the homes, a user's name, then the place.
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
                    return Some(words);
                }
                if !starts(name_at(folder.parts.len())) {
                    continue;
                }
                let names: Vec<String> = (folder.parts.len()..total)
                    .map(|at| name_at(at).to_string())
                    .collect();
                if reaches(&names) {
                    return Some(words);
                }
            }
        }
        None
    }

    /// Where a pattern lands, from the place of the folder before its first
    /// wildcard part and what the pattern can pick in it.
    fn pattern_place(
        place: Place,
        text: &str,
        tail: Option<&[String]>,
        flavour: Flavour,
        hidden: bool,
    ) -> Place {
        if matches!(place, Place::Inside | Place::Workspace { .. }) {
            match glob::shape(text, flavour) {
                // `.g*`, `*/.git`: can match hidden entries such as `.git`.
                Shape::Hidden => {
                    return Place::Sensitive(HIDDEN, Sensitivity::History);
                }
                // `*.log`, `*/*.o`: picks files inside the folder.
                Shape::Entries if place == (Place::Workspace { exact: true }) => {
                    // A PowerShell or cmd wildcard directly in the workspace
                    // folder can match the dot name `.git`, and reach what is
                    // in it; deeper down no `.git` is the model's to protect.
                    let hidden = hidden || flavour == Flavour::Windows;
                    let reaches = tail.is_some_and(|tail| {
                        let tail: Vec<&str> = tail.iter().map(String::as_str).collect();
                        glob::reaches_git(&tail, flavour, hidden)
                    });
                    if reaches {
                        return Place::Sensitive(HIDDEN, Sensitivity::History);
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

    /// A string that is the same for two spellings of the one file, for
    /// matching a script a line both writes and runs. `None` when `path` is
    /// not one definite file: a device or a wildcard.
    #[must_use]
    pub fn key(&self, path: Spelling<'_>, flavour: Flavour) -> Option<String> {
        let device = matches!(path, Spelling::Plain(text) if device(text, flavour).is_some());
        let long = self.plain(path, flavour);
        let path = long.as_deref().map_or(path, Spelling::Plain);
        if device || glob::has_wildcard(path.text()) || self.elsewhere(path, flavour) {
            return None;
        }
        self.locate(path, flavour).map(|loc| loc.key())
    }

    /// The absolute path `path` names, as it is spelled: `~` and `..` applied
    /// and the working directory put in front of a relative one, and nothing
    /// else read, so a symbolic link is not followed and a name is not folded
    /// to the case the disk keeps. A Windows long path is written as the plain
    /// path it names (`\\?\C:\x` is `C:\x`). `None` when the path is not one
    /// definite place on a disk: a device, or a path on another drive's own
    /// working directory (`D:x` from `C:`). A wildcard is not read: it is a
    /// part of the name, so the caller says the folder it expands in.
    #[must_use]
    pub fn absolute(&self, path: Spelling<'_>, flavour: Flavour) -> Option<PathBuf> {
        self.render_absolute(path, flavour, false)
    }

    /// The absolute path the system opens when it is handed `path`: like
    /// [`absolute`](Self::absolute), with `~` expanded, `.` dropped and the
    /// working directory put in front of a relative one, but a `..` is kept
    /// where it was written. The system applies a `..` after it has followed
    /// the link before it, so `link/../x` is the parent of what `link` points
    /// to, not the folder `link` is in: only a caller that can look at the
    /// disk can say where it lands, by walking the parts in order and
    /// following each link before the next `..` (what `canonicalize` does). A
    /// `..` with nothing above it (`/..`) is dropped, as the system does. `None`
    /// in the same cases as `absolute`.
    #[must_use]
    pub fn opened(&self, path: Spelling<'_>, flavour: Flavour) -> Option<PathBuf> {
        self.render_absolute(path, flavour, true)
    }

    fn render_absolute(&self, path: Spelling<'_>, flavour: Flavour, keep: bool) -> Option<PathBuf> {
        let device = matches!(path, Spelling::Plain(text) if device(text, flavour).is_some());
        let long = self.plain(path, flavour);
        let path = long.as_deref().map_or(path, Spelling::Plain);
        if device || self.elsewhere(path, flavour) {
            return None;
        }
        Some(PathBuf::from(
            self.locate_dots(path, flavour, keep).render(),
        ))
    }

    /// The plain path a Windows long path names (`\\?\C:\x` is `C:\x`,
    /// `\\?\UNC\server\share\x` is `\\server\share\x`); `None` for a path
    /// that is not one.
    fn plain(&self, path: Spelling<'_>, flavour: Flavour) -> Option<String> {
        let Spelling::Plain(text) = path else {
            return None;
        };
        if flavour != Flavour::Windows || verbatim(text).is_none() {
            return None;
        }
        match windows_root(text)? {
            (Root::Drive(letter), rest) => Some(format!("{letter}:\\{rest}")),
            (Root::Unc(share), rest) => Some(format!("\\\\{}\\{rest}", share.replace('/', "\\"))),
            (Root::Unix, _) => None,
        }
    }

    /// Whether `path` is on a drive's own working directory (`C:x`, `C:`)
    /// and the working directory is not on that drive, so which folder it
    /// is depends on the process: known only when it runs.
    fn elsewhere(&self, path: Spelling<'_>, flavour: Flavour) -> bool {
        let Spelling::Plain(text) = path else {
            return false;
        };
        flavour == Flavour::Windows
            && drive(text).is_some_and(|(letter, rest)| {
                !rest.starts_with(flavour.separators())
                    && !matches!(self.cwd.root, Root::Drive(cwd) if cwd == letter)
            })
    }

    /// The location a path names, made absolute however it was spelled, and
    /// landed (the first of [`landings`](Self::landings)); `None` for a
    /// landing past the budget.
    fn locate(&self, path: Spelling<'_>, flavour: Flavour) -> Option<Loc> {
        self.landings(path, flavour)
            .into_iter()
            .next()
            .flatten()
            .map(|landed| landed.loc.firm())
    }

    /// The work of placing `path` once (see `testing::mount_work`): what
    /// [`place`](Self::place) spends of a fresh resolver's budget, and the
    /// place.
    #[cfg(any(feature = "__testing", test))]
    pub(crate) fn mount_work(
        paths: &Paths,
        path: Spelling<'_>,
        flavour: Flavour,
    ) -> (usize, Place) {
        let resolver = Self::new(paths);
        let before = resolver.budget.left();
        let place = resolver.place(path, flavour);
        (before - resolver.budget.left(), place)
    }

    /// The work of placing `path` once (see `testing::link_work`): what
    /// [`place`](Self::place) spends of a fresh budget, how many places it
    /// reads the path as, and whether the tree of links this resolver reads
    /// is the one kept with the links (not one built for the call).
    #[cfg(any(feature = "__testing", test))]
    pub(crate) fn link_work(
        paths: &Paths,
        path: Spelling<'_>,
        flavour: Flavour,
    ) -> (usize, usize, bool) {
        let resolver = Self::new(paths);
        let kept = match (paths.links.kept(), &resolver.links) {
            (Some(kept), Some(used)) => Arc::ptr_eq(kept, used),
            _ => false,
        };
        let before = resolver.budget.left();
        let readings = resolver
            .readings(path, flavour, false, true, Writes::No, true)
            .len();
        (before - resolver.budget.left(), readings, kept)
    }

    /// The work each call of `place` on one resolver spends, in turn: the
    /// budget is the resolver's, shared by every question asked of it.
    #[cfg(any(feature = "__testing", test))]
    pub(crate) fn work_of_each(
        paths: &Paths,
        spellings: &[&str],
        flavour: Flavour,
    ) -> (Vec<usize>, Vec<Place>) {
        let resolver = Self::new(paths);
        let mut work = Vec::new();
        let mut places = Vec::new();
        for text in spellings {
            let before = resolver.budget.left();
            places.push(resolver.place(Spelling::Plain(text), flavour));
            work.push(before - resolver.budget.left());
        }
        (work, places)
    }

    /// The work each call of `picks_secret` on one resolver spends, in turn,
    /// and the words each picks: the budget is the resolver's, shared by every
    /// question asked of it.
    #[cfg(any(feature = "__testing", test))]
    pub(crate) fn picks_work_of_each(
        paths: &Paths,
        spellings: &[&str],
        flavour: Flavour,
    ) -> (Vec<usize>, Vec<Option<&'static str>>) {
        let resolver = Self::new(paths);
        let mut work = Vec::new();
        let mut picks = Vec::new();
        for text in spellings {
            let before = resolver.budget.left();
            picks.push(resolver.picks_secret(Spelling::Plain(text), flavour, false));
            work.push(before - resolver.budget.left());
        }
        (work, picks)
    }

    /// Whether some place `path` may land cannot be told: it goes through
    /// more links than any system follows, through a link that cannot be
    /// read or placed, or past the work one resolver may spend. A guard that
    /// lets a read of a place only known when it runs through says this one
    /// is not safe, since the caller said a link is on its way.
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
                .picked(path, cut, flavour, true)
                .iter()
                .any(Option::is_none),
        })
    }

    /// Whether `path`, read literally (a wildcard a character of a name),
    /// goes through a link the caller named: a link may be named `[x]`, so a
    /// path that spells such a name is the one path through it.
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

    /// Whether `share` (`server/share`, lower case) is one of the caller's
    /// own: its working directory, home directory, a workspace folder, a
    /// protected path or a secret it names is on it. A path spelled from it
    /// is the caller's own place, not a disk that may be this machine's.
    fn on_callers_share(&self, share: &str) -> bool {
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
                .any(|(loc, ..)| on(loc))
    }

    /// Whether `path` is spelled from an administrative share (`\\host\C$`,
    /// `\\host\ADMIN$`) the caller's own paths are not on: it is read as the
    /// disk it may be, so a place of the caller's own that the disk has is not
    /// where the share is, which is outside whatever the disk holds.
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

    /// Whether a link the caller named takes `path` to another machine, a
    /// share (`\\server\share`), where its spelling does not say so: where
    /// it lands, never a name a link lends it. Reading it offers the user's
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

    /// Whether `name` is the user whose home directory the caller gave: the
    /// folder it is in has that name (`me` for `/home/me`, `C:\Users\me` and
    /// `/Users/me`), without regard to case on a Mac and on Windows, where
    /// the system takes none. `~me` is the home directory itself, not
    /// another user's.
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
    /// than that: a path that may be in any of several folders lands where
    /// the most serious of them does, and never in the workspace's own place.
    /// The first of two as serious as each other.
    // Not API: the order places are told by, which may change in any release.
    #[doc(hidden)]
    #[must_use]
    pub fn most_serious_beyond(places: impl IntoIterator<Item = Place>) -> Place {
        places.into_iter().fold(Place::Outside, |best, place| {
            if severity(place) > severity(best) {
                place
            } else {
                best
            }
        })
    }

    /// Whether a link the caller named has a wildcard or a brace in its
    /// name (`[x]`, `{a,b}`): then a word that spells that name is the one
    /// path through it, not a pattern.
    // Not API: a question the guards ask of the links, which may change in
    // any release.
    #[doc(hidden)]
    #[must_use]
    pub fn wild_links(&self) -> bool {
        self.links.as_ref().is_some_and(|links| links.tree().wild())
    }

    /// The words of what a link the caller named at or below `path` lands
    /// on, for a tool that follows the links it meets (`grep -R`, `find -L`,
    /// `chown -RL`, `shutil.copytree`): a key or a credential, a protected
    /// path, the home directory, a folder holding it, the root of a disk, a
    /// disk, a place only known when it runs, or a place that, read all the
    /// way down, reaches a key. `None` when no link at or below it does, and
    /// for a tool that does not follow links (`grep -r`, `rm -rf`, `mv`,
    /// `chown -R`), which the guard asks no such thing of. What each folder
    /// holds is worked out once, when the tree is built, so this costs a
    /// lookup for each part of the path, whatever the number of links.
    // Not API: a question the guards ask of the links, which may change in
    // any release.
    #[doc(hidden)]
    #[must_use]
    pub fn linked_holder(&self, path: Spelling<'_>, flavour: Flavour) -> Option<&'static str> {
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
                return Some(Place::Unknown.words());
            };
            if cut.lent {
                continue;
            }
            if let Some(held) = links.held(&cut.loc, &self.budget) {
                found = Some(found.map_or(held, |known| known.max(held)));
            }
        }
        let held = found?;
        let serious = matches!(
            held.place,
            Place::Sensitive(_, Sensitivity::Secret)
                | Place::Protected(_)
                | Place::Home { .. }
                | Place::Top("the root of the disk")
                | Place::Disk
                | Place::Unknown
        );
        (serious || held.reaches).then(|| held.place.words())
    }

    /// Where the drive mounts are read for `path`: on a POSIX machine every
    /// POSIX path is on its root, the working directory's included; on
    /// Windows, only a POSIX path written from `/` (a Git Bash line's), on
    /// the root a `/` is read on there. A Windows spelling has none.
    fn mapping(&self, path: Spelling<'_>, flavour: Flavour) -> Option<Root> {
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

    /// The location a path names, with its `..` applied, or with `keep` left
    /// where they were written (see [`Loc::walk_dots`]).
    fn locate_dots(&self, path: Spelling<'_>, flavour: Flavour, keep: bool) -> Loc {
        let separators = flavour.separators();
        let text = match path {
            Spelling::Home(rest) => {
                return self.spelled_home.clone().walk_dots(rest, flavour, keep)
            }
            Spelling::Plain(text) => text,
        };
        if flavour == Flavour::Windows {
            if let Some((letter, rest)) = drive(text) {
                // `C:x` is from the drive's own working directory, which is
                // the working directory when it is on that drive (`elsewhere`
                // says it is not).
                if !rest.starts_with(separators) {
                    return self.cwd.clone().walk_dots(rest, flavour, keep);
                }
                return Loc::at(Root::Drive(letter)).walk_dots(rest, flavour, keep);
            }
            if let Some((share, rest)) = unc(text) {
                // The caller's own share is the share it is spelled from; any
                // other administrative share may be this machine's disk.
                let root = if self.on_callers_share(&share) {
                    Root::Unc(share)
                } else {
                    share_root(share)
                };
                return Loc::at(root).walk_dots(rest, flavour, keep);
            }
        }
        if text.starts_with(separators) {
            let root = if self.cwd.windows() {
                self.cwd.root.clone()
            } else {
                Root::Unix
            };
            return Loc::at(root).walk_dots(text, flavour, keep);
        }
        self.cwd.clone().walk_dots(text, flavour, keep)
    }

    /// How a pattern part is matched against a protected or a named path's
    /// name: as [`named_matches`] where one may be a pattern spelled out, and
    /// as [`pattern_matches`] otherwise, which gives the same answer.
    fn matcher(&self) -> fn(&str, &str, Flavour, bool, bool) -> bool {
        if self.wild_names {
            named_matches
        } else {
            pattern_matches
        }
    }

    /// The caller's words for the secret it named that `loc` (read as
    /// [`Loc::other_spelling`] spells it too) is, or is under.
    fn named_at(&self, loc: &Loc) -> Option<&'static str> {
        self.secrets
            .iter()
            .find(|(secret, ..)| below(loc, secret))
            .map(|(_, words, _)| *words)
    }

    /// Where a path lands. A protected path, or one under it, is `Protected`
    /// before anything else but the home directory itself, and a secret the
    /// caller named, or a path under it, is `Sensitive` as a key is, right
    /// after it. A verdict that would otherwise be harmless is `Protected`
    /// too when the path holds a protected one (`holding`), so a delete of
    /// the folder is a delete of it; a verdict that is already risky keeps
    /// its own place and words.
    fn judge(&self, loc: &Loc, flavour: Flavour, holding: bool) -> Place {
        if loc.parts.is_empty() {
            return Place::Top("the root of the disk");
        }
        // The home directory, or a folder holding it. A name that is the
        // home directory's without case (a Mac's file system ignores it too)
        // or by its Windows short name is the same folder.
        let stripped = loc.stripped();
        let strip = stripped.as_ref().unwrap_or(loc);
        if strip.parts.is_empty() {
            return Place::Top("the root of the disk");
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
        if let Some((_, words, _)) = self.protected.iter().find(|(file, ..)| below(strip, file)) {
            return Place::Protected(words);
        }
        // A secret the caller named wins over the workspace, a temporary
        // folder and the places core knows, as a protected path does.
        if let Some(words) = self.named_at(strip) {
            return Place::Sensitive(words, Sensitivity::Secret);
        }
        let place = self.judge_plain(loc, strip, flavour);
        if holding && place.harmless() {
            if let Some((_, words, _)) = self.protected.iter().find(|(file, ..)| above(strip, file))
            {
                return Place::Protected(words);
            }
        }
        // A folder that is, or holds, a mount's folder holds each drive in
        // it: what is in it, read or sent whole, is what is on the drives.
        // The workspace too: a folder of it may be a drive.
        let drive = Place::Top("the root of the disk");
        if holding
            && (severity(drive) >= severity(place) || matches!(place, Place::Workspace { .. }))
            && self.landing
            && (matches!(loc.root, Root::Unix) || loc.root.same(&self.cwd.root))
            && self.tree.holds_mount(loc, &self.budget)
        {
            return drive;
        }
        place
    }

    /// `loc` is the location as spelled, `strip` the same with a Mac's links
    /// dropped. The workspace and the temporary folders are matched by the
    /// spelling on any system but a Mac, the secrets always by the stripped.
    fn judge_plain(&self, spelled: &Loc, strip: &Loc, flavour: Flavour) -> Place {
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
                    return Place::Sensitive("the repository's history", Sensitivity::History);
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
            return Place::Top("a system folder");
        }
        if loc.parts.len() == 1 {
            return Place::Top("a top-level folder");
        }
        Place::Outside
    }
}

/// What a POSIX system keeps readable in `/dev`: what discards, what is
/// random or zero, and the terminal and standard streams. Every other device
/// is a way to the disk or the memory.
const DEV_READABLE: [&str; 8] = [
    "null", "zero", "random", "urandom", "tty", "stdin", "stdout", "stderr",
];

/// What is readable in `/proc` without being one process's secrets: the
/// machine's own facts. Everything else, and every process's folder (`self`
/// and a number: its environment, memory, command line, maps, and `root` and
/// `cwd`, which lead to any file), is not.
const PROC_READABLE: [&str; 6] = [
    "cpuinfo",
    "meminfo",
    "version",
    "loadavg",
    "uptime",
    "filesystems",
];

impl Resolver {
    /// Every location `path` names (see [`locations`](Self::locations));
    /// empty when it is known only when it runs (see [`place`](Self::place)).
    fn resolved(&self, path: Spelling<'_>, flavour: Flavour) -> Vec<Loc> {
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

    /// The words of what the kernel serves that `path` is, on a POSIX
    /// machine: a device under `/dev` that is not one of the few safe to read
    /// (`null`, `zero`, `random`, `urandom`, `tty`, the standard streams
    /// `stdin`, `stdout`, `stderr` and descriptors 0 to 2), or anything under
    /// `/proc` that is not one of the machine's own facts (`cpuinfo`,
    /// `meminfo`, ...): a process's environment, memory and command line, and
    /// its `root` and `cwd`, which lead to any file. Names compare without
    /// case, since a Mac does not; `None` for any other path and on Windows.
    ///
    /// A guard that lets reads through uses it to refuse these: they are
    /// files only by name, and what they hold is the agent's own keys.
    #[must_use]
    pub fn kernel(&self, path: Spelling<'_>, flavour: Flavour) -> Option<&'static str> {
        if flavour != Flavour::Posix {
            return None;
        }
        self.resolved(path, flavour).iter().find_map(kernel_at)
    }

    /// Whether `path` is in a git repository's own folder, at any depth
    /// (`vendor/x/.git/hooks/pre-commit`, not only the workspace's `.git`):
    /// `Some(words)` with what a reason calls it. A hook is a program git
    /// runs later, so it is named for that, and anything else in `.git` is
    /// the repository's history. Names read as for the workspace's own
    /// `.git`, without case and, on Windows, by short name.
    #[must_use]
    pub fn git(&self, path: Spelling<'_>, flavour: Flavour) -> Option<&'static str> {
        let windows = flavour == Flavour::Windows;
        self.resolved(path, flavour)
            .iter()
            .find_map(|loc| git_at(loc, windows))
    }
}

/// [`Resolver::kernel`] of one location.
fn kernel_at(loc: &Loc) -> Option<&'static str> {
    if !matches!(loc.root, Root::Unix) {
        return None;
    }
    let names: Vec<&str> = loc.parts.iter().map(String::as_str).collect();
    let is = |name: &str, other: &str| name.eq_ignore_ascii_case(other);
    match names.as_slice() {
        [dev, rest @ ..] if is(dev, "dev") => {
            let readable = match rest {
                [name] => DEV_READABLE.iter().any(|ok| is(name, ok)),
                [fd, number] => is(fd, "fd") && matches!(*number, "0" | "1" | "2"),
                _ => false,
            };
            (!readable).then_some("a device file")
        }
        [proc, rest @ ..] if is(proc, "proc") => {
            let readable = matches!(rest, [name] if PROC_READABLE.iter().any(|ok| is(name, ok)));
            (!readable).then_some("the kernel's process files")
        }
        _ => None,
    }
}

/// [`Resolver::git`] of one location.
fn git_at(loc: &Loc, windows: bool) -> Option<&'static str> {
    let at = loc
        .parts
        .iter()
        .position(|part| same_fold(part, ".git") || (windows && short_git(part)))?;
    let hooks = loc
        .parts
        .get(at + 1)
        .is_some_and(|part| same_fold(part, "hooks"));
    Some(if hooks {
        "a git hook, which runs code"
    } else {
        "the repository's history"
    })
}

impl Resolver {
    /// Whether a path written from the working directory, with nothing in it
    /// that climbs (no `..`), no `~`, no drive and no variable, can only land
    /// in the agent's own workspace: the working directory is in a workspace
    /// folder that holds no key, a startup file or another sensitive place,
    /// and is not under `/dev` or `/proc`. Such a path is not a secret, and a
    /// guard that asks of many paths may skip resolving it.
    #[must_use]
    pub fn cwd_is_clear(&self) -> bool {
        self.cwd_clear == CwdClear::Clear
    }

    /// As [`cwd_is_clear`](Self::cwd_is_clear) with no secret named in
    /// `Paths::secrets`: whether a plain path from the working directory can
    /// land on no key of core's own, so the secrets the caller names are the
    /// only ones it can be. A guard that skips resolving such a path when the
    /// working directory is clear looks it up among the named ones instead
    /// when only this is true.
    #[must_use]
    pub fn cwd_is_clear_but_for_named(&self) -> bool {
        self.cwd_clear != CwdClear::No
    }

    /// How `path`s are spelled on the machine these directories describe:
    /// `Windows` when the home directory is a Windows path, `Posix`
    /// otherwise, the way [`new`](Self::new) tells the two apart.
    #[must_use]
    pub fn flavour(&self) -> Flavour {
        if self.spelled_home.windows() {
            Flavour::Windows
        } else {
            Flavour::Posix
        }
    }

    /// Whether a sensitive place can lie inside `folder`: it is, or holds, a
    /// sensitive place of this home directory, another user's home
    /// directory, or the root user's. Names compare as `sensitive_at` does.
    fn holds_sensitive(&self, folder: &Loc) -> bool {
        self.sensitive
            .iter()
            .any(|(entry, ..)| above(folder, entry))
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
    /// is under: below this home directory, below the same place in another
    /// user's home directory (a sibling folder of this one, or the root
    /// user's), or one of the system's own secrets. Names compare without
    /// case on every host, and by their Windows short names on Windows.
    fn sensitive_at(&self, loc: &Loc) -> Option<(&'static str, Sensitivity)> {
        let windows = loc.windows();
        if let Some((_, words, kind)) = self.sensitive.iter().find(|(file, ..)| below(loc, file)) {
            return Some((words, *kind));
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
                return Some((words, *kind));
            }
        }
        None
    }
}

impl Resolver {
    /// Whether reading what `path` names can reach a secret
    /// ([`Sensitivity::Secret`] place, core's own or one the caller named in
    /// `Paths::secrets`) below it, that [`place`](Self::place) does not say.
    /// A path that is itself a secret, or inside one, is `place`'s to say;
    /// this is for a folder read whole, and for a pattern. Only a folder the
    /// caller named has something below its name for a pattern to go into.
    ///
    /// With `deep`, what the path names is read with everything below it (a
    /// recursive search, a listing of every name), so a folder holding a
    /// secret reaches it, and so does a pattern that picks a folder holding
    /// one. Without it only what the path names is read: a folder is not
    /// opened, and a pattern reaches a secret only when it picks the secret
    /// itself (or goes below it).
    ///
    /// A pattern is read as the shell reads it, with `hidden` for a shell
    /// whose wildcards match a leading dot (`dotglob`); Windows wildcards
    /// always do. A path known only when it runs may reach any, so it does.
    #[must_use]
    pub fn reaches_secret(
        &self,
        path: Spelling<'_>,
        flavour: Flavour,
        hidden: bool,
        deep: bool,
    ) -> bool {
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
            if self.reaches_at(&cut.loc, &tail, flavour, hidden, deep) {
                return true;
            }
            // A folder read all the way down that holds a mount's folder reads
            // each drive in it.
            if deep && cut.tail.is_none() && self.holds_drives(&cut.loc, path, flavour) {
                let drives = self
                    .letters
                    .iter()
                    .map(|&letter| Loc::at(Root::Drive(letter)));
                if drives
                    .into_iter()
                    .any(|drive| self.reaches_at(&drive, &[], flavour, hidden, true))
                {
                    return true;
                }
            }
            self.picked_reaches(path, &cut, flavour, hidden, deep)
        })
    }

    /// Whether `folder`, where `path` lands, is or holds the folder of a
    /// drive mount, read as one there (see [`mapping`](Self::mapping)).
    fn holds_drives(&self, folder: &Loc, path: Spelling<'_>, flavour: Flavour) -> bool {
        self.landing
            && self
                .mapping(path, flavour)
                .is_some_and(|root| folder.root.same(&root))
            && self.tree.holds_mount(folder, &self.budget)
    }

    /// Whether a pattern reaches a secret through a drive in a mount it can
    /// pick: what the drive's path lands on, or what the rest of the pattern
    /// reaches there.
    fn picked_reaches(
        &self,
        path: Spelling<'_>,
        cut: &Cut,
        flavour: Flavour,
        hidden: bool,
        deep: bool,
    ) -> bool {
        self.picked(path, cut, flavour, hidden)
            .into_iter()
            .any(|reading| match reading {
                // The drive's path itself is a secret: `place` says it of the
                // pattern's own path, and of this one nothing does.
                Some((loc, None)) => {
                    self.secret_at(&loc.clone().firm()).is_some()
                        || self.reaches_at(&loc, &[], flavour, hidden, deep)
                }
                Some((loc, Some(tail))) => self.reaches_at(&loc, &tail, flavour, hidden, deep),
                None => true,
            })
    }

    /// Whether reading from `loc`, the folder before a pattern's first
    /// wildcard part (or the whole path), with the pattern's parts `tail`
    /// (none for a plain path), reaches a secret (see `reaches_secret`).
    fn reaches_at(
        &self,
        loc: &Loc,
        tail: &[String],
        flavour: Flavour,
        hidden: bool,
        deep: bool,
    ) -> bool {
        let stripped = loc.stripped();
        let folder = stripped.as_ref().unwrap_or(loc);
        // Each secret, the folder it is looked up from, and whether it is a
        // folder: core's own are read as folders, the caller's as it says.
        let secrets = || {
            self.secrets
                .iter()
                .map(|(entry, _, is_folder)| (entry, folder, *is_folder))
                .chain(
                    self.sensitive
                        .iter()
                        .filter(|(_, _, kind)| *kind == Sensitivity::Secret)
                        .map(|(entry, ..)| (entry, folder, true)),
                )
        };
        if secrets().any(|(entry, from, _)| below(from, entry)) {
            return true;
        }
        let holds_homes = deep && self.holds_homes(folder);
        if tail.is_empty() {
            return holds_homes || (deep && secrets().any(|(entry, from, _)| above(from, entry)));
        }
        let windows = folder.windows();
        let hidden = hidden || flavour == Flavour::Windows;
        let tail: Vec<&str> = tail.iter().map(String::as_str).collect();
        holds_homes
            || secrets().any(|(entry, from, is_folder)| {
                above(from, entry) && {
                    let names = &entry.parts[from.parts.len()..];
                    let matches = self.matcher();
                    picks(&tail, names, !deep, is_folder, &|part, name| {
                        matches(part, name, flavour, hidden, windows)
                    })
                }
            })
    }

    /// The words of a key or a credential `loc` is, or is under: one the
    /// caller named, or one core knows of.
    fn secret_at(&self, loc: &Loc) -> Option<&'static str> {
        self.named_at(loc).or_else(|| {
            self.sensitive_at(loc)
                .filter(|(_, kind)| *kind == Sensitivity::Secret)
                .map(|(words, _)| words)
        })
    }

    /// Whether `folder` is, or holds, another user's home directory or the
    /// root user's, whose own secrets are in it.
    fn holds_homes(&self, folder: &Loc) -> bool {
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

    /// The words of a protected path that a pattern can pick, by name.
    /// `folder` is where the pattern starts (the folder before its first
    /// wildcard part), `tail` the pattern's parts from there, and `place`
    /// what the pattern would be without the protected paths.
    ///
    /// The pattern's parts are matched against the path's names below
    /// `folder`, one for one. A pattern that reaches the path itself, or goes
    /// below it, picks it, and wins over any place but the workspace or a
    /// temporary folder itself. One that stops at a folder holding the path
    /// picks that folder, which counts only where the place is harmless and
    /// the path is not only being written into (`holding`).
    fn picks_protected(
        &self,
        folder: &Loc,
        tail: Option<&[String]>,
        flavour: Flavour,
        hidden: bool,
        place: Place,
        holding: bool,
    ) -> Option<&'static str> {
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
        let hidden = hidden || flavour == Flavour::Windows;
        let folders = holding && place.harmless();
        self.protected.iter().find_map(|(path, words, is_folder)| {
            if !above(folder, path) {
                return None;
            }
            let names = &path.parts[folder.parts.len()..];
            let windows = path.windows();
            let matches = self.matcher();
            let reach = |whole: bool| {
                let tail: Vec<&str> = tail.iter().map(String::as_str).collect();
                picks(&tail, names, whole, *is_folder, &|part, name| {
                    matches(part, name, flavour, hidden, windows)
                })
            };
            (reach(true) || (folders && reach(false))).then_some(*words)
        })
    }
}

/// Whether a spelled name is the protected `name`: the same without case on
/// every host (some file systems on POSIX hosts ignore it, and what a
/// protected path is spelled as is the caller's to say), canonically the
/// same (see [`same_canonical`]), or, on Windows, its 8.3 short name.
fn same_name(spelled: &str, name: &str, windows: bool) -> bool {
    same_fold(spelled, name)
        || same_canonical(spelled, name)
        || (windows && spelled.contains('~') && short_name(spelled, name))
}

/// Whether two names that are not both ASCII are canonically the same
/// without case: equal once decomposed ([`canonical::decomposed`]), by
/// [`fold`]. APFS and HFS+ open `café` spelled with one `é` or with `e` and a
/// combining accent as one file, and HFS+ keeps the second on disk. Names
/// that differ in their marks stay apart. A place is never judged the
/// workspace by it: [`Loc::holds`] compares the workspace as spelled; only
/// [`Resolver::workspace_of`], which folds case as well, reads either
/// spelling as the workspace's.
fn same_canonical(a: &str, b: &str) -> bool {
    !(a.is_ascii() && b.is_ascii()) && {
        let (a, b) = (canonical::decomposed(a), canonical::decomposed(b));
        a.iter().map(|&c| fold(c)).eq(b.iter().map(|&c| fold(c)))
    }
}

/// The path `text` as `path` is spelled, from another text.
fn respell<'b>(path: Spelling<'_>, text: &'b str) -> Spelling<'b> {
    match path {
        Spelling::Plain(_) => Spelling::Plain(text),
        Spelling::Home(_) => Spelling::Home(text),
    }
}

/// The most parts of one pattern that are read as `.` and `..`: each makes
/// three readings, so more would be too many to read.
pub(crate) const MOST_CLIMBING: usize = 4;

/// The other readings of a POSIX pattern with parts that can match `..`: a
/// part that starts with a literal dot and matches `..` (`.*`, `.?`, `.[.]`,
/// `.[!a]`) stands for `.` and `..` as well as the names it picks, in an old
/// shell that matches them (bash 3.2, dash; bash 5 and zsh do not, and the
/// guard cannot know which runs the line). Each reading puts `.` or `..`
/// for such a part; none when no part can. PowerShell and cmd wildcards are
/// not read this way.
fn climbing(text: &str, flavour: Flavour) -> Vec<String> {
    if flavour != Flavour::Posix || !text.contains('.') || !glob::has_wildcard(text) {
        return Vec::new();
    }
    let parts: Vec<&str> = text.split('/').collect();
    let can: Vec<usize> = parts
        .iter()
        .enumerate()
        .filter(|(_, part)| {
            part.starts_with('.')
                && glob::has_wildcard(part)
                && glob::matches(part, "..", Flavour::Posix, false)
        })
        .map(|(at, _)| at)
        .take(MOST_CLIMBING)
        .collect();
    if can.is_empty() {
        return Vec::new();
    }
    // Each such part is its own name (0), `.` (1) or `..` (2); all names is
    // the text itself.
    let total = 3_usize.pow(u32::try_from(can.len()).unwrap_or(0));
    (1..total)
        .map(|mut choice| {
            let mut read = parts.clone();
            for &at in &can {
                read[at] = match choice % 3 {
                    1 => ".",
                    2 => "..",
                    _ => read[at],
                };
                choice /= 3;
            }
            read.join("/")
        })
        .collect()
}

/// How serious a place is to touch, for choosing among the readings of a
/// pattern: the agent's own, beyond it, a system folder, the home directory
/// or what holds the workspace, history or a startup file, a caller's own
/// path, a key.
fn severity(place: Place) -> u8 {
    match place {
        Place::Inside | Place::Temp { .. } | Place::Null | Place::Session(_) => 0,
        Place::Outside | Place::Unknown | Place::Registry => 1,
        Place::Top(_) => 2,
        Place::Workspace { .. } | Place::Home { .. } => 3,
        Place::Protected(_) => 5,
        Place::Sensitive(_, Sensitivity::Secret) | Place::Disk => 6,
        _ => 4,
    }
}

/// `c` as the widest reading of "the same without case" has it: the one
/// character its upper case is, then the one its lower case is, so the long
/// s `ſ`, the Kelvin sign `K`, the Ångström sign `Å`, the Ohm sign `Ω` and the
/// capital sharp s `ẞ` are an `s`, a `k`, an `å`, an `ω` and a `ß`; a
/// character whose case is more than one stays itself. APFS folds this far;
/// NTFS does not (its table maps `ſ` up and leaves the signs alone), so this
/// is used only where matching too much fails closed (the home directory,
/// the sensitive places, protected paths and `.git`), and never for the
/// workspace or a temporary folder, where it would make another folder the
/// agent's own.
fn fold(c: char) -> char {
    let upper = single(c.to_uppercase()).unwrap_or(c);
    single(upper.to_lowercase()).unwrap_or(upper)
}

/// The one character `chars` yields; `None` for none or several.
fn single(mut chars: impl Iterator<Item = char>) -> Option<char> {
    let only = chars.next()?;
    chars.next().is_none().then_some(only)
}

/// Whether two names are the same without case, by [`fold`].
fn same_fold(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
        || (!(a.is_ascii() && b.is_ascii()) && a.chars().map(fold).eq(b.chars().map(fold)))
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

/// Whether a pattern part can pick `name`, the name of a protected path or
/// of a secret the caller named: as [`pattern_matches`], or as the name
/// itself, spelled out. A shell that finds no match for a pattern hands it on
/// as written (`cat app/[id]/x.json` opens `app/[id]/x.json` when `[id]`
/// matches no `i` or `d`), and a word the line quotes, escapes or gives a
/// literal path parameter is that name, so a bracket or a star there may be a
/// character of the name. Matching it too fails closed.
fn named_matches(part: &str, name: &str, flavour: Flavour, hidden: bool, windows: bool) -> bool {
    pattern_matches(part, name, flavour, hidden, windows)
        // A name with a wildcard character in it can be a pattern part
        // spelled out that the pattern does not match, and a name that is not
        // all ASCII can be the same name by a fold the pattern does not make
        // (`ſ` for `s`, the Kelvin sign for `k`); any other is read as the
        // pattern reads it already.
        || ((has_wild_character(name) || !(part.is_ascii() && name.is_ascii()))
            && same_name(part, name, windows))
}

/// Whether a name holds a character a pattern reads as a wildcard.
fn has_wild_character(name: &str) -> bool {
    name.bytes()
        .any(|byte| matches!(byte, b'*' | b'?' | b'[' | b']' | b'`'))
}

/// Whether a pattern part can pick `name`, or on Windows its short name,
/// without case.
fn pattern_matches(part: &str, name: &str, flavour: Flavour, hidden: bool, windows: bool) -> bool {
    if !could_pick(part, name, windows) {
        return false;
    }
    let fold = |part: &str, name: &str| {
        if is_plain_pattern(part) && name.is_ascii() {
            return plain_matches(part.as_bytes(), name.as_bytes(), hidden);
        }
        glob::matches(part, name, flavour, hidden)
            || glob::matches(&part.to_lowercase(), &name.to_lowercase(), flavour, hidden)
    };
    // A pattern and a name that are not both ASCII are matched as well with
    // the marks of both dropped, as APFS and HFS+ read them: the disk may keep
    // either canonical spelling, so `caf?` and `caf[é]` pick `café` both ways
    // (see [`same_canonical`]). Every caller fails closed on a match too many.
    fold(part, name)
        || (!(part.is_ascii() && name.is_ascii())
            && fold(
                &canonical::without_marks(part),
                &canonical::without_marks(name),
            ))
        || (windows && short_form(name).is_some_and(|short| fold(part, &short)))
}

/// Whether a pattern part may pick `name` (see [`pattern_matches`]), by a
/// test that is cheaper than matching and never says no where matching says
/// yes: a pattern is matched against every protected path, startup file and
/// secret below its folder, and a line can hold thousands of patterns, each
/// its own (PowerShell's `sc *a0 x;.\b;sc *a1 x;.\b;…` to the length limit
/// took half a second).
///
/// Every letter and digit of the part before its first `[` (a class) and
/// first backtick (which makes the next character itself on Windows) is a
/// literal of every reading of it, as written and in lower case, and a
/// literal takes one character of the name. An ASCII name holds no other
/// character that such a literal takes without case, and its short name
/// holds none but the name's own, `~`, `1` and `.`, so a name without one of
/// them, in any case, is not picked. A name that is not ASCII is matched, as
/// a character of it may be one of these without case (the Kelvin sign is a
/// `k`).
fn could_pick(part: &str, name: &str, windows: bool) -> bool {
    !name.is_ascii()
        || part
            .bytes()
            .take_while(|byte| !matches!(byte, b'[' | b'`'))
            .filter(u8::is_ascii_alphanumeric)
            .all(|needed| {
                (windows && needed == b'1')
                    || name.bytes().any(|byte| byte.eq_ignore_ascii_case(&needed))
            })
}

/// Whether a pattern part is ASCII with no class and no backtick: one whose
/// every character is a `*`, a `?` or itself, in every flavour and reading,
/// which [`plain_matches`] reads.
fn is_plain_pattern(part: &str) -> bool {
    part.is_ascii() && !part.contains(['[', '`'])
}

/// [`pattern_matches`] for a part [`is_plain_pattern`] and an ASCII name,
/// without building the pattern's tokens or a name in lower case for each
/// name: as written and in lower case, the two readings of such a part pick
/// a name the same without case in ASCII, which this matches. `hidden` is as
/// for [`glob::matches`]: without it a name that starts with `.` is picked
/// only by a part that starts with one.
fn plain_matches(part: &[u8], name: &[u8], hidden: bool) -> bool {
    if !hidden && name.first() == Some(&b'.') && part.first() != Some(&b'.') {
        return false;
    }
    let (mut at, mut on) = (0, 0);
    // Where the last `*` was and the name position it has taken up to.
    let mut star: Option<(usize, usize)> = None;
    while on < name.len() {
        match part.get(at) {
            Some(b'*') => {
                star = Some((at, on));
                at += 1;
            }
            Some(&byte) if byte == b'?' || byte.eq_ignore_ascii_case(&name[on]) => {
                at += 1;
                on += 1;
            }
            _ => match star {
                Some((from, taken)) => {
                    star = Some((from, taken + 1));
                    at = from + 1;
                    on = taken + 1;
                }
                None => return false,
            },
        }
    }
    part[at..].iter().all(|byte| *byte == b'*')
}

/// Whether a pattern part is nothing but two or more stars.
fn is_globstar(part: &str) -> bool {
    part.len() >= 2 && part.bytes().all(|b| b == b'*')
}

/// Whether the pattern parts `tail` pick the names `names` in order. A part
/// that is nothing but two or more stars may stand for any number of names
/// (a shell with `globstar`) that a `*` could match, all the rest of them
/// when it is the last, and the last name itself too. `whole` asks that every name be reached; when
/// it is not, a pattern that ends first picks the folder holding the rest.
/// The pattern going on past the last name is below it, which counts only
/// when `below` says the last name is a folder.
fn picks(
    tail: &[&str],
    names: &[String],
    whole: bool,
    below: bool,
    matches: &dyn Fn(&str, &str) -> bool,
) -> bool {
    picks_from_each(tail, names, whole, below, matches)[0]
}

/// [`picks`] for every part the pattern may start at: entry `i` says whether
/// the parts `tail[i..]` pick `names`. The table is built from the end, so
/// asking it of every start costs no more than asking it of the first, where
/// a call of [`picks`] for each start took time in the square of the
/// pattern's length.
fn picks_from_each(
    tail: &[&str],
    names: &[String],
    whole: bool,
    below: bool,
    matches: &dyn Fn(&str, &str) -> bool,
) -> Vec<bool> {
    // `reach[j]`: parts `i..` pick names `j..`, built from the end.
    let mut reach = vec![false; names.len() + 1];
    let mut starts = vec![false; tail.len() + 1];
    // Whether the parts `i..` are all globstars, kept as `i` comes down, so
    // no row reads the rest of the pattern again.
    let mut globstars = true;
    for i in (0..=tail.len()).rev() {
        globstars &= tail.get(i).is_none_or(|part| is_globstar(part));
        let mut row = vec![false; names.len() + 1];
        for j in (0..=names.len()).rev() {
            row[j] = if j == names.len() {
                // Every name reached: more of the pattern goes below the
                // last one, which only a folder has.
                below || globstars
            } else if i == tail.len() {
                !whole
            } else if is_globstar(tail[i]) {
                // As many names as it takes, the last one included: a name
                // the stars take is what a part after them goes below.
                i + 1 == tail.len()
                    || reach[j]
                    || (matches("*", &names[j]) && row.get(j + 1).copied().unwrap_or(false))
            } else {
                matches(tail[i], &names[j]) && reach.get(j + 1).copied().unwrap_or(false)
            };
        }
        starts[i] = row[0];
        reach = row;
    }
    starts
}

/// The parts of a relative path, with `.` and `..` applied (a `..` with
/// nothing before it is dropped): `a/./b/../c` is `a`, `c`.
#[must_use]
pub fn parts(path: &str, flavour: Flavour) -> Vec<String> {
    Loc::at(Root::Unix).walk(path, flavour).parts
}

/// Whether `text` names a place on another machine: a share, spelled with two
/// separators (`\\server\share`, `//server/share`) or as a long path
/// (`\\?\UNC\server\share`, `\\.\UNC\server\share`,
/// `\\?\GLOBALROOT\Device\Mup\server\share`). Touching it contacts the
/// server, which is offered the user's Windows credentials. `false` on
/// `Posix`, where two separators are one.
///
/// Core reads a share's root only when it holds no wildcard, and a `?` is
/// one, so the root is read here: two separators start it, and what is not a
/// share is a long path or a device that is a disk (`\\?\C:\x`,
/// `\\.\PhysicalDrive0`). Windows folds repeated separators and drops `.`
/// parts, so `\\.\\UNC\host\share` and `\\.\.\UNC\host\share` are the same
/// share; a `..` could undo any of it, so a path with one counts.
#[must_use]
pub fn network(text: &str, flavour: Flavour) -> bool {
    if flavour == Flavour::Posix {
        return false;
    }
    let separators = flavour.separators();
    let mut chars = text.chars();
    if !(chars.next().is_some_and(|c| separators.contains(&c))
        && chars.next().is_some_and(|c| separators.contains(&c)))
    {
        return false;
    }
    let mut raw = text[2..].split(separators);
    let first = raw.next().unwrap_or_default();
    let rest: Vec<&str> = raw
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    if first == ".." || rest.contains(&"..") {
        return true;
    }
    match first {
        "?" | "." => rest.first().is_some_and(|kind| {
            kind.eq_ignore_ascii_case("unc") || kind.eq_ignore_ascii_case("globalroot")
        }),
        _ => true,
    }
}

/// A device a path names, by its spelling: `/dev/null`, `/dev/fd/<digits>`
/// and the disks under `/dev` on either flavour, and on Windows also the
/// names Windows keeps for a device in every folder (`NUL`, `CON`, `AUX`,
/// `PRN`, `COM1`, `LPT1`...), the same names in the `\\.\` device namespace
/// (`\\.\NUL` is the null device), and the rest of that namespace, which is
/// a disk (`\\.\PhysicalDrive0`).
///
/// On POSIX an absolute path is judged where it lands, with `.` and `..`
/// applied, so `/dev/./null` is the null device and `/dev/fd/../../etc` is
/// not a device at all. A name that is not exactly a device
/// (`/dev/fd`, `/dev/fd/3/x`) is not one. Nor is a spelling with any part
/// after a descriptor, which could be a folder, so a `..` after it lands
/// beside that folder's parent: that is any part after `fd/<name>` (digits,
/// a wildcard, any name) and any part after `stdin`, `stdout` or `stderr`
/// (links to the same descriptors), as in `/dev/fd/3*/../1` and
/// `/dev/stdout/../null`. Nor is any spelling that goes on past `/dev/fd`
/// with anything but one final number, `fd/..` included: on Linux `/dev/fd`
/// is a link to `/proc/self/fd`, so `/dev/fd/..` is `/proc/self`, not
/// `/dev`, and the resolver judges such a path both where its spelling lands
/// and as a place only known when it runs. A wildcard part with more parts
/// after it is no device either, since it can match `stdout` and be a
/// folder: `/dev/std*/../null` and `/dev/*/../null` land beside it, not on
/// `/dev/null`. A name that ends in `/`, `/.` or `/..` is no device
/// either, for the same reason. On Windows `/dev/...` is a real folder on
/// the current drive, so only the plain spellings count there, split at `/`
/// and never normalised. A text with a `{` can expand to paths its spelling
/// does not show, so it is never a device.
#[must_use]
pub fn device(text: &str, flavour: Flavour) -> Option<Place> {
    // `\\.\NUL` is the null device in the device namespace, as `NUL` is.
    if flavour == Flavour::Windows && prefix(text, '.').is_some_and(reserved_device) {
        return Some(Place::Null);
    }
    if flavour == Flavour::Windows
        && (prefix(text, '.').is_some()
            || (verbatim(text).is_some() && windows_root(text).is_none()))
    {
        // The device namespace is the root of what follows: `..` cannot
        // climb out of it. A long path that names no drive and no share
        // (`\\?\GLOBALROOT\...`, `\\?\Volume{...}\...`) is in a namespace
        // of its own, which is as much a disk.
        return Some(Place::Disk);
    }
    if text.contains('{') {
        return None;
    }
    if flavour == Flavour::Windows && reserved_device(text) {
        return Some(Place::Null);
    }
    let lower = text.to_ascii_lowercase();
    let rest = lower.strip_prefix('/')?;
    let name: Vec<String> = if flavour == Flavour::Windows {
        let plain: Vec<&str> = rest.split('/').collect();
        if plain.iter().any(|part| matches!(*part, "" | "." | "..")) {
            return None;
        }
        plain.into_iter().map(str::to_string).collect()
    } else {
        // A folder spelling (`/dev/fd/3/`, `/dev/fd/3/.`) is not a device.
        if lower.ends_with('/') || lower.ends_with("/.") || lower.ends_with("/..") {
            return None;
        }
        // Nor is a spelling that goes on past `/dev/fd` with anything but
        // one final number (see [`through_fd`]), or past `stdin`, `stdout`
        // and `stderr`, which are links to the same `/proc/self/fd`
        // entries: the descriptor could be a folder, and a `..` after it
        // lands beside that folder's parent. The kernel drops `//` and `/.`,
        // so an empty or `.` part changes nothing.
        if through_fd(&lower) {
            return None;
        }
        let raw: Vec<&str> = lower
            .split('/')
            .filter(|part| !part.is_empty() && *part != ".")
            .collect();
        // A wildcard part with more parts after it can expand to a folder
        // (`std*` and `*` match `stdout`), so a `..` after it lands beside
        // that folder's parent, whatever the pattern is spelled as.
        if raw
            .split_last()
            .is_some_and(|(_, init)| init.iter().any(|part| glob::has_wildcard(part)))
        {
            return None;
        }
        if let Some(at) = raw
            .iter()
            .position(|part| matches!(*part, "stdin" | "stdout" | "stderr"))
        {
            if at + 1 < raw.len() {
                return None;
            }
        }
        parts(&lower, flavour)
    };
    let [dev, name @ ..] = name.as_slice() else {
        return None;
    };
    if dev != "dev" {
        return None;
    }
    if let [fd, number] = name {
        if fd == "fd" && is_digits(number) {
            return Some(Place::Null);
        }
    }
    let name = name.join("/");
    if NULL_DEVICES.contains(&format!("/dev/{name}").as_str()) {
        return Some(Place::Null);
    }
    if DISK_DEVICES.iter().any(|disk| name.starts_with(disk)) {
        return Some(Place::Disk);
    }
    None
}

/// Whether a POSIX path `text`, absolute, goes on past `/dev/fd` with
/// anything but one final number (`/dev/fd/3` is a descriptor; `/dev/fd/..`,
/// `/dev/fd/3/x` and `/dev/fd/x/../1` go on), `.` and `..` applied as the
/// parts come, names without case. On Linux `/dev/fd` is a link to
/// `/proc/self/fd`, so `/dev/fd/..` is `/proc/self` and what follows it is
/// that process's folder; on a Mac it is a real folder, and a descriptor in
/// it may be a folder too. Where such a path lands is only known to the
/// system it runs on.
fn through_fd(text: &str) -> bool {
    if !text.starts_with('/') {
        return false;
    }
    let raw: Vec<&str> = text
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    let mut at: Vec<&str> = Vec::new();
    for (index, part) in raw.iter().enumerate() {
        if at.len() == 2 && same_fold(at[0], "dev") && same_fold(at[1], "fd") {
            let rest = &raw[index..];
            return !matches!(rest, [number] if is_digits(number));
        }
        if *part == ".." {
            at.pop();
        } else {
            at.push(part);
        }
    }
    false
}

/// Whether `text` is a name Windows keeps for a device in every folder:
/// `NUL`, `CON`, `AUX`, `PRN`, `COM1` to `COM9` and `LPT1` to `LPT9` (and
/// with `¹`, `²` or `³` for the digit), in any case, with or without a
/// closing `:`. A name that only starts like one (`COM10`, `AUX.txt`) is a
/// file.
fn reserved_device(text: &str) -> bool {
    let name = text.strip_suffix(':').unwrap_or(text).to_ascii_lowercase();
    if matches!(name.as_str(), "nul" | "con" | "aux" | "prn") {
        return true;
    }
    let Some(number) = name
        .strip_prefix("com")
        .or_else(|| name.strip_prefix("lpt"))
    else {
        return false;
    };
    matches!(
        number,
        "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "\u{b9}" | "\u{b2}" | "\u{b3}"
    )
}

/// Whether `text` is a descriptor number: one or more ASCII digits.
fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// What a wildcard part becomes while a path is resolved, followed by its
/// number among the wildcard parts: no real file name holds a NUL.
const WILDCARD: &str = "\u{0}*";

/// What a pattern that can match `.git` is called in a reason.
const HIDDEN: &str = "a hidden file such as the repository's history";

/// `text` with each part that holds a wildcard replaced by [`WILDCARD`] and
/// its number; `None` when it holds none.
fn mark_wildcards(text: &str, flavour: Flavour) -> Option<String> {
    if !glob::has_wildcard(text) {
        return None;
    }
    let mut count = 0;
    Some(
        text.split(flavour.separators())
            .map(|part| {
                if part.contains(WILDCARDS) {
                    count += 1;
                    format!("{WILDCARD}{}", count - 1)
                } else {
                    part.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join("/"),
    )
}

/// Whether `found`, the place a name a link lends a path gives it, means
/// something by the name alone: a key or another sensitive place, a
/// protected path, a file a tool runs on its own.
fn meant_by_name(found: (Place, Option<&'static str>)) -> bool {
    matches!(found.0, Place::Sensitive(..) | Place::Protected(_)) || found.1.is_some()
}

/// `loc` cut at its first wildcard part (see [`Resolver::cuts`]): each part
/// [`mark_wildcards`] marked is one, and `wildcards` gives its text back.
fn cut_of(mut loc: Loc, wildcards: &[&str], marks: bool) -> Cut {
    let first = marks
        .then(|| loc.parts.iter().position(|part| part.starts_with(WILDCARD)))
        .flatten();
    let tail = first.map(|at| {
        loc.parts[at..]
            .iter()
            .map(|part| match part.strip_prefix(WILDCARD) {
                Some(n) => n
                    .parse::<usize>()
                    .ok()
                    .and_then(|n| wildcards.get(n).copied())
                    .unwrap_or("*")
                    .to_string(),
                None => part.clone(),
            })
            .collect()
    });
    if let Some(at) = first {
        loc.parts.truncate(at);
    }
    Cut {
        loc,
        tail,
        moved: false,
        itself: None,
        lent: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{testing, Protected, ProtectedKind};

    fn unix(path: &str) -> Loc {
        Loc {
            root: Root::Unix,
            parts: path
                .split('/')
                .filter(|part| !part.is_empty())
                .map(str::to_string)
                .collect(),
        }
    }

    fn spelled(loc: Option<Loc>) -> Option<String> {
        loc.map(|loc| loc.parts.join("/"))
    }

    #[test]
    fn a_mac_links_the_boot_volume_and_nothing_else_by_its_leading_parts() {
        assert_eq!(unix("/System/Volumes/Data/x").link(), Some(3));
        assert_eq!(unix("/volumes/macintosh hd/x").link(), Some(2));
        assert_eq!(unix("/Volumes/Macintosh HD - Data/x").link(), Some(2));
        assert_eq!(unix("/System/Volumes").link(), None);
        assert_eq!(unix("/Volumes/Other/x").link(), None);
        assert_eq!(unix("/x/y").link(), None);
        assert_eq!(unix("/").link(), None);
        assert_eq!(
            unix("/System/Volumes/Data/Volumes/Macintosh HD/x")
                .firm()
                .parts,
            ["x"]
        );
    }

    #[test]
    fn a_path_under_tmp_var_or_etc_has_the_other_side_of_the_mac_link() {
        for (path, other) in [
            ("/tmp/x", "private/tmp/x"),
            ("/VAR/x", "private/VAR/x"),
            ("/etc", "private/etc"),
            ("/private/tmp/x", "tmp/x"),
            ("/Private/Etc/x/y", "Etc/x/y"),
        ] {
            assert_eq!(
                spelled(unix(path).other_spelling()),
                Some(other.to_string()),
                "{path}"
            );
        }
        // Only a name of three letters that is one of the three is a link.
        for path in [
            "/",
            "/usr/x",
            "/foo/x",
            "/tmpx/x",
            "/ab/x",
            "/a/tmp/x",
            "/private/foo/x",
            "/private/x/tmp",
            "/private",
        ] {
            assert_eq!(spelled(unix(path).other_spelling()), None, "{path}");
        }
        let windows = Loc {
            root: Root::Drive('C'),
            parts: vec!["tmp".to_string()],
        };
        assert!(windows.other_spelling().is_none());
    }

    #[test]
    fn a_home_is_a_macs_under_users_or_as_the_root_users_is() {
        for home in [
            "/Users/me",
            "/users/me/x",
            "/Users",
            "/var/root",
            "/VAR/ROOT",
            "/private/var/root",
            "/Private/Var/Root",
        ] {
            assert!(is_mac(&unix(home)), "{home}");
        }
        for home in [
            "/home/me",
            "/",
            "/var",
            "/var/x",
            "/x/root",
            "/var/root/x",
            "/private",
            "/private/var",
            "/private/var/x",
            "/private/x/root",
            "/x/var/root",
            "/private/tmp/root",
            "/x/y/z",
        ] {
            assert!(!is_mac(&unix(home)), "{home}");
        }
        let windows = Loc {
            root: Root::Drive('C'),
            parts: vec!["Users".to_string(), "me".to_string()],
        };
        assert!(!is_mac(&windows));
    }

    #[test]
    fn a_windows_part_loses_the_dots_and_spaces_windows_drops() {
        for (part, last, name) in [
            ("", true, ""),
            (".", true, "."),
            ("..", false, ".."),
            (".git.", true, ".git"),
            (".git. .", true, ".git"),
            (".git ", true, ".git"),
            ("...", true, ""),
            ("...", false, "..."),
            (".git.", false, ".git"),
            (".git..", false, ".git."),
            ("a.b", false, "a.b"),
            ("a", false, "a"),
        ] {
            assert_eq!(windows_name(part, last), name, "{part:?} {last}");
        }
    }

    const POSIX: Flavour = Flavour::Posix;
    const WINDOWS: Flavour = Flavour::Windows;

    fn at(paths: &Paths, path: &str, flavour: Flavour) -> Place {
        Resolver::new(paths).place(Spelling::Plain(path), flavour)
    }

    fn below_home(paths: &Paths, path: &str, flavour: Flavour) -> Place {
        Resolver::new(paths).place(Spelling::Home(path), flavour)
    }

    #[test]
    fn posix_paths_land_where_they_are_spelled() {
        let paths = testing::posix();
        for (path, place) in [
            ("src/main.rs", Place::Inside),
            ("./src/../target", Place::Inside),
            ("/home/me/work/repo/x", Place::Inside),
            ("/home/me/work/repo", Place::Workspace { exact: true }),
            ("..", Place::Workspace { exact: false }),
            ("/home/me", Place::Home { exact: true }),
            ("/home/me/notes", Place::Outside),
            ("/", Place::Top("the root of the disk")),
            ("/etc/hosts", Place::Top("a system folder")),
            ("/srv", Place::Top("a system folder")),
            ("/data", Place::Top("a top-level folder")),
            ("/data/x", Place::Outside),
            ("/tmp", Place::Temp { exact: true }),
            ("/tmp/x/y", Place::Temp { exact: false }),
            (
                ".git/config",
                Place::Sensitive("the repository's history", Sensitivity::History),
            ),
            (
                "/home/me/.ssh/id_rsa",
                Place::Sensitive("your SSH keys", Sensitivity::Secret),
            ),
            ("/dev/null", Place::Null),
            ("/dev/fd/3", Place::Null),
            ("/dev/sda1", Place::Disk),
            ("/dev/disk0", Place::Disk),
        ] {
            assert_eq!(at(&paths, path, POSIX), place, "{path}");
        }
    }

    #[test]
    fn a_posix_flavour_has_no_drives_and_no_backslashes() {
        let paths = testing::posix();
        assert_eq!(at(&paths, r"C:\x", POSIX), Place::Inside);
        assert_eq!(at(&paths, r"a\..\..\..", POSIX), Place::Inside);
        assert_eq!(at(&paths, r"\\.\PhysicalDrive0", POSIX), Place::Inside);
        assert_eq!(at(&paths, "NUL", POSIX), Place::Inside);
    }

    #[test]
    fn windows_paths_land_where_they_are_spelled() {
        let paths = testing::windows();
        for (path, place) in [
            (r"src\main.rs", Place::Inside),
            (r"C:\Users\me\dev\repo\x", Place::Inside),
            (r"c:\users\ME\DEV\repo", Place::Workspace { exact: true }),
            (r"C:\Users\me", Place::Home { exact: true }),
            (r"C:/Users/me", Place::Home { exact: true }),
            (r"C:\", Place::Top("the root of the disk")),
            (r"\Windows\System32", Place::Top("a system folder")),
            (r"D:\Windows", Place::Top("a top-level folder")),
            (r"D:\data\x", Place::Outside),
            (r"\\server\share\x", Place::Top("a top-level folder")),
            (r"\\server\share\x\y", Place::Outside),
            (
                r"C:\Users\me\AppData\Local\Temp",
                Place::Temp { exact: true },
            ),
            (r"C:\Windows\Temp\x", Place::Temp { exact: false }),
            (
                r"C:\Users\me\.SSH\id",
                Place::Sensitive("your SSH keys", Sensitivity::Secret),
            ),
            (
                r".GIT\config",
                Place::Sensitive("the repository's history", Sensitivity::History),
            ),
            ("nul", Place::Null),
            ("CON:", Place::Null),
            (r"\\.\PhysicalDrive0", Place::Disk),
            ("//./C:", Place::Disk),
        ] {
            assert_eq!(at(&paths, path, WINDOWS), place, "{path}");
        }
    }

    #[test]
    fn a_share_is_one_root_with_its_server_and_name() {
        let paths = testing::windows();
        let resolver = Resolver::new(&paths);
        let key = |path| resolver.key(Spelling::Plain(path), WINDOWS);
        assert_eq!(key(r"\\Srv\Share\a\B"), key("//srv/share/A/b"));
        assert_ne!(key(r"\\srv\share\a"), key(r"\\srv\other\a"));
        assert_eq!(unc(r"\\srv"), Some(("srv/".to_string(), "")));
        assert_eq!(unc(r"\\\x"), None);
    }

    #[test]
    fn a_home_spelling_is_read_from_the_home_directory() {
        let paths = testing::posix();
        for (rest, place) in [
            ("", Place::Home { exact: true }),
            ("/", Place::Home { exact: true }),
            (
                "/.ssh/id",
                Place::Sensitive("your SSH keys", Sensitivity::Secret),
            ),
            ("/C:/x", Place::Outside),
            ("/..", Place::Home { exact: false }),
            ("/../..", Place::Top("the root of the disk")),
            ("/work/repo/x", Place::Inside),
        ] {
            assert_eq!(below_home(&paths, rest, POSIX), place, "~{rest}");
        }
        let paths = testing::windows();
        assert_eq!(
            below_home(&paths, r"\AppData\Local\Temp\x", WINDOWS),
            Place::Temp { exact: false }
        );
    }

    #[test]
    fn a_windows_wildcard_in_the_workspace_folder_can_reach_the_repository_history() {
        let hidden = Place::Sensitive(
            "a hidden file such as the repository's history",
            Sensitivity::History,
        );
        let posix = testing::posix();
        for path in [
            "*git",
            "?git",
            "[!x]git",
            "*.*",
            "????",
            "*/objects",
            "????/HEAD",
        ] {
            assert_eq!(at(&posix, path, POSIX), Place::Inside, "{path}");
        }
        let windows = testing::windows();
        for path in [
            "*git",
            "?git",
            "*GIT",
            "[!.]git",
            "[^.]git",
            "`.gi?",
            "*g\u{131}t",
            "????",
            "*\\objects",
            "*.*\\objects",
            "????\\HEAD",
            "*\\*s",
            "*\\..\\*git",
            "src\\..\\*git",
            "*/OBJECTS/pack",
        ] {
            assert_eq!(at(&windows, path, WINDOWS), hidden, "{path}");
        }
        // Not a name `.git` has, or not directly in the workspace folder.
        for path in [
            "*.tmp",
            "*gitx",
            "?git2",
            "[!x]git",
            "*\\bin",
            "*\\obj",
            "*\\*.o",
            "*\\..\\*.tmp",
            "src\\*.obj",
            "src\\*git",
            "src\\*\\bin",
            "src\\*\\objects",
            "src\\*\\..\\*git",
            "node_modules\\*\\dist",
        ] {
            assert_eq!(at(&windows, path, WINDOWS), Place::Inside, "{path}");
        }
        // A catch-all takes the folder, as on POSIX; `*.*` is one on Windows.
        assert_eq!(at(&windows, "src\\*.*", WINDOWS), Place::Inside);
        for path in ["*.*", "*", "*\\*"] {
            assert_eq!(
                at(&windows, path, WINDOWS),
                Place::Workspace { exact: true },
                "{path}"
            );
        }
    }

    #[test]
    fn a_posix_wildcard_reaches_the_repository_history_when_hidden_names_match() {
        let hidden = Place::Sensitive(
            "a hidden file such as the repository's history",
            Sensitivity::History,
        );
        let posix = testing::posix();
        let resolver = Resolver::new(&posix);
        let place =
            |path: &str, flavour, on| resolver.place_hidden(Spelling::Plain(path), flavour, on);
        for path in [
            "*git",
            "?git",
            "[!x]git",
            "*.*",
            "????",
            "*/objects",
            "????/HEAD",
        ] {
            assert_eq!(place(path, POSIX, false), Place::Inside, "{path}");
            assert_eq!(place(path, POSIX, true), hidden, "{path}");
        }
        // The same picks as without the option: not a name `.git` has, or
        // not directly in the workspace folder.
        for path in [
            "*.tmp",
            "*gitx",
            "*/bin",
            "*/*.o",
            "src/*git",
            "src/*/objects",
        ] {
            assert_eq!(place(path, POSIX, true), Place::Inside, "{path}");
        }
        // A catch-all is the whole folder either way, and a path without a
        // wildcard is not read differently.
        assert_eq!(place("*", POSIX, true), Place::Workspace { exact: true });
        assert_eq!(place("src/a.rs", POSIX, true), Place::Inside);
        // `place` is the same as `place_hidden` with the flag off, and the
        // flag changes nothing on Windows, whose wildcards always match.
        let windows = testing::windows();
        let resolver = Resolver::new(&windows);
        for path in ["*git", "src\\*git", "*.tmp", "*\\bin"] {
            assert_eq!(
                resolver.place_hidden(Spelling::Plain(path), WINDOWS, true),
                resolver.place(Spelling::Plain(path), WINDOWS),
                "{path}"
            );
        }
    }

    #[test]
    fn a_pattern_that_picks_names_in_a_temporary_folder_picks_temporary_files() {
        let posix = testing::posix();
        for path in ["/tmp/*.log", "/tmp/build-*", "/var/tmp/*.log"] {
            assert_eq!(
                at(&posix, path, POSIX),
                Place::Temp { exact: false },
                "{path}"
            );
        }
        for path in ["/tmp/*", "/tmp/?*", "/tmp"] {
            assert_eq!(
                at(&posix, path, POSIX),
                Place::Temp { exact: true },
                "{path}"
            );
        }
        let windows = testing::windows();
        assert_eq!(
            at(&windows, r"C:\Users\me\AppData\Local\Temp\*.log", WINDOWS),
            Place::Temp { exact: false }
        );
        assert_eq!(
            at(&windows, r"C:\Users\me\AppData\Local\Temp\*", WINDOWS),
            Place::Temp { exact: true }
        );
    }

    #[test]
    fn a_wildcard_part_stands_for_one_entry() {
        let paths = testing::posix();
        for (path, place) in [
            ("*.log", Place::Inside),
            ("src/*/*.o", Place::Inside),
            ("*", Place::Workspace { exact: true }),
            ("*/*", Place::Workspace { exact: true }),
            ("src/*/../../..", Place::Workspace { exact: false }),
            ("src/*/../../../x", Place::Outside),
            (
                ".g*",
                Place::Sensitive(
                    "a hidden file such as the repository's history",
                    Sensitivity::History,
                ),
            ),
            (
                "*/.git",
                Place::Sensitive(
                    "a hidden file such as the repository's history",
                    Sensitivity::History,
                ),
            ),
            ("/home/me/*", Place::Home { exact: true }),
            ("/etc/*", Place::Top("a system folder")),
        ] {
            assert_eq!(at(&paths, path, POSIX), place, "{path}");
        }
    }

    #[test]
    fn a_workspace_beside_the_home_is_judged_by_its_own_folder() {
        let paths = Paths::new("/srv/app", "/home/me", ["/srv/app", "/srv/lib"]);
        assert_eq!(at(&paths, "/srv/lib/x", POSIX), Place::Inside);
        assert_eq!(
            at(&paths, "/srv/lib", POSIX),
            Place::Workspace { exact: true }
        );
        assert_eq!(
            at(&paths, "/srv/other", POSIX),
            Place::Top("a system folder")
        );
        let none = Paths::new("/srv/app", "/home/me", Vec::<&str>::new());
        assert_eq!(at(&none, "x", POSIX), Place::Top("a system folder"));
    }

    #[test]
    fn a_key_names_a_file_however_it_is_spelled() {
        let paths = testing::posix();
        let resolver = Resolver::new(&paths);
        let key = |path| resolver.key(Spelling::Plain(path), POSIX);
        assert_eq!(key("a/../b.sh"), key("./b.sh"));
        assert_eq!(key("b.sh"), key("/home/me/work/repo/b.sh"));
        assert_ne!(key("B.sh"), key("b.sh"));
        assert_eq!(key("/dev/null"), None);
        assert_eq!(key("*.sh"), None);
        assert_eq!(
            resolver.key(Spelling::Home(".zshrc"), POSIX),
            key("/home/me/.zshrc")
        );
        assert_eq!(resolver.key(Spelling::Home("*"), POSIX), None);

        let paths = testing::windows();
        let resolver = Resolver::new(&paths);
        let key = |path| resolver.key(Spelling::Plain(path), WINDOWS);
        assert_eq!(key(r"X.PS1"), key(r"c:/users/me/dev/repo/x.ps1"));
    }

    #[test]
    fn a_relative_working_directory_puts_every_path_outside() {
        let paths = Paths::new("repo", "/home/me", ["/home/me/repo"]);
        assert_eq!(at(&paths, "x", POSIX), Place::Outside);
        assert_eq!(at(&paths, "/x", POSIX), Place::Top("a top-level folder"));
    }

    #[test]
    fn parts_apply_dots_and_drop_a_climb_past_the_top() {
        assert_eq!(parts("a/./b/../c", POSIX), ["a", "c"]);
        assert_eq!(parts("../../a", POSIX), ["a"]);
        assert_eq!(parts(r"a\b", POSIX), [r"a\b"]);
        assert_eq!(parts(r"a\b", WINDOWS), ["a", "b"]);
    }

    #[test]
    fn a_device_is_named_by_its_spelling() {
        assert_eq!(device("/DEV/NULL", POSIX), Some(Place::Null));
        assert_eq!(device("/dev/nvme0n1", POSIX), Some(Place::Disk));
        assert_eq!(device("NUL", POSIX), None);
        assert_eq!(device("NUL", WINDOWS), Some(Place::Null));
        assert_eq!(device("src/null", WINDOWS), None);
    }

    #[test]
    fn only_a_real_device_path_is_a_device() {
        for (text, flavour, found) in [
            ("/dev/fd/0", POSIX, Some(Place::Null)),
            ("/dev/fd/12", POSIX, Some(Place::Null)),
            ("/dev/stdout", POSIX, Some(Place::Null)),
            ("/dev/stderr", POSIX, Some(Place::Null)),
            ("/dev/./null", POSIX, Some(Place::Null)),
            ("/dev//fd/../null", POSIX, None),
            ("/../dev/null", POSIX, Some(Place::Null)),
            ("/dev/mapper/vg-root", POSIX, Some(Place::Disk)),
            ("/dev/disk0", WINDOWS, Some(Place::Disk)),
            // A climb out of a device lands somewhere else.
            ("/dev/fd/../../Users/me", POSIX, None),
            ("/dev/fd/..", POSIX, None),
            ("/dev/fd/3/../../../etc/sudoers", POSIX, None),
            ("/dev/null/../../etc", POSIX, None),
            ("/dev/stderr/../x", POSIX, None),
            ("/dev/sda/../../etc", POSIX, None),
            ("/dev/disk0/..", POSIX, None),
            ("/dev/fd/../../dev/sda", POSIX, None),
            // Names that are not exactly a device.
            ("/dev/fd", POSIX, None),
            ("/dev/fd/", POSIX, None),
            ("/dev/fd/x", POSIX, None),
            ("/dev/fd/3x", POSIX, None),
            ("/dev/fd/3/x", POSIX, None),
            // A part after the descriptor makes it a folder, `..` or not.
            ("/dev/fd/3/../1", POSIX, None),
            ("/dev/fd//3/../1", POSIX, None),
            ("/dev/fd/./3/../1", POSIX, None),
            ("/dev//fd//3//..//1", POSIX, None),
            ("/dev/fd/0/./../1", POSIX, None),
            ("/dev/fd/3/../null", POSIX, None),
            ("/dev/fd/*", POSIX, None),
            ("/dev/fd/3*/../1", POSIX, None),
            ("/dev/fd/3?/../1", POSIX, None),
            ("/dev/fd/[0-9]/../1", POSIX, None),
            ("/dev/fd/x/../1", POSIX, None),
            ("/dev/fd/./3*/../1", POSIX, None),
            // A wildcard part followed by more parts can match a folder.
            ("/dev/std*/../null", POSIX, None),
            ("/dev/stdou?/../null", POSIX, None),
            ("/dev/[s]tdout/../null", POSIX, None),
            ("/dev/*/../null", POSIX, None),
            ("/dev/*/../stdout", POSIX, None),
            ("/dev/fd/../std*/../null", POSIX, None),
            ("/dev//std*//../null", POSIX, None),
            ("/dev/fd/../std*", POSIX, None),
            ("/dev/fd/../null", POSIX, None),
            ("/dev/stdout/../null", POSIX, None),
            ("/dev/stderr/../null", POSIX, None),
            ("/dev/stdin/../null", POSIX, None),
            ("/dev/stdout/x/../../null", POSIX, None),
            ("/dev//stdout//../null", POSIX, None),
            ("/dev/fd/../stdout", POSIX, None),
            ("/dev/fd/../cwd/../stdout", POSIX, None),
            ("/dev/fd//./7", POSIX, Some(Place::Null)),
            ("/dev/nulls", POSIX, None),
            ("dev/null", POSIX, None),
            // Windows spellings: a name is exact, the namespace is a root.
            ("NUL", WINDOWS, Some(Place::Null)),
            ("con:", WINDOWS, Some(Place::Null)),
            ("AUX", WINDOWS, Some(Place::Null)),
            ("prn:", WINDOWS, Some(Place::Null)),
            ("com9", WINDOWS, Some(Place::Null)),
            ("LPT\u{b3}", WINDOWS, Some(Place::Null)),
            ("COM0", WINDOWS, None),
            ("COM10", WINDOWS, None),
            ("AUX.txt", WINDOWS, None),
            ("AUX", POSIX, None),
            (r"\\.\NUL", WINDOWS, Some(Place::Null)),
            ("//./nul", WINDOWS, Some(Place::Null)),
            (r"\\.\COM1", WINDOWS, Some(Place::Null)),
            (r"\\.\NUL\x", WINDOWS, Some(Place::Disk)),
            (r"\\?\NUL", WINDOWS, Some(Place::Disk)),
            (r"NUL\..\x", WINDOWS, None),
            ("NUL/x", WINDOWS, None),
            (r"CON\..\..", WINDOWS, None),
            (r"\\.\PhysicalDrive0", WINDOWS, Some(Place::Disk)),
            (r"\\.\C:\..\..\x", WINDOWS, Some(Place::Disk)),
            ("//./C:/../x", WINDOWS, Some(Place::Disk)),
            (r"\\.", WINDOWS, None),
            (r"/dev\fd\..\..\etc", WINDOWS, None),
            // On Windows `/dev` is a real folder: only the plain spellings count.
            ("/dev/null", WINDOWS, Some(Place::Null)),
            ("/dev/fd/1", WINDOWS, Some(Place::Null)),
            (r"/dev\null", WINDOWS, None),
            (r"/dev\fd\1", WINDOWS, None),
            ("/dev/./null", WINDOWS, None),
            ("//dev/null", WINDOWS, None),
            ("/dev/fd/../fd/1", WINDOWS, None),
            // A folder spelling or a brace list is no device.
            ("/dev/fd/3/", POSIX, None),
            ("/dev/fd/3/.", POSIX, None),
            ("/dev/fd/3/..", POSIX, None),
            ("/dev/null/", POSIX, None),
            ("/dev/sda/", POSIX, None),
            ("/dev/fd/{0,1}", POSIX, None),
            ("/dev/{null,sda}", POSIX, None),
            ("{/dev/null}", POSIX, None),
        ] {
            assert_eq!(device(text, flavour), found, "{text}");
        }
    }

    #[test]
    fn a_path_climbing_out_of_a_device_is_judged_where_it_lands() {
        let paths = testing::macos();
        for (path, place) in [
            ("/dev/fd/../../Users/me", Place::Home { exact: true }),
            ("/dev/fd/../..", Place::Top("the root of the disk")),
            ("/dev/fd/../../etc/sudoers", Place::Top("a system folder")),
            ("/dev/fd/../../Users", Place::Home { exact: false }),
            ("/dev/fd/2", Place::Null),
            ("/dev/./fd/2", Place::Null),
        ] {
            assert_eq!(at(&paths, path, POSIX), place, "{path}");
        }
        let resolver = Resolver::new(&paths);
        assert_eq!(resolver.key(Spelling::Plain("/dev/fd/2"), POSIX), None);
        assert_eq!(
            resolver.key(Spelling::Plain("/dev/fd/../../Users/me/x"), POSIX),
            resolver.key(Spelling::Plain("/Users/me/x"), POSIX),
        );
    }

    #[test]
    fn windows_drops_the_dots_and_spaces_a_name_ends_in() {
        let paths = testing::windows();
        let history = Place::Sensitive("the repository's history", Sensitivity::History);
        for (path, place) in [
            (".git.", history),
            (".git ", history),
            (".git. .", history),
            (".GIT...", history),
            (r".git.\objects", history),
            (r"src\..\.git.", history),
            (r"C:\Users\me\dev\repo\.git.", history),
            (
                r"C:\Users\me\.ssh.\id",
                Place::Sensitive("your SSH keys", Sensitivity::Secret),
            ),
            ("notes.txt.", Place::Inside),
            ("notes.txt ", Place::Inside),
            ("build...", Place::Inside),
            (r"C:\Users\me\dev\repo.", Place::Workspace { exact: true }),
            // A non-breaking or ideographic space is not a space to Windows.
            (".git\u{a0}", Place::Inside),
            (".git\u{3000}", Place::Inside),
            (".git\u{a0}\\objects", Place::Inside),
            (".git\u{3000}.", Place::Inside),
            // Only a name's end is dropped.
            (" .git", Place::Inside),
            (".git.x", Place::Inside),
            (".g.it", Place::Inside),
        ] {
            assert_eq!(at(&paths, path, WINDOWS), place, "{path:?}");
        }
        // A POSIX name keeps them.
        let posix = testing::posix();
        for path in [".git.", ".git ", "notes.txt."] {
            assert_eq!(at(&posix, path, POSIX), Place::Inside, "{path:?}");
        }
        assert_eq!(parts("a./b./c. .", WINDOWS), ["a", "b", "c"]);
        assert_eq!(parts("a./b./c. .", POSIX), ["a.", "b.", "c. ."]);
        let resolver = Resolver::new(&paths);
        let key = |path| resolver.key(Spelling::Plain(path), WINDOWS);
        assert_eq!(key("run.cmd."), key("RUN.cmd"));
        assert_eq!(key("run.cmd "), key("run.cmd"));
    }

    #[test]
    fn a_short_name_directly_in_a_workspace_may_be_the_repository_history() {
        let paths = testing::windows();
        let history = Place::Sensitive("the repository's history", Sensitivity::History);
        for (path, place) in [
            ("GIT~1", history),
            ("git~2", history),
            ("Git~10", history),
            ("GI3F2A~1", history),
            ("gi3f2a~2", history),
            ("GIabcd~1", history),
            ("GIT~1.", history),
            ("GIT~1 ", history),
            (r"GIT~1\objects\pack", history),
            (r"src\..\GIT~1", history),
            (r"C:\Users\me\dev\repo\GIT~1", history),
            // Not a short form of `.git`, or not a short name at all.
            ("GITIGN~1", Place::Inside),
            ("GITHUB~1", Place::Inside),
            ("GIT123~1", Place::Inside),
            ("GI3F2~1", Place::Inside),
            ("GI3F2A5~1", Place::Inside),
            ("GIZZZZ~1", Place::Inside),
            ("G\u{130}T~1", Place::Inside),
            ("PROGRA~1", Place::Inside),
            ("PROGRA~1.txt", Place::Inside),
            ("GI~1", Place::Inside),
            ("GIT~", Place::Inside),
            ("GIT~1.txt", Place::Inside),
            ("GIT~1a", Place::Inside),
            ("GIT_~1", Place::Inside),
            ("GI T~1", Place::Inside),
            ("~1", Place::Inside),
            ("XGIT~1", Place::Inside),
            // Not directly in a workspace folder.
            (r"src\GIT~1", Place::Inside),
            (r"C:\Users\me\GIT~1", Place::Outside),
            (r"D:\x\GIT~1", Place::Outside),
        ] {
            assert_eq!(at(&paths, path, WINDOWS), place, "{path}");
        }
        // A short name is a short name on Windows only.
        assert_eq!(at(&testing::posix(), "GIT~1", POSIX), Place::Inside);
    }

    #[test]
    fn a_windows_stream_suffix_lands_where_its_path_does() {
        let paths = testing::windows();
        let history = Place::Sensitive("the repository's history", Sensitivity::History);
        let home = Place::Home { exact: true };
        // A stream of a file is that file, and one of a folder is in it.
        for (path, place) in [
            ("notes:stream", Place::Inside),
            ("xy::$DATA", Place::Inside),
            (r"src\x.txt:stream:$DATA", Place::Inside),
            (r"C:\Users\me\dev\repo\x:stream", Place::Inside),
            (r"C:\Users\me:x", home),
            (r"C:\Users\me::$DATA", home),
            (r"C:x:stream", Place::Inside),
            (".git::$INDEX_ALLOCATION", history),
            (".git:$I30:$INDEX_ALLOCATION", history),
            (r"\\server\share\x:stream", Place::Top("a top-level folder")),
            (
                r"C:\Users\me\.ssh\id_rsa:stream",
                Place::Sensitive("your SSH keys", Sensitivity::Secret),
            ),
        ] {
            assert_eq!(at(&paths, path, WINDOWS), place, "{path}");
        }
        let resolver = Resolver::new(&paths);
        assert_eq!(resolver.place(Spelling::Home(":x"), WINDOWS), home);
        assert_eq!(resolver.place(Spelling::Home("::$DATA"), WINDOWS), home);
        assert_eq!(
            resolver.place(Spelling::Home(r"\.ssh\id_rsa:x"), WINDOWS),
            Place::Sensitive("your SSH keys", Sensitivity::Secret)
        );
        // A `:` in a part before the last, and a stream of nothing or of a
        // device, are known only when it runs; so is a stream's name that
        // Windows cannot read, and a name with a wildcard before its colon,
        // which may be a pattern of a provider's drive.
        for path in [
            "*.txt:stream",
            "HKC*:Software",
            "H?:x",
            "a[b]:x",
            r"src\*\x:stream",
            r"src\x:s\y",
            ":x",
            "..:x",
            " :x",
            "NUL:x",
            r"src\ :x",
            r"C:\x:s\y",
        ] {
            assert_eq!(at(&paths, path, WINDOWS), Place::Unknown, "{path}");
        }
        // A drive or a share is no stream, and a device name keeps its colon.
        // One letter and a colon is a drive, as Windows reads it; with no
        // separator after it, the drive's own working directory.
        for (path, place) in [
            ("x:stream", Place::Unknown),
            (r"C:\Users\me\dev\repo\x", Place::Inside),
            (r"C:\Users\me", Place::Home { exact: true }),
            (r"c:\", Place::Top("the root of the disk")),
            (r"c:", Place::Workspace { exact: true }),
            (r"\\server\share\x\y", Place::Outside),
            ("nul:", Place::Null),
            ("CON:", Place::Null),
        ] {
            assert_eq!(at(&paths, path, WINDOWS), place, "{path}");
        }
        // A POSIX file name may hold a colon.
        assert_eq!(at(&testing::posix(), "x:stream", POSIX), Place::Inside);
        // The same stream is the same script, and not the file it is of.
        let key = |path| resolver.key(Spelling::Plain(path), WINDOWS);
        assert_eq!(key("run.cmd:s"), key("RUN.cmd:S"));
        assert_ne!(key("run.cmd:s"), key("run.cmd"));
    }

    #[test]
    fn a_windows_part_that_cannot_be_read_is_known_only_when_it_runs() {
        let paths = testing::windows();
        let history = Place::Sensitive("the repository's history", Sensitivity::History);
        for path in [
            // Before the last: only dots and spaces, but not `.` or `..`.
            r".git\...\..\objects",
            r".git\. \..\objects",
            r".git\refs\.. \..\heads",
            r"... \x",
            r"...\x",
            // Before the last: still ends in a dot or a space after one dot.
            r"C:\Users\me\dev\repo \x",
            r"..\repo.. \x",
            r"x..\y",
            r"x .\y",
            r"x \y",
            r".git .\objects",
            // The last part: only dots and spaces, but not `.` or `..`.
            "... ",
            ".. ",
            r"src\.. ",
            "....",
        ] {
            assert_eq!(at(&paths, path, WINDOWS), Place::Unknown, "{path:?}");
        }
        // A part before the last loses one dot, the last part all of them.
        for (path, place) in [
            (r".git.\objects", history),
            (r"src\..\.git.", history),
            (r".\.git.\.", history),
            (r".git\", history),
            (r"src.\x.\y.. .", Place::Inside),
            (r"src\.\x", Place::Inside),
            (r"src\..\x", Place::Inside),
        ] {
            assert_eq!(at(&paths, path, WINDOWS), place, "{path:?}");
        }
        // From a working directory inside `.git`.
        let inside = Paths::new(
            r"C:\Users\me\dev\repo\.git\hooks",
            r"C:\Users\me",
            [r"C:\Users\me\dev\repo"],
        );
        assert_eq!(at(&inside, r"...\..\..\objects", WINDOWS), Place::Unknown);
        assert_eq!(at(&inside, r"..\objects", WINDOWS), history);
        // None of it is a POSIX name's business.
        let posix = testing::posix();
        for path in ["x /y", "x../y", ".../y", "x /.. ", "x:y/z"] {
            assert_eq!(at(&posix, path, POSIX), Place::Inside, "{path:?}");
        }
    }

    const SETTINGS: &str = "the agent's settings";

    /// `paths` with protected folders.
    fn gated(paths: Paths, protected: &[&str]) -> Paths {
        kinds(paths, &[], protected)
    }

    /// `paths` with protected files and folders.
    fn kinds(paths: Paths, files: &[&str], folders: &[&str]) -> Paths {
        paths.with_protected(
            files
                .iter()
                .map(|path| Protected::file(*path, SETTINGS))
                .chain(
                    folders
                        .iter()
                        .map(|path| Protected::folder(*path, SETTINGS)),
                ),
        )
    }

    #[test]
    fn a_protected_path_and_everything_under_it_is_protected() {
        let paths = gated(testing::posix(), &["/home/me/.agent"]);
        let protected = Place::Protected(SETTINGS);
        for (path, place) in [
            ("/home/me/.agent", protected),
            ("/home/me/.agent/config.yaml", protected),
            ("/home/me/.agent/a/../rules", protected),
            ("/home/me/.agent/*", protected),
            ("/home/me/.agent/*.yaml", protected),
            ("/home/me/.agent/", protected),
            ("/home/me/.agent/.", protected),
            ("/home/me/x/../.agent", protected),
            // Names compare without case on every host.
            ("/home/me/.AGENT", protected),
            ("/home/me/.Agent/Rules", protected),
            // The home directory is a home directory, and keeps its words.
            ("/home/me", Place::Home { exact: true }),
            ("/home", Place::Home { exact: false }),
            // A sibling is not it.
            ("/home/me/.agents", Place::Outside),
            ("/home/me/other", Place::Outside),
        ] {
            assert_eq!(at(&paths, path, POSIX), place, "{path}");
        }
        let resolver = Resolver::new(&paths);
        assert_eq!(
            resolver.place(Spelling::Home(".agent/config.yaml"), POSIX),
            protected
        );
        assert!(!protected.harmless());
        assert_eq!(protected.words(), SETTINGS);
    }

    #[test]
    fn a_protected_path_wins_over_the_workspace_and_a_temporary_folder() {
        let paths = gated(
            testing::posix(),
            &["/home/me/work/repo/.agent", "/tmp/state"],
        );
        let protected = Place::Protected(SETTINGS);
        for (path, place) in [
            (".agent", protected),
            (".agent/rules", protected),
            (".AGENT/rules", protected),
            ("/home/me/work/repo/.agent/rules", protected),
            ("src/main.rs", Place::Inside),
            (".agentrc", Place::Inside),
            ("/tmp/state/x", protected),
            ("/tmp/other", Place::Temp { exact: false }),
        ] {
            assert_eq!(at(&paths, path, POSIX), place, "{path}");
        }
        // A workspace that is itself protected is protected throughout, and
        // is still the workspace as a whole.
        let whole = gated(testing::posix(), &["/home/me/work/repo"]);
        assert_eq!(at(&whole, "src/x", POSIX), protected);
        assert_eq!(at(&whole, ".", POSIX), protected);
        assert_eq!(at(&whole, "/home/me", POSIX), Place::Home { exact: true });
    }

    #[test]
    fn a_folder_holding_a_protected_path_is_protected_when_it_would_be_harmless() {
        let paths = kinds(
            testing::posix(),
            &["/home/me/work/repo/conf/app/x.yaml"],
            &[],
        );
        let protected = Place::Protected(SETTINGS);
        for (path, place) in [
            ("conf", protected),
            ("conf/app", protected),
            ("conf/app/x.yaml", protected),
            ("./conf/../conf/app", protected),
            ("CONF", protected),
            // Not holding it.
            ("conf/other.txt", Place::Inside),
            ("conf/app/y.yaml", Place::Inside),
            ("src", Place::Inside),
            ("confs", Place::Inside),
            // Already risky: keeps its own place and words.
            (".", Place::Workspace { exact: true }),
            ("/home/me/work/repo", Place::Workspace { exact: true }),
            ("/home/me/work", Place::Workspace { exact: false }),
            ("/home/me", Place::Home { exact: true }),
            ("/", Place::Top("the root of the disk")),
        ] {
            assert_eq!(at(&paths, path, POSIX), place, "{path}");
        }
        // A temporary folder holding one, too.
        let temp = gated(testing::posix(), &["/tmp/state/x"]);
        assert_eq!(at(&temp, "/tmp/state", POSIX), protected);
        assert_eq!(at(&temp, "/tmp", POSIX), Place::Temp { exact: true });
        // A path written into is not a write of the folder's contents.
        let resolver = Resolver::new(&paths);
        let into = |path| resolver.place_into(Spelling::Plain(path), POSIX, false);
        assert_eq!(into("conf"), Place::Inside);
        assert_eq!(into("conf/app"), Place::Inside);
        assert_eq!(into("conf/app/x.yaml"), protected);
        assert_eq!(into("conf/app/x.yaml/y"), protected);
        assert_eq!(into("conf/new.txt"), Place::Inside);
        assert_eq!(into("conf/*"), Place::Inside);
        assert_eq!(into("conf/app/*"), protected);
        assert_eq!(into("conf/app/x*"), protected);
    }

    #[test]
    fn a_pattern_that_picks_a_protected_path_or_its_folder_is_protected() {
        let paths = kinds(
            testing::posix(),
            &[
                "/home/me/work/repo/settings.yaml",
                "/home/me/work/repo/conf/app/x.yaml",
            ],
            &["/home/me/work/repo/.agent"],
        );
        let protected = Place::Protected(SETTINGS);
        for (path, place) in [
            ("set*", protected),
            ("S*", protected),
            ("*.yaml", protected),
            ("settings.y?ml", protected),
            ("[s]ettings.yaml", protected),
            ("/home/me/work/repo/s*", protected),
            ("src/*/../../set*", protected),
            (".a*", protected),
            (".agent/*", protected),
            // A protected file has nothing below it.
            ("set*/x", Place::Inside),
            ("**/y.yaml", Place::Inside),
            ("**/*.rs", Place::Inside),
            ("**/conf/*/y*", Place::Inside),
            // A pattern that picks the folder holding one.
            ("c*", protected),
            ("conf/a*", protected),
            ("conf/a*/x.yaml", protected),
            ("*/*/*.yaml", protected),
            ("*/*/x.y*", protected),
            ("**/x.yaml", protected),
            ("conf/**", protected),
            ("conf/**/x.yaml", protected),
            ("**/**/x.yaml", protected),
            // What the pattern cannot pick stays the agent's own.
            ("*.log", Place::Inside),
            ("src/*.rs", Place::Inside),
            ("src/set*", Place::Inside),
            ("sr*/x", Place::Inside),
            ("conf/o*", Place::Inside),
            ("conf/*/y.yaml", Place::Inside),
            // The whole workspace is still the workspace.
            ("*", Place::Workspace { exact: true }),
        ] {
            assert_eq!(at(&paths, path, POSIX), place, "{path}");
        }
        // A pattern does not match a leading dot on POSIX unless hidden
        // names match.
        let only_hidden = gated(testing::posix(), &["/home/me/work/repo/.agent"]);
        let resolver = Resolver::new(&only_hidden);
        let hidden = |path, hidden| resolver.place_hidden(Spelling::Plain(path), POSIX, hidden);
        assert_eq!(hidden("*gent", false), Place::Inside);
        assert_eq!(hidden("*gent", true), protected);
        // A pattern in a temporary folder.
        let temp = gated(testing::posix(), &["/tmp/state/x"]);
        for (path, place) in [
            ("/tmp/state/*", protected),
            ("/tmp/state/x*", protected),
            ("/tmp/*/x", protected),
            ("/tmp/s*", protected),
            ("/tmp/state/y*", Place::Temp { exact: false }),
            ("/tmp/*.log", Place::Temp { exact: false }),
            ("/tmp/*", Place::Temp { exact: true }),
        ] {
            assert_eq!(at(&temp, path, POSIX), place, "{path}");
        }
        // A pattern that picks the protected path in the home directory says
        // so, where one that picks the home directory itself says the home.
        let home = gated(testing::posix(), &["/home/me/.agent"]);
        assert_eq!(at(&home, "/home/me/.agent*", POSIX), protected);
        assert_eq!(at(&home, "/home/me/.a*", POSIX), protected);
        assert_eq!(at(&home, "/home/me/*", POSIX), Place::Home { exact: true });
        assert_eq!(at(&home, "/home/me/x*", POSIX), Place::Home { exact: true });
    }

    #[test]
    fn only_a_protected_folder_has_something_below_a_pattern_part() {
        let protected = Place::Protected(SETTINGS);
        let file = kinds(
            testing::posix(),
            &["/home/me/work/repo/conf/app/x.yaml"],
            &[],
        );
        for (path, place) in [
            ("**/x.yaml", protected),
            ("**/x.*", protected),
            ("conf/**", protected),
            ("conf/*/x.yaml", protected),
            ("conf", protected),
            ("conf/app/x.yaml", protected),
            ("**/y.yaml", Place::Inside),
            ("**/*.rs", Place::Inside),
            ("**/*.pyc", Place::Inside),
            ("*/*/x.yaml/z", Place::Inside),
            ("conf/app/x.yaml/*", protected),
        ] {
            assert_eq!(at(&file, path, POSIX), place, "{path}");
        }
        let folder = gated(testing::posix(), &["/home/me/work/repo/conf/app/x.yaml"]);
        for path in ["**/y.yaml", "**/*.rs", "conf/*/x.yaml/z", "conf/app/x*/z"] {
            assert_eq!(at(&folder, path, POSIX), protected, "{path}");
        }
        assert_eq!(Protected::file("/a", "x").kind, ProtectedKind::File);
        assert_eq!(Protected::folder("/a", "x").kind, ProtectedKind::Folder);
    }

    #[test]
    fn globstar_stars_can_take_the_protected_name_itself() {
        let paths = gated(testing::posix(), &["/home/me/work/repo/cfg"]);
        let protected = Place::Protected(SETTINGS);
        for (path, place) in [
            ("**/rules", protected),
            ("**/*.yaml", protected),
            ("**/*.rs", protected),
            ("**/cfg", protected),
            ("**/cfg/x", protected),
            ("src/**/x", Place::Inside),
            // A star part does not take a hidden name.
            ("**", Place::Workspace { exact: true }),
        ] {
            assert_eq!(at(&paths, path, POSIX), place, "{path}");
        }
        let hidden = gated(testing::posix(), &["/home/me/work/repo/.cfg"]);
        assert_eq!(at(&hidden, "**/rules", POSIX), Place::Inside);
        let resolver = Resolver::new(&hidden);
        let on = |path| resolver.place_hidden(Spelling::Plain(path), POSIX, true);
        assert_eq!(on("**/rules"), protected);
    }

    #[test]
    fn a_windows_protected_path_compares_without_case() {
        let paths = gated(
            testing::windows(),
            &[r"C:\Users\me\.agent", r"C:\Users\me\dev\repo\.agent"],
        );
        let protected = Place::Protected(SETTINGS);
        for (path, place) in [
            (r"C:\Users\me\.agent", protected),
            (r"c:\users\ME\.AGENT\config.yaml", protected),
            (r"C:/Users/me/.agent/config.yaml", protected),
            (r"C:\Users\me\.agent.\config.yaml", protected),
            (r"C:\Users\me\.agent\*", protected),
            (r".agent\rules", protected),
            (r"src\main.rs", Place::Inside),
            (r"C:\Users\me\.agents", Place::Outside),
            (r"C:\Users\me", Place::Home { exact: true }),
        ] {
            assert_eq!(at(&paths, path, WINDOWS), place, "{path}");
        }
        let resolver = Resolver::new(&paths);
        assert_eq!(
            resolver.place(Spelling::Home(r".agent\config.yaml"), WINDOWS),
            protected
        );
        // A name Windows reads as another is judged as that name.
        assert_eq!(at(&paths, r".agent\x:stream", WINDOWS), protected);
    }

    #[test]
    fn a_protected_path_compares_without_case_on_a_mac_too() {
        let paths = gated(testing::macos(), &["/Users/me/dev/repo/.agent"]);
        for path in [
            ".AGENT",
            ".Agent/rules",
            ".agent/rules",
            ".AGE*",
            "/Users/me/dev/repo/.AGENT",
        ] {
            assert_eq!(
                at(&paths, path, POSIX),
                Place::Protected(SETTINGS),
                "{path}"
            );
        }
    }

    #[test]
    fn a_windows_short_name_is_the_protected_name() {
        let paths = kinds(
            testing::windows(),
            &[r"C:\Users\me\dev\repo\conf\settings.yaml"],
            &[r"C:\Users\me\dev\repo\.agent"],
        );
        let protected = Place::Protected(SETTINGS);
        for (path, place) in [
            (r"AGENT~1\rules", protected),
            (r"agent~1", protected),
            (r"AGENT~2\rules", protected),
            (r"AG1B2C~1\rules", protected),
            (r"AGENT~*\rules", protected),
            (r"conf\SETTIN~1.YAM", protected),
            (r"conf\SETTIN~1.YAML", Place::Inside),
            (r"conf\SETTIN~1", Place::Inside),
            (r"conf\settin~1.yam", protected),
            (r"conf\SETTIN~*", protected),
            // Another name's short form is another name.
            (r"AGEN~1\rules", Place::Inside),
            (r"AGENTS~1\rules", Place::Inside),
            (r"OTHER~1\rules", Place::Inside),
        ] {
            assert_eq!(at(&paths, path, WINDOWS), place, "{path}");
        }
        // A short name is a Windows thing.
        let posix = gated(testing::posix(), &["/home/me/work/repo/.agent"]);
        assert_eq!(at(&posix, "AGENT~1/rules", POSIX), Place::Inside);
    }

    #[test]
    fn a_short_name_is_read_the_way_windows_makes_it() {
        assert!(short_name("GIT~1", ".git"));
        assert!(short_name("git~12", ".git"));
        assert!(short_name("GI1A2B~1", ".git"));
        assert!(!short_name("GIT", ".git"));
        assert!(!short_name("GIT~", ".git"));
        assert!(!short_name("GITHUB~1", ".git"));
        assert!(!short_name("~1", ""));
        assert!(!short_name("GIXYZW~1", ".git"));
        assert!(short_name("SETTIN~1.YAM", "settings.yaml"));
        assert!(!short_name("SETTIN~1", "settings.yaml"));
        assert!(!short_name("SETTIN~1.YAM", "settings"));
        assert_eq!(short_form(".agent").as_deref(), Some("AGENT~1"));
        assert_eq!(short_form("settings.yaml").as_deref(), Some("SETTIN~1.YAM"));
        assert_eq!(short_form("..."), None);
        assert_eq!(short_form("notes.txt").as_deref(), Some("NOTES~1.TXT"));
    }

    #[test]
    fn protected_paths_are_added_by_each_call() {
        let paths = testing::posix();
        assert!(paths.protected.is_empty());
        let paths = paths
            .with_protected([Protected::folder("/home/me/.a", "one")])
            .with_protected([Protected::folder("/home/me/.b", "two")]);
        assert_eq!(at(&paths, "/home/me/.a/x", POSIX), Place::Protected("one"));
        assert_eq!(at(&paths, "/home/me/.b/x", POSIX), Place::Protected("two"));
    }

    #[test]
    fn with_no_protected_paths_nothing_changes() {
        let plain = testing::posix();
        let empty = testing::posix().with_protected([]);
        for path in [".agent", "*", "set*", "/home/me/.agent/x", "/tmp/x"] {
            assert_eq!(at(&plain, path, POSIX), at(&empty, path, POSIX), "{path}");
        }
    }

    /// The cheaper ways a pattern part is matched against a name (a test of
    /// the letters and digits it must hold, and a matcher of plain ASCII
    /// parts) say what matching each reading by its tokens says, for every
    /// part of up to three characters of a few that matter, against names
    /// that start with a dot, differ in case, or have a short name.
    #[test]
    fn a_pattern_part_picks_the_same_names_however_it_is_matched() {
        let by_tokens = |part: &str, name: &str, flavour, hidden, windows| {
            let fold = |part: &str, name: &str| {
                glob::matches(part, name, flavour, hidden)
                    || glob::matches(&part.to_lowercase(), &name.to_lowercase(), flavour, hidden)
            };
            fold(part, name)
                || (windows && short_form(name).is_some_and(|short| fold(part, &short)))
        };
        let pieces = [
            "*", "?", "a", "A", "s", ".", "1", "~", "j", "[", "]", "`", "\u{212a}",
        ];
        let mut parts = vec![String::new()];
        for _ in 0..3 {
            let longer: Vec<String> = parts
                .iter()
                .flat_map(|part| pieces.iter().map(move |piece| format!("{part}{piece}")))
                .collect();
            parts.extend(longer);
        }
        parts.sort();
        parts.dedup();
        let names = [
            "a",
            "A",
            ".a",
            "as",
            "AS1",
            ".vscode",
            "tasks.json",
            "TASKS~1.JSO",
            "s~1",
            "k",
            "\u{212a}",
            "settings.local.json",
            ".envrc",
            "Jenkinsfile",
            "[a]",
            "a`s",
            "",
        ];
        for part in &parts {
            for name in names {
                for flavour in [Flavour::Posix, Flavour::Windows] {
                    for hidden in [false, true] {
                        for windows in [false, true] {
                            assert_eq!(
                                pattern_matches(part, name, flavour, hidden, windows),
                                by_tokens(part, name, flavour, hidden, windows),
                                "{part:?} {name:?} {flavour:?} hidden {hidden} windows {windows}"
                            );
                        }
                    }
                }
            }
        }
    }
}
