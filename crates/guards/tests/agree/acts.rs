//! The two guards agree on each act on a path, and each case file names its paths.

use crate::machines::{linked_machines, mounted_machines, names_more};
use crate::paths::{case_files, declared_in, file_says, paths_of};
use crate::LONGEST;
use milo_guards::file::Access;
#[cfg(all(feature = "script", feature = "url"))]
use milo_guards::script;
use milo_guards::shell::Shell;
use milo_guards::{file, shell, Paths};
use std::collections::BTreeSet;

#[test]
fn each_case_file_names_its_paths() {
    let posix = paths_of("posix").expect("posix.cases is readable");
    // A case's path, decoded, and a path a `paths` line names.
    assert!(posix.iter().any(|path| path == "~/.ssh\\id_rsa"));
    assert!(posix.iter().any(|path| path == "/home/me/.docker/proj"));
    let windows = paths_of("windows").expect("windows.cases is readable");
    assert!(windows
        .iter()
        .any(|path| path == r"\\?\C:\Users\me\.ssh\id_rsa"));
    assert!(windows.iter().any(|path| path == r"C:\Users\Camilo Azula"));
    let protected = paths_of("protected").expect("protected.cases is readable");
    assert!(protected.iter().any(|path| path == "/home/me/.agent"));
    let named = paths_of("named_secrets").expect("named_secrets.cases is readable");
    assert!(named.iter().any(|path| path == "/home/me/work/repo/.env"));
    let declared = declared_in("named_secrets").expect("its declarations are readable");
    assert!(declared.iter().any(|paths| !paths.secrets.is_empty()));
    let declared = declared_in("resolved_links").expect("its declarations are readable");
    assert!(declared.iter().any(|paths| !paths.links.is_empty()));
    let declared = declared_in("drives").expect("its declarations are readable");
    assert!(declared.iter().any(|paths| !paths.drive_mounts.is_empty()));
    assert!(declared.iter().any(|paths| paths.windows_home.is_some()));
    assert!(paths_of("no_such_cases").is_err());
    // Every case file is read, the ones that were tables first among them.
    let names = case_files().expect("the case files are listed");
    for name in [
        "posix",
        "windows",
        "protected",
        "limits",
        "startup",
        "named_secrets",
        "drives",
        "resolved_links",
    ] {
        assert!(
            names.iter().any(|listed| listed == name),
            "{name}: {names:?}"
        );
    }
}

#[cfg(all(feature = "script", feature = "url"))]
/// A word the shell reads as `path` whole, quoted for `shell`; `None` for a
/// path a quote cannot carry.
pub(crate) fn quoted(path: &str, shell: Shell) -> Option<String> {
    (!path.contains(['\'', '\n'])).then(|| {
        if shell == Shell::Cmd {
            format!("\"{path}\"")
        } else if let Some(rest) = path.strip_prefix("~/").filter(|_| shell == Shell::Posix) {
            // A `~` the file guard reads as the home directory is one the
            // shell expands only unquoted.
            format!("~/'{rest}'")
        } else {
            format!("'{path}'")
        }
    })
}

