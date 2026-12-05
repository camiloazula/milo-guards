//! A Windows program a POSIX line starts on Windows (Git Bash, MSYS2,
//! Cygwin), read as cmd and PowerShell read it.
//!
//! `xcopy`, `robocopy` and `schtasks` are programs on the `PATH`, not
//! builtins of cmd: a POSIX shell on Windows runs them, and they take the
//! words the shell hands them as they take them from cmd. The rules for them
//! are cmd's, which read `/E` as an option and `C:\x` as a path. This module
//! makes the units those rules read from the POSIX unit: the words as the
//! program is given them, and the unit is judged by them in place of the
//! POSIX rules, which know nothing of these programs or only a part.
//!
//! - The shell turns a word `/c/Users/me` (or `/cygdrive/c/Users/me`) into
//!   the drive's `C:/Users/me`. A `~` is the home directory to both.
//! - Where the program takes `-` for `/` in an option (`xcopy -E`, `robocopy
//!   -MIR`, `schtasks -create`, `findstr -s`), `-E` is the option `/E`.
//! - A word that is a brace list is only known when it runs.
//! - A word `//E` is `/E` already: the walk took the extra `/` off.
//! - A word written with one `/` is read both ways, and every finding of
//!   each is kept. Git Bash hands the program a path: `/d` is the drive's
//!   `D:/`, and any other (`/etc`, `/usr/bin`, `/MIR`) is a folder of Git for
//!   Windows. Cygwin hands it on as written, an option to the program. Which
//!   shell runs the line is not known.
//!
//! Only where the line runs on Windows: the working directory or the home is on
//! a drive, or the caller names the root of Git Bash (`/`) or Cygwin
//! (`/cygdrive`) as a mount of the drives. Anywhere else these are names the
//! guard knows nothing of, as they were. And not a script a package runner
//! starts (`pnpm format`, `npx format`).

use crate::unit::{Arg, Unit};
use crate::Shell;
use std::collections::HashSet;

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
    "xcopy", "robocopy", "schtasks", "format", "forfiles", "cipher", "findstr",
];

/// The folder Git for Windows is installed in, which a word `/etc` or
/// `/usr/bin` is below when it is handed to a Windows program.
const GIT_ROOT: &str = "C:/Program Files/Git";

/// Whether `text` is a word written with one `/`, which Git Bash hands a
/// Windows program as a path and Cygwin as written.
pub(crate) fn slashed(text: &str) -> bool {
    text.len() > 1 && text.starts_with('/') && !text.starts_with("//") && !text.starts_with("/\\")
}

/// The units cmd's rules read in place of `unit`, a POSIX command that runs
/// a Windows program: the words as the program is given them, and when
/// `raw` holds a word of it that is read two ways, another with those words
/// as paths. Empty for any other command.
pub(crate) fn views(unit: &Unit, raw: &HashSet<String>) -> Vec<Unit> {
    if unit.shell != Shell::Posix {
        return Vec::new();
    }
    let Some(key) = unit.key() else {
        return Vec::new();
    };
    let ours = unit.program.known().is_some_and(is_windows_program);
    // What a package runner starts is a script of the project (`pnpm format`).
    let script = unit
        .wrappers
        .iter()
        .any(|wrapper| crate::launch::RUNNERS.contains(&wrapper.as_str()));
    if !PROGRAMS.contains(&key.as_str()) || !ours || script {
        return Vec::new();
    }
    let dashed = DASHED.contains(&key.as_str());
    let mut view = unit.clone();
    view.shell = Shell::Cmd;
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
    // The words that are paths for Git Bash.
    let mut paths = view.clone();
    let mut two = false;
    for arg in &mut paths.args {
        if let Some(path) = arg
            .known()
            .filter(|text| raw.contains(*text))
            .and_then(handed_on)
        {
            *arg = Arg::Known(path);
            two = true;
        }
    }
    let mut views = vec![view];
    if two {
        views.push(paths);
    }
    views
}

