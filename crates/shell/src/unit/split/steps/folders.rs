//! How the walk follows the working folder.
//!
//! It follows a `cd` or `pushd`, the folders the line may be in, and the marks
//! it restores.

use std::rc::Rc;

use crate::unit::cd_target::{
    fold_dots, holds_code, names_after_dots, renames_location, steps_up, too_long, whole_path, Dir,
};
use crate::unit::limits::MAX_ELSEWHERE;
use crate::unit::split::{Saved, SavedLocation, Split, Stack};
use crate::unit::{Arg, Unit, Write};
use crate::{Rule, Shell};

/// Whether a `cd` that moves the line is sure to have run.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CdRan {
    /// It ran, so the line is where it went.
    Surely,
    /// It may not have run, so the line may still be where it was.
    Maybe,
}

impl Split {
    /// Whether `$PWD` is plain text here.
    ///
    /// It is plain when the line has not moved, or moved to a name it wrote out
    /// that holds no code (`sub`). After a `cd` to a name that may hold code,
    /// `$PWD` is that name. Such names are `d$(rm -rf ~)`, `d\044(…)`, `"$x"`,
    /// and a wildcard that matches a name the line made (`d*`). The same holds
    /// when the line makes `PWD` the physical path (`cd -P`, `set -P`). Then a
    /// link's target is the name. It also holds when the line sets `CDPATH` and
    /// moves. Then the folder it finds is the name.
    pub(crate) fn pwd_is_plain(&self) -> bool {
        !(self.locations.pwd.physical || self.moves_by_cdpath() || self.locations.dir_holds_code)
    }

    /// Whether the line sets `CDPATH` and moves.
    ///
    /// Then the folder `cd` finds on it is the name `PWD` takes.
    fn moves_by_cdpath(&self) -> bool {
        self.cds.all > 0 && (self.options.cdable || self.variables.reassigned("CDPATH"))
    }

    /// Judges each value with `$PWD` in it against every `cd` of the line.
    ///
    /// This runs after the whole line is read. Such a value is expanded
    /// where it runs. So every `cd` counts, not only the ones before it:
    /// those after it, and those in loops, functions and trap actions.
    pub(crate) fn settle_pwd(&mut self) {
        if self.locations.pwd.unplain || self.locations.pwd.physical || self.moves_by_cdpath() {
            if let Some(value) = self.locations.pwd.used.take() {
                self.problem(
                    Rule::Unknown,
                    "sets a variable the shell runs later to a value with the working directory in it, and the line moves to a folder whose name may hold code",
                    Some(&value),
                );
            }
        }
    }

    /// Moves the line by a `cd` to `target`, read as a `shell` path.
    ///
    /// The value `ran` tells whether the `cd` may not have run. Then the line
    /// may still be where it was.
    pub(super) fn move_line(&mut self, target: &Arg, shell: Shell, ran: CdRan) {
        self.cds.count();
        self.note_moved();
        self.cds.relative += usize::from(!whole_path(target, shell));
        if shell == Shell::Posix && target.known().is_some_and(names_after_dots) {
            self.locations.pwd.climbed = true;
        }
        let dir = self.moved_to(self.locations.dir.as_deref(), target, shell);
        // Every other folder the line may be in moves too; a `cd` that
        // may not have run also leaves the line where it was.
        let mut elsewhere: Vec<Dir> = self
            .locations
            .elsewhere
            .iter()
            .map(|from| Some(Rc::new(self.moved_to(from.as_deref(), target, shell))))
            .collect();
        if ran == CdRan::Maybe {
            elsewhere.push(self.locations.dir.clone());
            elsewhere.extend(self.locations.elsewhere.iter().cloned());
        }
        // The folders a plain `cd` that failed left the line in move on
        // too. A `cd` that may not have run keeps them as they were. A
        // plain one that may have failed keeps every folder the line may be
        // in now (see [`Locations::stayed`]).
        let mut stayed: Vec<Dir> = self
            .locations
            .stayed
            .iter()
            .map(|from| Some(Rc::new(self.moved_to(from.as_deref(), target, shell))))
            .collect();
        let mut added = Vec::new();
        if ran == CdRan::Maybe {
            stayed.extend(self.locations.stayed.iter().cloned());
        } else if !steps_up(target, shell) {
            added = std::iter::once(self.locations.dir.clone())
                .chain(self.locations.elsewhere.iter().cloned())
                .chain(self.locations.stayed.iter().cloned())
                .filter(|folder| !stayed.contains(folder))
                .collect();
            stayed.extend(added.iter().cloned());
        }
        // The folder holds code when the target does, since it replaced the
        // folder or was put after it. It also does when the folder did and
        // the target was put after it: a join is longer than its target.
        // Only the target is read, never the whole folder again.
        let target_text = target.known();
        self.locations.dir_holds_code = match &dir {
            Arg::Known(text) => {
                target_text.is_none_or(holds_code)
                    || (self.locations.dir_holds_code && target_text != Some(text.as_str()))
            }
            _ => true,
        };
        self.locations.pwd.unplain |= self.locations.dir_holds_code;
        self.locations.dir = Some(Rc::new(dir));
        self.locations.set_elsewhere(elsewhere);
        self.set_stayed(stayed);
        added.retain(|folder| self.locations.stayed.contains(folder));
        self.locations.last_cd_stayed = added;
    }