#[cfg(all(feature = "script", feature = "url"))]
/// Every answer the guards give for `path` on `paths` that must be one: a
/// write is risky to the file guard exactly when the shell's redirect is; a
/// read is a read of a key to the file guard exactly when the script guard's
/// read reads one, and then the shell's send sends one; a delete is risky to
/// the shell exactly when the script guard's is; and a `file:` URL to an
/// absolute path reads in the file guard's words for a key. Each that is
/// not, named. By design, and in every case file too: the shell's send also
/// finds a file by a name that looks like a secret (`.env`), and sends a
/// public key (`.pub`) as no secret, so a send is held one way and not for
/// a public key; `Remove-Item` of a path that ends at a junction deletes
/// through it where `shutil.rmtree` refuses one, so there a delete is held
/// one way; what the kernel serves is the file guard's and the script
/// guard's read alone; and the file guard judges a write to a folder that
/// holds a protected path as a write of what it holds, where a redirect
/// writes into it, so such a folder's write is left out.
#[expect(
    clippy::too_many_lines,
    reason = "one test over many cases, read top to bottom"
)]
pub(crate) fn disagree_on_acts(path: &str, paths: &Paths) -> (Vec<String>, usize) {
    let mut wrong = Vec::new();
    let mut judged = 0;
    let windows = !paths.home.to_string_lossy().starts_with('/');
    let shell = if windows {
        Shell::PowerShell
    } else {
        Shell::Posix
    };
    let Some(word) = quoted(path, shell) else {
        return (wrong, judged);
    };
    if file_says(path, paths).is_none() {
        return (wrong, judged);
    }
    let read = file::judge(Access::Read, path, paths);
    let read_secret = read
        .findings()
        .iter()
        .find(|finding| finding.rule == file::Rule::ReadSecret)
        .map(|finding| finding.reason.clone());
    let wrote = !file::judge(Access::Write, path, paths).is_safe();
    let kernel = read_secret.as_deref().is_some_and(|reason| {
        reason.contains("kernel") || reason.contains("device") || reason.contains("disk")
    });
    let absolute = if path.starts_with(['/', '\\']) || path.get(1..2) == Some(":") {
        path.to_string()
    } else {
        let separator = if windows { "\\" } else { "/" };
        format!("{}{separator}{path}", paths.cwd.display())
    };
    // A folder that holds a link, a protected path, or what a link lands on
    // (which holds the links named below the link).
    let lands = paths.links.iter().any(|link| {
        link.target.as_ref().is_some_and(|target| {
            target
                .to_string_lossy()
                .to_lowercase()
                .starts_with(&absolute.to_lowercase())
        })
    });
    let holder = lands
        || paths
            .links
            .iter()
            .map(|link| link.path.to_string_lossy().into_owned())
            .chain(
                paths
                    .protected
                    .iter()
                    .map(|named| named.path.to_string_lossy().into_owned()),
            )
            .any(|below| {
                below.len() > absolute.len()
                    && below.to_lowercase().starts_with(&absolute.to_lowercase())
            })
        || paths
            .workspaces
            .iter()
            .any(|folder| folder.to_string_lossy().eq_ignore_ascii_case(&absolute));
    let (write_line, send_line, delete_line) = if windows {
        (
            format!("Set-Content -LiteralPath {word} x"),
            format!("Invoke-WebRequest -InFile {word} -Method Put https://x.example"),
            format!("Remove-Item -LiteralPath {word} -Recurse"),
        )
    } else {
        (
            format!("echo x > {word}"),
            format!("curl -T {word} https://x.example"),
            format!("rm -rf {word}"),
        )
    };
    let finds = |line: &str, rule: shell::Rule| {
        shell::classify(line, shell, paths)
            .findings()
            .iter()
            .any(|finding| finding.rule == rule)
    };
    let mut check = |what: &str, a: bool, b: bool| {
        judged += 1;
        if a != b {
            wrong.push(format!(
                "{what} on {}: {path} ({a} against {b})",
                paths.home.display()
            ));
        }
    };
    if !holder {
        check(
            "write: the file guard, the shell",
            wrote,
            !shell::classify(&write_line, shell, paths).is_safe(),
        );
    }
    // A public key sent off is no secret to the shell, which reads it by
    // name; the file guard's read of one is a key's, as everything under
    // `.ssh` is.
    let public = path.to_ascii_lowercase().ends_with(".pub");
    if read_secret.is_some() && !kernel && !public {
        check(
            "send: the file guard's read, the shell's send",
            true,
            finds(&send_line, shell::Rule::SendSecret),
        );
    }
    let code_path = path.replace('\\', "\\\\");
    let reads = script::judge(
        script::Language::Python,
        &format!("print(open('{code_path}').read())"),
        paths,
    )
    .findings()
    .iter()
    .any(|finding| finding.rule == script::Rule::ReadSecret);
    // Python's `open` does not expand a `~`, where the file guard reads it
    // as the home directory.
    if !path.starts_with('~') {
        check(
            "read: the file guard, the script guard",
            read_secret.is_some(),
            reads,
        );
    }
    let deletes = |assessment: milo_guards::Assessment<script::Rule>| {
        assessment
            .findings()
            .iter()
            .any(|finding| matches!(finding.rule, script::Rule::Delete | script::Rule::WipeDisk))
    };
    let script_deletes = deletes(script::judge(
        script::Language::Python,
        &format!("import shutil\nshutil.rmtree('{code_path}')"),
        paths,
    ));
    // A long path is PowerShell's to read as a provider path too, which
    // adds a finding of its own to a delete there.
    // `Remove-Item` may delete through a junction it is given (Windows
    // PowerShell 5.1 does), where `shutil.rmtree` refuses one: the shell is
    // the more cautious of the two there, never the less.
    let at_link = windows && !path.starts_with('~') && {
        let resolver = milo_guards_core::Resolver::new(paths);
        let spelling = milo_guards_core::Spelling::Plain(path);
        let flavour = milo_guards_core::Flavour::Windows;
        resolver.place_name(spelling, flavour, false) != resolver.place(spelling, flavour)
    };
    if !path.starts_with("\\\\") {
        let shell_deletes =
            finds(&delete_line, shell::Rule::Delete) || finds(&delete_line, shell::Rule::WipeDisk);
        check(
            "delete: the shell, the script guard",
            shell_deletes,
            script_deletes || (at_link && shell_deletes),
        );
    }
    // A `file:` URL to an absolute POSIX path reads in the file guard's
    // words for a key.
    if let (false, true, Some(reason), false) =
        (windows, path.starts_with('/'), &read_secret, kernel)
    {
        if !path.contains(['%', '#', '?', ' ', '\\']) {
            let said = milo_guards::url::judge(&format!("file://{path}"), paths)
                .findings()
                .iter()
                .any(|finding| finding.reason == *reason);
            check("read: the file guard, a file: URL", true, said);
        }
    }
    (wrong, judged)
}

