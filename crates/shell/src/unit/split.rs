//! The walk of a line: `Split` holds everything it learns of the line, unit by
//! unit, and the state it keeps of folders, bodies and repeats.

use super::cd_target::Dir;
#[cfg(feature = "__testing")]
use super::driver::Parsed;
use crate::located::Placing;
use crate::shell_startup::Startup;
use crate::{shell_startup, Rule};

mod adding;
mod and_or_lists;
mod assignments;
pub(crate) use assignments::Added;
mod bodies;
mod body_records;
mod cds;
mod cmd_state;
mod definitions;
mod depth;
mod effect_only;
mod flags;
mod folders;
mod functions;
mod inline_code_notes;
mod limit_notices;
mod lists_and_pipes;
mod location_stacks;
mod locations;
mod notes;
mod opens_from;
pub(crate) use opens_from::OpensBefore;
mod output;
mod platform;
mod powershell_state;
mod problems;
mod program_env;
mod reading_shell;
mod readings;
mod redirections;
mod redirects;
mod saved_places;
mod shell_options;
mod variables;
mod work_counts;
mod zsh_repeat;

pub(crate) use and_or_lists::{Link, List, Lists};
pub(crate) use body_records::{Began, Bodies, Body, BodyStart, FunctionRun, Later};
pub(crate) use cds::Cds;
pub(crate) use cmd_state::CmdState;
pub(crate) use definitions::Definitions;
pub(crate) use depth::Depth;
pub(crate) use effect_only::EffectOnly;
pub(crate) use limit_notices::{Notice, Notices};
pub(crate) use location_stacks::{LocationStacks, Saved, Stack};
pub(crate) use locations::Locations;
pub(crate) use output::{Binding, Importing, Output, Read, Runs};
pub(crate) use platform::Platform;
pub(crate) use powershell_state::PowerShellState;
pub(crate) use program_env::ProgramEnv;
pub(crate) use reading_shell::ReadingShell;
pub(crate) use readings::Readings;
pub(crate) use redirections::Redirections;
pub(crate) use saved_places::{Exit, Moved, Place, Pwd};
pub(crate) use shell_options::{Autocd, ExtendedGlob, ShellOptions};
pub(crate) use variables::Variables;
pub(crate) use work_counts::Work;
pub(crate) use zsh_repeat::{RepeatBody, Repeating, Repeats, ZshRepeat};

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
    /// Whether the grammar read the line itself (depth 0) with no error, as
    /// the first parse of it in the line's first read found (`split` keeps
    /// it across a read again): `None` while it has not been parsed. Only
    /// the `__testing` feature reads it (`testing::grammar`).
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
    pub(crate) placing: Option<Box<Placing>>,
}

impl Split {
    /// Count one more fork of the line into two readings; `false` once
    /// `most` forks have been made, when the line is not read any further.
    pub(crate) fn fork(&mut self, most: usize) -> bool {
        self.work.forks += 1;
        self.work.forks <= most
    }

    /// Count `count` more commands given to a fish; `false` once `most` have
    /// been, when the line is not read any further.
    pub(crate) fn count_fish_codes(&mut self, count: usize, most: usize) -> bool {
        self.work.fish_codes = self.work.fish_codes.saturating_add(count);
        self.work.fish_codes <= most
    }

    /// The folder the `cd`s read so far moved the line to.
    pub(crate) fn directory(&self) -> Dir {
        self.locations.dir.clone()
    }

    /// Whether the line makes the shell keep the physical path (`cd -P`,
    /// `set -P`), which follows a link before it applies a `..`.
    pub(crate) fn physical(&self) -> bool {
        self.locations.pwd.physical
    }

    /// Whether the line runs on Windows (see [`Platform::windows`]).
    pub(crate) fn on_windows(&self) -> bool {
        self.platform.windows
    }

    /// Whether the caller names a root of Git Bash or Cygwin as a mount of
    /// the drives (see [`Platform::mounted`]).
    pub(crate) fn mounted(&self) -> bool {
        self.platform.mounted
    }

    /// Note that the line has a `start` read as cmd's only because of the
    /// mount (see [`Platform::mounted_start`]).
    pub(crate) fn note_mounted_start(&mut self) {
        self.platform.mounted_start = true;
    }

    /// Whether the line has a `start` read as cmd's only because of the mount.
    pub(crate) fn has_mounted_start(&self) -> bool {
        self.platform.mounted_start
    }

    /// Note a `BASH_ENV` file the line sets, for each shell it starts after.
    pub(crate) fn add_startup(&mut self, entry: Startup) {
        if !shell_startup::push(&mut self.program_env.startup, entry) {
            self.startup_overflow();
        }
    }

    /// The line sets more `BASH_ENV` files than are read: any shell it
    /// starts may run one of those left out.
    pub(crate) fn startup_overflow(&mut self) {
        if self.notices.first(Notice::StartupFiles) {
            self.problem(
                Rule::Unknown,
                "sets BASH_ENV to more files than the guard reads",
                None,
            );
        }
    }
}
