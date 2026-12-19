//! What each CI job runs, held to the recipes of the justfile.

use crate::reads_itself::setting_of;
use crate::workflow::{dependencies, fuzz_job, programs, read, runs, setting, systems, under_top};

#[test]
fn ci_runs_every_recipe_of_verify_with_timing_in_a_job_of_its_own() -> Result<(), String> {
    let verify = dependencies(&read("justfile")?, "verify")?;
    let workflow = read(".github/workflows/ci.yml")?;
    assert!(
        verify.iter().any(|recipe| recipe == "timing"),
        "`just verify` must run `timing` locally: {verify:?}"
    );
    let deterministic: Vec<&str> = verify
        .iter()
        .map(String::as_str)
        .filter(|recipe| *recipe != "timing")
        .collect();
    assert_eq!(
        runs(&workflow, "verify")?,
        [format!("just {}", deterministic.join(" "))],
        "the verify job of ci.yml must run every recipe of `just verify` but `timing`, in its order"
    );
    assert_eq!(
        setting(&workflow, "verify", &["name"])?,
        "verify",
        "release.yml asks for the check named `verify` before it publishes, and the ruleset requires it"
    );
    assert_eq!(
        runs(&workflow, "timing")?,
        ["just timing"],
        "the timing job of ci.yml must run `just timing` alone"
    );
    assert_eq!(
        setting(&workflow, "timing", &["name"])?,
        "timing",
        "the timing job's check is named `timing`"
    );
    Ok(())
}

/// Returns the comment right above the job `name` of `workflow`.
///
/// Its lines are joined by a space, without their `#`.
pub(crate) fn comment_above(workflow: &str, name: &str) -> Result<String, String> {
    let lines: Vec<&str> = workflow.lines().collect();
    let at = lines
        .iter()
        .position(|line| *line == format!("  {name}:"))
        .ok_or_else(|| format!("ci.yml has no job `{name}`"))?;
    let mut said: Vec<&str> = lines[..at]
        .iter()
        .rev()
        .map_while(|line| line.trim_start().strip_prefix('#'))
        .map(str::trim)
        .collect();
    said.reverse();
    Ok(said.join(" "))
}

#[test]
fn the_timing_job_is_described_as_a_required_check() -> Result<(), String> {
    // A guard that hangs on a crafted line is a vulnerability (SECURITY.md), so
    // the check that would catch one stops a merge.
    //
    // The workflow says so, and names the check the owner adds to the ruleset
    // on `main`.
    let comment = comment_above(&read(".github/workflows/ci.yml")?, "timing")?;
    assert!(
        comment.contains("Required: the ruleset on `main` requires its check, `timing`"),
        "the comment above the timing job of ci.yml must say it is required: {comment:?}"
    );
    assert!(
        !comment.to_lowercase().contains("advisory"),
        "the timing job is required, not advisory: {comment:?}"
    );
    Ok(())
}

#[test]
fn ci_runs_just_test_alone_on_windows_and_macos() -> Result<(), String> {
    let justfile = read("justfile")?;
    let workflow = read(".github/workflows/ci.yml")?;
    assert!(
        dependencies(&justfile, "test")?.is_empty(),
        "`just test` runs its own command, not other recipes"
    );
    assert_eq!(
        runs(&workflow, "test")?,
        ["just test"],
        "the test job of ci.yml must run `just test` alone"
    );
    // CONTRIBUTING.md names its checks, for the ruleset to require later.
    assert_eq!(
        setting(&workflow, "test", &["name"])?,
        "test (${{ matrix.os }})",
        "the test job's checks are named `test (<system>)`"
    );
    assert_eq!(
        setting(&workflow, "test", &["runs-on"])?,
        "${{ matrix.os }}",
        "the test job of ci.yml must run on each system of its matrix"
    );
    assert_eq!(
        systems(&workflow, "test")?,
        ["windows-latest", "macos-latest"],
        "the test job of ci.yml must run on Windows and on macOS"
    );
    Ok(())
}

