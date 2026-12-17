//! Where the relative paths of inline code land.
//!
//! The tests cover:
//! - `bun --cwd` moves the code first;
//! - `os.chdir` and Python's other ways to change directory move what comes
//!   after: `fchdir`, `contextlib.chdir`, a directory handle;
//! - a `chdir` is not where the code sits: in a function, a loop or a handler;
//! - a `chdir` in nested code is read rather than searched for;
//! - a relative read after a `chdir` the reader cannot place is unknown.
//!
//! The lines and their answers are in `tests/cases/inline_cwd.cases`.

use crate::common;

#[test]
fn every_case_holds() {
    common::cases::check("inline_cwd");
}
