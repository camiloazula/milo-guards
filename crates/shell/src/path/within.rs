//! Where a path lands against a folder.
//!
//! It lands below it, above it, on its drive or elsewhere.

use milo_guards_core::spelling::glob;

use super::{drive_of, found_below, found_in, is_letter, qualifier, start, whole_of, PathStart};
use crate::arg::Arg;
use crate::Shell;

/// Returns `path` as seen from `dir`, where an earlier `cd` moved.
///
/// A relative path is joined to `dir`. It is unknown when `dir` is.
pub(crate) fn within(dir: Option<&Arg>, path: &Arg, shell: Shell) -> Arg {
    let (Some(dir), Arg::Known(text)) = (dir, path) else {
        return path.clone();
    };
    // In PowerShell a rooted path with no drive (`\x`, `/x`) is the root of
    // the drive or share the folder before it is on. After a `cd` to another
    // provider, that is the provider's root, not the file system's.
    if shell == Shell::PowerShell && rooted(text) {
        return match root_of(dir) {
            Root::Plain => path.clone(),
            Root::Drive(drive) | Root::Share(drive) => Arg::Known(format!("{drive}{text}")),
            Root::Unknown => Arg::Unknown(text.clone()),
        };
    }
    // A relative path the file system provider names (`FileSystem::x`,
    // `Microsoft.PowerShell.Core\FileSystem::x`) is from the folder the line is
    // in, as a plain one is. After a `cd` to another provider, or to a dynamic
    // place, where it lands is dynamic.
    if shell == Shell::PowerShell {
        if let Some((qualifier, rest)) = text.split_once("::") {
            let provider = qualifier.rsplit('\\').next().unwrap_or(qualifier);
            if provider.eq_ignore_ascii_case("filesystem") && !rest.is_empty() {
                let inner = Arg::Known(rest.to_string());
                let joined = within(Some(dir), &inner, shell);
                return if joined == inner {
                    path.clone()
                } else if file_system_folder(dir) {
                    joined
                } else {
                    Arg::Unknown(text.clone())
                };
            }
        }
    }
    // `~` is the home of the provider the folder is in, and only the file
    // system has one. Elsewhere the `cd ~` fails and stays where it was. So the
    // place is dynamic.
    if shell == Shell::PowerShell && home(text) && !file_system_folder(dir) {
        return Arg::Unknown(text.clone());
    }
    let drive =
        text.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) && text[1..].starts_with(':');
    let absolute = text.starts_with(['/', '~'])
        || (shell != Shell::Posix && text.starts_with('\\'))
        || (shell != Shell::Posix && drive)
        || (shell == Shell::PowerShell
            && (text.contains("::") || qualifier(text, shell).is_some()));
    if absolute {
        // A path on a drive's own working directory (`C:x`) is not where a
        // `cd` on another drive, or this one, left it.
        if matches!(start(text, shell), PathStart::DriveRelative(..)) {
            return Arg::Unknown(text.clone());
        }
        return path.clone();
    }
    match dir {
        // After `cd C:` a path is on the drive's working directory (`C:x`),
        // not at the drive's root (`C:/x`).
        Arg::Known(dir) if shell != Shell::Posix && drive_of(dir).is_some() && dir.len() == 2 => {
            Arg::Known(format!("{dir}{text}"))
        }
        Arg::Known(dir) => Arg::Known(format!("{dir}/{text}")),
        _ => Arg::Unknown(text.clone()),
    }
}

/// Whether `text` is `~` or a path below it (`~\x`, `~/x`).
pub(super) fn home(text: &str) -> bool {
    text.strip_prefix('~')
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['\\', '/']))
}

/// Whether the PowerShell folder `dir` is on the file system.
///
/// It is on the file system when it is on a disk, or on no drive at all. A
/// provider drive, a provider path, and a dynamic place are not.
pub(super) fn file_system_folder(dir: &Arg) -> bool {
    match root_of(dir) {
        Root::Plain | Root::Share(_) => true,
        Root::Drive(drive) => {
            let name = drive.trim_end_matches(':');
            is_letter(name) || name.eq_ignore_ascii_case("temp")
        }
        Root::Unknown => false,
    }
}

/// Whether `text` is rooted at the current drive, with no drive of its own.
///
/// Examples are `\x` and `/x`, but not a UNC path (`\\server\share`).
pub(super) fn rooted(text: &str) -> bool {
    text.starts_with(['\\', '/']) && !text[1..].starts_with(['\\', '/'])
}

