//! The devices a path may name, and the brace lists it may spell.

use milo_guards_core::Place;

use super::{flavour, start, PathStart};
use crate::arg::Arg;
use crate::Shell;

/// What a command does with a path it names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Access {
    /// Writes a file by its file system path: a redirect, `Out-File`,
    /// `Tee-Object -FilePath`, `Invoke-WebRequest -OutFile`.
    ///
    /// These fail in a PowerShell provider that is not the file system, so a
    /// device name there is never a harmful one.
    Content,
    /// Reaches the item itself, in whatever provider the folder is.
    ///
    /// It deletes, moves, changes permissions or properties of, or creates
    /// it. It also covers `Set-Content`, `Add-Content`, `Clear-Content` and a
    /// copy or move's destination. The `Env:`, `Variable:`, `Function:` and
    /// `Alias:` providers take those as content, and the registry as a key.
    /// In a provider other than the file system `NUL` and `CON` are ordinary
    /// item names. So a device is read only where the folder is the file
    /// system.
    Item,
}

/// Whether a device spelling written from `dir` is a device wherever `dir` is.
///
/// In cmd and POSIX a `cd` is always to the file system. In PowerShell a bare
/// `NUL` or `CON` is the device for a content write, which fails elsewhere. It
/// is the device too after a `cd` to the file system. After a `cd` to the
/// registry, `Env:`, or a dynamic place, it is an item's name. So it joins to
/// where the `cd` went. PowerShell's `$null` is not a spelling at all (see
/// [`Arg::Null`]).
pub(super) fn device_in_any_folder(dir: Option<&Arg>, shell: Shell, access: Access) -> bool {
    if shell != Shell::PowerShell || access == Access::Content {
        return true;
    }
    match dir {
        None => true,
        Some(Arg::Known(dir)) => on_file_system(dir),
        Some(_) => false,
    }
}

/// Whether a PowerShell location is on the file system.
///
/// A path with no provider is, and so is one the file system provider names.
pub(super) fn on_file_system(dir: &str) -> bool {
    if let Some((qualifier, _)) = dir.split_once("::") {
        let provider = qualifier.rsplit('\\').next().unwrap_or(qualifier);
        return provider.eq_ignore_ascii_case("filesystem");
    }
    !matches!(
        start(dir, Shell::PowerShell),
        PathStart::Provider(..) | PathStart::Unknown
    )
}

/// Whether `arg` is a device wherever it is written from.
///
/// It is PowerShell's `$null` value, or a spelling [`device`] reads. In a POSIX
/// shell `$null` is the variable `null`, which is dynamic. In cmd, and quoted
/// in PowerShell (`'$null'`), it is a file name.
pub(super) fn is_device(arg: &Arg, shell: Shell) -> bool {
    matches!(arg, Arg::Null)
        || arg
            .known()
            .is_some_and(|text| device(text, shell).is_some())
}

/// Whether `text` names a device that holds nothing to read.
///
/// It is the null device, or in Windows the console (`NUL`, `/dev/null`,
/// `CON`).
pub(crate) fn null_device(text: &str, shell: Shell) -> bool {
    device(text, shell) == Some(Place::Null)
}

/// Whether `text` names a device that holds nothing, whatever the line opens
/// on it.
///
/// The only such device is the null device. It is not a descriptor, which holds
/// what the line opened on it (`/dev/fd/3`, `/dev/stderr`, `/dev/tty`).
pub(crate) fn empty_device(text: &str, shell: Shell) -> bool {
    if !null_device(text, shell) {
        return false;
    }
    let lower = text.to_ascii_lowercase();
    let parts = milo_guards_core::spelling::parts(&lower, flavour(shell));
    !matches!(
        parts.as_slice(),
        [dev, name, ..] if dev == "dev" && matches!(name.as_str(), "fd" | "stdout" | "stderr" | "tty")
    )
}

/// Returns the number of the descriptor `text` names, in a POSIX shell.
///
/// An example is `/dev/fd/3`, spelled any way [`device`] reads as one. The
/// names `/dev/stdin`, `/dev/stdout` and `/dev/stderr` are the descriptors 0, 1
/// and 2. A number too long to be one is one no redirect opens (`u64::MAX`).
pub(crate) fn descriptor(text: &str, shell: Shell) -> Option<u64> {
    if shell != Shell::Posix || !null_device(text, shell) {
        return None;
    }
    let lower = text.to_ascii_lowercase();
    // The one device of three parts is `/dev/fd/<digits>`.
    match milo_guards_core::spelling::parts(&lower, flavour(shell)).as_slice() {
        [_, _, number] => Some(number.parse().unwrap_or(u64::MAX)),
        [_, name] => match name.as_str() {
            "stdin" => Some(0),
            "stdout" => Some(1),
            "stderr" => Some(2),
            _ => None,
        },
        _ => None,
    }
}

/// Returns a device a path names, by its spelling: the core's.
pub(super) fn device(text: &str, shell: Shell) -> Option<Place> {
    milo_guards_core::spelling::device(text, flavour(shell))
}

/// Whether `text` holds a brace list: a `{` with a `,` before a later `}`.
pub(crate) fn brace_list(text: &str) -> bool {
    match (text.find('{'), text.rfind('}')) {
        (Some(open), Some(close)) if open < close => text[open..close].contains(','),
        _ => false,
    }
}

/// Whether `text` holds a brace expansion that bash and zsh spell out into
/// words.
///
/// It is a brace list, or a sequence expression (`{1..3}`, `{a..c}`,
/// `{1..9..2}`).
pub(crate) fn brace_expansion(text: &str) -> bool {
    // From each `{`, only to the next brace: the text between is the one a
    // sequence would be, and each is read once.
    brace_list(text)
        || text.match_indices('{').any(|(open, _)| {
            let after = text.get(open + 1..).unwrap_or_default();
            after.find(['{', '}']).is_some_and(|end| {
                after.as_bytes().get(end) == Some(&b'}') && sequence(&after[..end])
            })
        })
}

/// Whether `inner`, the text between a `{` and its `}`, is a sequence
/// expression.
///
/// A sequence expression is two integers or two single characters, and an
/// integer step.
pub(crate) fn sequence(inner: &str) -> bool {
    let number = |part: &str| {
        let digits = part.strip_prefix(['-', '+']).unwrap_or(part);
        !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
    };
    let single = |part: &str| part.chars().count() == 1;
    let parts: Vec<&str> = inner.split("..").collect();
    let (from, to, step) = match parts.as_slice() {
        [from, to] => (*from, *to, None),
        [from, to, step] => (*from, *to, Some(*step)),
        _ => return false,
    };
    step.is_none_or(number) && ((number(from) && number(to)) || (single(from) && single(to)))
}
