//! How PowerShell hands words to a native program, and what the program gets.
//!
//! The tests cover:
//! - a ``
//!   `u{…} `` that makes a space PowerShell splits on, in a script or one passed on through `cmd
//!   /c` or `bash -c`;
//! - the same escape in a path, which is still the place it names;
//! - the character a backtick names in an expandable string;
//! - each argument of `Write-Output` sent as a line;
//! - a value piped into a client, which tells what it is;
//! - the text after `--%`, and an unquoted `$null`;
//! - the spaces, quotes and dashes PowerShell reads as ASCII ones;
//! - the parameters and `-ArgumentList` of `Start-Process`.
//!
//! The lines and their answers are in `tests/cases/powershell_arguments.cases`.

use crate::common;

#[test]
fn every_case_holds() {
    common::cases::check("powershell_arguments");
}
