//! The walk of a line: [`Split`] holds everything it learns of the line, unit
//! by unit, in groups of what belongs together. Each field is a group.
//!
//! A method that needs one group is on that group's type, in `split/state/`:
//! `split.options.hide()`, `split.locations.places()`. So a call says which
//! state it touches. `Split`'s own methods, in `split/steps/`, are the steps
//! that join groups: `push`, `problem`, `write_at`, `begin_body` and more.
//!
//! | Group | What it holds | Who reads it |
//! |---|---|---|
//! | `work` | how much work the walk has done, counted against the limits | `launch`, the walkers, brace expansion |
//! | `platform` | what the caller and the line say of the machine | the rules, `launch` |
//! | `output` | what the walk collects: units, writes, reads, findings | the rules, the walkers, `effect`, `locate` |
//! | `redirections` | redirects, here-strings and the descriptors they open | the walkers, the rules |
//! | `locations` | the folder the `cd`s moved the line to, and the others it may be in | the walkers, `launch`, `effect` |
//! | `powershell` | PowerShell's location stacks, aliases, default parameter values, drives | the PowerShell walk, the rules |
//! | `cmd` | cmd's current drive; whether command extensions are on | the cmd walk |
//! | `variables` | which shell variables the line sets, reads into, locks or gives attributes | the walkers, the rules |
//! | `options` | shell options that change what a word reaches: dotglob, extendedglob, autocd | the POSIX walk, `launch` |
//! | `program_env` | what the programs the line starts get in their environment | the walkers, `launch`, inline code |
//! | `readings` | which reading of a command is being added: as written, braces spelled out, with values | the POSIX walk, `launch`, the rules |
//! | `reading_shell` | the shell whose commands are being read, saved across a script of another shell | `launch`, the POSIX walk |
//! | `notices` | limit findings already said, each once | the steps |
//! | `depth` | how deep the walk is inside what may not run, runs again or runs apart | the walkers, `launch` |
//! | `lists` | the `&&`/`\|\|` list being read | the POSIX and cmd walks |
//! | `definitions` | functions and aliases the line defines, and calls of them | the rules, the POSIX walk, `launch` |
//! | `bodies` | loops, function bodies and later actions read so far, and what each added | the steps, the driver |
//! | `cds` | the `cd`s read, and where each is among the units | the walkers, the rules |
//! | `zsh_repeat` | zsh `repeat` bodies and the groups the grammar did not see | the POSIX walk, `launch` |
//! | `effect_only` | what only `effect` needs; filled only when the line is read for `effect` | `effect`, the walkers, `launch` |
//! | `placing` | what `locate` needs for ranges ([`Ranges`]); `None` unless asked | `locate`, the walkers, `launch` |
//! | `grammar` | whether the grammar read the line whole; only with `__testing` | the crate's tests |
//!
//! "The walkers" are the walks of `posix/`, `powershell/` and `cmd/`; "the
//! rules" are `detect/`; "the steps" are `split/steps/`. Every group is also
//! read by the steps.

#[cfg(feature = "__testing")]
use super::driver::Parsed;
use crate::located::Ranges;

mod state;
mod steps;

pub(crate) use state::{
    Autocd, Began, Binding, Bodies, Body, BodyStart, Cds, CmdState, Definitions, Depth, EffectOnly,
    Exit, ExtendedGlob, FunctionRun, Importing, Later, Link, List, Lists, LocationStacks,
    Locations, Moved, Notice, Notices, Output, Platform, PowerShellState, ProgramEnv, Pwd, Read,
    ReadingShell, Readings, Redirections, RepeatBody, Repeating, Repeats, Runs, Saved,
    SavedLocation, ShellOptions, Stack, Variables, Work, ZshRepeat,
};
pub(crate) use steps::{Added, LoopStart, OpensBefore};

/// Everything the walk learns of a line, unit by unit, and the state it keeps
/// of folders, bodies and repeats, in groups of what belongs together.
#[derive(Debug, Default)]
pub(crate) struct Split {
    /// How much work the walk has done for the line, which its limits are
    /// counted against.
    pub(crate) work: Work,
    /// What the caller and the line say of the machine the line runs on.
    pub(crate) platform: Platform,
    /// What the walk collects of the line: its units, the files they write and
    /// read, and what it found.
    pub(crate) output: Output,
    /// What the walk keeps of the line's redirects, here-strings and the
    /// descriptors they open.
    pub(crate) redirections: Redirections,
    /// Where the line is: the folder the `cd`s read so far moved it to, and the
    /// others it may be in.
    pub(crate) locations: Locations,
    /// What the walk knows of a PowerShell line: its location stacks, aliases,
    /// default parameter values and drives.
    pub(crate) powershell: PowerShellState,
    /// What the walk knows of cmd: the drive it is on and whether command
    /// extensions are on.
    pub(crate) cmd: CmdState,
    /// What the line does to shell variables: which it sets, reads into, makes
    /// read-only or gives attributes.
    pub(crate) variables: Variables,
    /// The options of the shell reading the line that change what a word
    /// reaches.
    pub(crate) options: ShellOptions,
    /// What the programs the line starts are given in their environment, which
    /// the code they run does not show.
    pub(crate) program_env: ProgramEnv,
    /// Which reading of a command the units being added belong to: as written,
    /// with its brace lists spelled out or with the values of variables.
    pub(crate) readings: Readings,
    /// What the walk knows of the shell whose commands it reads: saved while
    /// the commands of a script of another shell are read.
    pub(crate) reading_shell: ReadingShell,
    /// The findings about the line's own limits that were said, each once.
    pub(crate) notices: Notices,
    /// How deep the walk is inside what may not run, runs again or runs apart,
    /// and the levels of the tree it reads.
    pub(crate) depth: Depth,
    /// The list of commands joined by `&&` or `||` being read.
    pub(crate) lists: Lists,
    /// The functions and aliases the line defines, and the calls of them.
    pub(crate) definitions: Definitions,
    /// The loops, function bodies and actions that run later that the walk has
    /// read, and what each added.
    pub(crate) bodies: Bodies,
    /// The `cd`s the walk has read, and where each is among the units.
    pub(crate) cds: Cds,
    /// Whether the grammar read the line itself (depth 0) with no error.
    ///
    /// The first parse of it in the line's first read found this. The
    /// function `split` keeps it across a read again. It is `None` while the
    /// line has not been parsed. Only the `__testing` feature reads it
    /// (`testing::grammar`).
    #[cfg(feature = "__testing")]
    pub(super) grammar: Option<Parsed>,
    /// What the walk keeps of zsh's `repeat` bodies and the groups and lists
    /// the grammar did not see.
    pub(crate) zsh_repeat: ZshRepeat,
    /// What only `effect` needs of the line, kept only when it is read for
    /// `effect`, so `judge` costs what it did.
    pub(crate) effect_only: EffectOnly,
    /// What the walk keeps for the ranges of the line's findings, when
    /// [`crate::locate`] asks for them; `None` otherwise, when it keeps
    /// nothing (see [`crate::located`]).
    pub(crate) placing: Ranges,
}
