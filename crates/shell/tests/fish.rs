//! The commands fish is given (`fish -c`, `-C`), which fish reads its own way.
//!
//! That covers an escape outside quotes (`\x72\x6d`, `\057`), and `\'` and `\\`
//! in a single quote. It also covers `(…)` as a command substitution, and
//! `source` and `psub` reading a download or the input. What the guard cannot
//! spell the way POSIX reads it is unknown.
//!
//! The lines and their answers are in `tests/cases/fish.cases`.

use crate::common;

#[test]
fn every_case_holds() {
    common::cases::check("fish");
}
