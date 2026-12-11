//! The walk of a line: `Split` holds everything it learns of the line, unit by
//! unit, and the state it keeps of folders, bodies and repeats.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::locations::{by_cdpath, cdable, makes_physical, moves_to, names_defaults, Dir};
use super::parse::{sets_environment, Parsed};
use super::variables::{Attributes, Carried, NodeOptions, Noted};
use super::walk::Flag;
use super::{Arg, Unit};
use crate::extended::{AUTO_CD, EXTENDED_GLOB};
use crate::located::Placing;
use crate::startup::Startup;
use crate::{dotglob, extended, startup, Rule, Shell};

mod assignments;
mod bodies;
mod cds;
mod chain;
mod cmd_state;
mod code;
mod definitions;
mod depth;
mod flags;
mod flow;
mod folders;
mod functions;
mod kept;
mod locations;
mod notes;
mod notices;
mod opens;
mod options;
mod output;
mod places;
mod platform;
mod powershell;
mod problems;
mod reading_shell;
mod readings;
mod redirections;
mod redirects;
mod rerun;
mod stacks;
mod work;
mod zsh_repeat;

pub(crate) use cds::Cds;
pub(crate) use chain::Lists;
pub(crate) use chain::{Link, List};
pub(crate) use cmd_state::CmdState;
pub(crate) use definitions::Definitions;
pub(crate) use depth::Depth;
pub(crate) use kept::Kept;
pub(crate) use locations::Locations;
pub(crate) use notices::{Notice, Notices};
pub(crate) use options::{Autocd, ExtendedGlob, ShellOptions};
pub(crate) use output::Output;
pub(crate) use output::{Binding, Importing, Read};
pub(crate) use places::{Exit, Moved, Place, Pwd};
pub(crate) use platform::Platform;
pub(crate) use powershell::PowerShellState;
pub(crate) use reading_shell::ReadingShell;
pub(crate) use readings::Readings;
pub(crate) use redirections::Redirections;
pub(crate) use rerun::Bodies;
pub(crate) use rerun::{Began, Body, BodyStart, FunctionRun, Later};
pub(crate) use stacks::{LocationStacks, Saved, Stack};
pub(crate) use work::Work;
pub(crate) use zsh_repeat::ZshRepeat;
pub(crate) use zsh_repeat::{Repeating, Repeats};

