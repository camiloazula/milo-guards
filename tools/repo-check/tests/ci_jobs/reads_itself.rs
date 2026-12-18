//! The reading of a job, a variable and a version checked on samples.

use crate::jobs::{full_version, installed, section, variable};
use crate::workflow::{fuzz_job, job, matrix, programs, runs, setting, systems, under_top, Entry};

#[test]
fn a_variable_and_a_section_are_read_from_their_lines() -> Result<(), String> {
    let justfile = "x := \"1\"\nnext_bump := \"\"\nlast := \"minor\"\n";
    assert_eq!(variable(justfile, "next_bump")?, "");
    assert_eq!(variable(justfile, "last")?, "minor");
    assert!(variable(justfile, "next").is_err());
    let changelog = "# Changelog\n\nIntro.\n\n## Unreleased\n\n## 0.1.4 (2026-11-22)\n\nA patch.\n";
    assert!(section(changelog, "Unreleased").is_empty());
    assert_eq!(section(changelog, "0.1.4 (2026-11-22)"), ["A patch."]);
    assert!(section(changelog, "0.1.3").is_empty());
    let open = changelog.replace("## Unreleased\n", "## Unreleased\n\nA change.\n");
    assert_eq!(section(&open, "Unreleased"), ["A change."]);
    Ok(())
}

#[test]
fn a_tool_version_is_read_whole_and_full() {
    assert!(full_version("0.51.0"));
    for partial in [
        "", "0", "0.5", "0.51.", "0.51.0.1", "0.51.x", "v0.51.0", "0.51.0 ",
    ] {
        assert!(
            !full_version(partial),
            "{partial:?} is read as a full version"
        );
    }
    let doc =
        "```sh\ncargo install --locked t@0.51.0   # for x\ncargo install --locked t@0.51.01\n\
               cargo install --locked t@\ncargo install --locked other@1.0.0\n```\n";
    assert_eq!(installed(doc, "t"), ["0.51.0", "0.51.01", ""]);
    assert_eq!(installed(doc, "other"), ["1.0.0"]);
    assert!(installed(doc, "none").is_empty());
}

/// Returns the value at `path` among `entries`.
pub(crate) fn setting_of<'a>(entries: &'a [Entry], path: &[&str]) -> Option<&'a str> {
    entries
        .iter()
        .find(|entry| entry.at(path))
        .map(|entry| entry.value.as_str())
}

/// A fuzz job as fuzz.yml writes it.
pub(crate) const FUZZ_SAMPLE: &str = "\
on:
  schedule:
    - cron: \"17 4 * * 1\"
  workflow_dispatch:
jobs:
  fuzz:
    strategy:
      matrix:
        target: [a, b]
    steps:
      - uses: x@sha
      - run: just fuzz ${{ matrix.target }} 300
      - name: Keep
        if: ${{ failure() }}
        uses: actions/upload-artifact@sha # v4
        with:
          path: target/fuzz/found/${{ matrix.target }}
";

#[test]
fn the_fuzz_job_keeps_what_it_found_in_its_last_step_alone() -> Result<(), String> {
    assert_eq!(
        under_top(FUZZ_SAMPLE, "on"),
        ["schedule", "workflow_dispatch"]
    );
    let entries = fuzz_job(FUZZ_SAMPLE, "fuzz")?;
    assert_eq!(
        setting_of(&entries, &["strategy", "matrix", "target"]),
        Some("[a, b]")
    );
    let unkept = FUZZ_SAMPLE.replacen("        if: ${{ failure() }}\n", "", 1);
    assert_eq!(matrix(&unkept, "fuzz", "target")?, ["a", "b"]);
    assert!(entries.iter().any(|entry| entry.at(&["steps", "-", "if"])));
    // Elsewhere an `if:` is still refused, in this job and in the others.
    assert!(
        job(FUZZ_SAMPLE, "fuzz").is_err(),
        "an `if:` in a job held by `job`"
    );
    let forms = [
        (
            "on the run",
            FUZZ_SAMPLE.replacen(
                "      - run: just fuzz ${{ matrix.target }} 300\n",
                "      - run: just fuzz ${{ matrix.target }} 300\n        if: ${{ failure() }}\n",
                1,
            ),
        ),
        (
            "another condition",
            FUZZ_SAMPLE.replacen("if: ${{ failure() }}", "if: ${{ always() }}", 1),
        ),
        (
            "on the job",
            FUZZ_SAMPLE.replacen(
                "    strategy:\n",
                "    if: ${{ failure() }}\n    strategy:\n",
                1,
            ),
        ),
        (
            "on a step that is not the last",
            FUZZ_SAMPLE.replacen(
                "      - uses: x@sha\n",
                "      - uses: actions/upload-artifact@sha\n        if: ${{ failure() }}\n",
                1,
            ),
        ),
        (
            "on a step that runs",
            FUZZ_SAMPLE.replacen(
                "        uses: actions/upload-artifact@sha # v4\n",
                "        run: just x\n",
                1,
            ),
        ),
    ];
    for (what, workflow) in forms {
        assert_ne!(workflow, FUZZ_SAMPLE, "{what}: the form was not put in");
        assert!(fuzz_job(&workflow, "fuzz").is_err(), "{what} is read");
    }
    let manifest = "[package]\nname = \"fuzz\"\n[[bin]]\nname = \"fuzz\"\npath = \"a\"\n\n[[bin]]\nname = \"x\"\n[dependencies]\nname = \"no\"\n";
    assert_eq!(programs(manifest), ["fuzz", "x"]);
    Ok(())
}