    /// Keeps PowerShell's location stacks for `unit`, which is about to be added.
    ///
    /// See [`LocationStacks`](crate::unit::split::LocationStacks):
    /// - `Push-Location` saves where the line is;
    /// - `Set-Location -StackName` picks the stack;
    /// - `Pop-Location` takes the last folder saved, which is returned when
    ///   the line goes back to it.
    ///
    /// A step the line may or may not take, or take again, leaves every stack
    /// unknown. So does a block or a script the guard does not read that may
    /// move the line (`moves`: `& $b`, `iex $s`). It may save or take a
    /// folder too.
    pub(super) fn location_step(&mut self, unit: &Unit, moves: bool) -> Option<Saved> {
        if unit.acts.relocates || (moves && unit.key().as_deref() == Some("invoke-expression")) {
            self.powershell.stack_steps += 1;
            self.powershell.stacks.lost = true;
            return None;
        }
        let key = unit.key()?;
        // An alias of a location cmdlet's name (`Set-Alias popd Get-Date`),
        // or of a dynamic name, may stand in for it.
        if renames_location(unit, &key) {
            self.powershell.lose_locations();
            return None;
        }
        if !matches!(
            key.as_str(),
            "push-location" | "pop-location" | "set-location"
        ) {
            return None;
        }
        let params = crate::powershell::Params::cmdlet(&unit.args, &crate::powershell::LOCATION);
        let named = params.has(&["stackname"]);
        // In a later stage of a pipeline it runs once for each item, which
        // may give it its folder and its stack (`$s | Pop-Location`).
        let piped = unit.stage.is_some_and(|stage| stage.index > 0);
        if key == "set-location" && !named && !piped {
            return None;
        }
        self.powershell.stack_steps += 1;
        if !self.location_step_is_certain(unit, &key, piped) {
            self.powershell.stacks.lost = true;
            if key == "set-location" {
                self.powershell.stacks.default = Stack::Unknown;
            }
            return None;
        }
        let name = self.stack_name(&params, named);
        match key.as_str() {
            "set-location" => {
                self.powershell.stacks.default = name.map_or(Stack::Unknown, Stack::Named);
                None
            }
            "push-location" => {
                self.push_location(name);
                None
            }
            _ => self.pop_location(name),
        }
    }

    /// Whether a location step surely runs once, here, with its own words.
    ///
    /// It runs on a path always taken, outside loops and bodies, and not
    /// wrapped or piped.
    fn location_step_is_certain(&self, unit: &Unit, key: &str, piped: bool) -> bool {
        self.depth.branches == self.depth.always_taken
            && self.depth.repeats == 0
            && self.depth.bodies == 0
            && unit.wrappers.is_empty()
            && !piped
            && crate::powershell::location_binds(&unit.args, key)
    }