/// The drive a PowerShell folder is on, as its root is read.
pub(super) enum Root {
    /// The file system's current drive: no earlier folder, or one that names
    /// no drive.
    Plain,
    /// A drive of its own: `HKCU:`, `Function:`, `C:`.
    Drive(String),
    /// A share of the file system, as its folder spells it:
    /// `\\server\share`, `\\?\UNC\server\share`.
    Share(String),
    /// Dynamic, or a provider path with no drive.
    Unknown,
}

/// Returns the drive the folder `dir` is on.
pub(super) fn root_of(dir: &Arg) -> Root {
    match dir {
        Arg::Known(dir) => root_of_text(dir),
        _ => Root::Unknown,
    }
}

pub(super) fn root_of_text(dir: &str) -> Root {
    // `FileSystem::C:\x` is the file system's own path, and any other
    // provider's `Provider::path` has no drive to take the root of.
    if let Some((qualifier, rest)) = dir.split_once("::") {
        let provider = qualifier.rsplit('\\').next().unwrap_or(qualifier);
        return if provider.eq_ignore_ascii_case("filesystem") {
            root_of_text(rest)
        } else {
            Root::Unknown
        };
    }
    if let Some(root) = share_root(dir) {
        return root;
    }
    match qualifier(dir, Shell::PowerShell) {
        Some((name, _)) => Root::Drive(format!("{name}:")),
        None => Root::Plain,
    }
}

/// Returns the root of a folder spelled from two separators.
///
/// - A share (`\\server\share\x`, `\\?\UNC\server\share\x`) is its own root.
/// - A long path to a drive (`\\?\C:\x`) has that drive's root.
/// - Anything else (a device, a share with no name) has no root the guard
///   can read.
///
/// The answer is `None` for a folder that does not start so.
pub(super) fn share_root(dir: &str) -> Option<Root> {
    let separator = |c: char| matches!(c, '\\' | '/');
    let mut chars = dir.chars();
    if !(chars.next().is_some_and(separator) && chars.next().is_some_and(separator)) {
        return None;
    }
    let names: Vec<&str> = chars.as_str().split(separator).collect();
    // The first `count` names, each a plain name, as one root.
    let root = |count: usize| {
        let first = names.get(..count)?;
        first
            .iter()
            .all(|name| !matches!(*name, "" | "." | ".."))
            .then(|| format!("\\\\{}", first.join("\\")))
    };
    let share = match names.first().copied() {
        Some("?") => {
            let rest = milo_guards_core::spelling::verbatim(dir).unwrap_or_default();
            if let Some((letter, tail)) = rest.split_once(':') {
                if is_letter(letter) && (tail.is_empty() || tail.starts_with(separator)) {
                    return Some(Root::Drive(format!("{letter}:")));
                }
            }
            names
                .get(1)
                .filter(|kind| kind.eq_ignore_ascii_case("unc"))
                .and_then(|_| root(4))
        }
        Some(".") => None,
        _ => root(2),
    };
    Some(share.map_or(Root::Unknown, Root::Share))
}

/// How a listing hands on what it finds, as [`listed`] reads it.
#[derive(Clone, Copy)]
pub(crate) struct ListingShape {
    /// The listing is narrowed to files inside its folders (a filter or
    /// `-Exclude`).
    pub(crate) filtered: bool,
    /// The listing goes through every folder below the ones it is given.
    pub(crate) recurses: bool,
    /// Whether the listing hands on everything in a folder, the folder itself
    /// too.
    ///
    /// `Get-Item` does not: it hands on the item as itself.
    pub(crate) whole: bool,
}

/// Returns what a listing of `text` hands on, as paths the resolver reads.
///
/// - A pattern is handed on as written. So the resolver judges it as it
///   would judge a delete of it: `..` applied, then what it can match. With
///   `recurses` it is also handed on as what it finds at any depth below the
///   folder it starts in. Its last part then matches in every folder below
///   (`Get-ChildItem *.yaml -Recurse`).
/// - A filtered listing hands files inside its folder.
/// - A folder listed whole (`.`, `~`) hands everything in it: the folder
///   itself and what it holds (see [`WHOLE`]). The exception is an item
///   handed on as itself (`Get-Item`, not `whole`).
pub(crate) fn listed(text: &str, found: ListingShape) -> Vec<String> {
    let ListingShape {
        filtered,
        recurses,
        whole,
    } = found;
    match (glob::has_wildcard(text), filtered) {
        (true, _) if recurses => vec![text.to_string(), found_below(text)],
        (false, true) => vec![found_in(text)],
        (false, false) if whole => vec![whole_of(text)],
        _ => vec![text.to_string()],
    }
}
