//! What the script of a `sed` runs, writes and reads besides editing its
//! text: the `e` command and flag, the `w` and `W` commands and the `w` flag
//! of `s`, `r` and `R`, a script a file holds, and a script that cannot be
//! split cleanly.
//!
//! The lines and their answers are in `tests/cases/sed_scripts.cases`. A long
//! script is read in time that grows with its length: see `tests/timing/`.

use crate::common;

#[test]
fn every_case_holds() {
    common::cases::check("sed_scripts");
}
