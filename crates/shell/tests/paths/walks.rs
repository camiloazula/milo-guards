//! How each entry says it is read, and walks that stay out of links.

use crate::common::{exact, glob, lists, posix, walk, windows};
use crate::ROOT;
use milo_guards_shell::{effect_paths, How, ReadPath, Shell};

/// How each line is read: exact paths, patterns as a folder and the rest,
/// and walks, with whether they open what they find through links.
#[test]
fn each_entry_says_how_it_is_read() {
    let rows: &[(&str, Vec<ReadPath>)] = &[
        ("cat a.txt", vec![exact("/home/me/work/repo/a.txt")]),
        ("cat < in.txt", vec![exact("/home/me/work/repo/in.txt")]),
        ("ls src", vec![exact("/home/me/work/repo/src")]),
        ("ls", vec![exact(ROOT)]),
        ("cd src && ls", vec![exact("/home/me/work/repo/src")]),
        // A pattern: the folder it expands in, and the rest.
        ("cat *.rs", vec![glob(ROOT, "*.rs")]),
        ("cat src/*.rs", vec![glob("/home/me/work/repo/src", "*.rs")]),
        (
            "cat src/*/x.rs",
            vec![glob("/home/me/work/repo/src", "*/x.rs")],
        ),
        (
            "cat src/**/x.rs",
            vec![glob("/home/me/work/repo/src", "**/x.rs")],
        ),
        ("cat ../*/x", vec![glob("/home/me/work/repo/..", "*/x")]),
        ("cat /*", vec![glob("/", "*")]),
        ("cat ~/.ssh/*", vec![glob("/home/me/.ssh", "*")]),
        ("echo ~/.ssh/*", vec![glob("/home/me/.ssh", "*")]),
        (
            "cat src/a?.rs",
            vec![glob("/home/me/work/repo/src", "a?.rs")],
        ),
        (
            "cat src/[ab].rs",
            vec![glob("/home/me/work/repo/src", "[ab].rs")],
        ),
        (
            "cat src/*.rs docs/*.md",
            vec![
                glob("/home/me/work/repo/docs", "*.md"),
                glob("/home/me/work/repo/src", "*.rs"),
            ],
        ),
        (
            "for f in *.rs; do cat \"$f\"; done",
            vec![glob(ROOT, "*.rs")],
        ),
        (
            "for d in a b; do ls $d/*; done",
            vec![
                glob("/home/me/work/repo/a", "*"),
                glob("/home/me/work/repo/b", "*"),
            ],
        ),
        // A walk that stays out of links.
        ("rg TODO src", vec![walk("/home/me/work/repo/src", false)]),
        ("rg TODO", vec![walk(ROOT, false)]),
        ("grep -r x src", vec![walk("/home/me/work/repo/src", false)]),
        (
            "find src -name x",
            vec![walk("/home/me/work/repo/src", false)],
        ),
        ("find . -name '*.rs'", vec![walk(ROOT, false)]),
        ("ls -R", vec![walk(ROOT, false)]),
        ("ls -R src", vec![walk("/home/me/work/repo/src", false)]),
        ("fd -e rs", vec![walk(ROOT, false)]),
        (
            "du -sh target",
            vec![walk("/home/me/work/repo/target", false)],
        ),
        ("git status", vec![walk(ROOT, false)]),
        (
            "git -C a -C b log",
            vec![walk("/home/me/work/repo/a/b", false)],
        ),
        // A walk that opens what it finds through links.
        ("grep -R x src", vec![walk("/home/me/work/repo/src", true)]),
        ("grep -rR x src", vec![walk("/home/me/work/repo/src", true)]),
        (
            "grep --dereference-recursive x src",
            vec![walk("/home/me/work/repo/src", true)],
        ),
        ("rg -L x src", vec![walk("/home/me/work/repo/src", true)]),
        (
            "rg --follow x src",
            vec![walk("/home/me/work/repo/src", true)],
        ),
        ("rg -nL x src", vec![walk("/home/me/work/repo/src", true)]),
        ("fd -L x src", vec![walk("/home/me/work/repo/src", true)]),
        ("find -L src", vec![walk("/home/me/work/repo/src", true)]),
        (
            "find src -follow",
            vec![walk("/home/me/work/repo/src", true)],
        ),
        (
            "find src -exec cat {} +",
            vec![walk("/home/me/work/repo/src", true)],
        ),
        (
            r"find src -execdir cat {} \;",
            vec![walk("/home/me/work/repo/src", true)],
        ),
        (
            "diff -r a b",
            vec![
                walk("/home/me/work/repo/a", true),
                walk("/home/me/work/repo/b", true),
            ],
        ),
        // What a lister hands to a program that opens the names.
        (
            "ls src | xargs cat",
            vec![walk("/home/me/work/repo/src", true)],
        ),
        ("ls | xargs cat", vec![walk(ROOT, true)]),
        ("ls | sort | xargs cat", vec![walk(ROOT, true)]),
        ("git ls-files | xargs cat", vec![walk(ROOT, true)]),
        ("fd -e rs | xargs cat", vec![walk(ROOT, true)]),
        (
            "find src -name '*.rs' | xargs cat",
            vec![walk("/home/me/work/repo/src", true)],
        ),
        (
            "find src -print0 | xargs -0 grep x",
            vec![walk("/home/me/work/repo/src", true)],
        ),
        (
            "ls src/* | xargs cat",
            vec![walk("/home/me/work/repo/src", true)],
        ),
        // A lister whose names nothing opens is only read.
        ("ls src | head -n 5", vec![exact("/home/me/work/repo/src")]),
        ("ls src | wc -l", vec![exact("/home/me/work/repo/src")]),
        // The same folder read two ways keeps the stronger.
        (
            "cat src; rg x src",
            vec![walk("/home/me/work/repo/src", false)],
        ),
        (
            "rg x src; grep -R y src",
            vec![walk("/home/me/work/repo/src", true)],
        ),
        (
            "rg x src; ls src | xargs cat",
            vec![walk("/home/me/work/repo/src", true)],
        ),
    ];
    lists(Shell::Posix, &posix(), rows);
}

