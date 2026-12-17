//! Runs and reads that are not on the line's own words.
//!
//! A script given as a descriptor (`bash /dev/fd/3 3< ~/x.sh`) is the file the
//! line opens on it. It is judged as running that file. The line may point git
//! at a file or folder outside the workspace for its config. That config is
//! config the guard does not read. Examples are
//! `GIT_CONFIG_GLOBAL=/tmp/x git status` and `HOME=/tmp/x git status`.
//!
//! The lines and their answers are in `tests/cases/unseen_runs_reads.cases`.

use crate::common;

#[test]
fn every_case_holds() {
    common::cases::check("unseen_runs_reads");
}