/// A workflow with two jobs, the first as ci.yml writes its `test` job.
pub(crate) const SAMPLE: &str = "\
env:
  test: x
jobs:
  test:
    name: test (${{ matrix.os }})
    strategy:
      fail-fast: false
      matrix:
        # The systems.
        os: [a, b]
    runs-on: ${{ matrix.os }}
    steps:
      - uses: x@sha # v1
        with:
          key: \"k-${{ vars.K || '1' }}\"
  # A comment two spaces in does not end the job.
      - run: just test
        timeout-minutes: 5

  other:
    steps:
      - run: just other
";

#[test]
fn a_job_is_read_from_its_own_lines() -> Result<(), String> {
    assert_eq!(runs(SAMPLE, "test")?, ["just test"]);
    assert_eq!(runs(SAMPLE, "other")?, ["just other"]);
    assert_eq!(
        setting(SAMPLE, "test", &["name"])?,
        "test (${{ matrix.os }})"
    );
    assert_eq!(setting(SAMPLE, "test", &["runs-on"])?, "${{ matrix.os }}");
    assert_eq!(
        setting(SAMPLE, "test", &["steps", "-", "with", "key"])?,
        "k-${{ vars.K || '1' }}"
    );
    assert_eq!(systems(SAMPLE, "test")?, ["a", "b"]);
    assert!(runs(SAMPLE, "gone").is_err(), "a job removed is missed");
    assert!(systems(SAMPLE, "other").is_err(), "a job with no matrix");
    let one = SAMPLE.replace("[a, b]", "a");
    assert!(systems(&one, "test").is_err(), "a system not in a list");
    // Comments after `jobs:` and a job's head, and steps not indented under
    // `steps:`, are read.
    let commented = SAMPLE
        .replace("jobs:\n", "jobs: # all\n")
        .replace("  test:\n", "  test: # here\n");
    assert_eq!(runs(&commented, "test")?, ["just test"]);
    let flush =
        "    steps:\n    - run: just test\n      timeout-minutes: 5\n    - run: just lint\n";
    let flat = SAMPLE.replace(
        "    steps:\n      - uses: x@sha # v1\n        with:\n          key: \"k-${{ vars.K || '1' }}\"\n  # A comment two spaces in does not end the job.\n      - run: just test\n        timeout-minutes: 5\n",
        flush,
    );
    assert_ne!(flat, SAMPLE);
    assert_eq!(runs(&flat, "test")?, ["just test", "just lint"]);
    // The `test:` under `env:` is no job.
    let moved = SAMPLE.replace("jobs:\n  test:", "jobs:\n  tests:");
    assert!(runs(&moved, "test").is_err(), "a key outside `jobs:`");
    Ok(())
}

#[test]
fn a_form_that_could_hide_what_a_job_runs_is_refused() {
    let step = "      - run: just test\n";
    let forms = [
        (
            "matrix exclude",
            "        os: [a, b]\n        exclude:\n          - os: a\n",
        ),
        ("job if", "    runs-on: ${{ matrix.os }}\n    if: false\n"),
        ("step if", "      - run: just test\n        if: false\n"),
        (
            "continue-on-error",
            "      - run: just test\n        continue-on-error: true\n",
        ),
        (
            "working-directory",
            "      - run: just test\n        working-directory: x\n",
        ),
        (
            "flow mapping",
            "      - run: just test\n      - {run: just package}\n",
        ),
        (
            "quoted key",
            "      - run: just test\n      - \"run\": just package\n",
        ),
        ("block run", "      - run: |\n          just test\n"),
        (
            "continued value",
            "      - run: just test\n          lint\n",
        ),
        ("alias", "      - run: just test\n      - <<: *steps\n"),
        (
            "run off a step",
            "      - run: just test\n    defaults:\n      run: x\n",
        ),
        ("twice", "      - run: just test\n        run: just lint\n"),
        (
            "tab after the colon",
            "      - run: just test\n      - run:\tjust package\n",
        ),
        (
            "explicit key",
            "      - run: just test\n      - ? run\n        : just package\n",
        ),
        (
            "plain list item",
            "      - run: just test\n      - just package\n",
        ),
        ("shell", "      - run: just test\n        shell: echo {0}\n"),
        ("needs", "    runs-on: ${{ matrix.os }}\n    needs: other\n"),
    ];
    for (what, form) in forms {
        let anchor = if form.starts_with("        os:") {
            "        os: [a, b]\n"
        } else if form.starts_with("    runs-on:") {
            "    runs-on: ${{ matrix.os }}\n"
        } else {
            step
        };
        let workflow = SAMPLE.replacen(anchor, form, 1);
        assert_ne!(workflow, SAMPLE, "{what}: the form was not put in");
        let read = runs(&workflow, "test").and_then(|_| systems(&workflow, "test"));
        assert!(read.is_err(), "{what} is read: {read:?}");
    }
    // A run kept in another step's block is text, not a step.
    let hidden = SAMPLE.replace(
        step,
        "      - uses: y@sha\n        with:\n          script: |\n            - run: just test\n",
    );
    assert_eq!(runs(&hidden, "test"), Ok(Vec::new()));
}