#[test]
fn ci_runs_just_grammars_alone_outside_the_gate() -> Result<(), String> {
    let justfile = read("justfile")?;
    let workflow = read(".github/workflows/ci.yml")?;
    // It takes the tool's flags, and depends on no other recipe.
    assert!(
        justfile.lines().any(|line| line == "grammars *flags:"),
        "the justfile has the recipe `grammars *flags:`, which runs its own commands"
    );
    for recipe in ["verify", "test"] {
        assert!(
            !dependencies(&justfile, recipe)?
                .iter()
                .any(|r| r == "grammars"),
            "`just {recipe}` must not run `grammars`: it starts the real shells"
        );
    }
    assert_eq!(
        runs(&workflow, "grammars")?,
        ["just grammars --require bash --entries"],
        "the grammars job of ci.yml must run `just grammars` alone, bash required and \
         PowerShell not run"
    );
    assert_eq!(
        setting(&workflow, "grammars", &["name"])?,
        "grammars",
        "the grammars job's check is named `grammars`"
    );
    assert_eq!(
        setting(&workflow, "grammars", &["runs-on"])?,
        "ubuntu-latest",
        "the grammars job runs on Linux, where bash and pwsh come with the runner"
    );
    Ok(())
}

#[test]
fn ci_runs_just_typos_alone_outside_the_gate() -> Result<(), String> {
    let justfile = read("justfile")?;
    let workflow = read(".github/workflows/ci.yml")?;
    assert!(
        justfile.lines().any(|line| line == "typos:"),
        "the justfile has the recipe `typos:`, which runs its own command"
    );
    assert!(
        dependencies(&justfile, "typos")?.is_empty(),
        "`just typos` runs its own command, not other recipes"
    );
    for recipe in ["verify", "test"] {
        assert!(
            !dependencies(&justfile, recipe)?
                .iter()
                .any(|r| r == "typos"),
            "`just {recipe}` must not run `typos`: it needs typos-cli, which the gate does not"
        );
    }
    assert_eq!(
        runs(&workflow, "typos")?,
        ["just typos"],
        "the typos job of ci.yml must run `just typos` alone"
    );
    assert_eq!(
        setting(&workflow, "typos", &["name"])?,
        "typos",
        "the typos job's check is named `typos`"
    );
    assert_eq!(
        setting(&workflow, "typos", &["runs-on"])?,
        "ubuntu-latest",
        "the typos job runs on Linux"
    );
    assert_eq!(
        setting(
            &workflow,
            "typos",
            &["steps", "-", "with", "persist-credentials"]
        )?,
        "false",
        "the typos job keeps no credentials in its checkout"
    );
    assert_eq!(
        setting(&workflow, "typos", &["permissions", "contents"])?,
        "read",
        "the typos job may only read the repository"
    );
    let tool = setting(&workflow, "typos", &["steps", "-", "with", "tool"])?;
    assert!(
        tool.strip_prefix("typos-cli@").is_some_and(full_version),
        "the typos job installs `{tool}`, not typos-cli@MAJOR.MINOR.PATCH"
    );
    Ok(())
}

#[test]
fn ci_runs_just_oldest_rust_alone_on_linux() -> Result<(), String> {
    let justfile = read("justfile")?;
    let workflow = read(".github/workflows/ci.yml")?;
    assert!(
        dependencies(&justfile, "oldest-rust")?.is_empty(),
        "`just oldest-rust` runs its own commands, not other recipes"
    );
    assert!(
        !dependencies(&justfile, "verify")?
            .iter()
            .any(|recipe| recipe == "oldest-rust"),
        "`just verify` runs with the pinned Rust alone, so it does not run `oldest-rust`"
    );
    assert_eq!(
        runs(&workflow, "oldest-rust")?,
        ["just oldest-rust"],
        "the oldest-rust job of ci.yml must run `just oldest-rust` alone"
    );
    assert_eq!(
        setting(&workflow, "oldest-rust", &["name"])?,
        "oldest-rust",
        "the oldest-rust job's check is named `oldest-rust`"
    );
    assert_eq!(
        setting(&workflow, "oldest-rust", &["runs-on"])?,
        "ubuntu-latest",
        "the oldest-rust job of ci.yml runs on Linux"
    );
    Ok(())
}

