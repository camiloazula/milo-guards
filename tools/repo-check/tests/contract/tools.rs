//! What a tool of the repository is held to.

use crate::code_text::{code_of, tokens, Token};
use crate::dependencies::{dependencies, strip_comment, unquote, Dependency};
use crate::{crates, root, sources};
use std::fs;
use std::path::{Path, PathBuf};

// ---- the tools ----

/// The tools of the repository, by folder.
///
/// They are programs that start processes or read the disk, which no crate
/// under `crates/` may, so they live outside it.
///
/// Each is a package of its own, which the workspace excludes, never published
/// (`tools/grammar-check` starts the real shells, `tools/fuzz` starts
/// cargo-fuzz and the nightly's `rustc`).
pub(crate) const TOOLS: [&str; 2] = ["tools/fuzz", "tools/grammar-check"];

/// The support packages of the repository, by folder.
///
/// They are unpublished members of the workspace that read files and start no
/// process. So the gates build and test them with the crates.
///
/// No crate depends on one in `[dependencies]` or `[build-dependencies]`; a
/// crate's tests may name one in `[dev-dependencies]`.
pub(crate) const SUPPORT: [&str; 2] = ["tools/repo-check", "tools/testkit"];

/// Whether `dep` is a support package named in a `dev-dependencies` table.
///
/// No published build reads such a table.
pub(crate) fn is_support_dev(dep: &Dependency) -> bool {
    dep.dev
        && dep.path.as_deref().is_some_and(|path| {
            SUPPORT
                .iter()
                .any(|support| path.trim_end_matches('/').ends_with(support))
        })
}

/// The files of each tool that may start a process, by their path in it.
///
/// No other Rust file of the tool names `process` at all.
pub(crate) const STARTS_PROCESSES: [(&str, &[&str]); 2] = [
    ("tools/fuzz", &["src/run.rs"]),
    (
        "tools/grammar-check",
        &["src/room.rs", "tests/fixtures/hold_output_open.rs"],
    ),
];

/// The packages a tool's lockfile may hold that the workspace's does not.
///
/// They are the fuzzing harness, `libfuzzer-sys`, and what it alone builds on:
/// its input type, and the build helper's job server with what that reads the
/// system through. They are in no build of the gates, so `just deny` and `just
/// advisories` read the tool's lockfile too. Every other package of a tool's
/// lockfile is in the workspace's, at the same version and from the same
/// source.
pub(crate) const HARNESS: [(&str, &[&str]); 1] = [(
    "tools/fuzz",
    &[
        "arbitrary",
        "cfg-if",
        "getrandom",
        "jobserver",
        "libc",
        "libfuzzer-sys",
        "r-efi",
    ],
)];

/// Returns what [`HARNESS`] lets `tool`'s lockfile hold beside the workspace's.
pub(crate) fn harness_of(tool: &str) -> &'static [&'static str] {
    HARNESS
        .iter()
        .find(|(name, _)| *name == tool)
        .map_or(&[], |(_, packages)| packages)
}

/// Returns the strings of the list `key = [...]` in `manifest`'s `[workspace]`.
pub(crate) fn workspace_list(manifest: &str, key: &str) -> Vec<String> {
    let mut in_workspace = false;
    let mut found = Vec::new();
    let mut lines = manifest.lines();
    while let Some(line) = lines.next() {
        let line = strip_comment(line).trim();
        if line.starts_with('[') {
            in_workspace = line == "[workspace]";
            continue;
        }
        let Some(rest) = line.strip_prefix(key).map(str::trim_start) else {
            continue;
        };
        let Some(rest) = rest.strip_prefix('=') else {
            continue;
        };
        if !in_workspace {
            continue;
        }
        let mut list = rest.to_string();
        while !list.contains(']') {
            match lines.next() {
                Some(more) => list.push_str(strip_comment(more)),
                None => break,
            }
        }
        found.extend(
            list.split([',', '[', ']'])
                .filter_map(unquote)
                .filter(|item| !item.is_empty()),
        );
    }
    found
}

/// Returns the text of the tables of lints under `prefix`.
///
/// It runs from the first table to the end of the last.
///
/// The prefix is `[workspace.lints` or `[lints`. Each header is written without
/// the prefix's `workspace.`.
pub(crate) fn lints_of(manifest: &str, prefix: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for line in manifest.lines() {
        if line.starts_with('[') {
            inside = line.starts_with(prefix);
        }
        if inside {
            out.push_str(&line.replacen("[workspace.lints", "[lints", 1));
            out.push('\n');
        }
    }
    out.trim_end().to_string()
}

