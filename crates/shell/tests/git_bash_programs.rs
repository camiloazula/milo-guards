//! Windows programs a POSIX line starts on Windows are judged as cmd judges
//! them.
//!
//! The programs are those on the `PATH`: `xcopy`, `robocopy`, `schtasks`,
//! `format`, `forfiles`, `findstr`, `certutil`, `cipher` and `comp`. The POSIX
//! line runs in Git Bash, MSYS2 or Cygwin. They are judged on the words the
//! program is given: a drive's `/c/…`, `~`, and an option as `-E` or `//E`.
//!
//! On a POSIX machine they are names the guard knows nothing of. The cases are
//! in `tests/cases/git_bash_programs.cases`.

use crate::common;

#[test]
fn every_case_holds() {
    common::cases::check("git_bash_programs");
}
