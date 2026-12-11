//! Devices and shares: the parts of a relative path, whether a path names a
//! place on another machine, and whether it is a device.

use super::matching::same_fold;
use super::tables::{DISK_DEVICES, NULL_DEVICES};
use super::windows::{prefix, verbatim, windows_root};
use super::{Flavour, Loc, Root};
use crate::spelling::glob;
use crate::Place;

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

/// Whether `text` is a name Windows keeps for a device in every folder:
/// `NUL`, `CON`, `AUX`, `PRN`, `COM1` to `COM9` and `LPT1` to `LPT9` (and
/// with `¹`, `²` or `³` for the digit), in any case, with or without a
/// closing `:`. A name that only starts like one (`COM10`, `AUX.txt`) is a
/// file.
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
