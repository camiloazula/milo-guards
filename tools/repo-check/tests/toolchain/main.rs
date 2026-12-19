//! Checks that each of three Rust versions is named the same everywhere.
//!
//! Each is named in several places.
//!
//! The pinned toolchain is `channel` in rust-toolchain.toml. The gate and CI
//! build with it. Each workflow that installs Rust names it in its
//! `RUSTUP_TOOLCHAIN` variable, and in the `toolchain:` input of each Rust
//! install step. Every workflow in `.github/workflows` is read.
//!
//! It is the one toolchain file of the workspace but the fuzz tool's. No other
//! is in a folder rustup reads one in when cargo runs here. Those folders are
//! the root, the workspace's members and excluded folders, and the folders
//! between.
//!
//! The fuzz tool's file, `tools/fuzz/rust-toolchain.toml`, names the nightly
//! cargo-fuzz builds the fuzz targets with. It names it by its date
//! (`nightly-YYYY-MM-DD`), never a moving `nightly`. Nothing of the workspace
//! builds with it. The `fuzz` job of fuzz.yml installs it beside the pinned
//! one, in one install step of its own, and overrides nothing. The runner names
//! it to the cargo-fuzz it starts. No other job installs it.
//!
//! The oldest Rust the crates support is `rust-version` in Cargo.toml, which
//! every crate inherits. It is at most the pinned one. The `oldest-rust` job of
//! ci.yml installs it, and overrides `RUSTUP_TOOLCHAIN` with it, alone in its
//! own `env:`. No other job overrides the toolchain.
//!
//! A workflow is read line by line, keys as the `ci_jobs` test reads them.
//! Every line but a comment and a `name:` is read for what could pick a Rust,
//! whether a key reads it or not:
//! - `RUSTUP_TOOLCHAIN` or a `toolchain` anywhere but in the keys above;
//! - `cargo +…` and `rustc +…`, with white space and joined lines made one;
//! - `rustup`, but to add a component or a target, or to show the toolchain.
//!
//! The justfile names the oldest Rust in `oldest_rust`, which its `oldest-rust`
//! recipe builds and tests with. The README says the crates declare it, and
//! CONTRIBUTING.md says how to install it. clippy.toml names no `msrv`, so
//! clippy reads `rust-version` too.

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    reason = "this test reads the repository's own files, which no guard may do"
)]

use std::fs;
use std::path::Path;

mod pinned_and_oldest;
mod toolchain_files;
mod workflow_checks;
mod workflow_lines;

use self::toolchain_files::workspace_folders;
use self::toolchain_files::workspace_list;
use self::workflow_lines::Key;

/// The workflow that holds the job for the oldest supported Rust.
const CI: &str = ".github/workflows/ci.yml";

/// That job, the one that installs another Rust than the pinned one for the
/// workspace.
const OLDEST_JOB: &str = "oldest-rust";

/// The workflow that fuzzes the guards.
const FUZZ: &str = ".github/workflows/fuzz.yml";

/// Its job, which installs the fuzzing nightly beside the pinned Rust.
const FUZZ_JOB: &str = "fuzz";

/// The fuzz tool's toolchain file, which names the fuzzing nightly.
const FUZZ_TOOLCHAIN: &str = "tools/fuzz/rust-toolchain.toml";

/// The fuzzing nightly the samples below name.
const NIGHTLY: &str = "nightly-2026-11-10";

/// Returns the fuzzing nightly: the channel of the fuzz tool's toolchain file.
///
/// It is a nightly named by its date.
fn nightly() -> Result<String, String> {
    let nightly = value(&read(FUZZ_TOOLCHAIN)?, "channel", FUZZ_TOOLCHAIN)?;
    dated(&nightly)?;
    Ok(nightly)
}

/// Whether `channel` is a nightly named by a date, or why not.
///
/// An example is `nightly-2026-11-10`. The moving `nightly` never is.
fn dated(channel: &str) -> Result<(), String> {
    let refused = || {
        format!(
            "{FUZZ_TOOLCHAIN} names `{channel}`: the fuzzing nightly is named by its date, \
             `nightly-YYYY-MM-DD`, so every run builds with the same one"
        )
    };
    let date = channel.strip_prefix("nightly-").ok_or_else(refused)?;
    let parts: Vec<&str> = date.split('-').collect();
    let [year, month, day] = parts[..] else {
        return Err(refused());
    };
    let digits = |part: &str, len: usize| {
        (part.len() == len && part.bytes().all(|b| b.is_ascii_digit()))
            .then(|| part.parse::<u32>().ok())
            .flatten()
    };
    match (digits(year, 4), digits(month, 2), digits(day, 2)) {
        (Some(year), Some(month), Some(day))
            if year >= 2015 && (1..=12).contains(&month) && (1..=31).contains(&day) =>
        {
            Ok(())
        }
        _ => Err(refused()),
    }
}