    /// Returns the stack a location step names, in lower case.
    ///
    /// It is `None` when the name is dynamic (`-StackName $s`, or no value at
    /// all).
    fn stack_name(&self, params: &crate::powershell::Params<'_>, named: bool) -> Option<String> {
        if named {
            match params.values(&["stackname"]).first() {
                Some(Arg::Known(name)) => Some(name.to_ascii_lowercase()),
                _ => None,
            }
        } else {
            match &self.powershell.stacks.default {
                Stack::Session => Some("default".to_string()),
                Stack::Named(name) => Some(name.clone()),
                Stack::Unknown => None,
            }
        }
    }

    /// Saves where the line is on the stack `name` (`Push-Location`).
    ///
    /// An unknown name leaves every stack unknown.
    fn push_location(&mut self, name: Option<String>) {
        let Some(name) = name else {
            self.powershell.stacks.lost = true;
            return;
        };
        let saved = Saved {
            dir: self.locations.dir.clone(),
            dir_code: self.locations.dir_holds_code,
            elsewhere: self.locations.elsewhere.clone(),
            stayed: self.locations.stayed.clone(),
        };
        match self
            .powershell
            .stacks
            .by_name
            .iter_mut()
            .find(|(n, _)| *n == name)
        {
            Some((_, stack)) => stack.push(saved),
            None => self.powershell.stacks.by_name.push((name, vec![saved])),
        }
    }

    /// Takes the last folder saved on the stack `name` (`Pop-Location`).
    ///
    /// It is `None` when no stack can be read.
    fn pop_location(&mut self, name: Option<String>) -> Option<Saved> {
        let Some(name) = name else {
            self.powershell.stacks.lost = true;
            return None;
        };
        if self.powershell.stacks.lost {
            return None;
        }
        let stack = self
            .powershell
            .stacks
            .by_name
            .iter_mut()
            .find(|(n, _)| *n == name)
            .map(|(_, stack)| stack);
        // A stack the line did not fill holds what the session saved
        // before it: from here on no stack can be read.
        let saved = stack.and_then(Vec::pop);
        if saved.is_none() {
            self.powershell.stacks.lost = true;
        }
        saved
    }

    /// Returns where a `cd` to `target` takes the line from `from`.
    pub(super) fn moved_to(&self, from: Option<&Arg>, target: &Arg, shell: Shell) -> Arg {
        match crate::path::within(from, target, shell) {
            // Once the line makes a drive, a drive letter may name it: the
            // place is dynamic.
            Arg::Known(text)
                if self.powershell.psdrive && crate::path::drive_of(&text).is_some() =>
            {
                Arg::Unknown(text)
            }
            // A folder spelt longer, or deeper, than any a system opens: every
            // path read from it would cost its length. A `cd` folds the `..` it
            // applies, so such a spelling is folded. Going down and back up is
            // no longer than staying. The folding is skipped when a `cd` may
            // have followed a link physically. When it is still too long, the
            // folder is not followed.
            Arg::Known(text) if too_long(&text) => {
                let folded = (shell != Shell::Posix
                    || !(self.locations.pwd.physical || self.locations.pwd.climbed))
                    .then(|| fold_dots(&text, shell))
                    .flatten()
                    .filter(|folded| !too_long(folded));
                match folded {
                    Some(folded) => Arg::Known(folded),
                    None => Arg::Unknown(target.text().to_string()),
                }
            }
            dir => dir,
        }
    }

    /// Notes that a failed plain `cd` may have left the line in each of `folders`.
    ///
    /// See [`Locations::stayed`]. Each folder is kept once, and not where the
    /// walk has the line. Past [`MAX_ELSEWHERE`], the files written so far
    /// are judged by their name instead (see [`Self::written_by_name`]). The
    /// line is then [`Locations::adrift`]. Once it is, it may be anywhere
    /// already. No folder is kept, and the files written since are judged by
    /// their name too.
    pub(super) fn set_stayed(&mut self, folders: Vec<Dir>) {
        let mut kept = self.locations.distinct(folders);
        if self.locations.adrift || kept.len() > MAX_ELSEWHERE {
            self.written_by_name();
            self.locations.adrift = true;
            kept.clear();
        }
        self.locations.stayed = kept;
    }