/// The recipes that need the network, each run by the CI job of its name.
///
/// Their answer depends on the advisory database and on crates.io, which change
/// without a commit here. So `just verify` runs neither.
pub(crate) const NETWORK: [&str; 2] = ["advisories", "semver"];

#[test]
fn ci_runs_each_recipe_that_needs_the_network_alone_in_a_job_of_its_own() -> Result<(), String> {
    let justfile = read("justfile")?;
    let workflow = read(".github/workflows/ci.yml")?;
    let verify = dependencies(&justfile, "verify")?;
    for recipe in NETWORK {
        assert!(
            dependencies(&justfile, recipe)?.is_empty(),
            "`just {recipe}` runs its own command, not other recipes"
        );
        assert!(
            !verify.iter().any(|name| name == recipe),
            "`just verify` reads no network, so it does not run `{recipe}`"
        );
        assert_eq!(
            runs(&workflow, recipe)?,
            [format!("just {recipe}")],
            "the {recipe} job of ci.yml must run `just {recipe}` alone"
        );
        assert_eq!(
            setting(&workflow, recipe, &["name"])?,
            recipe,
            "the {recipe} job's check is named `{recipe}`"
        );
        assert_eq!(
            setting(&workflow, recipe, &["runs-on"])?,
            "ubuntu-latest",
            "the {recipe} job of ci.yml runs on Linux"
        );
    }
    Ok(())
}

/// Returns the value of the justfile variable `name` (`name := "value"`),
/// unquoted.
pub(crate) fn variable(justfile: &str, name: &str) -> Result<String, String> {
    let head = format!("{name} := ");
    justfile
        .lines()
        .find_map(|line| line.strip_prefix(&head))
        .map(|rest| rest.trim().trim_matches('"').to_string())
        .ok_or_else(|| format!("the justfile has no variable `{name} := \"…\"`"))
}

/// Returns the text of the section `## title` of a changelog.
///
/// The section runs up to the next `## `.
///
/// It is empty when the changelog has no such section.
pub(crate) fn section<'a>(changelog: &'a str, title: &str) -> Vec<&'a str> {
    let head = format!("## {title}");
    changelog
        .lines()
        .skip_while(|line| line.trim_end() != head)
        .skip(1)
        .take_while(|line| !line.starts_with("## "))
        .filter(|line| !line.trim().is_empty())
        .collect()
}

#[test]
fn the_semver_job_reads_the_next_bump_with_the_checker_contributing_installs() -> Result<(), String>
{
    let justfile = read("justfile")?;
    let bump = variable(&justfile, "next_bump")?;
    assert!(
        bump.is_empty() || bump == "minor",
        "`next_bump` in the justfile is empty or `minor`, not `{bump}`"
    );
    let changelog = read("CHANGELOG.md")?;
    assert!(
        bump.is_empty() || !section(&changelog, "Unreleased").is_empty(),
        "`next_bump` is `minor` while CHANGELOG.md's Unreleased section is empty: a release's \
         commit, which moves that section under its version, empties `next_bump` too, so the \
         version it bumps to is what `just semver` reads"
    );
    let workflow = read(".github/workflows/ci.yml")?;
    assert_eq!(
        setting(
            &workflow,
            "semver",
            &["steps", "-", "with", "persist-credentials"]
        )?,
        "false",
        "the semver job keeps no credentials in its checkout"
    );
    assert_eq!(
        setting(&workflow, "semver", &["permissions", "contents"])?,
        "read",
        "the semver job may only read the repository"
    );
    let tool = setting(&workflow, "semver", &["steps", "-", "with", "tool"])?;
    let version = tool
        .strip_prefix("cargo-semver-checks@")
        .filter(|version| full_version(version))
        .ok_or_else(|| {
            format!("the semver job installs `{tool}`, not cargo-semver-checks@MAJOR.MINOR.PATCH")
        })?;
    assert_eq!(
        installed(&read("CONTRIBUTING.md")?, "cargo-semver-checks"),
        [version],
        "CONTRIBUTING.md installs cargo-semver-checks once, at {version}, the version the semver \
         job does"
    );
    Ok(())
}