/// Returns every `(name, version, source)` a `Cargo.lock` holds.
pub(crate) fn locked(lock: &str) -> Vec<(String, String, Option<String>)> {
    let mut found = Vec::new();
    for package in lock.split("[[package]]").skip(1) {
        let field = |key: &str| {
            package.lines().find_map(|line| {
                line.strip_prefix(key)
                    .and_then(|rest| rest.trim_start().strip_prefix('='))
                    .and_then(unquote)
            })
        };
        if let (Some(name), Some(version)) = (field("name"), field("version")) {
            found.push((name, version, field("source")));
        }
    }
    found
}

/// Returns the value of `key = "…"` in the table `table` of `manifest`.
pub(crate) fn table_value(manifest: &str, table: &str, key: &str) -> Option<String> {
    let mut inside = false;
    for line in manifest.lines() {
        let line = strip_comment(line).trim();
        if line.starts_with('[') {
            inside = line == table;
            continue;
        }
        if inside {
            if let Some((name, value)) = line.split_once('=') {
                if name.trim() == key {
                    return unquote(value);
                }
            }
        }
    }
    None
}

/// Returns the text of the file at `path`, or why it cannot be read.
fn read_path(path: PathBuf) -> Result<String, String> {
    fs::read_to_string(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))
}

/// Holds the workspace's members to `crates/` and the support packages.
///
/// It holds its exclusions to exactly the tools. Together they are the packages
/// under `tools/`.
fn check_workspace_lists(root_manifest: &str) -> Result<(), String> {
    // Every member is a crate under `crates/` or a support package, and every
    // tool is excluded: no gate, no `just package` and no release builds a tool.
    let members = workspace_list(root_manifest, "members");
    assert!(!members.is_empty(), "the workspace lists no members");
    for member in &members {
        assert!(
            member.starts_with("crates/") || SUPPORT.contains(&member.as_str()),
            "`{member}` is a member of the workspace: a member is a crate under `crates/` or \
             a support package (SUPPORT), and a tool is a package of its own the workspace \
             excludes"
        );
    }
    for support in SUPPORT {
        assert!(
            members.iter().any(|member| member == support),
            "`{support}` is a support package: it is a member of the workspace"
        );
    }
    let mut excluded = workspace_list(root_manifest, "exclude");
    excluded.sort();
    assert_eq!(excluded, TOOLS, "the workspace excludes exactly the tools");
    // A folder under `tools/` with a manifest is one of them.
    let mut folders: Vec<String> = fs::read_dir(root().join("tools"))
        .map_err(|e| format!("cannot list tools: {e}"))?
        .filter_map(Result::ok)
        .filter(|entry| entry.path().join("Cargo.toml").is_file())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .map(|name| format!("tools/{name}"))
        .collect();
    folders.sort();
    let mut listed: Vec<&str> = TOOLS.iter().chain(&SUPPORT).copied().collect();
    listed.sort_unstable();
    assert_eq!(
        folders, listed,
        "every package under `tools/` is listed in TOOLS or SUPPORT"
    );
    Ok(())
}

/// Holds the support package `support` to the rules of a support package.
///
/// It must be unpublished, follow the workspace's lints, and start no process.
fn check_support_package(support: &str) -> Result<(), String> {
    let folder = root().join(support);
    let manifest = read_path(folder.join("Cargo.toml"))?;
    let has = |line: &str| manifest.lines().any(|l| strip_comment(l).trim() == line);
    assert!(has("publish = false"), "{support} is never published");
    assert!(
        has("[lints]") && has("workspace = true"),
        "{support} has the workspace's lints (`[lints] workspace = true`)"
    );
    let mut files = Vec::new();
    for part in ["src", "tests", "examples", "benches"] {
        if folder.join(part).is_dir() {
            sources(&folder.join(part), &mut files)?;
        }
    }
    assert!(
        !folder.join("build.rs").exists(),
        "{support} has a build script"
    );
    for file in files {
        assert!(
            !names_process(&read_path(file.clone())?),
            "{} names `process`: a support package starts no process",
            file.display()
        );
    }
    Ok(())
}

/// Returns the name of the package of the support folder `support`.
fn support_name(support: &str) -> Result<String, String> {
    let manifest = read_path(root().join(support).join("Cargo.toml"))?;
    table_value(&manifest, "[package]", "name")
        .ok_or_else(|| format!("{support}/Cargo.toml names no package"))
}

