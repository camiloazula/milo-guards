//! The walk of a line, and [`Split`], which holds what it learns.
//!
//! [`Split`] holds everything the walk learns about the line, unit by unit, in
//! groups of what belongs together. Each field is a group.
//!
//! The groups are private to `unit`. The rest of the crate calls methods of
//! `Split` named for what they read or do, so a call never holds a group:
//! - a method on `&mut self` is how the walk writes a group
//!   (`split.enter_branches(1)`);
//! - a method on `&self` is how anyone reads one (`split.units()`).
//!
//! Each group's file in `split/state/` holds its type, the methods that need
//! only it, and last an `impl Split` block: the methods the rest of the crate
//! reaches it through. The methods in `split/steps/` are the steps that join
//! groups: `push`, `problem`, `write_at`, `begin_body` and more.
//!
//! Four methods hand out a group, or part of one, by `&mut`, for code
//! outside `unit` that changes it in place:
//! - `variable_values_mut`, for the POSIX walk to note each value it reads;
//! - `powershell_aliases_mut` and `powershell_defaults_mut`, for the
//!   PowerShell walk;
//! - `reading_shell_mut`, for `launch` to pick the shell a script is read as.
//!
//! The answers (`detect`, `effect`, `located`, `explain`) are handed a
//! `&Split`, so they only read. Some code in the answers makes a `Split` of
//! its own; see `docs/design/shell/code-map.md`, "The layers".
//!
//! | Group | What it holds | The walk writes it with | The answers read it with |
//! |---|---|---|---|
//! | `work` | how much work the walk has done, counted against the limits | `count_fork` and the `count_` methods; `start_command_words`, `inline_budget` | nothing |
//! | `platform` | what the caller and the line say of the machine | `note_slashed`, `note_mounted_start` | `on_windows`, `drives_mounted`, `slashed_words`, `has_mounted_start` |
//! | `output` | what the walk collects: units, writes, reads, findings | the steps (`push`, `problem`); `nest`, `assign_from`, `note_download` | `units`, `unit`, `writes`, `redirect_reads`, `findings` and the like |
//! | `redirections` | redirects, here-strings and the descriptors they open | `open_redirects_from`, `note_text_fed`, `note_input_copied`; the steps | `redirects`, `descriptor_openings`, `is_descriptor_reopened`, `text_fed_to`, `shares_text_fed`, `copies_input` |
//! | `locations` | the folder the `cd`s moved the line to, and the others it may be in | `note_statement`, `note_pwd_used`; the steps | `keeps_physical_path` |
//! | `powershell` | PowerShell's location stacks, aliases, default parameter values, drives | `powershell_aliases_mut`, `powershell_defaults_mut`, `note_sets_defaults`, `take_location_stacks` and the like | `powershell_aliases`, `sets_defaults`, `powershell_drives`, `powershell_template` |
//! | `cmd` | cmd's current drive; whether command extensions are on | the steps | nothing |
//! | `variables` | which shell variables the line sets, reads into, locks or gives attributes | `reassign`, `note_loop_variable`, `lock_variable`, `variable_values_mut`, `note_declares_unread` | `is_reassigned`, `is_looped`, `variable_values`, `declares_unread` |
//! | `options` | shell options that change what a word reaches: dotglob, extendedglob, autocd | `turn_dotglob_on`, `turn_extended_glob_on`, `turn_autocd_on`, `scope_dotglob` and the like | nothing |
//! | `program_env` | what the programs the line starts get in their environment | the `add_`, `note_`, `enter_` and `leave_` methods; `set_zip_variable` | `startup_files` |
//! | `readings` | which reading of a command is being added: as written, braces spelled out, with values | `set_brace_reading`, `start_value_reading` and their `back_to_` | `is_elsewhere_only_as_written` |
//! | `reading_shell` | the shell whose commands are being read, saved across a script of another shell | `reading_shell_mut`, `restore_reading_shell`, `note_second_reading` | nothing |
//! | `notices` | limit findings already said, each once | the steps | nothing |
//! | `depth` | how deep the walk is inside what may not run, runs again or runs apart | `enter_` and `leave_` pairs; `enter_tree_level` | nothing |
//! | `lists` | the `&&`/`\|\|` list being read | `set_list_head`; the steps | nothing |
//! | `definitions` | functions and aliases the line defines, and calls of them | `define_function`, `note_alias_body`, `note_last_read`, `count_alias_words` | `defines_function`, `function_bodies`, `is_alias`, `bodies_run_by`, `renames_builtins` |
//! | `bodies` | loops, function bodies and later actions read so far, and what each added | the steps | nothing |
//! | `cds` | the `cd`s read, and where each is among the units | the steps | `ever_moves` |
//! | `zsh_repeat` | zsh `repeat` bodies and the groups the grammar did not see | `note_open_groups`, `close_group`, `expect_do` and the like | nothing |
//! | `effect_only` | what only `effect` needs; filled only when the line is read for `effect` | `note_set_for_effect`, `keep_loop_for_effect`, `note_opaque`, `note_wrapper_effect` | `effect_sets`, `effect_loops`, `holds_opaque`, `wrapper_changes` |
//! | `ranges` | what `locate` needs for ranges ([`KeptRanges`]); `None` unless asked | `enter_located_command`, `leave_located_command`, `keep_word_spot` and the like; `launch`, `locate_finding` | `is_locating`, `ranges` |
//! | `grammar` | whether the grammar read the line whole; only with `__testing` | the driver | the crate's tests |
//!
//! "The walk" is `posix/`, `powershell/`, `cmd/`, `launch/` and the other
//! modules of the split layer. "The steps" are `split/steps/`, which also
//! read and write every group.

