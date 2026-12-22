//! A POSIX line on a Windows machine, with a word Windows reads otherwise.
//!
//! Such a word holds a `\`, a drive with no separator, a name that ends in a
//! dot or a space, a stream, a short name or a share. The line keeps what it
//! finds as written and what Windows finds. The cases are in
//! `tests/cases/windows_spellings_in_posix.cases`.

use crate::common;

#[test]
fn every_case_holds() {
    common::cases::check("windows_spellings_in_posix");
}
