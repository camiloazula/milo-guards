//! A delete or a move of a risky path.
//!
//! A risky path is one beyond the workspace, the workspace itself, a sensitive
//! file or a dynamic path. The cases are in `tests/cases/delete.cases`.

use crate::common;

#[test]
fn a_delete_beyond_the_workspace_is_delete() {
    common::cases::check("delete");
}