/// The rest of a pattern is what is written after its fixed folder, as
/// written, so the caller expands the same pattern: a leading dot is part of
/// it when the pattern starts at the working directory.
#[test]
fn a_leading_dot_stays_in_the_rest_of_a_pattern() {
    let src = "/home/me/work/repo/src";
    // The folder above, a `..` kept as the pattern's part picks it.
    const UP: &str = "/home/me/work/repo/..";
    let rows: &[(&str, Vec<ReadPath>)] = &[
        ("cat .a*/x", vec![glob(ROOT, ".a*/x")]),
        ("cat .??/x", vec![glob(ROOT, ".??/x")]),
        ("cat .*", vec![glob(ROOT, ".*"), exact(UP)]),
        ("ls .*", vec![glob(ROOT, ".*"), exact(UP)]),
        ("cat .[a-z]*/x", vec![glob(ROOT, ".[a-z]*/x")]),
        ("cat ./*.rs", vec![glob(ROOT, "*.rs")]),
        ("cat ./.*", vec![glob(ROOT, ".*"), exact(UP)]),
        ("cat a.*", vec![glob(ROOT, "a.*")]),
        ("cat src/.*rc", vec![glob(src, ".*rc")]),
        ("cat src/.[a-z]*/x", vec![glob(src, ".[a-z]*/x")]),
        (
            "cat x/.*",
            vec![
                glob("/home/me/work/repo/x", ".*"),
                exact("/home/me/work/repo/x/.."),
            ],
        ),
        ("cat ~/.*rc", vec![glob("/home/me", ".*rc")]),
        (
            "cat ../.*",
            vec![
                glob("/home/me/work/repo/..", ".*"),
                exact("/home/me/work/repo/../.."),
            ],
        ),
        ("cat /.*", vec![exact("/"), glob("/", ".*")]),
        (
            "cat src/*.rs lib/*.rs",
            vec![glob("/home/me/work/repo/lib", "*.rs"), glob(src, "*.rs")],
        ),
        ("cat ?x/y", vec![glob(ROOT, "?x/y")]),
        ("cat src/[ab]/x", vec![glob(src, "[ab]/x")]),
    ];
    lists(Shell::Posix, &posix(), rows);
    // The folder and the rest, put together, are the pattern as written.
    for line in [
        "cat .a*/x",
        "cat .*",
        "cat src/.*rc",
        "cat a.*",
        "cat src/*/x.rs",
    ] {
        let pattern = line.strip_prefix("cat ").unwrap();
        let reads = effect_paths(line, Shell::Posix, &posix()).unwrap();
        let joined = reads.iter().any(|read| match &read.how {
            How::Glob(rest) => {
                let folder = read.path.to_string_lossy();
                let whole = format!("{folder}/{rest}");
                whole == format!("{ROOT}/{pattern}")
            }
            _ => false,
        });
        assert!(joined, "{line}: {reads:?}");
    }
    // The same in PowerShell and cmd.
    let win = windows();
    let root = r"C:\Users\me\dev\repo";
    assert_eq!(
        effect_paths("Get-Content .a*\\x", Shell::PowerShell, &win),
        Some(vec![glob(root, ".a*\\x")])
    );
    assert_eq!(
        effect_paths("type .*", Shell::Cmd, &win)
            .unwrap()
            .into_iter()
            .filter(|read| matches!(read.how, How::Glob(_)))
            .collect::<Vec<_>>(),
        vec![glob(root, ".*")]
    );
}

