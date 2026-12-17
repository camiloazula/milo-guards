//! A device spelling is the same in any folder.
//!
//! So a redirect to it after a `cd`, even to a place the guard cannot read, is
//! not a write to a file there. The word `$null` is the null value only in
//! PowerShell, and only unquoted. Even there it is no device where a cmdlet
//! takes it for the folder the line is in, such as a copy's destination or the
//! path of `New-Item`.
//!
//! A part after `/dev/fd/<digits>` or a descriptor alias makes it a folder. So
//! a `..` after it is no longer the descriptor's own place.
//!
//! The lines and their answers are in `tests/cases/devices.cases`.

use crate::common;

#[test]
fn every_case_holds() {
    common::cases::check("devices");
}
