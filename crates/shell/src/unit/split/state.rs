//! The groups of [`Split`](super::Split), one file each.
//!
//! A file holds the group's data and the methods that need only it. It ends
//! with an `impl Split` block, which the rest of the crate reaches the group
//! through.

mod and_or_lists;
mod body_records;
mod cds;
mod cmd_state;
mod definitions;
mod depth;
mod effect_only;
mod limit_notices;
mod location_stacks;
mod locations;
mod output;
mod platform;
mod powershell_state;
mod program_env;
mod reading_shell;
mod readings;
mod redirections;
mod saved_locations;
mod shell_options;
mod variables;
mod work_counts;
mod zsh_repeat;

pub(crate) use and_or_lists::{Link, List, Lists};
pub(crate) use body_records::{
    ActionCopied, Began, Body, BodyRecords, BodyStart, FunctionRun, Later,
};
pub(crate) use cds::Cds;
pub(crate) use cmd_state::CmdState;
pub(crate) use definitions::Definitions;
pub(crate) use depth::Depth;
pub(crate) use effect_only::EffectOnly;
pub(crate) use limit_notices::{Notice, Notices};
pub(crate) use location_stacks::{LocationStacks, Saved, Stack};
pub(crate) use locations::Locations;
pub(in crate::unit::split) use locations::LoopEnd;
pub(crate) use output::{Binding, Importing, InlineCodeRuns, Output, RedirectRead};
pub(crate) use platform::Platform;
pub(crate) use powershell_state::{PowerShellState, StringTemplate};
pub(crate) use program_env::ProgramEnv;
pub(crate) use reading_shell::ReadingShell;
pub(crate) use readings::Readings;
pub(crate) use redirections::Redirections;
pub(crate) use saved_locations::{Exit, Moved, Pwd, SavedLocation};
pub(crate) use shell_options::{Autocd, ExtendedGlob, ShellOptions};
pub(crate) use variables::Variables;
pub(crate) use work_counts::Work;
pub(super) use work_counts::{MOST_VALUED, MOST_VALUED_BYTES, MOST_VALUED_WORK};
pub(crate) use zsh_repeat::{RepeatBody, Repeating, Repeats, ZshRepeat};
