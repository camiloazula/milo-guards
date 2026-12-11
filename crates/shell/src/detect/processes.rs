//! The rules about stopping processes by name: `killall`, `pkill`,
//! `taskkill` and `Stop-Process` are judged one way. A plain name is the
//! agent's own business (stopping a dev server is everyday work); a pattern
//! that matches every process, every process of a user, or a process the
//! system needs, stops the system.

use super::Checker;

mod names;
mod unix;
mod windows;

pub(super) use names::{
    is_system_label, is_system_unit, unit_pattern_matches, unit_pattern_stops_system,
};
pub(super) use windows::Pipeline;

/// How a program reads the name it is given.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Names {
    /// As written: `killall node`.
    Literal,
    /// As a regular expression, searched for in each name: `pkill node`.
    /// `exact` is `pkill -x`, which wants the whole name to match;
    /// `ignore_case` is `pkill -i` and `killall -I`; `full` is `pkill -f`,
    /// which searches the whole command line, not only the name.
    /// `dotnet` is PowerShell's `-match`, a .NET expression, where a `/` is
    /// a plain character and not the end of a folder.
    Regex {
        exact: bool,
        ignore_case: bool,
        full: bool,
        dotnet: bool,
    },
    /// With the wildcards `*`, `?` and `[a-z]`: `Stop-Process -Name node*`,
    /// `taskkill /IM node*`.
    Wildcard,
}

impl Checker<'_> {}
