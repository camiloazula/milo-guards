//! A write to a risky file.
//!
//! Such a file is beyond the workspace, sensitive, run by a tool on its own, or
//! a disk. The cases are in `tests/cases/overwrite.cases`.

use crate::common;

#[test]
fn a_write_beyond_the_workspace_is_overwrite() {
    common::cases::check("overwrite");
}
