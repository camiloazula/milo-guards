//! A tracer, recorder or timer that writes its own output to a file writes that
//! file as a redirect does.
//!
//! The file is named by an option or an operand beside the command it runs:
//! `strace -o`, `ltrace -o`, `script FILE`, `time -o`. It is judged by where it
//! lands. A file only known when it runs is not known. `strace -o '|cmd'` pipes
//! its output to a command, which is read as a shell line.
//!
//! The lines and their answers are in `tests/cases/wrapper_output.cases`. The
//! time many files a wrapper names take is in `tests/timing/`.

use crate::common;

#[test]
fn every_case_holds() {
    common::cases::check("wrapper_output");
}