#[test]
fn the_fuzz_workflow_runs_just_fuzz_for_each_target_weekly() -> Result<(), String> {
    let justfile = read("justfile")?;
    let workflow = read(".github/workflows/fuzz.yml")?;
    assert!(
        justfile
            .lines()
            .any(|line| line == "fuzz target seconds=\"300\" *flags:"),
        "the justfile has the recipe `fuzz target seconds=\"300\" *flags:`, which runs its own \
         commands"
    );
    for recipe in ["verify", "test"] {
        assert!(
            !dependencies(&justfile, recipe)?.iter().any(|r| r == "fuzz"),
            "`just {recipe}` must not run `fuzz`: it needs a nightly Rust and cargo-fuzz"
        );
    }
    // Weekly and by hand, never on a push or a pull request.
    assert_eq!(
        under_top(&workflow, "on"),
        ["schedule", "workflow_dispatch"],
        "fuzz.yml runs on a schedule and by hand alone"
    );
    let entries = fuzz_job(&workflow, "fuzz")?;
    let found: Vec<&str> = entries
        .iter()
        .filter(|entry| entry.at(&["steps", "-", "run"]))
        .map(|entry| entry.value.as_str())
        .collect();
    assert_eq!(
        found,
        ["just fuzz ${{ matrix.target }} 300"],
        "the fuzz job runs `just fuzz` alone, on its target, for five minutes"
    );
    assert_eq!(
        setting_of(&entries, &["name"]),
        Some("fuzz (${{ matrix.target }})"),
        "the fuzz job's checks are named `fuzz (<target>)`"
    );
    assert_eq!(
        setting_of(&entries, &["runs-on"]),
        Some("ubuntu-latest"),
        "the fuzz job runs on Linux"
    );
    // Every target of the tool, and only those, each in a job of its own.
    let manifest = read("tools/fuzz/Cargo.toml")?;
    let targets: Vec<String> = programs(&manifest)
        .into_iter()
        .filter(|name| name != "fuzz")
        .collect();
    assert!(targets.len() >= 9, "the fuzz targets: {targets:?}");
    let matrix = {
        let list = setting_of(&entries, &["strategy", "matrix", "target"]).unwrap_or_default();
        list.trim_matches(['[', ']'])
            .split(',')
            .map(|item| item.trim().to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        matrix, targets,
        "the fuzz job runs every target of tools/fuzz/Cargo.toml, in its order"
    );
    // What a failed run found is kept as an artifact of the run, never
    // printed: the folder the runner keeps it in.
    assert_eq!(
        setting_of(&entries, &["steps", "-", "with", "path"]),
        Some("target/fuzz/found/${{ matrix.target }}"),
        "the fuzz job keeps the folder the runner keeps what it found in"
    );
    Ok(())
}

/// Whether `version` is a full version, `MAJOR.MINOR.PATCH`, and nothing
/// else.
pub(crate) fn full_version(version: &str) -> bool {
    let parts: Vec<&str> = version.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

/// Returns every version `doc` installs `tool` at, as `cargo install --locked
/// tool@VERSION`.
///
/// The version is read to the white space or the end of the line after it.
pub(crate) fn installed<'a>(doc: &'a str, tool: &str) -> Vec<&'a str> {
    let head = format!("cargo install --locked {tool}@");
    doc.lines()
        .flat_map(|line| line.match_indices(&head).map(move |(at, _)| &line[at..]))
        .map(|rest| {
            let version = &rest[head.len()..];
            version
                .split_once(char::is_whitespace)
                .map_or(version, |(version, _)| version)
        })
        .collect()
}
