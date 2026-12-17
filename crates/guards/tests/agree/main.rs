//! The shell guard and the file guard give the same answer for the same file.
//!
//! An agent refused a key on the file API can read it through the shell. So
//! `cat <path>` must be `read_secret` exactly when a read of `<path>` is. That
//! holds for every path the file guard's own cases name, on a POSIX machine, a
//! Mac and a Windows one, in PowerShell and in cmd.
//!
//! The paths are read from every case file of the file guard,
//! `crates/file/tests/cases/*.cases`. They are the path of each case, and the
//! paths each `paths` line names. So a case added there is held against the
//! shell as soon as it lands.
//!
//! The paths of a case file are also judged on each machine its `paths` lines
//! declare with something named:
//! - a secret (`secret_file=`, `secret_folder=`);
//! - a link (`link=`);
//! - a drive mount (`drive_mount=`);
//! - a Windows home (`windows_home=`).
//!
//! They are judged with the protected paths and the secrets that file names. So
//! a secret the caller names, a path through a link it resolved, and a drive
//! spelled through a mount get one answer too.

#![cfg(all(feature = "shell", feature = "file"))]
#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    reason = "this test reads the repository's own files, which no guard may do"
)]

use milo_guards_testkit::cases as format;

mod acts;
mod machines;
mod paths;

/// The most a path may have in it for a case to be one worth a line.
const LONGEST: usize = 300;
