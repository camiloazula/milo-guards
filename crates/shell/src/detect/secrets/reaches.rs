//! How far down a place a read reaches.
//!
//! A program may go through every folder below the ones it is given.

use crate::powershell::Params;
use crate::unit::{has_flag, Arg, Unit};
use crate::Shell;

/// Where a read is made from.
pub(super) struct ReadOrigin<'a> {
    pub(super) shell: Shell,
    pub(super) dir: Option<&'a Arg>,
    pub(super) hidden: bool,
}

/// How far down a place reaches.
///
/// It is for a program that goes through every folder below the one it is
/// given, and for what `find` found. With `found`, the place is one of the
/// files it walked to, so the folder it started from is the place's parent.
#[derive(Clone, Copy, Default)]
pub(super) struct WalkReach {
    pub(super) recursive: bool,
    pub(super) found: bool,
    /// Whether the program follows the links it meets (`grep -R`, `find -L`, `cp -rL`).
    ///
    /// It then opens what it finds through them. A folder then holds what the
    /// links below it land on.
    pub(super) follows: bool,
}

/// Returns whether the program reads every folder below the ones it is given:
///
/// - `grep -r`, `rg`, `cp -r`, `rsync -a`, `tar`, `zip -r`, `diff -r`
/// - in cmd, `findstr /s`, `xcopy /s`, `robocopy /s`
/// - in PowerShell, `Copy-Item -Recurse`
pub(super) fn recursive(unit: &Unit, key: &str) -> bool {
    let args = unit.args.as_slice();
    match (unit.shell, key) {
        (Shell::Posix, "rg" | "tar") => true,
        (Shell::Posix, "grep" | "egrep" | "fgrep") => {
            has_flag(args, Some('r'), Some("recursive"))
                || has_flag(args, Some('R'), None)
                || has_flag(args, None, Some("dereference-recursive"))
        }
        (Shell::Posix, "cp" | "rsync") => {
            has_flag(args, Some('r'), Some("recursive"))
                || has_flag(args, Some('R'), None)
                || has_flag(args, Some('a'), Some("archive"))
        }
        (Shell::Posix, "diff" | "zip") => has_flag(args, Some('r'), Some("recursive")),
        (Shell::PowerShell, "copy-item") => Params::read(args)
            .named
            .iter()
            .any(|(name, _)| "recurse".starts_with(name.as_str())),
        (Shell::PowerShell | Shell::Cmd, "tar") => true,
        // `findstr` takes `-` for `/`, and runs its switches together.
        (Shell::PowerShell | Shell::Cmd, "findstr") => findstr_recursive(args),
        (Shell::PowerShell | Shell::Cmd, "xcopy" | "robocopy") => ["s", "e", "mir"]
            .iter()
            .any(|switch| crate::unit::has_switch(args, switch)),
        _ => false,
    }
}

/// Returns whether a `findstr` argument is the switch `s`, which searches every folder below.
///
/// The switch may stand alone or run on to others (`/sI`, `-s`, `/s/b`). It
/// may start with `/` or `-`.
fn findstr_recursive(args: &[Arg]) -> bool {
    args.iter().filter_map(Arg::known).any(|text| {
        text.strip_prefix(['/', '-']).is_some_and(|body| {
            body.split(':')
                .next()
                .is_some_and(|names| names.to_ascii_lowercase().contains('s'))
        })
    })
}

/// Returns whether a listing goes through every folder below the places it is given.
///
/// - `Some(true)` when what it passes on is entries of those folders, as
///   `find` does. The folder it started from is the place's parent.
/// - `Some(false)` when it passes on the folders themselves.
/// - `None` when it lists one level.
pub(super) fn lists_down(unit: &Unit) -> Option<bool> {
    let args = unit.args.as_slice();
    let down = match (unit.shell, unit.key().as_deref()) {
        (Shell::Posix, Some("find")) => return Some(true),
        (Shell::Posix, Some("fd")) => true,
        (Shell::Posix, Some("ls")) => has_flag(args, Some('R'), Some("recursive")),
        (Shell::PowerShell, Some("get-childitem")) => Params::read(args)
            .named
            .iter()
            .any(|(name, _)| "recurse".starts_with(name.as_str())),
        (Shell::Cmd, Some("dir")) => crate::unit::has_switch(args, "s"),
        _ => false,
    };
    down.then_some(false)
}
