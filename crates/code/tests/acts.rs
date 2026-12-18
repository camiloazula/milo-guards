//! What reading code finds: the acts, in order, with the paths they name.
//!
//! The acts are in the order the code makes them. The cases, each code and the
//! acts it must give, are in `tests/cases/acts.cases`.

use crate::common;

#[test]
fn reading_code_finds_its_acts_in_order() {
    common::cases::check("acts");
}
