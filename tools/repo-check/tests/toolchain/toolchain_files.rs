//! The toolchain files of the workspace and the fuzz tool, and the workspace lists.

use crate::workflow_lines::uncommented;
use crate::{dated, nightly, read, FUZZ_TOOLCHAIN, NIGHTLY};
use std::fs;
use std::path::Path;

/// Returns the quoted values of the list `key = [...]` in `manifest`'s
/// `[workspace]`.
pub(crate) fn workspace_list(manifest: &str, key: &str) -> Vec<String> {
    let table: Vec<&str> = manifest
        .lines()
        .skip_while(|line| line.trim() != "[workspace]")
        .skip(1)
        .take_while(|line| !line.trim_start().starts_with('['))
        .map(uncommented)
        .collect();
    let Some(at) = table.iter().position(|line| {
        line.trim()
            .strip_prefix(key)
            .is_some_and(|rest| rest.trim_start().starts_with('='))
    }) else {
        return Vec::new();
    };
    let list = table[at..].join("\n");
    let inside = list
        .split_once('[')
        .and_then(|(_, rest)| rest.split_once(']'))
        .map_or("", |(inside, _)| inside);
    inside
        .split(',')
        .map(|item| item.trim().trim_matches('"').to_string())
        .filter(|item| !item.is_empty())
        .collect()
}

/// Whether `path` is a folder, read without following a symlink.
pub(crate) fn real_folder(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir())
}

/// Whether `path` holds a `.git` entry: another checkout, never this one's.
pub(crate) fn holds_git(path: &Path) -> bool {
    fs::symlink_metadata(path.join(".git")).is_ok()
}

/// Returns the folders that a member or exclude `pattern` of the workspace
/// names.
///
/// Each is a path from the root.
///
/// It names the folder itself, or each real folder a trailing `/*` matches. A
/// folder that holds another checkout is left out.
pub(crate) fn workspace_folders(root: &Path, pattern: &str) -> Result<Vec<String>, String> {
    if pattern.contains(['?', '[', '{']) || pattern.trim_end_matches("/*").contains('*') {
        return Err(format!(
            "the workspace names `{pattern}`: this test reads a folder or `folder/*`"
        ));
    }
    let Some(parent) = pattern.strip_suffix("/*") else {
        let path = root.join(pattern);
        return Ok(if real_folder(&path) && !holds_git(&path) {
            vec![pattern.to_string()]
        } else {
            Vec::new()
        });
    };
    let path = root.join(parent);
    if !real_folder(&path) {
        return Ok(Vec::new());
    }
    let entries =
        fs::read_dir(&path).map_err(|e| format!("cannot list {}: {e}", path.display()))?;
    let mut found = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("cannot list {}: {e}", path.display()))?;
        let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
        if is_folder && !holds_git(&entry.path()) {
            found.push(format!("{parent}/{}", entry.file_name().to_string_lossy()));
        }
    }
    Ok(found)
}

#[test]
fn the_toolchain_files_are_the_roots_and_the_fuzz_tools() -> Result<(), String> {
    // rustup reads a toolchain file in the folder cargo runs in, and in each
    // folder above it.
    //
    // Here those are the root, each member or excluded folder of the workspace,
    // and the folders between them and the root. No other folder is looked in,
    // and a symlink is not followed. A folder that holds another checkout is
    // not this repository's.
    //
    // The fuzz tool's file names the nightly its targets are built with, by its
    // date. It is held here on purpose. No member of the workspace is in its
    // folder: `tools/repo-check`, a member, is beside it.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let manifest = read("Cargo.toml")?;
    let patterns: Vec<String> = workspace_list(&manifest, "members")
        .into_iter()
        .chain(workspace_list(&manifest, "exclude"))
        .collect();
    assert!(
        patterns.iter().any(|pattern| pattern == "crates/core"),
        "the workspace's members are read from Cargo.toml: {patterns:?}"
    );
    let mut folders = std::collections::BTreeSet::from([String::new()]);
    for pattern in &patterns {
        for folder in workspace_folders(&root, pattern)? {
            let parts: Vec<&str> = folder.split('/').collect();
            for end in 1..=parts.len() {
                folders.insert(parts[..end].join("/"));
            }
        }
    }
    let mut found = Vec::new();
    for folder in &folders {
        for name in ["rust-toolchain", "rust-toolchain.toml"] {
            let file = if folder.is_empty() {
                name.to_string()
            } else {
                format!("{folder}/{name}")
            };
            if fs::symlink_metadata(root.join(&file)).is_ok() {
                found.push(file);
            }
        }
    }
    assert_eq!(
        found,
        ["rust-toolchain.toml", FUZZ_TOOLCHAIN],
        "rustup reads a `rust-toolchain` file, or a `rust-toolchain.toml` in a folder cargo \
         runs in, before the root's: the toolchain files are rust-toolchain.toml at the root \
         and the fuzz tool's (looked for in {folders:?})"
    );
    let members = workspace_list(&manifest, "members");
    assert!(
        members
            .iter()
            .all(|member| !member.starts_with("tools/fuzz")),
        "no member of the workspace is the fuzz tool's folder, where its nightly would be read"
    );
    // The fuzz tool's names a dated nightly and nothing else picks a Rust.
    nightly()?;
    let keys: Vec<String> = read(FUZZ_TOOLCHAIN)?
        .lines()
        .map(|line| uncommented(line).trim().to_string())
        .filter(|line| !line.is_empty())
        .collect();
    assert_eq!(
        keys,
        [
            "[toolchain]".to_string(),
            format!("channel = \"{}\"", nightly()?),
            "profile = \"minimal\"".to_string(),
        ],
        "{FUZZ_TOOLCHAIN} names its dated nightly, with the minimal profile, and nothing else"
    );
    Ok(())
}

#[test]
fn the_fuzzing_nightly_is_named_by_its_date() {
    assert_eq!(dated(NIGHTLY), Ok(()));
    assert_eq!(dated("nightly-2015-01-01"), Ok(()));
    for refused in [
        "nightly",
        "stable",
        "1.99.1",
        "nightly-2026-11",
        "nightly-2026-13-10",
        "nightly-2026-11-32",
        "nightly-2026-00-10",
        "nightly-26-11-10",
        "nightly-2026-1-10",
        "nightly-2026-11-10-x",
        "nightly-2026-11-+1",
        "beta-2026-11-10",
    ] {
        assert!(dated(refused).is_err(), "{refused} is not refused");
    }
}

#[test]
fn the_workspace_lists_are_read_from_their_table() {
    let manifest = "[workspace.lints.rust]\nx = 1\n\n[workspace]\nresolver = \"2\"\n# members = [\"no\"]\nmembers = [\n    \"crates/a\", # one\n    \"crates/b\",\n]\nexclude = [\"tools/*\"]\n\n[workspace.package]\nmembers = [\"no\"]\n";
    assert_eq!(
        workspace_list(manifest, "members"),
        ["crates/a", "crates/b"]
    );
    assert_eq!(workspace_list(manifest, "exclude"), ["tools/*"]);
    assert!(workspace_list(manifest, "default-members").is_empty());
}

#[test]
fn a_missing_file_says_what_it_is_for() {
    let message = read("no-such-file.toml").err().unwrap_or_default();
    assert!(message.contains("no-such-file.toml"), "{message}");
    assert!(message.contains("must exist"), "{message}");
}
