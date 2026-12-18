//! CI runs the gate `just verify` runs locally, in two jobs.
//!
//! The `verify` job runs every recipe of it but `timing`, in its order. The
//! `timing` job runs `just timing` alone. A recipe added to `verify` and not to
//! CI fails here. The `timing` job is a required check, and the comment above
//! it must say so.
//!
//! The other jobs are held too:
//! - `test` runs `just test` alone, on Windows and on macOS.
//! - `oldest-rust` runs `just oldest-rust` alone, on Linux.
//! - `grammars` runs `just grammars --require bash --entries` alone. It starts
//!   bash, so it is not part of the gate. PowerShell is not run there yet, and
//!   bash is required.
//! - `typos` runs `just typos` alone. It needs typos-cli, is advisory, and is
//!   not part of `just verify` either.
//!
//! A job removed, a system dropped, or another command fails here too.
//!
//! The two recipes that need the network are not part of `just verify` either.
//! They are `advisories`, for the advisory database, and `semver`, for each
//! crate's last release on crates.io. Each has a job of its own, on Linux, that
//! runs it alone.
//!
//! The semver job checks out with no credentials kept, and may only read the
//! repository. It installs cargo-semver-checks at a full version,
//! `MAJOR.MINOR.PATCH`: the one CONTRIBUTING.md installs once, and no other.
//! The justfile's `next_bump`, which it reads, is empty or `minor`. It is empty
//! while CHANGELOG.md's Unreleased section is.
//!
//! The `fuzz` job of fuzz.yml is a workflow of its own. It runs weekly and by
//! hand, never on a push or a pull request. It runs `just fuzz` alone for each
//! fuzz target `tools/fuzz/Cargo.toml` names, one job each. Its one `if:` is
//! the step that keeps what a failed run found as an artifact, never in the
//! log.
//!
//! The workflow is read line by line, as plain block YAML: each job under
//! `jobs:`, each key by where it sits, comments skipped. In the nine jobs held
//! here, some ways a job could run less than it shows are refused, never read:
//! - the keys `if:` (but the fuzz job's one, above), `continue-on-error:`,
//!   `needs:`, `shell:`, `include:`, `exclude:` and `working-directory:`;
//! - a quoted key, an explicit `? key`, and any other line without a key;
//! - a flow mapping, a merge key, an anchor, an alias and a tag;
//! - a `run:` written as a block or off a step;
//! - a value continued on the next line;
//! - a key written twice;
//! - a tab anywhere.
//!
//! That list is not every way. What this test does not hold:
//! - `env:` at any level, since just itself reads variables such as
//!   `JUST_DRY_RUN` and `JUST_JUSTFILE`;
//! - the workflow's `on:` filters and its `defaults:`;
//! - `timeout-minutes:`;
//! - a `uses:` step added beside the run;
//! - a `container:` a job runs in.
//!
//! The Rust each job installs is held by the `toolchain` test, not here.

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    reason = "this test reads the repository's own files, which no guard may do"
)]

mod jobs;
mod reads_itself;
mod workflow;

use self::workflow::Entry;

impl Entry {
    fn at(&self, path: &[&str]) -> bool {
        self.path.len() == path.len()
            && self
                .path
                .iter()
                .zip(path)
                .all(|(have, want)| (*want == "-" && have.starts_with('-')) || have == want)
    }
}
