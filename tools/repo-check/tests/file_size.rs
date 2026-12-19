//! No Rust file of the repository is over a thousand lines.
//!
//! A file that long holds more than one topic: it is split into child
//! modules, each with a short `//!` saying what it holds. Every `.rs` file
//! under `crates/` and `tools/` is counted, tests and tools included; a
//! folder named `target` (a build's output) is left out.

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    reason = "this test reads the repository's own files, which no guard may do"
)]

use std::fs;
use std::path::{Path, PathBuf};

/// The most lines a `.rs` file may have.
const MOST_LINES: usize = 1_000;

/// Returns the repository's root, two folders above this crate.
fn root() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    root.canonicalize().unwrap_or(root)
}

/// Returns every `.rs` file under `dir`, but those in a folder named `target`.
///
/// An entry that cannot be read fails the walk rather than being skipped.
fn sources(dir: &Path, found: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("cannot list {}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("cannot list {}: {e}", dir.display()))?;
        let path = entry.path();
        // The entry's own type: a link to a folder is not followed, so a
        // loop of links cannot walk forever.
        let kind = entry
            .file_type()
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        if kind.is_dir() {
            if path.file_name().is_some_and(|name| name != "target") {
                sources(&path, found)?;
            }
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            found.push(path);
        }
    }
    Ok(())
}

/// Returns a line for each of `files` (a path and its line count) over `most`.
fn too_long(files: &[(String, usize)], most: usize) -> Vec<String> {
    files
        .iter()
        .filter(|(_, lines)| *lines > most)
        .map(|(path, lines)| format!("{path}: {lines} lines, over {most}"))
        .collect()
}

#[test]
fn no_rust_file_is_over_a_thousand_lines() -> Result<(), String> {
    let root = root();
    let mut found = Vec::new();
    for folder in ["crates", "tools"] {
        sources(&root.join(folder), &mut found)?;
    }
    assert!(
        found.len() > 100,
        "found {} source files: is the walk looking in the right place?",
        found.len()
    );
    let mut counted = Vec::new();
    for path in &found {
        let text =
            fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let shown = path.strip_prefix(&root).unwrap_or(path);
        counted.push((shown.display().to_string(), text.lines().count()));
    }
    counted.sort();
    let long = too_long(&counted, MOST_LINES);
    assert!(
        long.is_empty(),
        "split these files into child modules, each with a `//!` of what it holds:\n{}",
        long.join("\n")
    );
    Ok(())
}

#[test]
fn a_file_is_over_the_limit_only_past_it() {
    let files = [
        ("a.rs".to_string(), 999),
        ("b.rs".to_string(), 1_000),
        ("c.rs".to_string(), 1_001),
        ("d.rs".to_string(), 5_000),
    ];
    assert_eq!(
        too_long(&files, 1_000),
        ["c.rs: 1001 lines, over 1000", "d.rs: 5000 lines, over 1000"]
    );
    assert!(too_long(&[], 1_000).is_empty());
}
