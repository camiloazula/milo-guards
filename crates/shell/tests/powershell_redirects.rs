//! Redirects in PowerShell, including those the grammar reads as words.
//!
//! The grammar reads `>`, `>>`, `2>` to `6>`, `*>` and their doubled forms as
//! redirect operators. It reads `1>`, `7>`, and a `>` glued to its word (`x>f`)
//! as words. They are redirects all the same, so each writes its file. A word
//! that might be one and cannot be told apart makes the line unknown.
//!
//! The lines and their answers are in `tests/cases/powershell_redirects.cases`.

use crate::common;

#[test]
fn every_case_holds() {
    common::cases::check("powershell_redirects");
}
