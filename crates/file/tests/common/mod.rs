//! What the tests share.
//!
//! They are the directories paths are judged against, and a check that names
//! every wrong row at once. The runner of the case files in `tests/cases` is in
//! [`cases`].

#![allow(dead_code, unreachable_pub, unused_imports)]

pub mod cases;

use milo_guards_core::testing;
pub use milo_guards_core::testing::{macos, posix, windows};
use milo_guards_file::{judge, Access, Paths, Rule};

/// Checks the `safe` and `risky` paths for `access`.
///
/// Every `safe` path is safe, and every `risky` path breaks its rule. The rows
/// that do not are named together.
pub fn check(access: Access, paths: &Paths, safe: &[&str], risky: &[(&str, Rule)]) {
    testing::check(safe, risky, |path| judge(access, path, paths));
}

/// Checks that every path is safe for `access`.
pub fn safe(access: Access, paths: &Paths, rows: &[&str]) {
    check(access, paths, rows, &[]);
}
