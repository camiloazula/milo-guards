//! Files a tool runs on its own, such as `.vscode/tasks.json`, `.envrc`,
//! `.husky/*` and `.github/workflows/*`.
//!
//! A write to one is `write_sensitive`, at any depth in a workspace folder and
//! however it is spelled. A read is safe. Files that only run when someone
//! asks, such as `Makefile`, `justfile` and `package.json`, stay safe. Every
//! spelling a review could try is a case in `tests/cases/startup.cases`.

use crate::common;

#[test]
fn a_file_a_tool_runs_on_its_own_is_found_however_it_is_spelled() {
    common::cases::check("startup");
}
