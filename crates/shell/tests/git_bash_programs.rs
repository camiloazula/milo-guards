//! The Windows programs on the `PATH` (`xcopy`, `robocopy`, `schtasks`,
//! `format`, `forfiles`, `findstr`, `certutil`, `cipher`, `comp`) a POSIX line
//! starts on Windows (Git Bash, MSYS2, Cygwin) are judged as cmd judges them,
//! on the words the program is given: a drive's `/c/…`, `~`, an option as `-E`
//! or `//E`. On a POSIX machine they are names the guard knows nothing of, as
//! they were. The cases are in `tests/cases/git_bash_programs.cases`.

use crate::common;

#[test]
fn every_case_holds() {
    common::cases::check("git_bash_programs");
}
