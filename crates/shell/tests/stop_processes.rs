//! Stopping processes in a POSIX shell.
//!
//! A process stopped by a plain name that is not the system's is safe. These
//! are `stop_system`:
//! - a name, a pattern, an option or a service the system needs;
//! - every process of a user, a group, or the caller's own group (`kill 0`, a
//!   negative id);
//! - a fork bomb.
//!
//! An id, a name, a listing or a substitution the guard cannot read for sure
//! may be any process. It is `stop_unknown`. Signal 0 sends nothing, but only
//! in its one plain shape.
//!
//! The lines and their answers are in `tests/cases/stop_processes.cases`. Here
//! is the place of `stop_unknown` among the rules. The time long patterns and
//! the fork bomb scan take is in `tests/timing/`.

use crate::common;

use milo_guards_shell::Rule;

#[test]
fn every_case_holds() {
    common::cases::check("stop_processes");
}

#[test]
fn stop_unknown_is_named_beside_stop_system() {
    assert_eq!(Rule::StopUnknown.name(), "stop_unknown");
    let at = |rule: Rule| Rule::ALL.iter().position(|&listed| listed == rule);
    assert_eq!(
        at(Rule::StopUnknown),
        at(Rule::StopSystem).map(|position| position + 1)
    );
}
