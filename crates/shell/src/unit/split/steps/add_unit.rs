//! How a unit is added to the walk.
//!
//! It is stamped with where the line is. Then the shell options, folders and
//! environment it changes are noted.

use super::folders::CdRan;
use crate::unit::cd_target::{by_cdpath, cdable, makes_physical, moves_to, names_defaults};
use crate::unit::driver::sets_environment;
use crate::unit::split::Split;
use crate::unit::{Arg, Unit};
use crate::words::dotglob::DotglobOption;
use crate::words::extended_glob::{AUTO_CD, EXTENDED_GLOB};
use crate::{words::dotglob, words::extended_glob, Shell};

impl Split {
    /// Adds a unit, run where the line has moved to; a `cd` moves the line.
    pub(crate) fn push(&mut self, mut unit: Unit) {
        self.stamp(&mut unit);
        self.change_glob_options(&unit);
        if self.depth.bodies > 0 {
            self.bodies.in_body.push(self.output.units.len());
        }
        self.change_session(&unit);
        // A reading with the words a brace list makes moves nothing: `ls {,}`
        // is `ls` with no words, which is not an autocd of `ls`.
        let autocd = self.autocd_on() && self.runs_as_cd(&unit);
        unit.read_as.autocd = autocd && !self.readings.brace_reading;
        // Where it would be one and the line as written is not, the line is
        // somewhere dynamic.
        if autocd && self.readings.brace_reading {
            self.move_unknown("the folder an autocd moves it to");
        }
        let moved = moves_to(&unit);
        // Whether this `cd` may not have run, so the line may still be where
        // it was.
        let unsure = moved.is_some() && self.unsure_move(&unit);
        let moved = self.retarget(&unit, moved);
        self.move_the_line(&unit, moved, unsure);
        self.note_how_read(&mut unit);
        self.output.units.push(unit);
    }

    /// Gives `unit` what the line is like where it stands.
    ///
    /// It gives the folders it may be run from, the options it is read with,
    /// and the variables it is given.
    fn stamp(&mut self, unit: &mut Unit) {
        if unit.line_part.0.is_none() && self.placing.is_some() {
            unit.line_part = self.placing.placed_here();
        }
        self.locations.last_unit_shell = Some(unit.shell);
        unit.dir.clone_from(&self.locations.dir);
        unit.elsewhere.clone_from(&self.locations.elsewhere);
        unit.stayed.clone_from(&self.locations.stayed);
        unit.standing.adrift = self.locations.adrift;
        unit.argument_variables = self.program_env.argument_variables.clone();
        self.locations.last_cd_stayed.clear();
        unit.standing.dotglob = self.options.dotglob_on();
        unit.standing.repeated = self.depth.repeats > 0;
        self.note_call(unit);
        self.definitions.renaming |= unit
            .key()
            .is_some_and(|key| matches!(key.as_str(), "alias" | "enable" | "disable"));
    }

    /// Notes that `unit` turns the shell's `dotglob` or `extendedglob` on or off.
    fn change_glob_options(&mut self, unit: &Unit) {
        if let Some(change) = unit
            .key()
            .filter(|_| unit.shell == Shell::Posix)
            .and_then(|key| dotglob::change(&key, &unit.args))
        {
            for (flag, on) in [
                (DotglobOption::Bash, change.bash),
                (DotglobOption::Zsh, change.zsh),
            ] {
                // Behind `env` or `nohup` a builtin runs in a process of its
                // own, and behind zsh's `noglob` bash runs nothing.
                let certain = dotglob::in_shell(&unit.wrappers, flag) && unit.stage.is_none();
                match on {
                    Some(true) => self.options.turn_flag_on(flag),
                    Some(false) => self.turn_dotglob_off(flag, certain),
                    None => {}
                }
            }
        }
        if let Some(on) = unit
            .key()
            .filter(|_| unit.shell == Shell::Posix)
            .and_then(|key| extended_glob::change(EXTENDED_GLOB, &key, &unit.args))
        {
            if on {
                self.options.extend_glob();
            } else if dotglob::in_shell(&unit.wrappers, DotglobOption::Zsh)
                && unit.stage.is_none()
                && self.depth.branches == 0
            {
                self.options.dotglob_flags.extended = false;
            }
        }
    }

