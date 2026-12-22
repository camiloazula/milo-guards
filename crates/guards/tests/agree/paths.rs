//! Reads the paths and the machines of the file guard's cases.
//!
//! It also says how each guard judges a path.

use crate::format::{NamedKind, Word, PATH_FIELDS};
use crate::{format, LONGEST};
use milo_guards::file::Access;
use milo_guards::shell::Shell;
use milo_guards::{file, shell, Link, Paths, Protected, Secret};
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

/// Returns the folder of the file guard's case files.
pub(crate) fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../file/tests/cases")
}

/// Returns the names of the file guard's case files, sorted.
pub(crate) fn case_files() -> Result<Vec<String>, String> {
    let entries =
        fs::read_dir(folder()).map_err(|e| format!("cannot read {}: {e}", folder().display()))?;
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "cases"))
        .filter_map(|path| Some(path.file_stem()?.to_str()?.to_string()))
        .collect();
    names.sort();
    Ok(names)
}

/// Returns the records of the file guard's case file `name`.
pub(crate) fn records_of(name: &str) -> Result<Vec<format::Record>, String> {
    let shown = format!("crates/file/tests/cases/{name}.cases");
    let path = folder().join(format!("{name}.cases"));
    let source =
        fs::read_to_string(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    format::parse(&shown, &source).map_err(|refused| refused.join("\n"))
}

/// Returns every path the case file `name` of the file guard names.
///
/// These are the path of each case, and each path a `paths` line names.
pub(crate) fn paths_of(name: &str) -> Result<Vec<String>, String> {
    let records = records_of(name)?;
    let mut found = Vec::new();
    for record in records {
        match record.text {
            Some(text) => found.push(text),
            None => found.extend(record.words.into_iter().filter_map(|word| match word {
                Word::Field(field, value) if PATH_FIELDS.contains(&field.as_str()) => Some(value),
                _ => None,
            })),
        }
    }
    Ok(found)
}

/// Returns the paths of the file guard's cases: each that a line can name
/// whole.
pub(crate) fn paths_of_the_cases() -> Result<BTreeSet<String>, String> {
    let mut found = BTreeSet::new();
    for name in case_files()? {
        found.extend(paths_of(&name)?.into_iter().filter(|path| {
            !path.is_empty()
                && path.len() <= LONGEST
                && !path.chars().any(char::is_control)
                && !path.starts_with(char::is_whitespace)
        }));
    }
    Ok(found)
}

/// Whether `read_secret` is among the file guard's findings for a read of
/// `path`.
///
/// It is `None` when the path is not one literal path the shell could be given,
/// such as a wildcard, a variable or `~user`. The file guard calls those
/// unreadable.
pub(crate) fn file_says(path: &str, paths: &Paths) -> Option<bool> {
    let assessment = file::judge(Access::Read, path, paths);
    let found: Vec<_> = assessment.findings().iter().map(|f| f.rule).collect();
    if found.contains(&file::Rule::Unreadable) {
        return None;
    }
    Some(found.contains(&file::Rule::ReadSecret))
}

pub(crate) fn shell_says(line: &str, shell: Shell, paths: &Paths) -> bool {
    shell::judge(line, shell, paths)
        .findings()
        .iter()
        .any(|finding| finding.rule == shell::Rule::ReadSecret)
}

/// Returns the lines that read `path` in `shell`, in every form that names it
/// whole.
///
/// The forms are:
/// - quoted, so the shell reads it as written;
/// - as the source of a `<` redirect, in cmd and POSIX;
/// - where the path starts at the home directory, spelled with the variable
///   that names it (`$HOME`, `%USERPROFILE%`).
///
/// A path a form cannot carry is left out of that form, never out of the
/// others:
/// - cmd cannot carry `"`: no Windows name has one, so there is nothing to
///   judge.
/// - cmd cannot carry `%`: it expands `%name%` even in quotes, so the word is a
///   variable and not this file.
/// - cmd cannot carry `^`: the guard reads a caret as cmd's escape, which cmd
///   does not do inside quotes. This is a known gap, kept visible by the skip.
/// - A word spelled with `$HOME` cannot carry `$`, a backtick, `"` or `\` in
///   POSIX, which are not plain text in it. Bare in PowerShell, it cannot carry
///   a space or one of `;|&(){},'"<>@#`, which end the word.
pub(crate) fn lines(path: &str, shell: Shell, home: &str) -> Vec<String> {
    let mut lines = Vec::new();
    // The path with the home directory spelled as a variable, when it starts
    // there (whole parts, without case on Windows).
    let under = |variable: &str| {
        let rest = path.get(home.len()..)?;
        let same = path.get(..home.len()).is_some_and(|head| {
            if home.starts_with('/') {
                head == home
            } else {
                head.eq_ignore_ascii_case(home)
            }
        });
        (same && (rest.is_empty() || rest.starts_with(['/', '\\'])))
            .then(|| format!("{variable}{rest}"))
    };
    match shell {
        Shell::Posix => {
            // A `~` the file guard reads as the home directory is one the
            // shell expands only unquoted.
            let quoted = match path.strip_prefix("~/") {
                Some(rest) => format!("~/'{}'", rest.replace('\'', "'\\''")),
                None => format!("'{}'", path.replace('\'', "'\\''")),
            };
            lines.push(format!("cat {quoted}"));
            lines.push(format!("cat < {quoted}"));
            lines.push(format!("base64 <{quoted}"));
            if let Some(spelled) =
                under("$HOME").filter(|text| !text.contains(['"', '$', '`', '\\', '!', '\n']))
            {
                lines.push(format!("cat \"{spelled}\""));
                lines.push(format!("cat < \"{spelled}\""));
            }
        }
        Shell::PowerShell => {
            let quoted = format!("'{}'", path.replace('\'', "''"));
            lines.push(format!("Get-Content -LiteralPath {quoted}"));
            lines.push(format!("Get-Content {quoted}"));
            lines.push(format!("Get-Content -Path {quoted} -Raw"));
            if let Some(spelled) = under("$HOME") {
                if !spelled.contains([
                    ' ', ';', '|', '&', '(', ')', '{', '}', ',', '\'', '"', '<', '>', '@', '#',
                    '$', '`',
                ]) {
                    lines.push(format!("Get-Content {spelled}"));
                    lines.push(format!("Get-Content -Path {spelled}"));
                }
            }
        }
        Shell::Cmd if !path.contains(['"', '%', '^']) => {
            lines.push(format!("type \"{path}\""));
            lines.push(format!("more < \"{path}\""));
            lines.push(format!("more <\"{path}\""));
            lines.push(format!("sort < \"{path}\""));
            lines.push(format!("findstr x 0< \"{path}\""));
            if !path.contains([' ', '&', '|', '<', '>', '(', ')', ',', ';', '=']) {
                lines.push(format!("more < {path}"));
            }
            if let Some(spelled) = under("%USERPROFILE%") {
                lines.push(format!("type \"{spelled}\""));
                lines.push(format!("more < \"{spelled}\""));
            }
        }
        _ => {}
    }
    lines
}

/// Returns the three machines a case names by default.
///
/// They are named as a `paths` line's `base=` names them.
pub(crate) fn machines() -> HashMap<String, Paths> {
    HashMap::from([
        (
            "posix".to_string(),
            Paths::new("/home/me/work/repo", "/home/me", ["/home/me/work/repo"]),
        ),
        (
            "macos".to_string(),
            Paths::new("/Users/me/dev/repo", "/Users/me", ["/Users/me/dev/repo"]),
        ),
        (
            "windows".to_string(),
            Paths::new(
                r"C:\Users\me\dev\repo",
                r"C:\Users\me",
                [r"C:\Users\me\dev\repo"],
            ),
        ),
    ])
}

/// Returns the machines the `paths` lines of the case file `name` declare.
///
/// Each comes with the protected paths and the secrets it names, in order.
pub(crate) fn declared_in(name: &str) -> Result<Vec<Paths>, String> {
    let mut known = machines();
    let mut declared = Vec::new();
    for record in records_of(name)? {
        if record.text.is_some() || record.words.first() != Some(&Word::Bare("paths".to_string())) {
            continue;
        }
        let made = format::declaration(&record.words[1..])
            .map_err(|why| format!("{}: {why}", record.origin))?;
        let mut paths = match (&made.base, made.cwd, made.home) {
            (Some(base), ..) => known
                .get(base)
                .cloned()
                .ok_or_else(|| format!("{}: no paths named `{base}`", record.origin))?,
            (None, Some(cwd), Some(home)) => Paths::new(cwd, home, Vec::<PathBuf>::new()),
            _ => return Err(format!("{}: no base, cwd or home", record.origin)),
        };
        paths.workspaces.extend(made.workspaces);
        for named in made.named {
            paths = match named.kind {
                NamedKind::ProtectedFolder => {
                    paths.with_protected([Protected::folder(named.path, named.words)])
                }
                NamedKind::ProtectedFile => {
                    paths.with_protected([Protected::file(named.path, named.words)])
                }
                NamedKind::SecretFolder => {
                    paths.with_secrets([Secret::folder(named.path, named.words)])
                }
                NamedKind::SecretFile => {
                    paths.with_secrets([Secret::file(named.path, named.words)])
                }
            };
        }
        paths = paths
            .with_drive_mounts(made.drive_mounts)
            .with_links(made.links.into_iter().map(|(path, to)| Link::new(path, to)));
        if let Some(home) = made.windows_home {
            paths = paths.with_windows_home(home);
        }
        known.insert(made.name, paths.clone());
        declared.push(paths);
    }
    Ok(declared)
}

/// Returns the shells a line is read in on `paths`.
///
/// These are POSIX on a POSIX machine, and all three on a Windows one.
pub(crate) fn shells_of(paths: &Paths) -> &'static [Shell] {
    let home = paths.home.to_string_lossy();
    if home.starts_with('/') {
        &[Shell::Posix]
    } else {
        &[Shell::PowerShell, Shell::Cmd, Shell::Posix]
    }
}

