//! The deletes a line runs on another machine over `ssh`.
//!
//! The lines and their answers are in `tests/cases/remote_deletes.cases`.

use crate::common;

#[test]
fn every_case_holds() {
    common::cases::check("remote_deletes");
}
