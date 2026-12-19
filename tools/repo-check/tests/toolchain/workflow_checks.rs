//! Checks samples of a workflow held to the two versions.
//!
//! The fuzz workflow is held to its nightly too.

use crate::pinned_and_oldest::{just_variable, recipe_lines, rusts_named};
use crate::workflow_lines::{
    check_workflow, install_steps, lines, normalised, refused_command, uncommented, Line,
};
use crate::{major_minor, numbers, value, values, CI, FUZZ, NIGHTLY};

#[test]
fn a_version_line_is_read_from_toml_and_yaml() -> Result<(), String> {
    let toml = "[toolchain]\nchannel = \"1.99.1\"  # pinned\ncomponents = [\"clippy\"]\n";
    assert_eq!(value(toml, "channel", "t")?, "1.99.1");
    let yaml = "env:\n  CARGO_TERM_COLOR: always\n  RUSTUP_TOOLCHAIN: \"1.99.1\"\n";
    assert_eq!(value(yaml, "RUSTUP_TOOLCHAIN", "y")?, "1.99.1");
    assert!(value(yaml, "channel", "y").is_err());
    let steps = "- uses: dtolnay/rust-toolchain@abc # master\n  with:\n    toolchain: \"1.99.1\"\n\
                 - uses: dtolnay/rust-toolchain@abc\n  with:\n    toolchain: 1.98.0 # old\n";
    assert_eq!(values(steps, "toolchain"), ["1.99.1", "1.98.0"]);
    assert_eq!(install_steps(steps), 2);
    assert_eq!(major_minor("1.99.1"), "1.99");
    assert_eq!(major_minor("1.99"), "1.99");
    assert_eq!(numbers("1.90", 2, "v")?, [1, 90]);
    assert!(numbers("1.90.0", 2, "v").is_err());
    assert!(numbers("stable", 3, "v").is_err());
    assert!(numbers("1.9x.1", 3, "v").is_err());
    assert!(numbers("1.9", 2, "v")? < numbers("1.10", 2, "v")?);
    let justfile = "x := \"1\"\noldest_rust := \"1.90\"\n\n# Doc.\noldest-rust:\n    cargo a\n    cargo b\n\nnext:\n    c\n";
    assert_eq!(just_variable(justfile, "oldest_rust")?, "1.90");
    assert!(just_variable(justfile, "oldest").is_err());
    assert_eq!(
        recipe_lines(justfile, "oldest-rust")?,
        ["cargo a", "cargo b"]
    );
    assert!(recipe_lines(justfile, "gone").is_err());
    assert_eq!(
        rusts_named("needs Rust 1.90 or newer. Rust 1.99.1. A Rust library, Rust 2."),
        ["1.90", "1.99.1"]
    );
    Ok(())
}

/// A workflow as ci.yml writes its jobs.
///
/// One job is on the pinned Rust, and one on the oldest supported Rust.
pub(crate) const SAMPLE: &str = "\
env:
  RUSTUP_TOOLCHAIN: \"1.99.1\"

jobs:
  verify:
    steps:
      - uses: dtolnay/rust-toolchain@abc # master
        with:
          toolchain: \"1.99.1\"
      - run: just verify

  oldest-rust:
    # RUSTUP_TOOLCHAIN in a comment is no override.
    env:
      RUSTUP_TOOLCHAIN: \"1.90\"
    steps:
      - name: Install
        uses: dtolnay/rust-toolchain@abc # master
        with:
          toolchain: \"1.90\"
      - run: just oldest-rust
";