    /// Counts each file written so far as written in every folder, by its name.
    ///
    /// This is for when a plain `cd` that failed may have left the line in
    /// more folders than are kept. The line may then be in any of them. Each
    /// file written so far counts as written in every folder by its name
    /// (see [`Output::unsure_writes`]). So a later run of a script of that
    /// name, from any folder, may be it. A run of another name stays what it
    /// was.
    fn written_by_name(&mut self) {
        // A write placed from one of the other folders the line may be in
        // is not one of the files written (see [`Write::in_other_folder`]).
        let redirects = self
            .output
            .writes
            .get(self.locations.named_writes..)
            .unwrap_or_default();
        let mut named: Vec<Write> = redirects
            .iter()
            .filter(|write| !write.in_other_folder)
            .cloned()
            .collect();
        for unit in self
            .output
            .units
            .get(self.locations.named_units..)
            .unwrap_or_default()
        {
            named.extend(
                crate::programs::written_files::written_by(unit)
                    .into_iter()
                    .map(|target| Write {
                        shell: unit.shell,
                        target,
                        dir: unit.dir.clone(),
                        dotglob: unit.standing.dotglob,
                        line_part: unit.line_part.clone(),
                        spot: None,
                        in_other_folder: false,
                        other_folder_by_value: false,
                    }),
            );
        }
        self.locations.named_writes = self.output.writes.len();
        self.locations.named_units = self.output.units.len();
        self.output.unsure_writes.extend(named);
    }

    /// Starts what is read next in `target`, as a process started there does.
    ///
    /// An example is a PowerShell job's `-WorkingDirectory`. It is no `cd` of
    /// this shell, so the caller puts the line back where it was afterwards.
    pub(crate) fn enter(&mut self, target: &Arg, shell: Shell) {
        let dir = self.moved_to(self.locations.dir.as_deref(), target, shell);
        let elsewhere = self
            .locations
            .elsewhere
            .iter()
            .map(|from| Some(Rc::new(self.moved_to(from.as_deref(), target, shell))))
            .collect();
        let stayed = self
            .locations
            .stayed
            .iter()
            .map(|from| Some(Rc::new(self.moved_to(from.as_deref(), target, shell))))
            .collect();
        let target_text = target.known();
        self.locations.dir_holds_code = match &dir {
            Arg::Known(text) => {
                target_text.is_none_or(holds_code)
                    || (self.locations.dir_holds_code && target_text != Some(text.as_str()))
            }
            _ => true,
        };
        self.locations.dir = Some(Rc::new(dir));
        self.locations.set_elsewhere(elsewhere);
        self.set_stayed(stayed);
    }

