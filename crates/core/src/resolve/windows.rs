//! Windows path syntax.
//!
//! It covers drive letters, UNC and share roots, verbatim (`\\?\`) prefixes,
//! trailing dots and spaces, alternate streams and 8.3 short names.

use super::device::device;
use super::{Flavour, Root, Spelling};

/// Which part of a Windows path a part is: the last, or one before it.
///
/// It says what trailing dots and spaces the part loses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WhichPart {
    /// The last part, which loses every trailing dot and space.
    Last,
    /// A part before the last, which loses one trailing dot only.
    Earlier,
}

impl WhichPart {
    /// Returns which part the one at `index` is, among `count` parts.
    pub(crate) fn of_index(index: usize, count: usize) -> Self {
        if index + 1 == count {
            Self::Last
        } else {
            Self::Earlier
        }
    }
}

/// Returns a part of a Windows path as Windows names it.
///
/// The `.` and `..` parts are read first. The last part then loses every
/// trailing dot and space, so `.git.` and `.git ` are `.git`. A part before it
/// loses one trailing dot only, and a run of dots is a name. A part that still
/// ends in a dot or a space is not one this reads. The function
/// [`unreadable_name`] says so.
pub(crate) fn windows_name(part: &str, which: WhichPart) -> &str {
    if matches!(part, "" | "." | "..") {
        part
    } else if which == WhichPart::Last {
        part.trim_end_matches(['.', ' '])
    } else if part.bytes().all(|b| b == b'.') {
        part
    } else {
        part.strip_suffix('.').unwrap_or(part)
    }
}

/// Whether a Windows part is one [`windows_name`] cannot say the name of.
///
/// It cannot when the part is nothing but dots and spaces (and not `.` or
/// `..`). Nor can it when a part before the last still ends in a dot or a
/// space, once its one trailing dot is gone.
pub(super) fn unreadable_name(part: &str, which: WhichPart) -> bool {
    if matches!(part, "" | "." | "..") {
        return false;
    }
    part.bytes().all(|b| matches!(b, b'.' | b' '))
        || (which == WhichPart::Earlier
            && part.strip_suffix('.').unwrap_or(part).ends_with([' ', '.']))
}

