//! Every recipe `just --list` shows has a one-line summary that reads well.
//!
//! just shows, beside each recipe, the comment line right above it. So that
//! line is the recipe's summary: it starts with a capital letter and ends with
//! a full stop. The details go in the comment lines above it.
//!
//! A recipe whose name starts with `_` is private: `just --list` leaves it
//! out, so it needs no summary. The test reads the `justfile` and runs no
//! `just`.

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    reason = "this test reads the repository's own files, which no guard may do"
)]

use std::fs;
use std::path::{Path, PathBuf};

/// Returns the repository's root, two folders above this crate.
fn root() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    root.canonicalize().unwrap_or(root)
}

/// Returns the name of the recipe `line` starts, if it starts one.
///
/// A recipe line is not indented and is not a comment. Its first word is the
/// name, and a `:` follows the name and its parameters. A variable's line,
/// `name := value`, starts no recipe.
fn recipe_name(line: &str) -> Option<&str> {
    if line.starts_with(char::is_whitespace) || line.starts_with('#') || line.contains(":=") {
        return None;
    }
    let line = line.strip_prefix('@').unwrap_or(line);
    let end = line
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
        .unwrap_or(line.len());
    let (name, rest) = line.split_at(end);
    let starts_well = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
    (starts_well && rest.contains(':')).then_some(name)
}

/// Returns each public recipe of `justfile`, with the summary `just --list`
/// shows.
///
/// The summary is the comment line right above the recipe, or `None`.
fn summaries(justfile: &str) -> Vec<(String, Option<String>)> {
    let lines: Vec<&str> = justfile.lines().collect();
    let mut found = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let Some(name) = recipe_name(line) else {
            continue;
        };
        if name.starts_with('_') {
            continue;
        }
        let summary = index
            .checked_sub(1)
            .and_then(|above| lines[above].strip_prefix('#'))
            .map(|text| text.trim().to_string());
        found.push((name.to_string(), summary));
    }
    found
}

/// Whether `summary` starts with a capital letter and ends with a full stop.
fn reads_well(summary: &str) -> bool {
    summary.starts_with(char::is_uppercase) && summary.ends_with('.')
}

#[test]
fn every_recipe_has_a_summary_with_a_capital_and_a_full_stop() -> Result<(), String> {
    let path = root().join("justfile");
    let justfile = fs::read_to_string(&path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let found = summaries(&justfile);
    assert!(
        found.len() > 10,
        "the justfile holds only {} public recipes: is it read right?",
        found.len()
    );
    let problems: Vec<String> = found
        .iter()
        .filter(|(_, summary)| !summary.as_deref().is_some_and(reads_well))
        .map(|(name, summary)| format!("{name}: {summary:?}"))
        .collect();
    assert!(
        problems.is_empty(),
        "the comment line right above each recipe is its `just --list` summary: one \
         line that starts with a capital letter and ends with a full stop. These do \
         not: {problems:?}"
    );
    Ok(())
}

#[test]
fn recipes_and_their_summaries_are_read() {
    let justfile = "\
# Details.
# The summary.
verify: lint
    cargo x

answer := \"1\"

# A detail only.

lint:
    cargo y
# Hidden.
_member crate:
    @true
# One with parameters.
fuzz target seconds=\"300\" *flags:
    cargo z
";
    assert_eq!(
        summaries(justfile),
        [
            ("verify".to_string(), Some("The summary.".to_string())),
            ("lint".to_string(), None),
            ("fuzz".to_string(), Some("One with parameters.".to_string())),
        ]
    );
    assert!(reads_well("The summary."));
    assert!(!reads_well("the summary."));
    assert!(!reads_well("The summary"));
    assert!(!reads_well("`cargo login`."));
}
