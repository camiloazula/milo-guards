//! A write to a risky file.
//!
//! That is a file beyond the workspace, a sensitive file, a file a tool runs on
//! its own, or a disk. The cases are in `tests/cases/overwrite.cases`.

use crate::common;

#[test]
fn a_write_beyond_the_workspace_is_overwrite() {
    common::cases::check("overwrite");
}