/// Returns sample workflows, each with one way to pick another Rust put in.
///
/// Each must be refused.
#[allow(clippy::too_many_lines, reason = "a list of workflows, one each")]
fn refused_forms() -> Vec<(&'static str, String)> {
    vec![
        ("the job removed", SAMPLE.split("  oldest-rust:").next().unwrap_or_default().to_string()),
        (
            "the job's override another version",
            SAMPLE.replacen("RUSTUP_TOOLCHAIN: \"1.90\"", "RUSTUP_TOOLCHAIN: \"1.95\"", 1),
        ),
        (
            "the job's input another version",
            SAMPLE.replacen("toolchain: \"1.90\"", "toolchain: \"1.95\"", 1),
        ),
        (
            "the job's override dropped",
            SAMPLE.replacen("    env:\n      RUSTUP_TOOLCHAIN: \"1.90\"\n", "", 1),
        ),
        (
            "the override on a step",
            SAMPLE.replacen(
                "    env:\n      RUSTUP_TOOLCHAIN: \"1.90\"\n",
                "",
                1,
            )
            .replacen(
                "      - run: just oldest-rust\n",
                "      - run: just oldest-rust\n        env:\n          RUSTUP_TOOLCHAIN: \"1.90\"\n",
                1,
            ),
        ),
        (
            "another job overriding",
            SAMPLE.replacen(
                "  verify:\n",
                "  verify:\n    env:\n      RUSTUP_TOOLCHAIN: \"1.90\"\n",
                1,
            ),
        ),
        (
            "another job installing the oldest",
            SAMPLE.replacen("toolchain: \"1.99.1\"", "toolchain: \"1.90\"", 1),
        ),
        (
            "the global variable another version",
            SAMPLE.replacen("RUSTUP_TOOLCHAIN: \"1.99.1\"", "RUSTUP_TOOLCHAIN: \"1.98.0\"", 1),
        ),
        (
            "a script setting it",
            SAMPLE.replacen(
                "      - run: just verify\n",
                "      - run: echo RUSTUP_TOOLCHAIN=1.90 >> \"$GITHUB_ENV\"\n      - run: just verify\n",
                1,
            ),
        ),
        (
            "a command picking its own",
            SAMPLE.replacen("run: just verify", "run: cargo +1.90 test", 1),
        ),
        (
            "rustup picking one",
            SAMPLE.replacen("run: just verify", "run: rustup default 1.90", 1),
        ),
        (
            "an install step with no input",
            SAMPLE.replacen("        with:\n          toolchain: \"1.99.1\"\n", "", 1),
        ),
        (
            "Rust installed by another action",
            SAMPLE.replacen(
                "      - run: just verify\n",
                "      - uses: actions-rust-lang/setup-rust-toolchain@abc\n        with:\n          toolchain: \"1.80\"\n      - run: just verify\n",
                1,
            ),
        ),
        (
            "another variable in the job's env",
            SAMPLE.replacen(
                "      RUSTUP_TOOLCHAIN: \"1.90\"\n",
                "      RUSTUP_TOOLCHAIN: \"1.90\"\n      CARGO: /bin/true\n",
                1,
            ),
        ),
        (
            "a script setting it after a quoted hash",
            SAMPLE.replacen(
                "run: just verify",
                "run: echo \"release #1\"; echo RUSTUP_TOOLCHAIN=1.90 >> $GITHUB_ENV",
                1,
            ),
        ),
        (
            "a block script picking one",
            SAMPLE.replacen(
                "      - run: just verify\n",
                "      - run: |\n          set -e\n          rustup override set 1.90\n",
                1,
            ),
        ),
    ]
}

/// Returns more sample workflows, each with a way to pick another Rust put in.
///
/// Each must be refused.
fn more_refused_forms() -> Vec<(&'static str, String)> {
    vec![
        (
            "an install step after a step name written as a block",
            SAMPLE.replacen(
                "      - run: just verify\n",
                "      - name: >-\n          Install\n        uses: dtolnay/rust-toolchain@abc\n        with:\n          toolchain: nightly\n      - run: just verify\n",
                1,
            ),
        ),
        (
            "a step env after a step name written as a block",
            SAMPLE.replacen(
                "      - run: just verify\n",
                "      - name: >-\n          Verify\n        run: just verify\n        env:\n          RUSTUP_TOOLCHAIN: \"1.90\"\n",
                1,
            ),
        ),
        (
            "a plain run continued on the next line",
            SAMPLE.replacen("run: just verify\n", "run: just verify\n          && rustup default 1.90\n", 1),
        ),
        (
            "a quoted run key",
            SAMPLE.replacen("- run: just verify", "- \"run\": rustup default 1.90", 1),
        ),
        (
            "a flow mapping step",
            SAMPLE.replacen("- run: just verify", "- { run: rustup default 1.90 }", 1),
        ),
        (
            "a quoted toolchain input",
            SAMPLE.replacen("toolchain: \"1.99.1\"", "\"toolchain\": nightly", 1),
        ),
        (
            "a flow mapping env",
            SAMPLE.replacen("  verify:\n", "  verify:\n    env: { RUSTUP_TOOLCHAIN: \"1.90\" }\n", 1),
        ),
        (
            "two spaces after cargo",
            SAMPLE.replacen("run: just verify", "run: cargo  +1.90 test", 1),
        ),
        (
            "cargo and its toolchain on two lines of a block",
            SAMPLE.replacen(
                "      - run: just verify\n",
                "      - run: >\n          cargo\n          +1.90 test\n",
                1,
            ),
        ),
        (
            "cargo and its toolchain split by a backslash",
            SAMPLE.replacen(
                "      - run: just verify\n",
                "      - run: |\n          cargo \\\n            +1.90 test\n",
                1,
            ),
        ),
        (
            "rustup in a block that is not a run",
            SAMPLE.replacen(
                "          toolchain: \"1.99.1\"\n",
                "          toolchain: \"1.99.1\"\n          script: |\n            rustup default x\n",
                1,
            ),
        ),
    ]
}

