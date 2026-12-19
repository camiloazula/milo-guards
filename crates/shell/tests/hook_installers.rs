//! A program that installs a git hook is judged as the write it makes is.
//!
//! The finding has the same rule and words.
//!
//! That covers:
//! - installing a hook: `pre-commit install`, `lefthook install`,
//!   `simple-git-hooks`;
//! - setting `core.hooksPath`: `husky`;
//! - rewriting a hook manager's config: `pre-commit autoupdate`.
//!
//! It holds through every package runner. Running the hooks is not such a
//! write. A `git clone` or `git init` that copies a template folder, hooks
//! included, is unknown unless the folder is in the workspace.
//!
//! The lines and their answers are in `tests/cases/hook_installers.cases`.

use crate::common;

#[test]
fn every_case_holds() {
    common::cases::check("hook_installers");
}