/// Whether `program`, the word a POSIX line starts a program by, names the
/// Windows program and not a script of the project that is called so: a bare
/// name, a path of a drive (`C:/Windows/System32/xcopy.exe`,
/// `/c/Windows/System32/format`) or an absolute path to an `.exe`. A relative
/// path (`./scripts/format`, `tools/format`) or any other absolute one
/// (`/usr/local/bin/format`) is not.
fn is_windows_program(program: &str) -> bool {
    if !program.contains(['/', '\\']) {
        return true;
    }
    let on_drive =
        crate::path::drive_of(program).is_some() && program[2..].starts_with(['/', '\\']);
    on_drive
        || drive(program).is_some()
        || (program.starts_with(['/', '\\']) && program.to_ascii_lowercase().ends_with(".exe"))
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
    // The shell takes an extra `/` off a word `//E` (a host with a drive has
    // read it so already, where the working directory or the home is on one).
    if let Some(switch) = crate::posix::msys_switch(text) {
        return Some(Arg::Known(switch));
    }
    if dashed {
        let name = text.strip_prefix('-')?;
        if name.starts_with(|c: char| c.is_ascii_alphabetic()) {
            return Some(Arg::Known(format!("/{name}")));
        }
    }
    None
}

/// The path Git Bash hands a Windows program for a word `text` written with
/// one `/`: the drive's root for `/d`, and below Git for Windows's folder for
/// any other name (`/etc`). `None` for a word that is an option with a value
/// (`/R:1`, `/LOG=x`) or help (`/?`), which the shell does not take for a
/// path.
fn handed_on(text: &str) -> Option<String> {
    let name = text.strip_prefix('/')?;
    if name.contains([':', '=', '?']) {
        return None;
    }
    let mut chars = name.chars();
    match (chars.next(), chars.next()) {
        (Some(letter), None) if letter.is_ascii_alphabetic() => {
            Some(format!("{}:/", letter.to_ascii_uppercase()))
        }
        _ => Some(format!("{GIT_ROOT}{text}")),
    }
}

/// The drive's path a word `/c/x` or `/cygdrive/c/x` is to a Windows program:
/// `C:/x`. A word `/c` alone is an option as well as a drive (see [`views`]).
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
    fn a_word_with_one_slash_is_a_path_to_git_bash() {
        assert_eq!(handed_on("/d"), Some("D:/".to_string()));
        assert_eq!(handed_on("/C"), Some("C:/".to_string()));
        assert_eq!(
            handed_on("/etc"),
            Some("C:/Program Files/Git/etc".to_string())
        );
        assert_eq!(
            handed_on("/usr/bin"),
            Some("C:/Program Files/Git/usr/bin".to_string())
        );
        assert_eq!(handed_on("/1"), Some("C:/Program Files/Git/1".to_string()));
        for text in ["/R:1", "/LOG=x", "/?", "x"] {
            assert_eq!(handed_on(text), None, "{text}");
        }
    }

    #[test]
    fn a_word_is_slashed_when_it_starts_with_one_slash() {
        for text in ["/d", "/etc", "/usr/bin", "/c/Users", "/R:1"] {
            assert!(slashed(text), "{text}");
        }
        for text in ["/", "//d", "/\\d", "d", "-d", "C:/x", ""] {
            assert!(!slashed(text), "{text}");
        }
    }

    #[test]
    fn a_program_is_the_windows_one_by_its_name_or_its_drive() {
        for text in [
            "xcopy",
            "xcopy.exe",
            "C:/Windows/System32/xcopy.exe",
            "C:\\Windows\\System32\\xcopy.exe",
            "/c/Windows/System32/format",
            "/cygdrive/c/Windows/System32/format",
            "/Windows/System32/xcopy.exe",
        ] {
            assert!(is_windows_program(text), "{text}");
        }
        for text in [
            "./format",
            "./scripts/format",
            "script/format",
            "bin/format",
            "tools/format",
            "node_modules/.bin/format",
            "/usr/local/bin/format",
            "../format.exe",
            "~/bin/format",
        ] {
            assert!(!is_windows_program(text), "{text}");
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