/// Whether a POSIX line on a Windows machine names another file than the API.
///
/// Two kinds of path do, so the guards are not held to one answer for them:
///
/// - a path from one `/`, which a POSIX line reads through the mount;
/// - `\\.\`, which a POSIX line reads as the drive or disk behind it.
fn posix_reads_otherwise(path: &str) -> bool {
    let one_slash = path.starts_with('/') && !path[1..].starts_with(['/', '\\']);
    one_slash || path.starts_with(r"\\.\")
}

/// Whether the shell and the file guard agree on reading `path` on `paths`.
///
/// They must agree in every line that names it.
///
/// It returns each line they do not agree on, how many lines were judged, and
/// how many were secrets.
pub(crate) fn disagree(path: &str, paths: &Paths, shells: &[Shell]) -> (Vec<String>, usize, usize) {
    let (mut wrong, mut judged, mut flagged) = (Vec::new(), 0_usize, 0_usize);
    let Some(expected) = file_says(path, paths) else {
        return (wrong, judged, flagged);
    };
    let home = paths.home.to_string_lossy();
    let skip =
        |shell| shell == Shell::Posix && !home.starts_with('/') && posix_reads_otherwise(path);
    for &shell in shells.iter().filter(|&&shell| !skip(shell)) {
        for line in lines(path, shell, &home) {
            judged += 1;
            flagged += usize::from(expected);
            let got = shell_says(&line, shell, paths);
            if got != expected {
                wrong.push(format!(
                    "{shell:?} on {home}: the file guard says read_secret = {expected}, \
                     the shell says {got}: {line}"
                ));
            }
        }
    }
    (wrong, judged, flagged)
}
