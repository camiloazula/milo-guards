//! Runs and reads that are not on the line's own words: a script given as a
//! descriptor (`bash /dev/fd/3 3< ~/x.sh`) is the file the line opens on it,
//! judged as running that file, and the config git reads from a file or a
//! folder the line points it at outside the workspace
//! (`GIT_CONFIG_GLOBAL=/tmp/x git status`, `HOME=/tmp/x git status`) is
//! config the guard does not read. The lines and their answers are in
//! `tests/cases/unseen_runs_reads.cases`.

use crate::common;

#[test]
fn every_case_holds() {
    common::cases::check("unseen_runs_reads");
}
