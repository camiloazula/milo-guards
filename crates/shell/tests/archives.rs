//! Archives: unpacking writes into a folder, and some archiving deletes what it
//! archives.
//!
//! Unpacking writes into the folder an option names, or the working directory
//! with none. It is judged like any write, in every shell and by every prefix
//! of tar's long options. A mode only known when it runs may unpack. The
//! `tar -xP` command unpacks to absolute paths.
//!
//! Archiving that deletes what it archives deletes its members, judged as `rm`
//! judges its operands and with the reasons of `rm`. Such options are
//! `tar --remove-files`, `zip -m`, `7z a -sdel`, `rar m` and
//! `rsync --remove-source-files`. Without such an option it deletes nothing.
//! The commands `tar` and `zip` run through a shell are judged as lines of
//! their own.
//!
//! The lines and their answers are in `tests/cases/archives.cases`. Here is a
//! long chain of `-C`. Its time, and that of many options and folders of an
//! unpacker, is in `tests/timing/`.

use crate::common;

use common::lines::dash_c_chain;
use common::posix;
use milo_guards_shell::{judge, Shell};

#[test]
fn every_case_holds() {
    common::cases::check("archives");
}

#[test]
fn a_long_chain_of_dash_c_is_not_safe() {
    assert!(!judge(&dash_c_chain(8_000, 3_000), Shell::Posix, &posix())
        .findings()
        .is_empty());
}
