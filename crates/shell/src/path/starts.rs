//! How a path starts, once the shell's own syntax is read.
//!
//! A path may start with a drive (`C:`, `HKLM:`), a home (`~`), or a
//! PowerShell location stack. What follows the start is the path itself.

use milo_guards_core::spelling::glob;

use super::{flavour, Place, SessionKind};
use crate::Shell;

/// Registry hives as PowerShell names its drives.
pub(super) const REGISTRY: [&str; 6] = ["hklm", "hkcu", "hkcr", "hku", "hkcc", "registry"];

/// What a path starts from, once the shell's own syntax is read.
pub(super) enum PathStart<'a> {
    /// The path as written: absolute, or from the working directory.
    Plain,
    /// The part below `~`.
    Home(&'a str),
    /// A PowerShell drive that is not a disk, and the path on it.
    ///
    /// An example is `HKLM:`. The drive's name is lower case.
    Provider(String, &'a str),
    /// PowerShell's `Temp:` drive, the user's temporary folder, and the path on
    /// it.
    ///
    /// The drive is a drive of the file system since PowerShell 7.4.
    Temp(&'a str),
    /// A path on a disk's drive with no separator after the colon.
    ///
    /// Examples are `C:x` and `C:*`. The path starts from that drive's own
    /// working directory. The variant holds the drive letter, and the path
    /// after it.
    DriveRelative(char, &'a str),
    /// Another user's home (`~user`): the spelling does not say which folder
    /// it is (see [`user_homes`](super::user_homes)).
    Unknown,
}

/// What is done with a `..` when a path is made absolute.
#[derive(Clone, Copy)]
pub(super) enum Dots {
    /// Applied by spelling, as the guard judges a path.
    Applied,
    /// Left where it was written, for a caller that looks at the disk.
    Kept,
}

/// Returns the `name:` a path starts with, and what follows it.
///
/// The name is a disk's drive letter (`C:`). In PowerShell it is any drive:
/// `HKLM:`, `Env:`, or a drive made with `New-PSDrive` (`my_drive:`,
/// `my-drive:`). A PowerShell drive's name may hold any character but
/// `: / \ . ~` and a wildcard. So `x.txt:stream` is a file's stream, not a
/// drive.
///
/// It is read before anything else, since a wildcard after it (`HKCU:*`) does
/// not change what it names. A name that starts with `$` is no drive the line
/// has not made (see [`named`]). A variable, `$env:X`, is dynamic. What is left
/// in single quotes is the text of a file name, not a variable.
pub(super) fn qualifier(text: &str, shell: Shell) -> Option<(&str, &str)> {
    named(text, shell).filter(|(name, _)| !name.starts_with('$'))
}

/// Returns the drive name and the rest, as [`qualifier`] does.
///
/// It also takes a drive named with a `$`, which `New-PSDrive` may have made.
pub(super) fn named(text: &str, shell: Shell) -> Option<(&str, &str)> {
    if shell == Shell::Posix {
        return None;
    }
    let (name, rest) = text.split_once(':')?;
    let named = if shell == Shell::PowerShell {
        !name.is_empty()
            && !name.contains(['/', '\\', '.', '~'])
            && !name.contains(flavour(shell).separators())
            && !glob::has_wildcard(name)
    } else {
        is_letter(name)
    };
    named.then_some((name, rest))
}

/// Whether `name` is one ASCII letter: a disk's drive letter.
pub(super) fn is_letter(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic()) && chars.next().is_none()
}

/// Reads what `text` starts from.
///
/// The drive is read first; then a first part holding a wildcard is a pattern,
/// not a `~`, so it is left as written.
pub(super) fn start(text: &str, shell: Shell) -> PathStart<'_> {
    let separators = flavour(shell).separators();
    if let Some((name, rest)) = qualifier(text, shell) {
        if name.eq_ignore_ascii_case("temp") {
            return PathStart::Temp(rest);
        }
        if !is_letter(name) {
            return PathStart::Provider(name.to_ascii_lowercase(), rest);
        }
        let letter = name.chars().next().unwrap_or_default();
        // `C:` alone is the drive's working directory.
        if rest.is_empty() {
            return PathStart::DriveRelative(letter, ".");
        }
        if !rest.starts_with(separators) {
            return PathStart::DriveRelative(letter, rest);
        }
        return PathStart::Plain;
    }
    let first = text.split(separators).next().unwrap_or_default();
    if glob::has_wildcard(first) {
        return PathStart::Plain;
    }
    if let Some(rest) = text.strip_prefix('~') {
        // `~:x` is the home folder and a colon. A variable that names it,
        // glued to a stream (PowerShell's `${HOME}:x`), is the home folder's.
        // In a line of any shell it is read there, not as another user's.
        return if rest.is_empty() || rest.starts_with(separators) || rest.starts_with(':') {
            PathStart::Home(rest)
        } else {
            PathStart::Unknown
        };
    }
    PathStart::Plain
}

/// Whether a name after a `~` is a bash directory stack entry, not a user.
///
/// Examples are `~-`, the previous folder, `~+2` and `~-2`.
pub(super) fn stack_name(name: &str) -> bool {
    name == "-"
        || name
            .strip_prefix(['+', '-'])
            .is_some_and(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
}

/// Returns a word that starts with a directory stack entry, with `~` for the entry.
///
/// The entry is a `~` and a sign or a number. It is a dynamic folder, and the
/// home directory is one it may be. It is `None` for any other word.
pub(crate) fn stack_home(text: &str) -> Option<String> {
    let user = text.strip_prefix('~')?;
    let (name, _) = user.split_once('/').unwrap_or((user, ""));
    let entry = stack_name(name) || (!name.is_empty() && name.bytes().all(|b| b.is_ascii_digit()));
    entry.then(|| format!("~{}", &user[name.len()..]))
}

/// The most names taken from the end of a path below an unknown folder.
///
/// The folder is dynamic. Each tail is tried as a path in
/// the home directory. A path of a key or a credential is never deeper than
/// that below the home directory.
pub(super) const MOST_TAIL: usize = 8;

/// Returns a path on PowerShell's `Temp:` drive, as the part of it below home.
///
/// The drive is the user's temporary folder, as `$env:TEMP` is.
pub(super) fn in_temp(rest: &str) -> String {
    format!("\\AppData\\Local\\Temp\\{rest}")
}

/// Returns what a PowerShell provider holds when it is the session's own.
///
/// The answer also gives the words for it.
///
/// The provider is named by its own name (`Environment`,
/// `Microsoft.PowerShell.Core\Variable`) or a drive of it (`env`,
/// `variable`, lower case). It holds the session's environment or its
/// variables.
pub(super) fn session(name: &str) -> Option<Place> {
    match name {
        "env" | "environment" => Some(Place::Session(SessionKind::Environment)),
        "variable" => Some(Place::Session(SessionKind::Variables)),
        _ => None,
    }
}
