//! Devices and shares, and the parts of a relative path.
//!
//! It says whether a path names a place on another machine, and whether it is a
//! device.

use super::matching::same_fold;
use super::tables::{DISK_DEVICES, NULL_DEVICES};
use super::windows::{prefix, verbatim, windows_root};
use super::{Flavour, Loc, Root};
use crate::spelling::glob;
use crate::Place;

/// Returns the parts of a relative path, with `.` and `..` applied.
///
/// A `..` with nothing before it is dropped: `a/./b/../c` is `a`, `c`.
#[must_use]
pub fn parts(path: &str, flavour: Flavour) -> Vec<String> {
    Loc::of_root(Root::Unix).walk(path, flavour).parts
}

/// Whether `text` names a place on another machine: a share.
///
/// A share is spelled with two separators (`\\server\share`,
/// `//server/share`), or as a long path (`\\?\UNC\server\share`,
/// `\\.\UNC\server\share`, `\\?\GLOBALROOT\Device\Mup\server\share`).
/// Touching it contacts the server, which is offered the user's Windows
/// credentials. `false` on `Posix`, where two separators are one.
///
/// Core reads a share's root only when it holds no wildcard, and a `?` is
/// one. So the root is read here: two separators start it. What is not a
/// share is a long path or a device that is a disk (`\\?\C:\x`,
/// `\\.\PhysicalDrive0`). Windows folds repeated separators and drops `.`
/// parts. So `\\.\\UNC\host\share` and `\\.\.\UNC\host\share` are the same
/// share. A `..` could undo any of it, so a path with one counts.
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

/// Returns a device a path names, by its spelling.
///
/// On either flavour it is `/dev/null`, `/dev/fd/<digits>` or a disk under
/// `/dev`. On Windows it is also:
///
/// - a name Windows keeps for a device in every folder (`NUL`, `CON`, `AUX`,
///   `PRN`, `COM1`, `LPT1`...);
/// - the same names in the `\\.\` device namespace (`\\.\NUL` is the null
///   device);
/// - the rest of that namespace, which is a disk (`\\.\PhysicalDrive0`).
///
/// On POSIX an absolute path is judged where it lands, with `.` and `..`
/// applied. So `/dev/./null` is the null device, and `/dev/fd/../../etc` is
/// not a device at all. These are no device:
///
/// - A name that is not exactly a device (`/dev/fd`, `/dev/fd/3/x`).
/// - A spelling with any part after a descriptor, which could be a folder. A
///   `..` after it lands beside that folder's parent. The part may follow
///   `fd/<name>` (digits, a wildcard, any name). It may also follow `stdin`,
///   `stdout` or `stderr`, which are links to the same descriptors. Examples
///   are `/dev/fd/3*/../1` and `/dev/stdout/../null`.
/// - A spelling that goes on past `/dev/fd` with anything but one final
///   number, `fd/..` included. On Linux `/dev/fd` is a link to
///   `/proc/self/fd`, so `/dev/fd/..` is `/proc/self`, not `/dev`. The
///   resolver judges such a path both where its spelling lands and as a
///   dynamic place.
/// - A wildcard part with more parts after it, since it can match `stdout`
///   and be a folder. `/dev/std*/../null` and `/dev/*/../null` land beside
///   it, not on `/dev/null`.
/// - A name that ends in `/`, `/.` or `/..`, for the same reason.
/// - A text with a `{`, which can expand to paths its spelling does not
///   show.
///
/// On Windows `/dev/...` is a real folder on the current drive. So only the
/// plain spellings count there, split at `/` and never normalised.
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
    let name = if flavour == Flavour::Windows {
        windows_device_parts(rest)?
    } else {
        posix_device_parts(&lower, flavour)?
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

/// Returns the parts of a Windows spelling of a device, split at `/`, never
/// normalised.
///
/// The `rest` is the text after its first `/`, in lower case. It is `None` when
/// a part is empty, `.` or `..`.
fn windows_device_parts(rest: &str) -> Option<Vec<String>> {
    let plain: Vec<&str> = rest.split('/').collect();
    if plain.iter().any(|part| matches!(*part, "" | "." | "..")) {
        return None;
    }
    Some(plain.into_iter().map(str::to_string).collect())
}

/// Returns the parts of a POSIX spelling of a device, as the kernel reads them.
///
/// The text `lower` is in lower case. It is `None` for a spelling that may be a
/// folder.
fn posix_device_parts(lower: &str, flavour: Flavour) -> Option<Vec<String>> {
    // A folder spelling (`/dev/fd/3/`, `/dev/fd/3/.`) is not a device.
    if lower.ends_with('/') || lower.ends_with("/.") || lower.ends_with("/..") {
        return None;
    }
    // Nor is a spelling that goes on past `/dev/fd` with anything but
    // one final number (see [`through_fd`]). Nor is one that goes on past
    // `stdin`, `stdout` and `stderr`, which are links to the same
    // `/proc/self/fd` entries. The descriptor could be a folder, and a
    // `..` after it lands beside that folder's parent. The kernel drops
    // `//` and `/.`, so an empty or `.` part changes nothing.
    if through_fd(lower) {
        return None;
    }
    let raw: Vec<&str> = lower
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    // A wildcard part with more parts after it can expand to a folder
    // (`std*` and `*` match `stdout`). So a `..` after it lands beside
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
    Some(parts(lower, flavour))
}

/// Whether an absolute POSIX path goes on past `/dev/fd` with more than a
/// number.
///
/// The path is `text`. One final number is all it may have after `/dev/fd`.
///
/// `/dev/fd/3` is a descriptor. `/dev/fd/..`, `/dev/fd/3/x` and
/// `/dev/fd/x/../1` go on. The `.` and `..` parts are applied as they come,
/// and names have no case. On Linux `/dev/fd` is a link to `/proc/self/fd`.
/// So `/dev/fd/..` is `/proc/self`, and what follows it is that process's
/// folder. On a Mac it is a real folder, and a descriptor in it may be a
/// folder too. Where such a path lands is only known to the system it runs
/// on.
pub(super) fn through_fd(text: &str) -> bool {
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

/// Whether `text` is a name Windows keeps for a device in every folder.
///
/// The names are `NUL`, `CON`, `AUX`, `PRN`, `COM1` to `COM9` and `LPT1` to
/// `LPT9`, also with `¹`, `²` or `³` for the digit. They match in any
/// case, with or without a closing `:`. A name that only starts like one
/// (`COM10`, `AUX.txt`) is a file.
pub(super) fn reserved_device(text: &str) -> bool {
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
pub(super) fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}
