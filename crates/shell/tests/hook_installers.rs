//! A program that installs a git hook (`pre-commit install`, `lefthook
//! install`, `simple-git-hooks`), sets `core.hooksPath` (`husky`) or
//! rewrites a hook manager's config (`pre-commit autoupdate`) is judged as
//! the write it makes is, in the same rule and words, through every package
//! runner; running the hooks is not. A `git clone` or `git init` that copies
//! a template folder, hooks included, is unknown unless the folder is in the
//! workspace.
//!
//! The lines and their answers are in `tests/cases/hook_installers.cases`.

use crate::common;

#[test]
fn every_case_holds() {
    common::cases::check("hook_installers");
}
