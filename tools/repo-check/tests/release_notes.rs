//! From 0.2.0 every release has its notes, `docs/releases/X.Y.Z.md`.
//!
//! The release workflow publishes the notes as the tag's release on GitHub,
//! once the crates are on crates.io. It refuses a tag without notes. Every
//! version CHANGELOG.md names from 0.2.0 on has its page. Every page is a
//! version the changelog names. And `release.yml` still refuses a tag with no
//! page, and still publishes it.

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    reason = "this test reads the repository's own files, which no guard may do"
)]

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// The first release that has notes.
const FIRST: (u64, u64, u64) = (0, 2, 0);

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Returns a file at the repository root, or a message saying which one is
/// missing.
fn read(relative: &str) -> Result<String, String> {
    let path = root().join(relative);
    fs::read_to_string(&path)
        .map_err(|e| format!("cannot read {relative} ({e}) at {}", path.display()))
}

/// Returns `X.Y.Z` as three numbers, or `None` for anything else.
fn version(text: &str) -> Option<(u64, u64, u64)> {
    let mut parts = text.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    parts.next().is_none().then_some((major, minor, patch))
}

/// Returns every version the changelog has a section for: `## X.Y.Z (date)`.
fn released(changelog: &str) -> Result<Vec<String>, String> {
    let mut versions = Vec::new();
    for line in changelog.lines() {
        let Some(heading) = line.strip_prefix("## ") else {
            continue;
        };
        if heading == "Unreleased" {
            continue;
        }
        let number = heading.split(' ').next().unwrap_or_default();
        if version(number).is_none() {
            return Err(format!(
                "CHANGELOG.md: `{line}` is neither `## Unreleased` nor `## X.Y.Z (date)`"
            ));
        }
        versions.push(number.to_owned());
    }
    Ok(versions)
}

/// Returns the version of every page in `docs/releases`.
fn pages() -> Result<BTreeSet<String>, String> {
    let folder = root().join("docs/releases");
    let entries =
        fs::read_dir(&folder).map_err(|e| format!("cannot read {} ({e})", folder.display()))?;
    let mut pages = BTreeSet::new();
    for entry in entries {
        let name = entry
            .map_err(|e| format!("cannot read {} ({e})", folder.display()))?
            .file_name();
        let name = name.to_string_lossy();
        let Some(number) = name.strip_suffix(".md").filter(|n| version(n).is_some()) else {
            return Err(format!(
                "docs/releases/{name} is not a release's notes, `X.Y.Z.md`"
            ));
        };
        pages.insert(number.to_owned());
    }
    Ok(pages)
}

#[test]
fn every_release_from_0_2_0_has_its_notes() -> Result<(), String> {
    let versions = released(&read("CHANGELOG.md")?)?;
    assert!(
        versions.iter().any(|v| version(v) == Some(FIRST)),
        "CHANGELOG.md has a section for 0.2.0: {versions:?}"
    );
    let pages = pages()?;
    let mut missing = Vec::new();
    for number in &versions {
        if version(number).is_some_and(|v| v >= FIRST) && !pages.contains(number) {
            missing.push(format!("docs/releases/{number}.md"));
        }
    }
    assert!(
        missing.is_empty(),
        "every release from 0.2.0 on has its notes; missing: {missing:?}"
    );
    let named: BTreeSet<&String> = versions.iter().collect();
    let strays: Vec<&String> = pages.iter().filter(|p| !named.contains(p)).collect();
    assert!(
        strays.is_empty(),
        "every page in docs/releases is a release CHANGELOG.md has a section for: {strays:?}"
    );
    Ok(())
}

#[test]
fn the_release_workflow_refuses_a_tag_with_no_notes_and_publishes_them() -> Result<(), String> {
    let workflow = read(".github/workflows/release.yml")?;
    for line in [
        "notes=\"docs/releases/${TAG#v}.md\"",
        "if [ ! -s \"$notes\" ]; then",
        "--title \"milo-guards $version\" --notes-file \"docs/releases/$version.md\"",
        "needs: publish",
        "contents: write",
    ] {
        assert!(
            workflow
                .lines()
                .any(|l| l.trim() == line || l.trim().ends_with(line)),
            "release.yml has `{line}`"
        );
    }
    // Only the notes job writes to the repository, never the one that holds
    // the crates.io token.
    assert_eq!(
        workflow
            .lines()
            .filter(|l| l.trim() == "contents: write")
            .count(),
        1,
        "one job of release.yml may write to the repository"
    );
    let publish = workflow
        .split("\n  publish:\n")
        .nth(1)
        .and_then(|rest| rest.split("\n  notes:\n").next())
        .ok_or("release.yml has a `publish` job followed by a `notes` job")?;
    assert!(
        !publish.contains("contents: write"),
        "the publish job holds the crates.io token and may not write to the repository"
    );
    Ok(())
}