#[cfg(feature = "__testing")]
use super::parsing::Parsed;
use crate::located::KeptRanges;

mod state;
mod steps;

pub(crate) use state::{
    ActionCopied, Autocd, Began, Binding, Body, BodyRecords, BodyStart, Cds, CmdState, Definitions,
    Depth, EffectOnly, Exit, ExtendedGlob, FunctionRun, Importing, InlineCodeRuns, Later, Link,
    List, Lists, LocationStacks, Locations, Moved, Notice, Notices, Output, Platform,
    PowerShellState, ProgramEnv, Pwd, ReadingShell, Readings, RedirectRead, Redirections,
    RepeatBody, Repeating, Repeats, Saved, SavedLocation, ShellOptions, Stack, StringTemplate,
    Variables, Work, ZshRepeat,
};
pub(crate) use steps::{Appended, FileNaming, LoopStart, OpensBefore, StartRead};

/// Everything the walk learns of a line, unit by unit, in groups.
///
/// It also holds the state the walk keeps of folders, bodies and repeats. Each
/// group holds what belongs together.
#[derive(Debug, Default)]
pub(crate) struct Split {
    /// How much work the walk has done for the line.
    ///
    /// The line's limits are counted against it.
    pub(super) work: Work,
    /// What the caller and the line say of the machine the line runs on.
    pub(super) platform: Platform,
    /// What the walk collects from the line.
    ///
    /// It holds its units, the files they write and read, and what it found.
    pub(super) output: Output,
    /// What the walk keeps about the line's redirects, here-strings and the
    /// descriptors they open.
    pub(super) redirections: Redirections,
    /// Where the line is.
    ///
    /// It holds the folder the `cd`s read so far moved it to, and the others it
    /// may be in.
    pub(super) locations: Locations,
    /// What the walk knows of a PowerShell line.
    ///
    /// It holds its location stacks, aliases, default parameter values and
    /// drives.
    pub(super) powershell: PowerShellState,
    /// What the walk knows of cmd.
    ///
    /// It holds the drive cmd is on, and whether command extensions are on.
    pub(super) cmd: CmdState,
    /// What the line does to shell variables.
    ///
    /// It holds which it sets, reads into, makes read-only or gives attributes.
    pub(super) variables: Variables,
    /// The options of the shell reading the line that change what a word
    /// reaches.
    pub(super) options: ShellOptions,
    /// What the programs the line starts are given in their environment.
    ///
    /// The code they run does not show it.
    pub(super) program_env: ProgramEnv,
    /// Which reading of a command the units being added belong to.
    ///
    /// The command is taken as written, with its brace lists spelled out, or
    /// with the values of variables.
    pub(super) readings: Readings,
    /// What the walk knows of the shell whose commands it reads.
    ///
    /// It is saved while the commands of a script of another shell are read.
    pub(super) reading_shell: ReadingShell,
    /// The findings about the line's own limits that were said, each once.
    pub(super) notices: Notices,
    /// How deep the walk is inside what may not run, runs again or runs apart.
    ///
    /// It also holds the levels of the tree it reads.
    pub(super) depth: Depth,
    /// The list of commands joined by `&&` or `||` being read.
    pub(super) lists: Lists,
    /// The functions and aliases the line defines, and the calls of them.
    pub(super) definitions: Definitions,
    /// The loops, function bodies and later actions the walk has read.
    ///
    /// It also holds what each added.
    pub(super) bodies: BodyRecords,
    /// The `cd`s the walk has read, and where each is among the units.
    pub(super) cds: Cds,
    /// Whether the grammar read the line itself (depth 0) with no error.
    ///
    /// The first parse of it in the line's first read found this. The
    /// function `split` keeps it across a read again. It is `None` while the
    /// line has not been parsed. Only the `__testing` feature reads it
    /// (`testing::grammar`).
    #[cfg(feature = "__testing")]
    pub(super) grammar: Option<Parsed>,
    /// What the walk keeps of zsh's `repeat` bodies.
    ///
    /// It also keeps the groups and lists the grammar did not see.
    pub(super) zsh_repeat: ZshRepeat,
    /// What only `effect` needs of the line.
    ///
    /// It is kept only when the line is read for `effect`. So `judge` does
    /// none of this work.
    pub(super) effect_only: EffectOnly,
    /// What the walk keeps for the ranges of the line's findings.
    ///
    /// It keeps it when [`crate::locate`] asks for them. Otherwise it is
    /// `None`, and it keeps nothing (see [`crate::located`]).
    pub(super) ranges: KeptRanges,
}
