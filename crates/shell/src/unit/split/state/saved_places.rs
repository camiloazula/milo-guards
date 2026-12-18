//! Where the line was.
//!
//! It holds the `PWD` the line leaves, and the places a walk sets aside to put
//! back.

use super::LocationStacks;
use crate::unit::cd_target::Dir;

/// What the line does to `PWD`, read from the whole line.
#[derive(Debug, Default)]
pub(crate) struct Pwd {
    /// Whether a `cd` or `pushd` of the line ever landed on a code-holding
    /// name.
    ///
    /// Such a name may hold code.
    ///
    /// It counts anywhere in the line: a loop, a function, a trap action, a
    /// subshell. `PWD` was that name for as long as the line stayed there.
    pub(in crate::unit::split) unplain: bool,
    /// Whether the line makes `PWD` the physical path.
    ///
    /// The physical path resolves the links on the way. Examples are `cd -P`,
    /// `set -P` and `set -o physical`.
    pub(in crate::unit::split) physical: bool,
    /// Whether a POSIX `cd` of the line went to a name after a `..`.
    ///
    /// That is a target with a name after a `..`.
    ///
    /// Examples are `link/../etc` and `../x`. Bash and zsh follow such a
    /// target physically when the folded folder does not exist. So the `..`
    /// the line's folder holds are not folded by spelling.
    pub(in crate::unit::split) climbed: bool,
    /// The first `PS4` or `BASH_ENV` value the line wrote with `$PWD` in it.
    ///
    /// It is judged against every `cd` of the line once the line is all read.
    pub(in crate::unit::split) used: Option<String>,
}

/// Where a command moved the line to, set aside for a while.
///
/// It is set aside while what the shell expands for the command before it runs
/// is read from where it started (see [`Split::enter_start`]).
#[derive(Debug)]
pub(crate) struct Moved {
    /// The unit that moves the line, by its place in [`Output::units`].
    pub(in crate::unit::split) mover: usize,
    /// How many `cd`s this shell had run then (see `Cds::moves_so_far`).
    pub(in crate::unit::split) moves: usize,
    pub(in crate::unit::split) dir: Dir,
    pub(in crate::unit::split) dir_code: bool,
    pub(in crate::unit::split) elsewhere: Vec<Dir>,
    pub(in crate::unit::split) stayed: Vec<Dir>,
    pub(in crate::unit::split) adrift: bool,
    pub(in crate::unit::split) last_stayed: Vec<Dir>,
}

/// Where the line was, to put back after a subshell or a nested script.
///
/// The `cd` of such a subshell or script must not reach the rest of the line.
#[derive(Debug, Clone)]
pub(crate) struct SavedLocation {
    pub(in crate::unit::split) dir: Dir,
    pub(in crate::unit::split) dir_code: bool,
    pub(in crate::unit::split) drive: Option<char>,
    pub(in crate::unit::split) drive_guess: bool,
    pub(in crate::unit::split) moves: usize,
    pub(in crate::unit::split) later: usize,
    pub(in crate::unit::split) maybe_moved: bool,
    pub(in crate::unit::split) elsewhere: Vec<Dir>,
    pub(in crate::unit::split) stayed: Vec<Dir>,
    pub(in crate::unit::split) locations: LocationStacks,
}

/// Where the line is when the right side of an `||` ends the shell.
///
/// See [`Split::exits_after`]. The rest of the line runs only when the left
/// side did not fail.
#[derive(Debug)]
pub(crate) struct Exit {
    pub(in crate::unit::split) dir: Dir,
    pub(in crate::unit::split) dir_code: bool,
    pub(in crate::unit::split) drive: Option<char>,
    pub(in crate::unit::split) drive_guess: bool,
    pub(in crate::unit::split) maybe_moved: bool,
    pub(in crate::unit::split) elsewhere: Vec<Dir>,
    pub(in crate::unit::split) stayed: Vec<Dir>,
}
