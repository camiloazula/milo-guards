//! Tests `effect_paths`: the absolute paths a reads-only line reads.
//!
//! It comes from the same reading as `effect`. Each row names the list for a
//! line. A line that does not only read has none. Every case of every case file
//! is also held to agree with `effect` (see `common::path_disagreement`). The
//! effect of the lines here that only that checks is in
//! `tests/cases/paths.cases`.

#[path = "../common/mod.rs"]
mod common;

use std::path::PathBuf;

use milo_guards_shell::{effect_paths, Paths, Shell};

mod listed;
mod walks;

/// Returns the places `effect_paths` lists for a line, each once, whatever way it is
/// read.
fn places(line: &str, shell: Shell, paths: &Paths) -> Option<Vec<PathBuf>> {
    let mut places: Vec<PathBuf> = effect_paths(line, shell, paths)?
        .into_iter()
        .map(|read| read.path)
        .collect();
    // By the text, not by `Path`'s own equality, which on Windows takes `\`
    // for `/` and would merge `a\b` and `a/b`, two places in a POSIX line.
    places.dedup_by(|a, b| a.as_os_str() == b.as_os_str());
    Some(places)
}

/// Checks the paths of each row, or none, against what the row says.
///
/// The rows that differ are named together.
fn check(shell: Shell, paths: &Paths, rows: &[(&str, Option<&[&str]>)]) {
    let wrong: Vec<String> = rows
        .iter()
        .filter_map(|(line, want)| {
            let want = want.map(|paths| paths.iter().map(PathBuf::from).collect::<Vec<_>>());
            let got = places(line, shell, paths);
            (got != want).then(|| format!("{line}\n    want {want:?}\n    got  {got:?}"))
        })
        .collect();
    assert!(
        wrong.is_empty(),
        "{} rows wrong:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

const ROOT: &str = "/home/me/work/repo";