/// What the workspace's manifest and lockfile hold, which each tool is held
/// to.
struct Workspace {
    manifest: String,
    lints: String,
    lock: Vec<(String, String, Option<String>)>,
}

/// Holds the manifest and the lockfile of `tool` to the workspace's.
fn check_tool_manifest(tool: &str, workspace: &Workspace) -> Result<(), String> {
    let Workspace {
        manifest: root_manifest,
        lints: root_lints,
        lock: root_lock,
    } = workspace;
    let manifest = read_path(root().join(tool).join("Cargo.toml"))?;
    let has = |line: &str| manifest.lines().any(|l| strip_comment(l).trim() == line);
    assert!(has("publish = false"), "{tool} is never published");
    // The workspace's Rust: the edition and the oldest Rust it builds
    // with are read from the root manifest, never written twice.
    for key in ["edition", "rust-version"] {
        assert_eq!(
            table_value(&manifest, "[package]", key),
            table_value(root_manifest, "[workspace.package]", key),
            "{tool} has the workspace's `{key}`"
        );
    }
    assert!(has("[workspace]"), "{tool} is a workspace of its own");
    assert_eq!(
        &lints_of(&manifest, "[lints"),
        root_lints,
        "{tool} has the workspace's lints, word for word"
    );
    // Every package of the tool's lockfile but its own is the workspace
    // lockfile's, at the same version and source.
    //
    // So what it builds is what the gates build, and what `just advisories`
    // audits. The recipe builds it `--locked`. The reverse need not hold: the
    // workspace's lockfile also holds its members' dev-dependencies, which the
    // tool does not build.
    let tool_lock = read_path(root().join(tool).join("Cargo.lock"))?;
    let harness = harness_of(tool);
    let mut beside = Vec::new();
    for package in locked(&tool_lock) {
        // The tool itself, named as its folder is.
        if tool.rsplit('/').next() == Some(package.0.as_str()) {
            continue;
        }
        // Its fuzzing harness, which no build of the workspace has.
        if harness.contains(&package.0.as_str())
            && !root_lock.iter().any(|(name, ..)| *name == package.0)
        {
            beside.push(package.0);
            continue;
        }
        assert!(
            root_lock.contains(&package),
            "{tool}/Cargo.lock holds {} {} ({:?}), which Cargo.lock does not: \
             copy Cargo.lock over it and let cargo prune it (docs/maintainers.md)",
            package.0,
            package.1,
            package.2
        );
    }
    // The harness names what the tool's lockfile holds beside the
    // workspace's, and nothing it does not: the list cannot go stale.
    beside.sort();
    let mut named = harness.to_vec();
    named.sort_unstable();
    assert_eq!(
        beside, named,
        "{tool}/Cargo.lock holds, beside Cargo.lock, exactly its harness (HARNESS)"
    );
    Ok(())
}

