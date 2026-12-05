//! A Windows program a POSIX line starts on Windows (Git Bash, MSYS2,
//! Cygwin), read as cmd and PowerShell read it.
//!
//! `xcopy`, `robocopy` and `schtasks` are programs on the `PATH`, not
//! builtins of cmd: a POSIX shell on Windows runs them, and they take the
//! words the shell hands them as they take them from cmd. The rules for them
//! are cmd's, which read `/E` as an option and `C:\x` as a path. This module
//! makes the unit those rules read from the POSIX unit: the words as the
//! program is given them.
//!
//! - The shell turns a word `/c/Users/me` (or `/cygdrive/c/Users/me`) into
//!   the drive's `C:/Users/me`. A `~` is the home directory to both.
//! - Where the program takes `-` for `/` in an option (`xcopy -E`, `robocopy
//!   -MIR`, `schtasks -create`), `-E` is the option `/E`.
//! - A word that is a brace list is only known when it runs.
//! - A word `//E` is `/E` already: the walk took the extra `/` off.
//!
//! Only the programs a POSIX rule does not already judge as cmd's rule does
//! are read so, and only where the line runs on Windows (see
//! [`crate::unit::Split::on_windows`]); anywhere else these are names the
//! guard knows nothing of, as they were.

use crate::unit::{Arg, Unit};
use crate::Shell;

/// The Windows programs on the `PATH` that cmd and PowerShell judge and a
/// POSIX line does not. Not the ones a POSIX shell has its own of (`find`,
/// `sort`, `tar`, `curl`, `kill`, and `fc`, a builtin of bash), nor the
/// builtins of cmd (`del`, `copy`, `move`, `type`, `mklink`), which are no
/// programs a POSIX shell can start.
const PROGRAMS: &[&str] = &[
    "xcopy", "robocopy", "schtasks", "format", "forfiles", "findstr", "certutil", "cipher", "comp",
];

/// The programs that take `-` for the `/` that starts an option.
const DASHED: &[&str] = &[
    "xcopy", "robocopy", "schtasks", "format", "forfiles", "cipher",
];

/// `unit`, a POSIX command that runs the Windows program `key`, as the
/// unit cmd's rules read: `None` for any other program.
pub(crate) fn view(unit: &Unit, key: &str) -> Option<Unit> {
    if unit.shell != Shell::Posix || !PROGRAMS.contains(&key) {
        return None;
    }
    let dashed = DASHED.contains(&key);
    let mut view = unit.clone();
    view.shell = Shell::Cmd;
    // What wraps the program on Windows is the line's own to judge.
    view.wrappers.clear();
    for arg in &mut view.args {
        if let Some(read) = arg.known().and_then(|text| reading(text, dashed)) {
            *arg = read;
        }
    }
    if let Some(read) = view
        .dir
        .as_ref()
        .and_then(Arg::known)
        .and_then(|text| reading(text, false))
    {
        view.dir = Some(read);
    }
    Some(view)
}

/// The word `text` as the program is given it, when that is not the text:
/// `None` when it is. The home directory, `~`, is the same word to cmd's
/// rules (they read `%USERPROFILE%` as it).
fn reading(text: &str, dashed: bool) -> Option<Arg> {
    // The shell spells a brace list out into words: one only the line's other
    // reading, with those words, knows.
    if crate::path::brace_expansion(text) {
        return Some(Arg::Unknown(text.to_string()));
    }
    if let Some(path) = drive(text) {
        return Some(Arg::Known(path));
    }
    if dashed {
        let name = text.strip_prefix('-')?;
        if name.starts_with(|c: char| c.is_ascii_alphabetic()) {
            return Some(Arg::Known(format!("/{name}")));
        }
    }
    None
}

/// The drive's path a word `/c/x` or `/cygdrive/c/x` is to a Windows program:
/// `C:/x`. A word `/c` alone is an option as well as a drive (the shell
/// reads it as the drive `C:/`, and the rules of `cmd /c` as `/c`): it is
/// left as written.
fn drive(text: &str) -> Option<String> {
    let (rest, cygwin) = match text.strip_prefix("/cygdrive") {
        Some(rest) => (rest, true),
        None => (text, false),
    };
    let mut chars = rest.strip_prefix('/')?.chars();
    let letter = chars.next().filter(char::is_ascii_alphabetic)?;
    let tail = chars.as_str();
    (tail.starts_with('/') || (cygwin && tail.is_empty()))
        .then(|| format!("{}:{tail}", letter.to_ascii_uppercase()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drive_is_read_as_windows_reads_it() {
        assert_eq!(drive("/c/Users/me"), Some("C:/Users/me".to_string()));
        assert_eq!(drive("/D/x"), Some("D:/x".to_string()));
        assert_eq!(drive("/cygdrive/c/x"), Some("C:/x".to_string()));
        assert_eq!(drive("/cygdrive/c"), Some("C:".to_string()));
        assert_eq!(drive("/c/"), Some("C:/".to_string()));
    }

    #[test]
    fn a_word_that_is_not_a_drive_is_not_read_as_one() {
        for text in ["/c", "/E", "/cmd/x", "/home/me", "c/x", "//c/x", "/1/x", ""] {
            assert_eq!(drive(text), None, "{text}");
        }
    }

    #[test]
    fn a_brace_list_is_only_known_when_it_runs() {
        assert_eq!(
            reading("{C:/Windows/x,y}", true),
            Some(Arg::Unknown("{C:/Windows/x,y}".to_string()))
        );
        assert_eq!(reading("{a}", true), None);
    }

    #[test]
    fn a_dash_is_a_slash_only_where_the_program_takes_it() {
        assert_eq!(reading("-E", true), Some(Arg::Known("/E".to_string())));
        assert_eq!(
            reading("-exclude:x", true),
            Some(Arg::Known("/exclude:x".to_string()))
        );
        assert_eq!(reading("-E", false), None);
        for text in ["-", "--", "--help", "-1", "src"] {
            assert_eq!(reading(text, true), None, "{text}");
        }
    }
}