#[derive(Debug, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each flag is a separate fact the one walk of the line latches"
)]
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
    /// Variables the line sets, unsets or reads into (lower case): a path
    /// built from one of them is no longer the place its name says.
    pub(super) reassigned: Vec<String>,
    /// Whether a POSIX declaration (`export`, `declare` and the like) has a
    /// word, as written, whose name the guard does not read: the part before
    /// its `=` is not a plain name (`export "PATH=./bin"`, `export
    /// PA''TH=./bin`, `export {PATH,X}=./bin`, `export "$v=./bin"`), so it may
    /// set any variable.
    pub(crate) declares_unread: bool,
    /// Variables a `for` loop or a `read` sets (lower case): each holds one
    /// item of what the loop walks, so a rule that counts what a command
    /// reaches reads `"$c"` as every item, not one.
    pub(super) looped: Vec<String>,
    /// What a POSIX line sets its variables to, for the places bash reads a
    /// value again as code (arithmetic, `${!x}`, `${x@P}`).
    pub(crate) values: crate::values::Values,
    /// The options of the shell reading the line that change what a word
    /// reaches.
    pub(crate) options: ShellOptions,
    /// The values `NODE_OPTIONS` is given for the program being added: a
    /// prefix assignment, `env NODE_OPTIONS=…`, an `export` earlier in the
    /// line. Node reads them as its own options, and a script it starts gets
    /// them too.
    pub(crate) node_options: NodeOptions,
    /// The values `PYTHONPATH` is given for the program being added, noted
    /// as `node_options` is. Python puts each folder in it where an import
    /// looks, and runs its `sitecustomize` before any code it is given.
    pub(crate) python_path: Vec<Arg>,
    /// What `ZIPOPT` and `ZIP` hold for the program being added: `zip`
    /// reads them as options before its own. Each value the line may give
    /// either (see [`crate::zipopt::ZipEnv`]).
    pub(crate) zip_env: crate::zipopt::ZipEnv,
    /// What a script that runs in this shell (`eval`) set of the variables
    /// above, for the unit that ran it to hand on: its own wrappers' values
    /// are put back off after it, and these stay for the rest of the line.
    pub(super) carried: Option<Carried>,
    /// The values the variables of [`read_as_arguments`] are given for the
    /// program being added, by name, noted as `node_options` is: terraform
    /// reads `TF_CLI_ARGS` and `TF_CLI_ARGS_<command>` as arguments of its
    /// command, npm reads `npm_config_call` as the command `npx` and `npm
    /// exec` run, and `psql` runs `PAGER`, `EDITOR` and the like as command
    /// lines. Each unit shares the list (see
    /// [`Split::note_argument_variable`]).
    pub(crate) argument_variables: Noted,
    /// How many assignments and wrappers hand the program being added an
    /// environment of its own (`FOO=1 python3 -c …`, `env`, `sudo`): the
    /// interpreter loads what that environment tells it to, which the code
    /// does not show.
    pub(crate) environment: usize,
    /// Whether an earlier part of the line assigned, read into or unset a
    /// variable on a line of its own (`NODE_OPTIONS=x; node -e …`): if the
    /// variable is already exported, which `PATH` and `HOME` always are, the
    /// assignment changes what the interpreter is given.
    pub(crate) assigned_earlier: bool,
    /// Which reading of a command the units being added belong to: as written,
    /// with its brace lists spelled out or with the values of variables.
    pub(crate) readings: Readings,
    /// What the walk knows of the shell whose commands it reads: saved while
    /// the commands of a script of another shell are read.
    pub(crate) reading_shell: ReadingShell,
    /// The findings about the line's own limits that were said, each once.
    pub(crate) notices: Notices,
    /// Whether a unit pushed so far sets the environment (see
    /// [`sets_environment`]): asked once for every unit that reads inline
    /// code, so noted as each is pushed, not found by a scan of them all.
    pub(crate) sets_environment: bool,
    /// Whether any part of the line assigned, read into or unset a variable
    /// on a line of its own, set a loop's variable (`for` and `select`,
    /// whatever its name: zsh ties `path` to `PATH`) or put an assignment in
    /// front of a call to a function it defines, wherever it stands:
    /// [`Self::assigned_earlier`] without the definition of a function, for
    /// code that runs later than where it stands (a loop's body, a trap, a
    /// function).
    pub(super) assigned_anywhere: bool,
    /// The first value of a variable Ruby's tools read that holds the folder
    /// the line is in (see [`Self::note_ruby_pwd`]), and how many programs
    /// the line starts in a folder of their own.
    pub(super) ruby_pwd: Option<String>,
    pub(super) elsewhere_starts: usize,
    /// How deep the walk is inside what may not run, runs again or runs apart,
    /// and the levels of the tree it reads.
    pub(crate) depth: Depth,
    /// The list of commands joined by `&&` or `||` being read.
    pub(crate) lists: Lists,
    /// The files `BASH_ENV` has been set to anywhere in the line, as a
    /// statement or after `export`, for each shell the line starts: wherever
    /// the shell sits, since a trap action, the next pass of a loop or a
    /// function body may run after the assignment.
    pub(crate) startup: Rc<Vec<Startup>>,
    /// The functions and aliases the line defines, and the calls of them.
    pub(crate) definitions: Definitions,
    /// The variables the line made read-only, whose later assignments fail
    /// (`readonly`, `declare -r`), so what an assignment gives one is not
    /// surely what it holds after.
    pub(super) locked: HashSet<String>,
    /// The variables the line gave an attribute that changes what an
    /// assignment gives them (`declare -l`, `-u`, `-i`, `-A`, `-n`): what is
    /// assigned to one is one more value it may hold, next to the value as
    /// written (see [`Self::attributed`]).
    pub(super) attributes: HashMap<String, Attributes>,
    /// Whether a declaration named a variable only known when it runs, which
    /// may be any variable of the two lists above.
    pub(super) locked_any: bool,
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
    /// `effect`, so `classify` costs what it did.
    pub(crate) kept: Kept,
    /// What the walk keeps for the ranges of the line's findings, when
    /// [`crate::locate`] asks for them; `None` otherwise, when it keeps
    /// nothing (see [`crate::located`]).
    pub(crate) placing: Option<Box<Placing>>,
}

