//! What the guard does not see, kept as cases.
//!
//! So a change to any of them is a decision.
//!
//! A case here is a limit named in `docs/design/file.md`, not a goal. For
//! example, a symlink is judged by its own name. Core's table lists places
//! known to hold a secret, not every one. The cases are in
//! `tests/cases/limits.cases`.

use crate::common;

#[test]
fn what_the_guard_does_not_see_stays_as_it_is() {
    common::cases::check("limits");
}
