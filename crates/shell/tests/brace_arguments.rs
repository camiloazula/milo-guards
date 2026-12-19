//! A brace list or a sequence among arguments is read as the words it spells.
//!
//! The shell spells it out into those words.
//!
//! That happens before the program's options are read, for every program: a
//! shell or an interpreter, a launcher, a wrapper and every other. A part only
//! known when the line runs is a word only known then. So is a list that makes
//! too many words.
//!
//! The lines and their answers are in `tests/cases/brace_arguments.cases`.

use crate::common;

#[test]
fn every_case_holds() {
    common::cases::check("brace_arguments");
}