    /// Starts what a wrapper runs in `target`, the folder its own option names.
    ///
    /// Examples are `env -C DIR`, `pnpm --dir DIR`,
    /// `Start-Process -WorkingDirectory DIR` and `start /d DIR`. The folder is
    /// read as a `shell` path. Every folder the line may be in moves there,
    /// as for a `cd` that ran. The
    /// wrapper fails rather than run its program anywhere else. The move is
    /// that program's alone: [`Self::leave_folders`] puts the line back.
    pub(crate) fn start_in(&mut self, target: &Arg, shell: Shell) {
        self.program_env.starts_elsewhere();
        self.locations.wrapped_from.push(self.dir_snapshot());
        if shell == Shell::Cmd {
            // `start /d` names the whole folder: its drive too, and a network
            // path is on a drive the line does not name.
            match target.known() {
                Some(text) if text.starts_with(r"\\") || text.starts_with("//") => {
                    self.cmd.change_drive(None);
                }
                Some(text) => {
                    if let Some(letter) = crate::path::drive_of(text) {
                        self.cmd.change_drive(Some(letter));
                    }
                }
                None => self.cmd.change_drive(None),
            }
        }
        let dir = self.moved_to(self.locations.dir.as_deref(), target, shell);
        let elsewhere: Vec<Dir> = self
            .locations
            .elsewhere
            .iter()
            .map(|from| Some(Rc::new(self.moved_to(from.as_deref(), target, shell))))
            .collect();
        let stayed: Vec<Dir> = self
            .locations
            .stayed
            .iter()
            .map(|from| Some(Rc::new(self.moved_to(from.as_deref(), target, shell))))
            .collect();
        // As for a `cd`: the folder holds code when the target does, or when
        // the folder did and the target was put after it.
        let target_text = target.known();
        self.locations.dir_holds_code = match &dir {
            Arg::Known(text) => {
                target_text.is_none_or(holds_code)
                    || (self.locations.dir_holds_code && target_text != Some(text.as_str()))
            }
            _ => true,
        };
        self.locations.pwd.unplain |= self.locations.dir_holds_code;
        self.locations.dir = Some(Rc::new(dir));
        self.locations.set_elsewhere(elsewhere);
        self.set_stayed(stayed);
    }

    /// Puts the line back where it was before wrappers' folders since `mark`.
    ///
    /// Those are the folders wrappers started their programs in (see
    /// [`Self::start_in`]).
    pub(crate) fn leave_folders(&mut self, mark: usize) {
        if mark < self.locations.wrapped_from.len() {
            let mut left = self.locations.wrapped_from.split_off(mark);
            let place = left.swap_remove(0);
            self.restore_dir(place);
        }
    }

    /// Runs what comes next from a dynamic folder, `why`, as a `cd` there would.
    ///
    /// It is for the script a program runs in a folder of its own choosing
    /// (`git submodule foreach`). Put the line back with [`Self::restore_dir`]
    /// from a [`Self::dir_snapshot`] taken before.
    pub(crate) fn move_unknown(&mut self, why: &str) {
        self.cds.count();
        self.note_moved();
        self.locations.dir = Some(Rc::new(Arg::Unknown(why.to_string())));
        self.locations.dir_holds_code = true;
        self.locations.pwd.unplain = true;
        self.locations.elsewhere.clear();
        self.locations.stayed.clear();
        self.locations.last_cd_stayed.clear();
    }

    /// Returns where the line has moved to, to put back after a subshell or script.
    ///
    /// The `cd` of such a subshell or nested script must not reach the rest of
    /// the line.
    pub(crate) fn dir_snapshot(&self) -> SavedLocation {
        SavedLocation {
            dir: self.locations.dir.clone(),
            dir_code: self.locations.dir_holds_code,
            drive: self.cmd.current,
            drive_guess: self.cmd.guess,
            moves: self.cds.in_shell,
            later: self.bodies.later.len(),
            maybe_moved: self.locations.maybe_moved,
            elsewhere: self.locations.elsewhere.clone(),
            stayed: self.locations.stayed.clone(),
            locations: self.powershell.stacks.clone(),
        }
    }

    /// Puts the line back where it was.
    ///
    /// An action that runs later, set inside what ended, is settled by the
    /// `cd`s inside it. The rest of the line counts against it as it would
    /// against one set before.
    pub(crate) fn restore_dir(&mut self, place: SavedLocation) {
        let inside = self.bodies.later.split_off(place.later);
        for mut later in inside {
            if later.moved_since(self.cds.in_shell, self.cds.all) {
                self.output.move_later(&later);
            } else {
                later.moves = place.moves;
                self.bodies.later.push(later);
            }
        }
        self.locations.dir = place.dir;
        self.locations.dir_holds_code = place.dir_code;
        self.cmd.current = place.drive;
        self.cmd.guess = place.drive_guess;
        self.cds.in_shell = place.moves;
        self.locations.maybe_moved = place.maybe_moved;
        self.locations.elsewhere = place.elsewhere;
        self.locations.stayed = place.stayed;
        self.powershell.stacks = place.locations;
        self.locations.last_cd_stayed.clear();
    }
}