/// The most readings of a line's commands with the values it gives their
/// variables (see [`Split::valued_units`]): past it the line is `unknown`.
const MOST_VALUED: usize = 256;

/// The most words those readings read again between them: past it the line is
/// `unknown`.
const MOST_VALUED_WORK: usize = 1 << 15;

/// The most bytes those readings copy between them, the text of each word and
/// each value in it: past it the line is `unknown`. The words are counted as
/// well ([`MOST_VALUED_WORK`]), but a long value used many times is copied in
/// full each time.
const MOST_VALUED_BYTES: usize = 1 << 18;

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

    /// Whether the line runs on Windows (see [`Split::windows`]).
    pub(crate) fn on_windows(&self) -> bool {
        self.platform.windows
    }

    /// Whether the caller names a root of Git Bash or Cygwin as a mount of
    /// the drives (see [`Split::mounted`]).
    pub(crate) fn mounted(&self) -> bool {
        self.platform.mounted
    }

    /// Note that the line has a `start` read as cmd's only because of the
    /// mount (see [`Split::mounted_start`]).
    pub(crate) fn note_mounted_start(&mut self) {
        self.platform.mounted_start = true;
    }

    /// Whether the line has a `start` read as cmd's only because of the mount.
    pub(crate) fn has_mounted_start(&self) -> bool {
        self.platform.mounted_start
    }

    /// Note a `BASH_ENV` file the line sets, for each shell it starts after.
    pub(crate) fn add_startup(&mut self, entry: Startup) {
        if !startup::push(&mut self.startup, entry) {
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

    /// Add a unit, run where the line has moved to; a `cd` moves the line.
    pub(crate) fn push(&mut self, mut unit: Unit) {
        if unit.place.0.is_none() && self.placing.is_some() {
            unit.place = self.placed_here();
        }
        self.locations.fold_shell = Some(unit.shell);
        unit.dir.clone_from(&self.locations.dir);
        unit.elsewhere.clone_from(&self.locations.elsewhere);
        unit.stayed.clone_from(&self.locations.stayed);
        unit.adrift = self.locations.adrift;
        unit.argument_variables = self.argument_variables.clone();
        self.locations.last_stayed.clear();
        unit.hidden = self.hidden();
        unit.repeated = self.depth.repeats > 0;
        self.note_call(&unit);
        self.definitions.renaming |= unit
            .key()
            .is_some_and(|key| matches!(key.as_str(), "alias" | "enable" | "disable"));
        if let Some(change) = unit
            .key()
            .filter(|_| unit.shell == Shell::Posix)
            .and_then(|key| dotglob::change(&key, &unit.args))
        {
            for (flag, on) in [(Flag::Bash, change.bash), (Flag::Zsh, change.zsh)] {
                // Behind `env` or `nohup` a builtin runs in a process of its
                // own, and behind zsh's `noglob` bash runs nothing.
                let certain = dotglob::in_shell(&unit.wrappers, flag) && unit.stage.is_none();
                match on {
                    Some(true) => self.set_flag(flag, true),
                    Some(false) => self.show(flag, certain),
                    None => {}
                }
            }
        }
        if let Some(on) = unit
            .key()
            .filter(|_| unit.shell == Shell::Posix)
            .and_then(|key| extended::change(EXTENDED_GLOB, &key, &unit.args))
        {
            if on {
                self.extend_glob();
            } else if dotglob::in_shell(&unit.wrappers, Flag::Zsh)
                && unit.stage.is_none()
                && self.depth.branches == 0
            {
                self.options.hidden.extended = false;
            }
        }
        if self.depth.bodies > 0 {
            self.bodies.in_body.push(self.output.units.len());
        }
        if unit.shell == Shell::Posix && makes_physical(&unit) {
            self.locations.pwd.physical = true;
        }
        if unit.shell == Shell::PowerShell && unit.key().as_deref() == Some("new-psdrive") {
            self.powershell.psdrive = true;
            self.powershell
                .drives
                .push(crate::powershell::made_drive(&unit.args));
        }
        if unit.shell == Shell::Posix
            && unit
                .key()
                .and_then(|key| extended::change(AUTO_CD, &key, &unit.args))
                == Some(true)
        {
            self.turn_autocd_on();
        }
        // A reading with the words a brace list makes moves nothing: `ls {,}`
        // is `ls` with no words, which is not an autocd of `ls`.
        let autocd = self.autocd_on() && self.runs_as_cd(&unit);
        unit.autocd = autocd && !self.readings.spelled;
        // Where it would be one and the line as written is not, the line is
        // somewhere only known when it runs.
        if autocd && self.readings.spelled {
            self.move_unknown("the folder an autocd moves it to");
        }
        let mut moved = moves_to(&unit);
        // Whether this `cd` may not have run, so the line may still be where
        // it was.
        let mut unsure = false;
        if moved.is_some() {
            // A `cd` in a loop or a function body starts from where the
            // last pass left the line; one after a `cd` that may not have
            // moved it starts from a place that is not certain either.
            if self.depth.repeats > 0 || self.locations.maybe_moved {
                self.cds.unsure_starts.insert(self.output.units.len());
            }
            // Whether this one moved the line is not certain when it may not
            // have run, or runs in a process of its own: a pipeline stage,
            // or behind a wrapper (`env cd`, `nohup cd`, `coproc { cd; }`,
            // `start cd`) that runs it as a program or in another shell.
            if self.depth.branches > 0
                || self.depth.repeats > 0
                || unit.stage.is_some()
                || !unit.wrappers.is_empty()
            {
                self.locations.maybe_moved = true;
                // An `if true` body surely runs, so its `cd` does not leave
                // the line where it was; nor does a stage of a PowerShell
                // pipeline (each of its commands is one), which runs in the
                // line's own session.
                // The right side of `&&` or `||` is left to the list it is
                // in (see [`Self::link_end`]).
                unsure = self.depth.branches > self.depth.always_taken + self.depth.links
                    || self.depth.repeats > 0
                    || (unit.stage.is_some() && unit.shell != Shell::PowerShell)
                    || !unit.wrappers.is_empty();
            }
        }
        // The move a reading with a value makes leaves the line where the
        // command as written left it too, which is not a `cd` that failed.
        if moved.is_some() {
            let forced = self.readings.valued && !unsure;
            let alone = self.locations.elsewhere.is_empty() && !self.locations.adrift;
            self.readings.valued_other = forced && (alone || self.readings.valued_other);
            unsure |= forced;
        }
        if unit.shell == Shell::Cmd {
            // A program only known when it runs may be a drive switch.
            if unit.program.is_unknown() {
                self.change_drive(None);
            }
            moved = moved.and_then(|target| self.cmd_target(&unit, target));
        }
        self.options.cdable |= unit.shell == Shell::Posix && cdable(&unit);
        self.powershell.sets_defaults |= unit.shell == Shell::PowerShell && names_defaults(&unit);
        if unit.shell == Shell::Posix && (self.options.cdable || self.reassigned("CDPATH")) {
            moved = moved.map(|target| by_cdpath(&unit, target));
        }
        // A `Pop-Location` the line is certain to run, of a folder the line
        // saved, goes back to it.
        let back = if unit.shell == Shell::PowerShell {
            self.location_step(&unit, moved.is_some())
        } else {
            None
        };
        if moved.is_some() && self.locations.dir_code {
            self.cds.code_starts.insert(self.output.units.len());
        }
        if let (Some(_), Some(saved)) = (&moved, back) {
            self.cds.count();
            self.note_moved();
            self.cds.relative += 1;
            self.locations.dir = saved.dir;
            self.locations.dir_code = saved.dir_code;
            self.locations.pwd.unplain |= self.locations.dir_code;
            self.set_elsewhere(saved.elsewhere);
            self.set_stayed(saved.stayed);
        } else if let Some(target) = moved {
            self.move_line(&target, unit.shell, unsure);
        }
        unit.spelled = self.readings.spelled;
        if self.readings.valued_other {
            self.readings.valued_others.insert(self.output.units.len());
        }
        self.sets_environment |= sets_environment(&unit)
            || (self.reading_shell.family.is_some()
                && unit.key().is_some_and(|key| key == "setenv"));
        unit.bare_exec = unit.shell == Shell::Posix
            && unit.key().is_some_and(|key| key == "exec")
            && crate::launch::after_getopt(&unit.args, "a", &[]).is_none();
        self.output.units.push(unit);
    }
}
