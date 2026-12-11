//! What every guard promises, checked on the code itself.
//!
//! A guard reads what an agent is about to do and answers; it does not do
//! anything itself. So no guard's source (nor its `build.rs`) may touch the
//! file system, the environment, processes, the network, threads, the
//! clock, the terminal or the operating system's own APIs, and no guard may
//! build on another guard: each stands on the shared core and its own
//! parsers.
//!
//! This is a text scan, a backstop for the `disallowed-*` lists in
//! `clippy.toml`, which refuse the same calls by what they resolve to.
//!
//! A tool of the repository (`tools/`) may start processes, so it is held to
//! the other side of the line: a package of its own that the workspace
//! excludes, never published, built on by no crate, with the workspace's
//! lints and the versions of the workspace's lockfile.

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    reason = "this test reads the repository's own files, which no guard may do"
)]

use std::fs;
use std::path::{Path, PathBuf};

mod checks_itself;
mod code_text;
mod dependencies;
mod rules;
mod tools;

use self::dependencies::inline;
use self::dependencies::inline_is_true;
use self::dependencies::unquote;
use self::dependencies::Dependency;

/// The repository's root, two folders above this crate.
fn root() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    root.canonicalize().unwrap_or(root)
}

/// The folders under `crates/`, by name.
fn crates() -> Result<Vec<String>, String> {
    let dir = root().join("crates");
    let entries = fs::read_dir(&dir).map_err(|e| format!("cannot list {}: {e}", dir.display()))?;
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.path().join("Cargo.toml").is_file())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort();
    Ok(names)
}

/// Every `.rs` file under `dir`.
fn sources(dir: &Path, found: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("cannot list {}: {e}", dir.display()))?;
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if path.is_dir() {
            sources(&path, found)?;
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            found.push(path);
        }
    }
    Ok(())
}

/// The code a crate ships: every `.rs` file under its `src`, and its
/// `build.rs` if it has one, which runs at build time and so is as much a
/// part of the guard as its source.
fn crate_sources(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut found = Vec::new();
    sources(&dir.join("src"), &mut found)?;
    let build = dir.join("build.rs");
    if build.is_file() {
        found.push(build);
    }
    Ok(found)
}

impl Dependency {
    /// Take in `key = value` written about this dependency: a `package`,
    /// `path` or `workspace` key, or an inline table holding them.
    fn read(&mut self, key: &str, value: &str) {
        match key {
            "package" => self.package = unquote(value),
            "path" => self.path = unquote(value),
            "workspace" => self.workspace = value.trim() == "true",
            _ => {}
        }
        if let Some(table) = value.trim().strip_prefix('{') {
            for field in ["package", "path"] {
                if let Some(found) = inline(table, field) {
                    self.read(field, &format!("\"{found}\""));
                }
            }
            if inline_is_true(table, "workspace") {
                self.workspace = true;
            }
        }
    }
}
