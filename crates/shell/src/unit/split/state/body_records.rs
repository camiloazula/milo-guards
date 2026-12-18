//! What the walk keeps of a body, to read it again from another folder.
//!
//! A body is a loop, a function body or an action that runs later.

use std::ops::Range;

use crate::unit::cd_target::Dir;
use crate::unit::variables::RubyValue;

/// Whether a subshell copies an action that runs later.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ActionCopied {
    /// A subshell copies it (an `ERR`, `DEBUG` or `RETURN` trap).
    ///
    /// It then also runs from where a subshell moved to.
    BySubshells,
    /// Only this shell runs it.
    NotCopied,
}

/// Where the walk was when an action that runs later began.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Began {
    pub(in crate::unit::split) units: usize,
    pub(in crate::unit::split) writes: usize,
    pub(in crate::unit::split) reads: usize,
    pub(in crate::unit::split) findings: usize,
    pub(in crate::unit::split) importing: usize,
    pub(in crate::unit::split) moved: usize,
    pub(in crate::unit::split) location_steps: usize,
    /// How many values of [`ProgramEnv::argument_variables`] there were.
    pub(in crate::unit::split) variables: usize,
}

impl Began {
    /// Returns how many `cd`s the walk had read in all.
    pub(crate) fn moved(&self) -> usize {
        self.moved
    }
}

/// Where the walk was when a loop or a function body began.
///
/// It holds how much of the line the walk had read, and how many `cd`s this
/// shell had run and the walk had read. It also holds every folder the line
/// may have been in.
#[derive(Debug)]
pub(crate) struct BodyStart {
    pub(in crate::unit::split) units: usize,
    pub(in crate::unit::split) writes: usize,
    pub(in crate::unit::split) reads: usize,
    pub(in crate::unit::split) moves: usize,
    pub(in crate::unit::split) moved: usize,
    /// Where the body's own redirects end and its definition's redirects begin.
    ///
    /// The second ones are written on a function's definition. It is set once
    /// the walk is there.
    pub(in crate::unit::split) redirects: Option<(usize, usize)>,
    /// Where the walk had the line, then each other folder it may have been in.
    ///
    /// See [`Locations::elsewhere`] and [`Locations::stayed`].
    pub(in crate::unit::split) places: Vec<Dir>,
    pub(in crate::unit::split) adrift: bool,
    /// The count of [`Cds::relative`] at that time.
    pub(in crate::unit::split) relative_moves: usize,
    /// How many values of [`ProgramEnv::argument_variables`] there were.
    pub(in crate::unit::split) variables: usize,
}

/// What the walk added while it read a body that may run again elsewhere.
///
/// The body is a loop or a function body that may run again from another
/// folder. This holds its units and its redirects' writes and reads. It
/// also holds the folders the walk knows it may run again from (see
/// [`Unit::rerun`]).
#[derive(Debug)]
pub(crate) struct Body {
    pub(in crate::unit::split) units: Range<usize>,
    pub(in crate::unit::split) writes: Range<usize>,
    pub(in crate::unit::split) reads: Range<usize>,
    pub(in crate::unit::split) from: Vec<Dir>,
    /// Whether it may also run again from a dynamic folder.
    pub(in crate::unit::split) again: bool,
}

/// A function body read (see [`Split::end_body`]).
///
/// It holds how many `cd`s the walk had read when it began, and the function's
/// name as a call names it.
#[derive(Debug)]
pub(crate) struct FunctionRun {
    pub(in crate::unit::split) body: Body,
    pub(in crate::unit::split) moved: usize,
    pub(in crate::unit::split) name: String,
}

/// An action that runs later in this shell, from wherever the line is by then.
///
/// Examples are a `trap`'s script and a PowerShell event's block. This
/// holds the units and writes it added. It also holds how many `cd`s the
/// line had read when it ended.
#[derive(Debug)]
pub(crate) struct Later {
    pub(in crate::unit::split) units: Range<usize>,
    pub(in crate::unit::split) writes: Range<usize>,
    pub(in crate::unit::split) reads: Range<usize>,
    pub(in crate::unit::split) importing: Range<usize>,
    /// The `cd`s this shell had run, and all the `cd`s read, when it ended.
    pub(in crate::unit::split) moves: usize,
    pub(in crate::unit::split) moved: usize,
    /// Whether a subshell copies it (`ERR`, `DEBUG`, `RETURN`).
    ///
    /// Then it also runs from where a subshell moved to, so any `cd` counts.
    pub(in crate::unit::split) inherited: bool,
    /// The values the action gave the variables Ruby loads code through.
    ///
    /// With them is how many values the line had when the action ended. The
    /// action runs after the values the line gives later. A `DEBUG` trap's
    /// action runs before each command.
    pub(in crate::unit::split) own: Vec<RubyValue>,
    pub(in crate::unit::split) after: usize,
}

impl Later {
    /// Whether a `cd` has come since.
    ///
    /// It is told how many `cd`s the shell has run and how many the walk has
    /// read.
    pub(in crate::unit::split) fn moved_since(&self, moves: usize, moved: usize) -> bool {
        if self.inherited {
            self.moved != moved
        } else {
            self.moves != moves
        }
    }
}

/// The loops, function bodies and later actions the walk has read.
///
/// It also holds what each added.
#[derive(Debug, Default)]
pub(crate) struct BodyRecords {
    /// The units and redirect writes added inside a function body or a loop.
    pub(in crate::unit) in_body: Vec<usize>,
    pub(in crate::unit) write_in_body: Vec<usize>,
    pub(in crate::unit) read_in_body: Vec<usize>,
    /// For each loop and function body the walk is reading, where it began
    /// (see [`Split::end_body`]).
    pub(in crate::unit) began: Vec<BodyStart>,
    /// Each function body read.
    ///
    /// Once the line is read, a body a `cd` came after runs from a dynamic
    /// folder. It also runs from where each call is made (see
    /// [`Split::settle_bodies`]).
    pub(in crate::unit) function_runs: Vec<FunctionRun>,
    /// The loops and function bodies that may run again from a dynamic folder.
    ///
    /// See [`Split::settle_bodies`].
    pub(in crate::unit) reruns: Vec<Body>,
    /// The actions that run later in this shell (a `trap`'s script).
    pub(in crate::unit) later: Vec<Later>,
    /// Whether the line has an action that runs later, kept once those are
    /// settled.
    ///
    /// See [`BodyRecords::later`].
    pub(in crate::unit) ever_later: bool,
    /// The values each loop body gave the variables Ruby loads code through.
    ///
    /// They come with the units of the body (see [`Split::settle_later_actions`]).
    pub(in crate::unit) loop_values: Vec<(Range<usize>, Vec<RubyValue>)>,
}
