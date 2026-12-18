//! Every test file of a crate runs exactly once.
//!
//! A crate builds its test files into one `suite` binary, and the files that
//! must stay alone are `[[test]]` entries of its `Cargo.toml`. A file that is
//! neither would silently stop running, so each `tests/*.rs` and
//! `tests/*/main.rs` is a `mod` of a suite file or a `[[test]]` path, and the
//! reverse. A crate with `[[test]]` entries also turns `autotests` off.

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    reason = "this test reads the repository's own files, which no guard may do"
)]

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// The suite files: the `mod` lines of these name test files.
const SUITES: [&str; 2] = ["tests/suite.rs", "tests/suite_testing.rs"];

/// Returns the repository's root, two folders above this crate.
fn root() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    root.canonicalize().unwrap_or(root)
}

/// Returns the folders of the crates under `crates/`.
fn crates() -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(root().join("crates"))
        .map(|entries| entries.filter_map(Result::ok).map(|e| e.path()).collect())
        .unwrap_or_default();
    found.retain(|path| path.join("Cargo.toml").is_file());
    found.sort();
    found
}

/// Returns the test files of `crate_dir` as paths below it.
///
/// They are `tests/NAME.rs` and `tests/NAME/main.rs`, but not the suite files
/// themselves.
fn test_files(crate_dir: &Path) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let entries = fs::read_dir(crate_dir.join("tests")).map(|e| e.filter_map(Result::ok));
    for entry in entries.into_iter().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.path().is_dir() {
            if entry.path().join("main.rs").is_file() {
                found.insert(format!("tests/{name}/main.rs"));
            }
        } else if Path::new(&name).extension().is_some_and(|e| e == "rs")
            && !SUITES.contains(&format!("tests/{name}").as_str())
        {
            found.insert(format!("tests/{name}"));
        }
    }
    found
}

/// Returns the `path = "..."` of every `[[test]]` entry of `manifest`.
fn manifest_paths(manifest: &str) -> BTreeSet<String> {
    let mut paths = BTreeSet::new();
    let mut in_test = false;
    for line in manifest.lines().map(str::trim) {
        if line.starts_with('[') {
            in_test = line == "[[test]]";
        } else if let Some(value) = line.strip_prefix("path = ").filter(|_| in_test) {
            paths.insert(value.trim_matches('"').to_string());
        }
    }
    paths
}

/// Returns the test files `tests/NAME.rs` that the suite files of `crate_dir`
/// list.
///
/// A suite file lists one with `mod NAME;`. The folder `common` holds helpers,
/// not a test.
fn suite_modules(crate_dir: &Path) -> BTreeSet<String> {
    let mut modules = BTreeSet::new();
    for suite in SUITES {
        let source = fs::read_to_string(crate_dir.join(suite)).unwrap_or_default();
        for line in source.lines() {
            let name = line.strip_prefix("mod ").and_then(|l| l.strip_suffix(';'));
            if let Some(name) = name.filter(|name| *name != "common") {
                modules.insert(format!("tests/{name}.rs"));
            }
        }
    }
    modules
}

#[test]
fn every_test_file_runs_once_and_every_listed_file_exists() {
    let mut problems = Vec::new();
    for dir in crates() {
        let name = dir
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let manifest = fs::read_to_string(dir.join("Cargo.toml")).unwrap_or_default();
        let alone = manifest_paths(&manifest);
        let folded = suite_modules(&dir);
        let files = test_files(&dir);
        for file in &files {
            let places = usize::from(alone.contains(file)) + usize::from(folded.contains(file));
            if places == 0 {
                problems.push(format!(
                    "{name}: {file} is in no suite and no [[test]] (it never runs)"
                ));
            } else if places == 2 {
                problems.push(format!(
                    "{name}: {file} is in a suite and a [[test]] (it runs twice)"
                ));
            }
        }
        for listed in alone.iter().chain(&folded) {
            if !files.contains(listed) && !SUITES.contains(&listed.as_str()) {
                problems.push(format!("{name}: {listed} is listed but is not a test file"));
            }
        }
        let suites_alone = alone
            .iter()
            .filter(|path| SUITES.contains(&path.as_str()))
            .count();
        let suites_present = SUITES.iter().filter(|s| dir.join(s).is_file()).count();
        if suites_alone != suites_present {
            problems.push(format!(
                "{name}: a suite file has no [[test]] entry, or the reverse"
            ));
        }
        if !alone.is_empty() && !manifest.contains("autotests = false") {
            problems.push(format!(
                "{name}: has [[test]] entries but not `autotests = false`"
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn the_check_finds_the_crates() {
    assert!(crates().len() >= 8, "no crates found under crates/");
}