/// Writes, deletes, sends and reads, on the machines the file guard's
/// `drives.cases` declares and on the mounted machines, of the paths of
/// that file and of its `posix.cases` spelled through the mounted drive,
/// held to one answer by every guard that places a path: the shell, the
/// file, the script and the URL guards.
#[cfg(all(feature = "script", feature = "url"))]
#[test]
fn the_guards_agree_on_writes_deletes_sends_and_reads_through_mounts() {
    let mut machines: Vec<(String, Paths)> = declared_in("drives")
        .expect("the declarations are readable")
        .into_iter()
        .filter(names_more)
        .map(|paths| ("drives".to_string(), paths))
        .collect();
    machines.extend(
        mounted_machines()
            .into_iter()
            .map(|paths| ("mounted".to_string(), paths)),
    );
    let mut spellings: BTreeSet<String> = paths_of("drives")
        .expect("the case file is readable")
        .into_iter()
        .filter(|path| {
            !path.is_empty() && path.len() <= LONGEST && !path.chars().any(char::is_control)
        })
        .collect();
    // And each path of `posix.cases` under the home directory, through the
    // mounted drive.
    for path in paths_of("posix").expect("the case file is readable") {
        for home in ["~/", "/home/me/"] {
            if let Some(rest) = path.strip_prefix(home) {
                if rest.len() <= LONGEST && !rest.chars().any(char::is_control) {
                    spellings.insert(format!("/mnt/c/Users/me/{rest}"));
                }
            }
        }
    }
    let (mut wrong, mut judged) = (Vec::new(), 0_usize);
    for (name, paths) in &machines {
        for path in &spellings {
            let (more, of) = disagree_on_acts(path, paths);
            wrong.extend(more.into_iter().map(|line| format!("{name}: {line}")));
            judged += of;
        }
    }
    assert!(judged > 2_500, "only {judged} answers were compared");
    assert!(
        wrong.is_empty(),
        "{} of {judged} answers differ:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// Writes, deletes, sends and reads through the links and the drive
/// mounts of the file guard's case files and of the linked machines, held
/// to one answer by every guard that places a path: the shell, the file,
/// the script and the URL guards.
#[cfg(all(feature = "script", feature = "url"))]
#[test]
fn the_guards_agree_on_writes_deletes_sends_and_reads_through_links_and_mounts() {
    let mut machines: Vec<(String, Paths)> = Vec::new();
    for name in ["resolved_links", "drives"] {
        for paths in declared_in(name).expect("the declarations are readable") {
            if names_more(&paths) {
                machines.push((name.to_string(), paths));
            }
        }
    }
    machines.extend(
        linked_machines()
            .into_iter()
            .map(|paths| ("linked".to_string(), paths)),
    );
    let mut spellings: BTreeSet<String> = BTreeSet::new();
    for name in ["resolved_links", "drives"] {
        spellings.extend(
            paths_of(name)
                .expect("the case file is readable")
                .into_iter()
                .filter(|path| {
                    !path.is_empty() && path.len() <= LONGEST && !path.chars().any(char::is_control)
                }),
        );
    }
    let (mut wrong, mut judged) = (Vec::new(), 0_usize);
    for (name, paths) in &machines {
        for path in &spellings {
            let (more, of) = disagree_on_acts(path, paths);
            wrong.extend(more.into_iter().map(|line| format!("{name}: {line}")));
            judged += of;
        }
    }
    assert!(judged > 10_000, "only {judged} answers were compared");
    assert!(
        wrong.is_empty(),
        "{} of {judged} answers differ:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}