/// Holds `tool` to starting processes only in the files `starts` names.
fn check_tool_processes(tool: &str, starts: &[&str]) -> Result<(), String> {
    let folder = root().join(tool);
    let mut files = Vec::new();
    for part in ["src", "tests", "examples", "benches"] {
        if folder.join(part).is_dir() {
            sources(&folder.join(part), &mut files)?;
        }
    }
    assert!(
        !folder.join("build.rs").exists(),
        "{tool} has a build script"
    );
    for start in starts {
        assert!(folder.join(start).is_file(), "{tool}/{start} is gone");
    }
    for file in files {
        let allowed = starts.iter().any(|start| file.ends_with(Path::new(start)));
        assert!(
            allowed || !names_process(&read_path(file.clone())?),
            "{} names `process`: in {tool} only {starts:?} start a process",
            file.display()
        );
    }
    let manifest = read_path(folder.join("Cargo.toml"))?;
    for line in manifest.lines() {
        let line = strip_comment(line).trim();
        assert!(
            !line.starts_with("build"),
            "{tool} names a build script: {line}"
        );
        if let Some(path) = line
            .strip_prefix("path")
            .and_then(|rest| rest.trim_start().strip_prefix('='))
            .and_then(unquote)
        {
            if !path.starts_with("../") {
                assert!(
                    path.starts_with("src/") || path.starts_with("tests/"),
                    "{tool} has a target outside src/ and tests/: {path}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn a_tool_is_a_package_of_its_own_that_nothing_ships() -> Result<(), String> {
    let root_manifest = read_path(root().join("Cargo.toml"))?;
    check_workspace_lists(&root_manifest)?;
    let workspace = Workspace {
        lock: locked(&read_path(root().join("Cargo.lock"))?),
        lints: lints_of(&root_manifest, "[workspace.lints"),
        manifest: root_manifest,
    };
    assert!(
        workspace.lints.contains("unsafe_code"),
        "{}",
        workspace.lints
    );
    for tool in TOOLS {
        check_tool_manifest(tool, &workspace)?;
    }
    // In a tool, only the files STARTS_PROCESSES names start processes.
    //
    // Those are grammar-check's `src/room.rs` with its layers, the program its
    // tests start, and the fuzz runner's `src/run.rs`. No other Rust file of
    // the tool names `process` at all, however it is imported. The tool has no
    // target outside `src/` and `tests/`, and no build script.
    let named: Vec<&str> = STARTS_PROCESSES.iter().map(|(tool, _)| *tool).collect();
    assert_eq!(named, TOOLS, "STARTS_PROCESSES names each tool");
    for (tool, starts) in STARTS_PROCESSES {
        check_tool_processes(tool, starts)?;
    }
    // A support package is held to its manifest and to starting no process.
    let mut support_names = Vec::new();
    for support in SUPPORT {
        check_support_package(support)?;
        support_names.push(support_name(support)?);
    }
    // No crate builds on a tool; none builds on a support package but in its
    // `[dev-dependencies]`, which a published build never reads.
    for name in crates()? {
        let manifest = read_path(root().join("crates").join(&name).join("Cargo.toml"))?;
        for dep in dependencies(&manifest) {
            let names = [Some(dep.name.as_str()), dep.package.as_deref()];
            let tool = TOOLS.iter().find(|tool| {
                names.iter().flatten().any(|n| tool.ends_with(n))
                    || dep
                        .path
                        .as_deref()
                        .is_some_and(|path| path.trim_end_matches('/').ends_with(**tool))
            });
            assert!(tool.is_none(), "crates/{name} depends on the tool {tool:?}");
            let by_path = dep.path.as_deref().and_then(|path| {
                SUPPORT
                    .iter()
                    .find(|s| path.trim_end_matches('/').ends_with(**s))
            });
            let support = names
                .iter()
                .flatten()
                .find(|n| support_names.iter().any(|s| s == **n))
                .copied()
                .or(by_path.copied())
                .filter(|_| !dep.dev);
            assert!(
                support.is_none(),
                "crates/{name} depends on the support package {support:?}"
            );
        }
    }
    Ok(())
}

/// Whether `source` names `process` in its code, as the tool check reads it.
pub(crate) fn names_process(source: &str) -> bool {
    tokens(&code_of(source))
        .iter()
        .any(|token| *token == Token::Name("process".to_string()))
}

#[test]
fn every_way_of_naming_process_is_found() {
    for source in [
        "use std::process; fn f() { process::Command::new(\"x\"); }",
        "use std::process as pr;",
        "use std::process::*;",
        "use std::{process, fs};",
        "let _ = std::process::id();",
        "use ::std::{fs, process::{Command}};",
    ] {
        assert!(names_process(source), "{source}");
    }
    for source in [
        "// std::process::Command",
        "let a = \"process substitution\";",
        "let processes = 1;",
    ] {
        assert!(!names_process(source), "{source}");
    }
}

#[test]
fn a_workspace_list_and_a_lockfile_are_read() {
    let manifest = "[package]\nmembers = [\"no\"]\n[workspace]\nmembers = [\n    \"crates/a\", # one\n    \"crates/b\",\n]\nexclude = [\"tools/x\"]\n[workspace.lints.rust]\nx = 1\n[workspace.lints.clippy]\ny = 2\n[workspace.package]\nz = 3\n";
    assert_eq!(
        workspace_list(manifest, "members"),
        ["crates/a", "crates/b"]
    );
    assert_eq!(workspace_list(manifest, "exclude"), ["tools/x"]);
    assert_eq!(
        lints_of(manifest, "[workspace.lints"),
        "[lints.rust]\nx = 1\n[lints.clippy]\ny = 2"
    );
    let lock = "version = 4\n\n[[package]]\nname = \"a\"\nversion = \"1.0.0\"\nsource = \"registry+x\"\n\n[[package]]\nname = \"b\"\nversion = \"0.1.4\"\ndependencies = [\n \"a\",\n]\n";
    assert_eq!(
        locked(lock),
        [
            (
                "a".to_string(),
                "1.0.0".to_string(),
                Some("registry+x".to_string())
            ),
            ("b".to_string(), "0.1.4".to_string(), None),
        ]
    );
}
