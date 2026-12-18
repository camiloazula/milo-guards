//! A program that starts the command after its own options hands that command
//! on.
//!
//! The command is judged as one written alone. The programs are:
//! - Windows' console hosts and remote runners: `conhost`, `wt`, `psexec`,
//!   `nircmd`, `pcalua`, rundll32's launchers, `gsudo`, and Windows' `sudo`;
//! - WMI's process class;
//! - on POSIX systems, the queues, and the session, display and container
//!   runners;
//! - programs that run a command as another user, or with other limits;
//! - toolboxes that share the home directory, and terminal emulators.
//!
//! An option the guard does not know may take the word after it. So the command
//! is not read past it.
//!
//! The lines and their answers are in `tests/cases/launchers.cases`.

use crate::common;

use common::posix;
use milo_guards_shell::{judge, Shell};

#[test]
fn every_case_holds() {
    common::cases::check("launchers");
}

/// Checks that the library a prompt shows is the newest the line gave.
///
/// That holds whatever variables the line set after. A case cannot name a
/// finding's target.
#[test]
fn the_library_shown_is_the_newest_the_line_gave() {
    for (line, library) in [
        (
            "LD_PRELOAD=/tmp/a.so; PAGER=less; EDITOR=vi; ls",
            "/tmp/a.so",
        ),
        (
            "LD_PRELOAD=/tmp/a.so; LD_PRELOAD=/tmp/b.so; ls",
            "/tmp/b.so",
        ),
        (
            "LD_PRELOAD=/tmp/a.so; LD_PRELOAD=/tmp/b.so; PAGER=less; ls",
            "/tmp/b.so",
        ),
        // An empty value loads none, so the one before it is the library.
        (
            "LD_PRELOAD=/tmp/a.so; LD_PRELOAD=; PAGER=less; ls",
            "/tmp/a.so",
        ),
        (
            "DYLD_INSERT_LIBRARIES=./a.dylib; LD_AUDIT=./b.so; EDITOR=vi; ls",
            "./b.so",
        ),
    ] {
        let assessment = judge(line, Shell::Posix, &posix());
        let found: Vec<_> = assessment
            .findings()
            .iter()
            .filter(|finding| finding.reason == "loads a library into the program")
            .map(|finding| finding.target.as_deref())
            .collect();
        assert_eq!(found, [Some(library)], "{line}");
    }
}