/// A walker stays out of links only when every flag it is given is one its
/// own list says does not change that: any other flag, an abbreviation
/// included, and any reader that is not listed, follows them.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one test over many cases, read top to bottom"
)]
fn a_walk_stays_out_of_links_only_with_flags_known_not_to_follow_them() {
    let src = "/home/me/work/repo/src";
    let rows: &[(&str, bool)] = &[
        // Stays out.
        ("ls -R src", false),
        ("ls -laR src", false),
        ("ls -R -a src", false),
        ("ls --recursive src", false),
        ("ls --recursive --all --color=never src", false),
        ("du -sh src", false),
        ("du -a src", false),
        ("du -d 2 src", false),
        ("du --max-depth=2 src", false),
        ("du -P src", false),
        ("grep -r x src", false),
        ("grep -rn x src", false),
        ("grep -rniI x src", false),
        ("grep -rn --include='*.rs' x src", false),
        ("grep -r -e x -e y src", false),
        ("grep -rA3 x src", false),
        ("grep -rO x src", false),
        ("grep -rp x src", false),
        ("grep -r -- -L src", false),
        ("grep --recursive x src", false),
        ("rg x src", false),
        ("rg -n --no-heading x src", false),
        ("rg -g '*.rs' x src", false),
        ("rg -A3 -i x src", false),
        ("rg --glob=*.rs --hidden x src", false),
        ("rg -t rust x src", false),
        ("fd x src", false),
        ("fd -e rs -H x src", false),
        ("fd -t f x src", false),
        ("find src", false),
        ("find src -name x -type f", false),
        ("find src -name x -type f -print0", false),
        ("find -H src", false),
        ("find src -maxdepth 2 -mtime -3", false),
        ("git status", false),
        ("git log -p --stat", false),
        // Follows: a flag that opens through links.
        ("ls -RL src", true),
        ("ls -LR src", true),
        ("ls -R -L src", true),
        ("ls --dereference -R src", true),
        ("ls -RH src", true),
        ("ls -R --dereference-command-line src", true),
        ("du -L src", true),
        ("du -aL src", true),
        ("du --dereference src", true),
        ("du -H src", true),
        ("grep -R x src", true),
        ("grep -rS x src", true),
        ("grep -r -S x src", true),
        ("grep --dereference-recursive x src", true),
        ("rg -L x src", true),
        ("rg -uL x src", true),
        ("rg --follow x src", true),
        ("fd -L x src", true),
        ("fd -HL x src", true),
        ("fd --follow x src", true),
        ("find -L src", true),
        ("find src -follow", true),
        ("find src -name x -follow", true),
        ("find src -xtype l", true),
        ("find src -exec cat {} +", true),
        (r"find src -execdir cat {} ;", true),
        (r"find src -ok cat {} ;", true),
        // Follows: any other flag, and an abbreviation.
        ("ls -R --recurs src", true),
        ("ls -R --colo src", true),
        ("ls -R -Z src", true),
        ("du --max src", true),
        ("grep -r --recurs x src", true),
        ("grep -r --binary x src", true),
        ("grep -r -X x src", true),
        ("rg --max-c 3 x src", true),
        ("rg --no-follow x src", true),
        ("rg --some-new-flag x src", true),
        ("fd --max-d 2 x src", true),
        ("find src -fstype ext4", true),
        ("find src -newerct x", true),
        ("git diff --no-index a b", true),
        // Follows: a reader the guard does not know to stay out of links.
        ("diff -r a b", true),
        ("diff -r --no-dereference a b", true),
    ];
    let wrong: Vec<String> = rows
        .iter()
        .filter_map(|(line, follows)| {
            let got = effect_paths(line, Shell::Posix, &posix());
            // The walk is the one root the row names; a row's other reads
            // do not matter, only whether any walk follows links.
            let follows_any = got.as_ref().map(|reads| {
                reads.iter().any(|read| {
                    read.how
                        == How::Tree {
                            follows_links: true,
                        }
                })
            });
            let walks = got.as_ref().is_some_and(|reads| {
                reads
                    .iter()
                    .any(|read| matches!(read.how, How::Tree { .. }))
            });
            (follows_any != Some(*follows) || !walks)
                .then(|| format!("{line}\n    want follows_links {follows}\n    got  {got:?}"))
        })
        .collect();
    let _ = src;
    assert!(
        wrong.is_empty(),
        "{} rows wrong:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

#[test]
fn powershell_and_cmd_walks_are_taken_to_follow_links() {
    let win = windows();
    let root = r"C:\Users\me\dev\repo";
    for (shell, line, want) in [
        (
            Shell::PowerShell,
            "Get-ChildItem -Recurse src",
            vec![walk(&format!(r"{root}\src"), true)],
        ),
        (Shell::PowerShell, "gci -Rec", vec![walk(root, true)]),
        (
            Shell::PowerShell,
            "Get-ChildItem src",
            vec![exact(&format!(r"{root}\src"))],
        ),
        (
            Shell::PowerShell,
            "Get-ChildItem src | Get-Content",
            vec![walk(&format!(r"{root}\src"), true)],
        ),
        (
            Shell::PowerShell,
            "Get-Content src\\*.rs",
            vec![glob(&format!(r"{root}\src"), "*.rs")],
        ),
        (
            Shell::PowerShell,
            "Get-Content C:\\*",
            vec![glob(r"C:\", "*")],
        ),
        (Shell::PowerShell, "Get-Content C:*", vec![glob("C:", "*")]),
        (
            Shell::Cmd,
            "dir /s src",
            vec![walk(&format!(r"{root}\src"), true)],
        ),
        (
            Shell::Cmd,
            "findstr foo src\\*.rs",
            vec![glob(&format!(r"{root}\src"), "*.rs")],
        ),
        (
            Shell::Cmd,
            "type a.txt",
            vec![exact(&format!(r"{root}\a.txt"))],
        ),
    ] {
        let got = effect_paths(line, shell, &win);
        // `C:*` on the drive of the working directory is its working directory.
        let want = if line == "Get-Content C:*" {
            vec![glob(root, "*")]
        } else {
            want
        };
        assert_eq!(got, Some(want), "{line}");
    }
}

#[test]
fn a_long_path_and_a_provider_prefix_are_not_patterns() {
    let win = windows();
    let root = r"C:\Users\me\dev\repo";
    for line in [
        r"Get-Content \\?\C:\Users\me\dev\repo\x",
        r"Get-Content FileSystem::\\?\C:\Users\me\dev\repo\x",
        r"Get-Content FileSystem::C:\Users\me\dev\repo\x",
        r"Get-Content Microsoft.PowerShell.Core\FileSystem::\\?\C:\Users\me\dev\repo\x",
    ] {
        assert_eq!(
            effect_paths(line, Shell::PowerShell, &win),
            Some(vec![exact(&format!(r"{root}\x"))]),
            "{line}"
        );
    }
    // A pattern behind either is still one.
    assert_eq!(
        effect_paths(
            r"Get-Content \\?\C:\Users\me\dev\repo\*.rs",
            Shell::PowerShell,
            &win
        ),
        Some(vec![glob(root, "*.rs")])
    );
    assert_eq!(
        effect_paths(
            r"Get-Content FileSystem::\\?\C:\Users\me\dev\repo\*.rs",
            Shell::PowerShell,
            &win
        ),
        Some(vec![glob(root, "*.rs")])
    );
}

/// The caller's side of the contract, with the disk played by a table of
/// links and files (the guard itself does no I/O, and neither do its tests): a
/// link in the workspace that points out of it reads as `Workspace` by
/// spelling, and checking each entry as the docs say finds where it really
/// goes. Every way of reading is covered: exact, a pattern the shell expands
/// across a link, a walk that follows links, and names a lister hands on.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one test over many cases, read top to bottom"
)]
fn a_link_that_leaves_the_workspace_is_found_by_checking_each_entry() {
    const LINKS: [(&str, &str); 3] = [
        ("/home/me/work/repo/link", "/home/me/.ssh"),
        ("/home/me/work/repo/src/a", "/home/me"),
        ("/home/me/work/repo/a.rs", "/home/me/.ssh/id_rsa"),
    ];
    // Every name on the disk, as spelled (links included).
    const FILES: [&str; 8] = [
        "/home/me/work/repo/a.rs",
        "/home/me/work/repo/b.rs",
        "/home/me/work/repo/src/a",
        "/home/me/work/repo/src/a/x.rs",
        "/home/me/work/repo/src/b",
        "/home/me/work/repo/src/b/x.rs",
        "/home/me/work/repo/link",
        "/home/me/work/repo/link/id_rsa",
    ];

    /// Where `path` really is: each link on the way is followed, a `..`
    /// climbs from where the parts before it led, and the names below one
    /// that does not exist are put back.
    fn resolve(path: &str) -> String {
        let mut at = String::new();
        for name in path.split('/').filter(|name| !name.is_empty()) {
            if name == ".." {
                at.truncate(at.rfind('/').unwrap_or(0));
                continue;
            }
            at = format!("{at}/{name}");
            if let Some((_, to)) = LINKS.iter().find(|(from, _)| *from == at) {
                at = (*to).to_string();
            }
        }
        at
    }
    let inside = |real: &str| real == ROOT || real.starts_with(&format!("{ROOT}/"));
    /// Whether `name` matches one part of a pattern with `*` in it.
    fn part(pattern: &str, name: &str) -> bool {
        match pattern.split_once('*') {
            Some((head, tail)) => {
                name.len() >= head.len() + tail.len()
                    && name.starts_with(head)
                    && name.ends_with(tail)
            }
            None => pattern == name,
        }
    }
    /// The names a pattern picks: the folder, then the parts of the rest.
    fn expand(folder: &str, rest: &str) -> Vec<String> {
        let mut found = vec![folder.to_string()];
        for pattern in rest.split('/') {
            found = FILES
                .iter()
                .map(|file| (*file).to_string())
                .filter(|file| {
                    found.iter().any(|from| {
                        file.strip_prefix(&format!("{from}/"))
                            .is_some_and(|name| part(pattern, name))
                    })
                })
                .collect();
        }
        found
    }

    let paths = posix();
    let leaves = |line: &str| {
        effect_paths(line, Shell::Posix, &paths)
            .unwrap()
            .iter()
            .any(|read| {
                let path = read.path.to_string_lossy();
                match &read.how {
                    How::Exact
                    | How::Tree {
                        follows_links: false,
                    } => !inside(&resolve(&path)),
                    How::Glob(rest) => {
                        !inside(&resolve(&path))
                            || expand(&path, rest)
                                .iter()
                                .any(|name| !inside(&resolve(name)))
                    }
                    How::Tree {
                        follows_links: true,
                    } => true,
                }
            })
    };
    // Judged by spelling, all of them stay in the workspace (their cases are
    // in `tests/cases/paths.cases`, and `cat *.rs`, `git ls-files | xargs
    // cat` and `grep -R x src` in `effect.cases` and `reach.cases`); on the
    // disk, each reads what a link points at.
    for line in [
        "cat link/id_rsa",
        "ls link",
        "rg TODO link",
        "cat link/*",
        "cd link && ls",
        "cat src/../link/id_rsa",
        "cat *.rs",
        "cat src/*/x.rs",
        "for f in *.rs; do cat \"$f\"; done",
        "ls src | xargs cat",
        "git ls-files | xargs cat",
        "find src -exec cat {} +",
        "grep -R x src",
        "rg -L x src",
        "rg --follow x src",
        "find -L src",
    ] {
        assert!(leaves(line), "{line}");
    }
    // What is in the workspace stays in it.
    for line in [
        "cat src/b/x.rs",
        "cat b.rs",
        "cat src/b/*.rs",
        "ls",
        "rg TODO src/b",
        "grep -r x src/b",
        "find src/b -name x",
        "git status",
        "ls -R src/b",
    ] {
        assert!(!leaves(line), "{line}");
    }
    assert_eq!(
        resolve("/home/me/work/repo/link/id_rsa"),
        "/home/me/.ssh/id_rsa"
    );
}
