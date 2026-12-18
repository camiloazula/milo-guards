//! The last name, the extension and the found marks of a path.

use milo_guards_core::spelling::glob;
use milo_guards_core::Flavour;

use super::{flavour, WILDCARD_MATCHES_DOT};
use crate::Shell;

/// The name that stands for an entry a search or a filtered listing finds.
///
/// The search looks inside a folder (`find . -name '*.yaml'`,
/// `Get-ChildItem -Filter`). The line does not show which entry it finds,
/// so it may be any entry at any depth below the folder. This name is not a
/// wildcard, a device or anything else a path is read as. So the entry is
/// judged as a plain file in the folder, and then as what the folder holds.
/// A path a line spells with it is read the same way (`rm ./…`). That costs
/// only a finding where the folder holds a protected path.
pub(crate) const FOUND: &str = "\u{2026}";

/// The name that stands for a folder a search or a listing hands on whole.
///
/// Examples are `find . -type f`, `ls` and `Get-ChildItem -Recurse`. It
/// stands for the folder itself, judged as it is (a delete of it says so).
/// It also stands for every entry below it, which may be a protected path
/// the folder holds. It is read as [`FOUND`] is.
pub(crate) const WHOLE: &str = "\u{22ef}";

/// Returns what a pattern finds when its last part matches in every folder below.
///
/// The folders are below the one the pattern starts in.
///
/// Examples are `Get-ChildItem *.yaml -Recurse` and `del /s *.yaml`. They find
/// an entry at any depth below that folder (see [`FOUND`]).
pub(crate) fn found_below(pattern: &str) -> String {
    let mut folder = pattern_folder(pattern);
    // A drive's root is its folder with the separator (`C:\*`).
    if folder.ends_with(':') {
        folder.push('\\');
    }
    found_in(&folder)
}

/// Returns an entry a search finds inside `folder` (see [`FOUND`]).
pub(crate) fn found_in(folder: &str) -> String {
    format!("{folder}/{FOUND}")
}

/// Returns `folder` marked as handed on whole (see [`WHOLE`]).
pub(crate) fn whole_of(folder: &str) -> String {
    format!("{folder}/{WHOLE}")
}

/// Returns the folder `text` stands for when it is exactly a folder handed on whole.
///
/// See [`WHOLE`]. A path made from one does not count. The folder is what a
/// delete of `text` deletes.
pub(crate) fn whole_folder(text: &str) -> Option<&str> {
    let folder = text.strip_suffix(WHOLE)?.strip_suffix(['/', '\\'])?;
    Some(if folder.is_empty() { "/" } else { folder })
}

/// Returns the folder a search or a listing found the entry `text` in.
///
/// This holds when `text` is such an entry, marked with `marker`, or is made
/// from one (`-exec cp {} {}.bak`). The folder is what comes before the first
/// `marker` part.
pub(super) fn marked_folder<'a>(text: &'a str, marker: &str) -> Option<&'a str> {
    let at = text.find(marker)?;
    let folder = text[..at].strip_suffix(['/', '\\'])?;
    Some(if folder.is_empty() { "/" } else { folder })
}

/// Returns the parent folder a wildcard part can also pick, as a path to read.
///
/// A part that starts with a dot and matches `..` (`.*`, `.?`) is `..` in
/// the shells whose patterns match it. So `cat .*/x` can read the folder
/// above. The answer is `None` when no part can.
pub(crate) fn climb(text: &str, shell: Shell) -> Option<String> {
    let flavour = flavour(shell);
    let mut start = 0;
    for part in text.split(flavour.separators()) {
        if part.starts_with('.')
            && glob::has_wildcard(part)
            && glob::matches(part, "..", flavour, WILDCARD_MATCHES_DOT)
        {
            return Some(format!("{}..", &text[..start]));
        }
        start += part.len() + 1;
    }
    None
}

/// Returns how the absolute path `text`, a folder the caller names, is spelled.
///
/// It is spelled the Windows way when it starts with a drive or a backslash.
/// Otherwise it is spelled as `flavour`.
pub(super) fn spelled_flavour(text: &str, flavour: Flavour) -> Flavour {
    let windows = matches!(text.as_bytes(), [letter, b':', ..] if letter.is_ascii_alphabetic())
        || text.starts_with('\\');
    if windows {
        Flavour::Windows
    } else {
        flavour
    }
}

/// Returns the last name of `text`, a path as `shell`'s system spells it.
///
/// The name is after the last `/`, with trailing separators left off. On
/// Windows it is also after the last `\`, and after the drive of `C:name`.
/// The answer is `None` for a path that ends in `..` or names no file (`/`,
/// `C:`). This is the guard's own reading, the same on every host. In
/// contrast, `std::path` reads a path by the rules of the host it runs on.
pub(crate) fn last_name(text: &str, shell: Shell) -> Option<&str> {
    let separators = flavour(shell).separators();
    let mut text = text.trim_end_matches(separators);
    if shell != Shell::Posix {
        if let [letter, b':', ..] = text.as_bytes() {
            if letter.is_ascii_alphabetic() {
                text = &text[2..];
            }
        }
    }
    let name = text.rsplit(separators).next().unwrap_or(text);
    (!name.is_empty() && name != "..").then_some(name)
}

/// Returns the extension of the last name of `text` (see [`last_name`]), as
/// `std::path::Path::extension` reads one.
///
/// It is what follows the name's last dot. There is none when that dot is the
/// first character (`.bashrc` has none), or when the name is `.`. The answer
/// is the same on every host for the shell given. On Windows `C:.py` is the
/// name `.py`, with no extension. In a POSIX shell it is the name `C:.py`,
/// whose extension is `py`.
pub(crate) fn extension(text: &str, shell: Shell) -> Option<&str> {
    let name = last_name(text, shell)?;
    match name.rsplit_once('.') {
        Some(("", _)) | None => None,
        Some((_, extension)) => Some(extension),
    }
}

/// Returns the folder a pattern starts in.
///
/// It is what comes before the pattern's first wildcard, up to the last
/// separator before it, or `.` when there is none. A text with no wildcard
/// is its own folder.
pub(crate) fn pattern_folder(text: &str) -> String {
    let Some(wild) = text.find(['*', '?', '[']) else {
        return text.to_string();
    };
    match text[..wild].rfind(['/', '\\']) {
        Some(0) => text[..1].to_string(),
        Some(at) => text[..at].to_string(),
        None => ".".to_string(),
    }
}
