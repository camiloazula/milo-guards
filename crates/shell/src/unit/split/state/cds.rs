//! The `cd`s the walk has read, and where each is among the units.

use std::collections::{HashMap, HashSet};

use crate::unit::cd_target::Dir;
use crate::unit::split::{FunctionRun, Moved};
use crate::unit::Split;

/// The `cd`s the walk has read, and where each is among the units.
#[derive(Debug, Default)]
pub(crate) struct Cds {
    /// How many `cd`s this shell has run so far.
    ///
    /// A later one means an action that runs later may run from somewhere else.
    /// A subshell or a script in a process of its own gives the count back as
    /// it was, as it does the directory.
    pub(in crate::unit) in_shell: usize,
    /// How many `cd`s the walk has read in all, in a subshell or not.
    ///
    /// Nothing gives this count back. An action that runs later tells by it
    /// that it holds one.
    pub(in crate::unit) all: usize,
    /// For each of those `cd`s, in order, where it is among the units.
    ///
    /// The place is one of:
    /// - the `cd`'s own unit, or the first unit read after it;
    /// - in a loop, where the outermost loop or body around it begins. What the
    ///   loop runs before the `cd` runs again after it (see
    ///   [`Self::uncalled_since`]).
    pub(in crate::unit) unit_places: Vec<usize>,
    /// How many of them go to a folder the line does not write out whole.
    ///
    /// Such a `cd` goes to where it starts from: `cd sub`, `cd ..`, `cd -`,
    /// `cd "$d"`, or a folder a location stack gives back. A loop
    /// whose `cd`s all go to a whole path (`cd /srv/app`) starts each pass
    /// in a folder its first pass may end in (see [`Split::end_body`]).
    pub(in crate::unit) relative: usize,
    /// The units that move the line from a folder that is not certain.
    ///
    /// They are kept by their index in `units`.
    ///
    /// See [`Locations::maybe_moved`]. A loop or a function body runs again
    /// from where its last `cd` went.
    pub(in crate::unit) unsure_starts: HashSet<usize>,
    /// The units that move the line from a folder that may hold code.
    ///
    /// They are kept by their index in `units`.
    ///
    /// See [`Locations::dir_code`]. What the shell expands for one before it
    /// runs is read from there (see `Split::enter_start`).
    pub(in crate::unit) code_starts: HashSet<usize>,
    /// Where the command each open `Split::enter_start` read moved the line.
    ///
    /// There is one for each `Split::enter_start` not yet put back. It is
    /// `None` for a command that does not move it.
    pub(in crate::unit) entered_starts: Vec<Option<Moved>>,
    /// For each range of units `Split::starts_in` read, the unit that moves the line.
    ///
    /// The value is the index of that unit, if one does. A command with many
    /// redirects asks for its range once for each. The answers must not read
    /// the command's units again, whatever runs in between.
    pub(in crate::unit) starts_cache: HashMap<(usize, usize), Option<usize>>,
    /// The same for the folders of the functions a range of units calls.
    ///
    /// These are functions that move the line (see `Split::function_starts`).
    pub(in crate::unit) called_cache: HashMap<(usize, usize), Vec<Dir>>,
}

impl Cds {
    /// Counts one more `cd`, run by this shell and read by the walk.
    pub(in crate::unit) fn count(&mut self) {
        self.in_shell += 1;
        self.all += 1;
    }

    /// Whether the body of `run` cannot run after any `cd` read since it began.
    ///
    /// That holds when both are true:
    /// - the first of those `cd`s comes after the body, and after every unit
    ///   that may call a function (`calls_end`, see `Split::calls_end`);
    /// - the shell calls no function of that name by itself. zsh calls its
    ///   `TRAP…` and hook functions (`chpwd` on every `cd`), and bash its
    ///   `command_not_found_handle`.
    ///
    /// Then each call is made before the `cd`, from where the walk has it:
    /// `f() { rm -rf build; }; f; (cd sub && make)`.
    pub(in crate::unit::split) fn uncalled_since(
        &self,
        run: &FunctionRun,
        calls_end: Option<usize>,
    ) -> bool {
        const HOOKS: [&str; 9] = [
            "chpwd",
            "precmd",
            "preexec",
            "periodic",
            "zshexit",
            "zshaddhistory",
            "zsh_directory_name",
            "command_not_found_handle",
            "command_not_found_handler",
        ];
        let Some(calls_end) = calls_end else {
            return false;
        };
        let Some(&cd) = self.unit_places.get(run.moved) else {
            return false;
        };
        cd >= run.body.units.end
            && calls_end <= cd
            && !run.name.starts_with("TRAP")
            && !HOOKS.contains(&run.name.as_str())
    }

    /// Whether the line moves to another folder anywhere: `cd`, `pushd`,
    /// `popd`.
    pub(in crate::unit) fn ever_moves(&self) -> bool {
        self.all > 0
    }

    /// Returns how many `cd`s this shell has run so far, for `Split::opens_before`.
    ///
    /// A subshell gives the count back, as it does the directory. So a `cd` in
    /// one has not moved the line.
    pub(in crate::unit) fn moves_so_far(&self) -> usize {
        self.in_shell
    }

    /// Returns how many `cd`s the walk has read, in a subshell or not, for
    /// `Split::opens_before`.
    pub(in crate::unit) fn moved_so_far(&self) -> usize {
        self.all
    }

    /// Whether what was read since the last `Split::enter_start` moved the
    /// line itself.
    ///
    /// This is asked when that call read from where a command started. A
    /// PowerShell `$()` argument runs in the session (`cd $(cd ..; 'x')`). A
    /// `cd` in a subshell or a POSIX substitution has not moved it.
    pub(in crate::unit) fn moved_since_start(&self) -> bool {
        self.entered_starts
            .last()
            .and_then(Option::as_ref)
            .is_some_and(|moved| moved.moves != self.in_shell)
    }
}

/// What the rest of the crate may read and change of the group `cds`.
impl Split {
    /// Returns how many `cd`s the walk has read, in a subshell or not, for `Split::opens_before`.
    pub(crate) fn cds_read_so_far(&self) -> usize {
        self.cds.moved_so_far()
    }

    /// Returns how many `cd`s this shell has run so far, for `Split::opens_before`.
    pub(crate) fn cds_run_so_far(&self) -> usize {
        self.cds.moves_so_far()
    }

    /// Whether the line moves to another folder anywhere: `cd`, `pushd`, `popd`.
    pub(crate) fn ever_moves(&self) -> bool {
        self.cds.ever_moves()
    }

    /// Whether what was read since the last `Split::enter_start` moved the line itself.
    pub(crate) fn moved_since_start(&self) -> bool {
        self.cds.moved_since_start()
    }
}
