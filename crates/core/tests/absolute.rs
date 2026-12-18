//! The absolute path a spelling names, as spelled.
//!
//! Nothing is read from the disk, so a link is not followed and no case is
//! folded. The cases, each a way to spell a path, are in
//! `tests/cases/absolute.cases`.

use crate::common;

#[test]
fn every_spelling_names_the_absolute_path_its_dots_and_drive_give() {
    common::cases::check("absolute");
}
