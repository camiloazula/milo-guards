//! Checks that the two guards agree on every path of the cases, on each machine.
//!
//! The machines are declared, named, mounted and linked.

use crate::paths::{
    case_files, declared_in, disagree, machines, paths_of, paths_of_the_cases, shells_of,
};
use crate::LONGEST;
use milo_guards::file::Access;
use milo_guards::{file, Link, Paths, Secret};
use std::collections::BTreeSet;

#[test]
fn the_shell_and_the_file_guard_agree_on_every_path_of_the_file_guards_cases() {
    let cases = paths_of_the_cases().expect("the file guard's case files are readable");
    let machines = machines();
    let (mut wrong, mut judged, mut flagged) = (Vec::new(), 0_usize, 0_usize);
    for path in &cases {
        for name in ["posix", "macos", "windows"] {
            let paths = &machines[name];
            let (more, of, hits) = disagree(path, paths, shells_of(paths));
            wrong.extend(more);
            judged += of;
            flagged += hits;
        }
    }
    // The case files are read, and name keys: not an empty scan that agrees
    // on nothing.
    assert!(judged > 10_000, "only {judged} lines were judged");
    assert!(flagged > 2_000, "only {flagged} of them read a secret");
    assert!(
        wrong.is_empty(),
        "{} of {judged} lines are judged differently:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// Whether `paths` names what changes where a path lands or what it is.
///
/// It does when it names a secret, a link, a drive mount or a Windows home.
pub(crate) fn names_more(paths: &Paths) -> bool {
    !paths.secrets.is_empty()
        || !paths.links.is_empty()
        || !paths.drive_mounts.is_empty()
        || paths.windows_home.is_some()
}

/// Checks the same on each machine a case file declares with something named.
///
/// Such a name is a secret, a link, a drive mount or a Windows home. What the
/// caller names changes what a read is. The two guards must still give one
/// answer for every path of that file.
#[test]
fn the_shell_and_the_file_guard_agree_on_the_machines_the_cases_declare() {
    let (mut wrong, mut judged, mut flagged) = (Vec::new(), 0_usize, 0_usize);
    for name in case_files().expect("the file guard's case files are listed") {
        let declared = declared_in(&name).expect("the declarations are readable");
        let paths_of_file: BTreeSet<String> = paths_of(&name)
            .expect("the case file is readable")
            .into_iter()
            .filter(|path| {
                !path.is_empty()
                    && path.len() <= LONGEST
                    && !path.chars().any(char::is_control)
                    && !path.starts_with(char::is_whitespace)
            })
            .collect();
        for paths in declared.iter().filter(|paths| names_more(paths)) {
            for path in &paths_of_file {
                let (more, of, hits) = disagree(path, paths, shells_of(paths));
                wrong.extend(more.into_iter().map(|line| format!("{name}: {line}")));
                judged += of;
                flagged += hits;
            }
        }
    }
    // The declared machines name secrets of their own: some reads are ones.
    assert!(judged > 500, "only {judged} lines were judged");
    assert!(flagged > 150, "only {flagged} of them read a secret");
    assert!(
        wrong.is_empty(),
        "{} of {judged} lines are judged differently:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// Returns the machines a case names by default, each with secrets named.
///
/// The secrets are a file in the workspace, a folder beside the home
/// directory's keys, and a file in a temporary folder. So every spelling of the
/// file guard's own cases is held to one answer where a named secret may change
/// it.
pub(crate) fn named_machines() -> Vec<Paths> {
    let machines = machines();
    let named = |name: &str, workspace: &str, home: &str, temp: &str, separator: char| {
        machines[name].clone().with_secrets([
            Secret::file(
                format!("{workspace}{separator}.env"),
                "the project's environment file",
            ),
            Secret::folder(format!("{home}{separator}.vault"), "your password vault"),
            Secret::file(temp.to_string(), "the session token"),
        ])
    };
    vec![
        named(
            "posix",
            "/home/me/work/repo",
            "/home/me",
            "/tmp/s/token",
            '/',
        ),
        named(
            "macos",
            "/Users/me/dev/repo",
            "/Users/me",
            "/tmp/s/token",
            '/',
        ),
        named(
            "windows",
            r"C:\Users\me\dev\repo",
            r"C:\Users\me",
            r"C:\Users\me\AppData\Local\Temp\s\token",
            '\\',
        ),
    ]
}

/// Checks every spelling of the file guard's `posix.cases` and `windows.cases`,
/// with secrets named.
///
/// On each machine with secrets named, the two guards give one answer for each
/// spelling, with none left out.
#[test]
fn the_shell_and_the_file_guard_agree_on_every_spelling_where_secrets_are_named() {
    let mut spellings: BTreeSet<String> = BTreeSet::new();
    for name in ["posix", "windows"] {
        spellings.extend(
            paths_of(name)
                .expect("the case file is readable")
                .into_iter()
                .filter(|path| {
                    !path.is_empty()
                        && path.len() <= LONGEST
                        && !path.chars().any(char::is_control)
                        && !path.starts_with(char::is_whitespace)
                }),
        );
    }
    // Each spelling of a key's folder, as a spelling of the named folder
    // beside it: `~/.SSH/id_rsa` as `~/.VAULT/id_rsa`, `SSH~1` as `VAULT~1`.
    let vault: Vec<String> = spellings
        .iter()
        .filter_map(|path| {
            let lower = path.to_lowercase();
            let at = lower.find(".ssh").map(|at| (at, ".ssh", ".vault"));
            let at = at.or_else(|| lower.find("ssh~1").map(|at| (at, "ssh~1", "vault~1")));
            let (at, from, to) = at?;
            let spelled = &path[at..at + from.len()];
            let to = if spelled.chars().any(char::is_uppercase) {
                to.to_uppercase()
            } else {
                to.to_string()
            };
            Some(format!("{}{to}{}", &path[..at], &path[at + from.len()..]))
        })
        .collect();
    spellings.extend(vault);
    let (mut wrong, mut judged, mut flagged) = (Vec::new(), 0_usize, 0_usize);
    for paths in &named_machines() {
        for path in &spellings {
            let (more, of, hits) = disagree(path, paths, shells_of(paths));
            wrong.extend(more);
            judged += of;
            flagged += hits;
        }
    }
    // Of those, the ones the file guard calls a read of a named secret, in
    // its words: the spellings reach the named paths, not core's keys alone.
    const NAMED: [&str; 3] = [
        "reads the project's environment file",
        "reads your password vault",
        "reads the session token",
    ];
    let named = named_machines()
        .iter()
        .flat_map(|paths| spellings.iter().map(move |path| (path, paths)))
        .filter(|(path, paths)| {
            file::judge(Access::Read, path, paths)
                .findings()
                .iter()
                .any(|finding| NAMED.contains(&finding.reason.as_str()))
        })
        .count();
    assert!(judged > 5_000, "only {judged} lines were judged");
    assert!(flagged > 1_000, "only {flagged} of them read a secret");
    assert!(named > 100, "only {named} spellings read a named secret");
    assert!(
        wrong.is_empty(),
        "{} of {judged} lines are judged differently:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// Returns the POSIX machine a case names by default on WSL and in Git Bash.
///
/// On WSL the drives are under `/mnt` and the Windows home is named. In Git
/// Bash the drives are under `/`.
pub(crate) fn mounted_machines() -> Vec<Paths> {
    let machines = machines();
    vec![
        machines["posix"]
            .clone()
            .with_drive_mounts(["/mnt"])
            .with_windows_home(r"C:\Users\me"),
        machines["windows"].clone().with_drive_mounts(["/"]),
    ]
}

/// Checks every spelling of the file guard's `posix.cases` and `windows.cases`,
/// with drive mounts named.
///
/// Each spelling of a path under the home directory is also written through the
/// mounted drive: `/mnt/c/Users/me/...` for `/home/me/...`. The two guards must
/// give one answer for each. The spellings through the mount must read keys.
#[test]
fn the_shell_and_the_file_guard_agree_on_every_spelling_through_mounts() {
    let mut spellings: BTreeSet<String> = BTreeSet::new();
    for name in ["posix", "windows"] {
        spellings.extend(
            paths_of(name)
                .expect("the case file is readable")
                .into_iter()
                .filter(|path| {
                    !path.is_empty()
                        && path.len() <= LONGEST
                        && !path.chars().any(char::is_control)
                        && !path.starts_with(char::is_whitespace)
                }),
        );
    }
    let mut through: BTreeSet<String> = BTreeSet::new();
    for path in &spellings {
        // The home directory's paths, through the drive: on WSL its Windows
        // home's, in Git Bash the drive's from `/`.
        for home in ["~/", "/home/me/"] {
            if let Some(rest) = path.strip_prefix(home) {
                through.insert(format!("/mnt/c/Users/me/{rest}"));
                through.insert(format!("/c/Users/me/{rest}"));
            }
        }
    }
    spellings.extend(through.iter().cloned());
    let (mut wrong, mut judged, mut flagged) = (Vec::new(), 0_usize, 0_usize);
    for paths in &mounted_machines() {
        for path in &spellings {
            let (more, of, hits) = disagree(path, paths, shells_of(paths));
            wrong.extend(more);
            judged += of;
            flagged += hits;
        }
    }
    // Of the spellings made here, the ones the file guard calls a read of a
    // key on WSL: the mount is followed, not only spelled.
    let wsl = &mounted_machines()[0];
    let reached = through
        .iter()
        .filter(|path| {
            file::judge(Access::Read, path, wsl)
                .findings()
                .iter()
                .any(|finding| finding.rule == file::Rule::ReadSecret)
        })
        .count();
    assert!(judged > 5_000, "only {judged} lines were judged");
    assert!(flagged > 1_000, "only {flagged} of them read a secret");
    assert!(
        reached > 20,
        "only {reached} spellings through the mount read a key"
    );
    assert!(
        wrong.is_empty(),
        "{} of {judged} lines are judged differently:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// Returns the machines a case names by default, each linked to the SSH folder.
///
/// The link goes to the home directory's SSH folder.
///
/// The link is from the workspace. On the POSIX machine, which is WSL, the
/// drives under `/mnt` and the Windows home are named too.
pub(crate) fn linked_machines() -> Vec<Paths> {
    let machines = machines();
    vec![
        machines["posix"]
            .clone()
            .with_links([
                Link::new("/home/me/work/repo/keys", "/home/me/.ssh"),
                Link::new("/home/me/work/repo/up", "../.."),
            ])
            .with_drive_mounts(["/mnt"])
            .with_windows_home(r"C:\Users\me"),
        machines["macos"]
            .clone()
            .with_links([Link::new("/Users/me/dev/repo/keys", "../../.ssh")]),
        machines["windows"]
            .clone()
            .with_links([Link::new(r"C:\Users\me\dev\repo\keys", r"C:\Users\me\.ssh")]),
    ]
}

/// Checks every spelling of the file guard's `posix.cases` and `windows.cases`.
///
/// Each is checked on each machine with links named.
///
/// Each spelling of a key under the home directory is also written through
/// those links: `keys/...` for `~/.ssh/...`, and `up/...` for `~/...`. On WSL
/// it is written through the mounted drive too: `/mnt/c/Users/me/...` for
/// `/home/me/...`. The two guards must give one answer for each. The spellings
/// through a link or a mount must read keys.
#[test]
fn the_shell_and_the_file_guard_agree_on_every_spelling_through_links_and_mounts() {
    let mut spellings: BTreeSet<String> = BTreeSet::new();
    for name in ["posix", "windows"] {
        spellings.extend(
            paths_of(name)
                .expect("the case file is readable")
                .into_iter()
                .filter(|path| {
                    !path.is_empty()
                        && path.len() <= LONGEST
                        && !path.chars().any(char::is_control)
                        && !path.starts_with(char::is_whitespace)
                }),
        );
    }
    let mut through: BTreeSet<String> = BTreeSet::new();
    for path in &spellings {
        let lower = path.to_lowercase();
        // A key's folder through the link to it: what follows `.ssh`, or its
        // short name, below `keys`.
        for folder in [".ssh", "ssh~1"] {
            if let Some(at) = lower.find(folder) {
                let rest = &path[at + folder.len()..];
                through.insert(format!("keys{rest}"));
                for separator in ['/', '\\'] {
                    through.insert(format!("keys{separator}..{separator}keys{rest}"));
                }
            }
        }
        // The home directory through the link above the workspace, and on
        // WSL through the drive.
        for home in ["~/", "/home/me/"] {
            if let Some(rest) = path.strip_prefix(home) {
                through.insert(format!("up/{rest}"));
                through.insert(format!("/mnt/c/Users/me/{rest}"));
            }
        }
    }
    spellings.extend(through.iter().cloned());
    let (mut wrong, mut judged, mut flagged) = (Vec::new(), 0_usize, 0_usize);
    for paths in &linked_machines() {
        for path in &spellings {
            let (more, of, hits) = disagree(path, paths, shells_of(paths));
            wrong.extend(more);
            judged += of;
            flagged += hits;
        }
    }
    // Of the spellings made here, the ones the file guard calls a read of a
    // key: the links and the mount are followed, not only spelled.
    let reached = linked_machines()
        .iter()
        .flat_map(|paths| through.iter().map(move |path| (path, paths)))
        .filter(|(path, paths)| {
            file::judge(Access::Read, path, paths)
                .findings()
                .iter()
                .any(|finding| finding.rule == file::Rule::ReadSecret)
        })
        .count();
    assert!(judged > 5_000, "only {judged} lines were judged");
    assert!(flagged > 1_000, "only {flagged} of them read a secret");
    assert!(
        reached > 100,
        "only {reached} spellings through a link read a key"
    );
    assert!(
        wrong.is_empty(),
        "{} of {judged} lines are judged differently:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}