/// Whether `part` could be the 8.3 short name of `name`.
///
/// A short name drops the dots of the name and keeps its first six
/// characters in capitals, then `~` and a number (`AGENT~1` for `.agent`,
/// `SETTIN~1.YAM` for `settings.yaml`). Once names collide it is two
/// characters, four hex digits and `~1`. Any other `NAME~N` is a plain name.
pub(super) fn short_name(part: &str, name: &str) -> bool {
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

/// Returns the short name `name` would get, with the number `1`.
///
/// A pattern is matched against it as well as the name.
pub(super) fn short_form(name: &str) -> Option<String> {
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

/// Returns the short-name stem and extension of a name.
///
/// The stem is the first six characters of the name's base, without dots,
/// spaces and what a short name leaves out. The extension is cut to three.
/// It is `None` when nothing is left of the base.
pub(super) fn short_stem(name: &str) -> Option<(String, Option<String>)> {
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
pub(super) fn short_git(part: &str) -> bool {
    short_name(part, ".git")
}

/// Returns a Windows path with the stream of its last part taken off.
///
/// So `x.txt:stream` is `x.txt`, `.git::$INDEX_ALLOCATION` is `.git`, and
/// `${HOME}:x` is the home folder. A stream is a name of the file, or of the
/// folder, it is a stream of, so it lands where that path does.
///
/// It is `None` for:
///
/// - a path with no stream on its last part;
/// - a stream of nothing, a part that is no more than the stream;
/// - a path whose name before the stream is a device;
/// - a path with a wildcard before the first colon, which may be a pattern
///   of a provider's drive.
pub(super) fn without_stream(path: Spelling<'_>, flavour: Flavour) -> Option<String> {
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

/// Whether a Windows path is dynamic because its spelling names no one name.
///
/// Such a path has a stream (`x.txt:stream`, `.git::$INDEX_ALLOCATION`, a `:`
/// in a part below the drive or share). It may also have a part that
/// [`unreadable_name`] cannot read.
pub(super) fn known_when_run(path: Spelling<'_>, flavour: Flavour) -> bool {
    if flavour != Flavour::Windows {
        return false;
    }
    let rest = match path {
        Spelling::Home(rest) => rest,
        Spelling::Plain(text) => windows_root(text).map_or(text, |(_, rest)| rest),
    };
    let names: Vec<&str> = rest.split(flavour.separators()).collect();
    names.iter().enumerate().any(|(at, part)| {
        part.contains(':') || unreadable_name(part, WhichPart::of_index(at, names.len()))
    })
}

/// Splits a path that starts with a drive, `C:`, into its letter and the rest.
pub(super) fn drive(text: &str) -> Option<(char, &str)> {
    let mut chars = text.chars();
    let letter = chars.next().filter(char::is_ascii_alphabetic)?;
    (chars.next() == Some(':')).then(|| (letter.to_ascii_uppercase(), &text[2..]))
}

/// Splits a share path into `\\server\share` (lower case) and what follows it.
pub(super) fn unc(text: &str) -> Option<(String, &str)> {
    let rest = text
        .strip_prefix("\\\\")
        .or_else(|| text.strip_prefix("//"))?;
    unc_parts(rest)
}

/// Returns what a Windows path starts from, and what follows it.
///
/// It starts from a drive (`C:`), a share (`\\server\share`), or a long path
/// (`\\?\C:\x`, `\\?\UNC\server\share`) read as the drive or the share it
/// names. It is `None` for a path that starts at none of them. It is `None`
/// too for a long path that names neither (`\\?\GLOBALROOT\...`,
/// `\\?\Volume{...}\...`), which is a device.
pub(super) fn windows_root(text: &str) -> Option<(Root, &str)> {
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

/// Returns the root a share is, for a path spelled from it.
///
/// The share is not one of the caller's own shares.
///
/// The share is `server/share`, in lower case. Its root is the disk itself
/// for an administrative share (see [`share_drive`]), and the share
/// otherwise. What `windows_root` gives is always the share as spelled.
pub(super) fn share_root(share: String) -> Root {
    match share_drive(&share) {
        Some(letter) => Root::Drive(letter),
        None => Root::Unc(share),
    }
}

/// Returns the drive an administrative share is: `C$` on any server is the disk
/// `C:`.
///
/// The guard does not know this machine's own name. And `localhost`, an
/// address of the loopback, the name the machine has and a DNS name it
/// answers to all reach its disk. So the share of any server may be this
/// machine's. It is read as the disk, and a path past it is judged as that
/// drive's path, as serious as the same path on this machine. The argument
/// `share` is `server/share`; case does not count. `None` for any other
/// share (`\\server\data`, `\\server\CC$`, `IPC$`).
pub(super) fn share_drive(share: &str) -> Option<char> {
    let (_, share) = share.split_once('/')?;
    let mut chars = share.chars();
    let letter = chars.next().filter(char::is_ascii_alphabetic)?;
    (chars.next() == Some('$') && chars.next().is_none()).then(|| letter.to_ascii_uppercase())
}

/// Returns the share `text` is spelled from, and the path after it.
///
/// The share is `server/share`, in lower case. The text may be spelled from it
/// directly or as a long path (`\\?\UNC\…`).
pub(super) fn share_of(text: &str) -> Option<(String, &str)> {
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

/// Whether `text` is spelled from an administrative share on any server.
///
/// See [`share_drive`]. Examples are `\\localhost\C$\x`, `\\files\D$\x`,
/// `\\?\UNC\127.0.0.1\C$\x`, and `ADMIN$`.
pub(super) fn disk_share(text: &str) -> bool {
    share_of(text).is_some_and(|(share, _)| {
        share_drive(&share).is_some()
            || share
                .split_once('/')
                .is_some_and(|(_, name)| name == "admin$")
    })
}

/// Returns the path on the disk that `text` names from an administrative share.
///
/// The share may be on any server.
///
/// The machine's own name is not known, so any server counts. The path
/// after a `C$` share is on that drive. The path after an `ADMIN$` share is
/// in the Windows folder, which is on `C:`. Windows keeps it there unless it
/// was put elsewhere when it was set up. `None` for any other path.
pub(super) fn share_disk(text: &str) -> Option<String> {
    let (share, rest) = share_of(text)?;
    if let Some(letter) = share_drive(&share) {
        return Some(format!("{letter}:\\{rest}"));
    }
    let (_, name) = share.split_once('/')?;
    (name == "admin$").then(|| format!("C:\\Windows\\{rest}"))
}

/// Returns what follows the long-path prefix `\\?\` when `text` starts with it.
///
/// Its separators may be of either kind.
#[must_use]
pub fn verbatim(text: &str) -> Option<&str> {
    prefix(text, '?')
}

/// Returns what follows a two-separator prefix, `mark` and one more separator.
///
/// Examples are `\\?\` and `//./`. Each separator may be of either kind.
pub(super) fn prefix(text: &str, mark: char) -> Option<&str> {
    let mut chars = text.chars();
    let sep = |c: Option<char>| c.is_some_and(|c| matches!(c, '/' | '\\'));
    (sep(chars.next()) && sep(chars.next()) && chars.next() == Some(mark) && sep(chars.next()))
        .then_some(chars.as_str())
}

/// Splits a share's text into `server` and `share` (lower case) and what follows.
///
/// The text is what follows the separators of a share: `server\share\x`.
pub(super) fn unc_parts(rest: &str) -> Option<(String, &str)> {
    let mut parts = rest.splitn(3, ['/', '\\']);
    let server = parts.next().filter(|server| !server.is_empty())?;
    let share = parts.next().unwrap_or_default();
    let tail = parts.next().unwrap_or_default();
    Some((format!("{server}/{share}").to_lowercase(), tail))
}
