//! A word built from parts, some known and some only known when the line
//! runs: the grammar cuts a word that holds a variable, more text and then
//! a second variable in two, and the shell reads it as the one word it is,
//! a path judged as a path with a part only known when it runs. A name
//! that is only partly known in a folder that holds keys is a name in that
//! folder.
//!
//! The lines and their answers are in `tests/cases/word_parts.cases`.

use crate::common;

#[test]
fn every_case_holds() {
    common::cases::check("word_parts");
}
