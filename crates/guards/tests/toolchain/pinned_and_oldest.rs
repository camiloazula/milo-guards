//! The pinned and the oldest supported Rust, as the justfile and the docs name them.

use crate::workflow_lines::{check_workflow, install_steps};
use crate::{
    crates, major_minor, nightly, numbers, oldest, pinned, read, values, workflows, CI, FUZZ,
    OLDEST_JOB, OLDEST_RECIPE,
};
use std::path::Path;

/// The value of the justfile variable `name` (`name := "value"`).
pub(crate) fn just_variable(justfile: &str, name: &str) -> Result<String, String> {
    let head = format!("{name} := ");
    justfile
        .lines()
        .find_map(|line| line.strip_prefix(&head))
        .map(|rest| rest.trim().trim_matches('"').to_string())
        .ok_or_else(|| format!("the justfile has no variable `{name} := \"…\"`"))
}

/// The command lines of the justfile recipe `recipe`, trimmed.
pub(crate) fn recipe_lines(justfile: &str, recipe: &str) -> Result<Vec<String>, String> {
    let head = format!("{recipe}:");
    let mut lines = justfile.lines();
    lines
        .by_ref()
        .find(|line| line.starts_with(&head))
        .ok_or_else(|| format!("the justfile has no recipe `{recipe}`"))?;
    Ok(lines
        .take_while(|line| line.starts_with([' ', '\t']))
        .map(|line| line.trim().to_string())
        .collect())
}

/// Every version a text names as `Rust 1.N` or `Rust 1.N.M`, in order.
pub(crate) fn rusts_named(text: &str) -> Vec<String> {
    text.match_indices("Rust ")
        .filter_map(|(at, word)| {
            let rest = &text[at + word.len()..];
            let version: String = rest
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            let version = version.trim_end_matches('.');
            (version.contains('.') && version.starts_with(|c: char| c.is_ascii_digit()))
                .then(|| version.to_string())
        })
        .collect()
}

#[test]
fn the_oldest_supported_rust_is_at_most_the_pinned_one() -> Result<(), String> {
    let pinned = pinned()?;
    let oldest = oldest()?;
    let pinned_release = numbers(&major_minor(&pinned), 2, "the pinned release")?;
    let oldest_release = numbers(&oldest, 2, "rust-version")?;
    assert!(
        oldest_release <= pinned_release,
        "rust-version in Cargo.toml (`{oldest}`) is above the pinned toolchain (`{pinned}`): \
         the gate would build with a Rust the crates do not support"
    );
    Ok(())
}

#[test]
fn every_crate_inherits_rust_version_from_the_workspace() -> Result<(), String> {
    let crates = crates()?;
    assert!(crates.len() >= 2, "the workspace's crates: {crates:?}");
    for folder in crates {
        let file = format!("{folder}/Cargo.toml");
        let manifest = read(&file)?;
        let lines: Vec<&str> = manifest
            .lines()
            .filter(|line| line.trim_start().starts_with("rust-version"))
            .map(str::trim)
            .collect();
        assert_eq!(
            lines,
            ["rust-version.workspace = true"],
            "{file} takes rust-version from the workspace, and names none of its own"
        );
    }
    Ok(())
}

#[test]
fn every_workflow_installs_the_pinned_rust_but_the_oldest_rust_job() -> Result<(), String> {
    let pinned = pinned()?;
    let oldest = oldest()?;
    let nightly = nightly()?;
    let workflows = workflows()?;
    for held in [CI, FUZZ] {
        assert!(
            workflows.iter().any(|file| file == held),
            "{held} is read: {workflows:?}"
        );
    }
    let mut installing = 0;
    for file in workflows {
        let workflow = read(&file)?;
        if install_steps(&workflow) > 0 {
            installing += 1;
        }
        check_workflow(&file, &workflow, &pinned, &oldest, &nightly)?;
    }
    assert!(installing >= 2, "ci.yml and release.yml both install Rust");
    Ok(())
}

#[test]
fn the_justfile_builds_and_tests_with_the_oldest_supported_rust() -> Result<(), String> {
    let oldest = oldest()?;
    let justfile = read("justfile")?;
    assert_eq!(
        just_variable(&justfile, "oldest_rust")?,
        oldest,
        "`oldest_rust` in the justfile must be rust-version in Cargo.toml"
    );
    assert_eq!(
        recipe_lines(&justfile, OLDEST_JOB)?,
        OLDEST_RECIPE,
        "`just {OLDEST_JOB}` builds and tests the workspace with `oldest_rust`"
    );
    Ok(())
}

#[test]
fn the_docs_name_the_oldest_supported_rust() -> Result<(), String> {
    let pinned = pinned()?;
    let oldest = oldest()?;
    let readme = read("README.md")?;
    assert!(
        readme.contains(&format!("The crates declare Rust {oldest}")),
        "README.md says the crates declare Rust {oldest}, rust-version in Cargo.toml"
    );
    let contributing = read("CONTRIBUTING.md")?;
    assert!(
        contributing.contains(&format!(
            "rustup toolchain install {oldest} --profile minimal"
        )),
        "CONTRIBUTING.md says how to install Rust {oldest} for `just {OLDEST_JOB}`"
    );
    let mut docs = vec!["README.md".to_string(), "CONTRIBUTING.md".to_string()];
    for folder in crates()? {
        let readme = format!("{folder}/README.md");
        if Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(&readme)
            .is_file()
        {
            docs.push(readme);
        }
    }
    for doc in docs {
        for named in rusts_named(&read(&doc)?) {
            assert!(
                named == oldest || named == pinned,
                "{doc} names Rust {named}: the Rust a doc names is the oldest supported, \
                 `{oldest}`, or the pinned one, `{pinned}`"
            );
        }
    }
    let clippy = read("clippy.toml")?;
    assert!(
        values(&clippy, "msrv").is_empty(),
        "clippy.toml names no `msrv`: clippy reads rust-version in Cargo.toml, the one place it is named"
    );
    Ok(())
}