/// Returns sample workflows, each with an added part that picks no Rust.
///
/// The check reads each one and lets it through.
fn allowed_forms() -> Vec<(&'static str, String)> {
    vec![
        (
            "rustup in a step's name",
            SAMPLE.replacen(
                "      - name: Install\n",
                "      - name: Install with rustup and its proxies\n",
                1,
            ),
        ),
        (
            "a component added",
            SAMPLE.replacen(
                "run: just verify",
                "run: rustup component add clippy && just verify",
                1,
            ),
        ),
        (
            "the toolchain shown",
            SAMPLE.replacen("run: just verify", "run: rustup show", 1),
        ),
        (
            "a hash in a quoted string",
            SAMPLE.replacen("run: just verify", "run: echo \"release #1\" # a note", 1),
        ),
        (
            "a step's name folded over lines",
            SAMPLE.replacen(
                "      - name: Install\n",
                "      - name: >-\n          Install with rustup\n          and its toolchain\n",
                1,
            ),
        ),
    ]
}

#[test]
fn a_workflow_is_held_to_the_two_versions() {
    assert_eq!(
        check_workflow(CI, SAMPLE, "1.99.1", "1.90", NIGHTLY),
        Ok(())
    );
    let read = lines(SAMPLE);
    let inputs: Vec<(Option<&str>, &str)> = read
        .iter()
        .filter_map(|(_, line)| match line {
            Line::Key(key) if key.key == "toolchain" => Some((key.job(), key.value.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(
        inputs,
        [(Some("verify"), "1.99.1"), (Some("oldest-rust"), "1.90")]
    );
    // The oldest-rust job is held in ci.yml alone.
    assert!(check_workflow("release.yml", SAMPLE, "1.99.1", "1.90", NIGHTLY).is_err());
    for (what, workflow) in refused_forms().into_iter().chain(more_refused_forms()) {
        assert_ne!(workflow, SAMPLE, "{what}: the form was not put in");
        let checked = check_workflow(CI, &workflow, "1.99.1", "1.90", NIGHTLY);
        assert!(checked.is_err(), "{what} is not refused");
    }
    // What does not pick a Rust is read and let through.
    for (what, workflow) in allowed_forms() {
        assert_ne!(workflow, SAMPLE, "{what}: the form was not put in");
        assert_eq!(
            check_workflow(CI, &workflow, "1.99.1", "1.90", NIGHTLY),
            Ok(()),
            "{what} is refused"
        );
    }
}

/// A workflow as fuzz.yml writes its job.
///
/// It uses the pinned Rust, and the fuzzing nightly in a step of its own.
pub(crate) const FUZZ_SAMPLE: &str = "\
env:
  RUSTUP_TOOLCHAIN: \"1.99.1\"

jobs:
  fuzz:
    steps:
      - name: Install the pinned Rust
        uses: dtolnay/rust-toolchain@abc # master
        with:
          toolchain: \"1.99.1\"
      - name: Install the fuzzing nightly
        uses: dtolnay/rust-toolchain@abc # master
        with:
          toolchain: \"nightly-2026-11-10\"
      - run: just fuzz x 300
";

#[test]
fn a_fuzz_workflow_installs_the_nightly_in_its_job_alone() {
    let check = |workflow: &str| check_workflow(FUZZ, workflow, "1.99.1", "1.90", NIGHTLY);
    assert_eq!(check(FUZZ_SAMPLE), Ok(()));
    // The nightly is held in fuzz.yml alone.
    assert!(check_workflow(CI, FUZZ_SAMPLE, "1.99.1", "1.90", NIGHTLY).is_err());
    let forms = [
        (
            "another nightly",
            FUZZ_SAMPLE.replacen("nightly-2026-11-10", "nightly-2026-11-11", 1),
        ),
        (
            "the moving nightly",
            FUZZ_SAMPLE.replacen("\"nightly-2026-11-10\"", "nightly", 1),
        ),
        (
            "the nightly installed twice",
            FUZZ_SAMPLE.replacen(
                "toolchain: \"1.99.1\"",
                "toolchain: \"nightly-2026-11-10\"",
                1,
            ),
        ),
        (
            "no nightly",
            FUZZ_SAMPLE.replacen(
                "toolchain: \"nightly-2026-11-10\"",
                "toolchain: \"1.99.1\"",
                1,
            ),
        ),
        (
            "the nightly in another job",
            FUZZ_SAMPLE.replacen("  fuzz:\n", "  other:\n", 1),
        ),
        (
            "the job overriding the pinned Rust",
            FUZZ_SAMPLE.replacen(
                "  fuzz:\n",
                "  fuzz:\n    env:\n      RUSTUP_TOOLCHAIN: \"nightly-2026-11-10\"\n",
                1,
            ),
        ),
        (
            "a command picking the nightly",
            FUZZ_SAMPLE.replacen(
                "run: just fuzz x 300",
                "run: cargo +nightly-2026-11-10 fuzz",
                1,
            ),
        ),
    ];
    for (what, workflow) in forms {
        assert_ne!(workflow, FUZZ_SAMPLE, "{what}: the form was not put in");
        assert!(check(&workflow).is_err(), "{what} is not refused");
    }
}

#[test]
fn a_line_is_read_without_its_comment_and_a_step_for_what_it_runs() {
    assert_eq!(uncommented("a: b # c"), "a: b ");
    assert_eq!(uncommented("# all"), "");
    assert_eq!(uncommented("echo \"a #1\" # c"), "echo \"a #1\" ");
    assert_eq!(uncommented("echo 'a #1'"), "echo 'a #1'");
    assert_eq!(uncommented("echo a#1"), "echo a#1");
    assert_eq!(uncommented("echo \"open #1"), "echo \"open #1");
    let read = lines(
        "steps:\n  - name: >-\n      rustup x\n    uses: y\n  - run: just a # b\n    \"run\": c\n  - run: |\n      one \"#2\"\n\n      # gone\n  - run: d\n      && e\n",
    );
    let read: Vec<String> = read
        .iter()
        .map(|(_, line)| match line {
            Line::Blank => "-".to_string(),
            Line::Key(key) => format!("{}.{}={}", key.above.join("."), key.key, key.value),
            Line::Text { text, label } => {
                format!("{}{text}", if *label { "label " } else { "text " })
            }
        })
        .collect();
    assert_eq!(
        read,
        [
            ".steps=",
            "steps.name=>-",
            "label rustup x",
            "steps.uses=y",
            "steps.run=just a",
            "text \"run\": c",
            "steps.run=|",
            "text one \"#2\"",
            "-",
            "-",
            "steps.run=d",
            "text && e",
        ]
    );
    assert_eq!(normalised("cargo  +1.90\ttest"), "cargo +1.90 test");
    assert_eq!(normalised("cargo \\\n  +1.90 test"), "cargo +1.90 test");
    assert_eq!(normalised("cargo \\\n+1.90"), "cargo +1.90");
    assert!(refused_command("rustup component add clippy").is_none());
    assert!(refused_command("rustup target add x && rustup show").is_none());
    assert!(refused_command("rustup show && rustup default 1.90").is_some());
    assert!(refused_command("rustup toolchain install 1.90").is_some());
    assert!(refused_command("cargo +1.90 test").is_some());
}