    /// Notes what `unit` changes of the session besides its folder.
    ///
    /// Examples are `PWD` made physical, a PowerShell drive made, and `autocd`
    /// turned on.
    fn change_session(&mut self, unit: &Unit) {
        if unit.shell == Shell::Posix && makes_physical(unit) {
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
                .and_then(|key| extended_glob::change(AUTO_CD, &key, &unit.args))
                == Some(true)
        {
            self.options.turn_autocd_on();
        }
    }

    /// Whether the `cd` that `unit` is may not have moved the line.
    ///
    /// When so, it notes where the next `cd` then starts from a place that is
    /// not certain.
    fn unsure_move(&mut self, unit: &Unit) -> bool {
        let mut unsure = false;
        // A `cd` in a loop or a function body starts from where the last
        // pass left the line. One after a `cd` that may not have moved it
        // starts from a place that is not certain either.
        if self.depth.repeats > 0 || self.locations.maybe_moved {
            self.cds.unsure_starts.insert(self.output.units.len());
        }
        // Whether this one moved the line is not certain when it may not have
        // run, or runs in a process of its own. Such a unit is a pipeline
        // stage, or a command behind a wrapper that runs it as a program or in
        // another shell. Examples are `env cd`, `nohup cd`, `coproc { cd; }`
        // and `start cd`.
        if self.depth.branches > 0
            || self.depth.repeats > 0
            || unit.stage.is_some()
            || !unit.wrappers.is_empty()
        {
            self.locations.maybe_moved = true;
            // An `if true` body surely runs, so its `cd` does not leave
            // the line where it was. Nor does a stage of a PowerShell
            // pipeline, which runs in the line's own session. Each of its
            // commands is one.
            // The right side of `&&` or `||` is left to the list it is
            // in (see [`Self::link_end`]).
            unsure = self.depth.branches > self.depth.always_taken + self.depth.links
                || self.depth.repeats > 0
                || (unit.stage.is_some() && unit.shell != Shell::PowerShell)
                || !unit.wrappers.is_empty();
        }
        // The move a reading with a value makes leaves the line where the
        // command as written left it too, which is not a `cd` that failed.
        let forced = self.readings.value_reading && !unsure;
        let alone = self.locations.elsewhere.is_empty() && !self.locations.adrift;
        self.readings.other_folder_only_as_written =
            forced && (alone || self.readings.other_folder_only_as_written);
        unsure | forced
    }

    /// Returns the folder `unit`'s `cd` goes to, `moved`, as its shell reads it.
    ///
    /// That takes in cmd's drive switches, a `cdable_vars` name and a `CDPATH`
    /// search.
    fn retarget(&mut self, unit: &Unit, mut moved: Option<Arg>) -> Option<Arg> {
        if unit.shell == Shell::Cmd {
            // A dynamic program may be a drive switch.
            if unit.program.is_unknown() {
                self.cmd.change_drive(None);
            }
            moved = moved.and_then(|target| self.cmd.cmd_target(unit, target));
        }
        self.options.cdable |= unit.shell == Shell::Posix && cdable(unit);
        self.powershell.sets_defaults |= unit.shell == Shell::PowerShell && names_defaults(unit);
        if unit.shell == Shell::Posix
            && (self.options.cdable || self.variables.reassigned("CDPATH"))
        {
            moved = moved.map(|target| by_cdpath(unit, target));
        }
        moved
    }

    /// Moves the line to where `unit`'s `cd` (`moved`) goes.
    ///
    /// Or move it back to a folder a `Pop-Location` it is certain to run takes
    /// it to.
    fn move_the_line(&mut self, unit: &Unit, moved: Option<Arg>, unsure: bool) {
        // A `Pop-Location` the line is certain to run, of a folder the line
        // saved, goes back to it.
        let back = if unit.shell == Shell::PowerShell {
            self.location_step(unit, moved.is_some())
        } else {
            None
        };
        if moved.is_some() && self.locations.dir_holds_code {
            self.cds.code_starts.insert(self.output.units.len());
        }
        if let (Some(_), Some(saved)) = (&moved, back) {
            self.cds.count();
            self.note_moved();
            self.cds.relative += 1;
            self.locations.dir = saved.dir;
            self.locations.dir_holds_code = saved.dir_code;
            self.locations.pwd.unplain |= self.locations.dir_holds_code;
            self.locations.set_elsewhere(saved.elsewhere);
            self.set_stayed(saved.stayed);
        } else if let Some(target) = moved {
            let ran = if unsure { CdRan::Maybe } else { CdRan::Surely };
            self.move_line(&target, unit.shell, ran);
        }
    }

    /// Notes on `unit` and the line how the walk came to read it.
    ///
    /// It also notes what the unit does to the environment of the programs
    /// after it.
    fn note_how_read(&mut self, unit: &mut Unit) {
        unit.read_as.spelled = self.readings.brace_reading;
        if self.readings.other_folder_only_as_written {
            self.readings
                .units_elsewhere_as_written
                .insert(self.output.units.len());
        }
        self.program_env.sets_environment |= sets_environment(unit)
            || (self.reading_shell.family.is_some()
                && unit.key().is_some_and(|key| key == "setenv"));
        unit.form.bare_exec = unit.shell == Shell::Posix
            && unit.key().is_some_and(|key| key == "exec")
            && crate::launch::after_getopt(&unit.args, "a", &[]).is_none();
    }
}