/// The lines of the justfile's recipe of the same name, as written.
///
/// First what a caller builds: default features, and the shell guard without
/// them. Then the tests: every feature, and the shell guard's test without
/// `inline`.
const OLDEST_RECIPE: [&str; 4] = [
    "cargo +{{oldest_rust}} build --workspace --locked",
    "cargo +{{oldest_rust}} build -p milo-guards-shell --no-default-features --locked",
    "cargo +{{oldest_rust}} test --workspace --all-features --locked",
    "cargo +{{oldest_rust}} test -p milo-guards-shell --no-default-features --test inline_off --locked",
];

/// Returns every workflow of the repository, by its path from the root.
fn workflows() -> Result<Vec<String>, String> {
    files(".github/workflows", &["yml", "yaml"])
}

/// Returns the files in `folder` (from the root) with one of `extensions`,
/// sorted.
fn files(folder: &str, extensions: &[&str]) -> Result<Vec<String>, String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(folder);
    let entries =
        fs::read_dir(&path).map_err(|e| format!("cannot list {}: {e}", path.display()))?;
    let mut found = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("cannot list {}: {e}", path.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let extension = Path::new(&name).extension().and_then(|e| e.to_str());
        if extension.is_some_and(|e| extensions.contains(&e)) {
            found.push(format!("{folder}/{name}"));
        }
    }
    found.sort();
    Ok(found)
}

/// Returns every crate of the workspace, by its folder from the root.
///
/// These are the members Cargo.toml names, each a folder that holds a
/// `Cargo.toml`.
fn crates() -> Result<Vec<String>, String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut found = Vec::new();
    for pattern in workspace_list(&read("Cargo.toml")?, "members") {
        for folder in workspace_folders(&root, &pattern)? {
            if fs::symlink_metadata(root.join(&folder).join("Cargo.toml")).is_ok() {
                found.push(folder);
            }
        }
    }
    found.sort();
    Ok(found)
}

/// Returns a file at the repository root, or a message saying which one is
/// missing.
fn read(relative: &str) -> Result<String, String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(relative);
    fs::read_to_string(&path).map_err(|e| {
        format!(
            "cannot read {relative} ({e}): the Rust version is pinned there, so the file must exist at {}",
            path.display()
        )
    })
}

/// Returns the quoted value of every `key = "value"` or `key: "value"` in
/// `text`.
///
/// Only lines that start with `key` are read, in order.
fn values(text: &str, key: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| line.trim().strip_prefix(key))
        .filter_map(|rest| rest.trim_start().strip_prefix(['=', ':']))
        .filter_map(|rest| rest.split('#').next())
        .map(|rest| rest.trim().trim_matches('"').to_string())
        .filter(|value| !value.is_empty())
        .collect()
}

/// Returns the first of those, or a message saying the file has none.
fn value(text: &str, key: &str, file: &str) -> Result<String, String> {
    values(text, key)
        .into_iter()
        .next()
        .ok_or_else(|| format!("{file} has no line `{key} = \"…\"`"))
}

/// Returns the major and minor version, such as `1.99` for `1.99.1`.
fn major_minor(version: &str) -> String {
    version.split('.').take(2).collect::<Vec<_>>().join(".")
}

/// Returns the `parts` numbers of `version`, such as `[1, 99, 1]` for `1.99.1`.
fn numbers(version: &str, parts: usize, what: &str) -> Result<Vec<u32>, String> {
    let numbers: Vec<u32> = version
        .split('.')
        .map(str::parse)
        .collect::<Result<_, _>>()
        .map_err(|_| format!("{what} is `{version}`, which is not a version"))?;
    if numbers.len() == parts {
        Ok(numbers)
    } else {
        Err(format!(
            "{what} is `{version}`: it is written with {parts} numbers"
        ))
    }
}

/// Returns the pinned toolchain, a full version (major.minor.patch).
fn pinned() -> Result<String, String> {
    let pinned = value(
        &read("rust-toolchain.toml")?,
        "channel",
        "rust-toolchain.toml",
    )?;
    numbers(
        &pinned,
        3,
        "the channel rust-toolchain.toml pins (a full version, not a moving channel)",
    )?;
    Ok(pinned)
}

/// Returns the oldest supported Rust, `rust-version` in Cargo.toml, as
/// major.minor.
///
/// Cargo reads it so, and every copy of it is spelled the same.
fn oldest() -> Result<String, String> {
    let oldest = value(&read("Cargo.toml")?, "rust-version", "Cargo.toml")?;
    numbers(&oldest, 2, "rust-version in Cargo.toml (major.minor)")?;
    Ok(oldest)
}

impl Key {
    /// Returns the job it is in, if it is in one.
    fn job(&self) -> Option<&str> {
        match self.above.as_slice() {
            [jobs, job, ..] if jobs == "jobs" => Some(job),
            _ => None,
        }
    }

    /// Whether the keys above it are `path`.
    fn under(&self, path: &[&str]) -> bool {
        self.above.len() == path.len() && self.above.iter().zip(path).all(|(a, b)| a == b)
    }
}
