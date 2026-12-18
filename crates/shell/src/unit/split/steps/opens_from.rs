//! Where a unit opens from: the folder it runs in.
//!
//! That folder is known once the walk has seen what moved before it.

use std::ops::Range;
use std::rc::Rc;

use super::folders::CdRan;
use crate::unit::cd_target::{moves_to, Dir};
use crate::unit::limits::MAX_CALL_STARTS;
use crate::unit::split::{Moved, Split};
use crate::unit::walk_types::{OpensFrom, Start, Went};
use crate::Rule;

/// A folder a redirect opens its file from (see [`Split::redirect_dirs`]).
pub(super) struct RedirectDir {
    /// The folder.
    pub(super) dir: Dir,
    /// Whether it is one of the other folders the line may be in.
    ///
    /// Those are the folders [`crate::unit::Unit::others`] holds.
    pub(super) in_other_folder: bool,
}

/// Whether what is read from where a command starts holds anything that
/// runs (see [`Split::enter_start`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StartRead {
    /// Nothing in it runs (`cd sub`), so where it is read from does not matter.
    Plain,
    /// Something in it may run, such as a substitution.
    MayRun,
}

impl StartRead {
    /// Gives [`Self::Plain`] when `plain`, otherwise [`Self::MayRun`].
    pub(crate) fn plain_if(plain: bool) -> Self {
        if plain {
            Self::Plain
        } else {
            Self::MayRun
        }
    }
}

/// How a redirect names its file, which tells whether a function's `cd`
/// places it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileNaming {
    /// By the folder it is opened from (`> out.txt`).
    ByFolder,
    /// Not by folder (`2>&1`, `> /dev/null`).
    ///
    /// The folder of a call to a function that moves the line does not place
    /// it.
    Fixed,
}

/// What [`Split::opens_before`] places a redirect from.
///
/// - The folder the body starts in.
/// - Where the line stays.
/// - The body's units.
/// - How many `cd`s had been read, and how many this shell had run, when the
///   statement began.
pub(crate) struct OpensBefore {
    pub(crate) start: OpensFrom,
    pub(crate) stays: OpensFrom,
    pub(crate) units: Range<usize>,
    pub(crate) moved_before: usize,
    pub(crate) moves_before: usize,
}

impl Split {
    /// Returns the folders where the moving functions called in `units` were defined.
    ///
    /// These are functions that move the line. A call opens its redirects
    /// before the body runs, from where the line is then. The walk takes
    /// that to be one of these folders.
    ///
    /// The walk applies the body's `cd` once, where the function is defined.
    /// So that is the folder the call starts in only when all of these hold:
    /// - nothing has moved the line since. `moved_at` is how many `cd`s had
    ///   been read when the redirected statement began.
    /// - the function has not been called before;
    /// - the line was surely there when the function was defined.
    ///
    /// When it is not certain, the call starts in a dynamic folder.
    fn function_starts(&mut self, units: Range<usize>, moved_at: usize) -> Vec<Dir> {
        if self.definitions.moving_definitions == 0 {
            return Vec::new();
        }
        // As for [`Self::starts_in`], a range is read once however many
        // redirects ask for it.
        let key = (units.start, units.end);
        if let Some(starts) = self.cds.called_cache.get(&key) {
            return starts.clone();
        }
        let mut starts = Vec::new();
        let mut unsure = Vec::new();
        let mut over = false;
        'units: for unit in self.output.units.get(units.clone()).into_iter().flatten() {
            for index in self.definitions.names.calling(unit) {
                let Some(function) = self
                    .definitions
                    .reaching
                    .get(index)
                    .filter(|function| function.moves)
                else {
                    continue;
                };
                if !starts.contains(&function.dir) {
                    if starts.len() >= MAX_CALL_STARTS {
                        over = true;
                        break 'units;
                    }
                    starts.push(function.dir.clone());
                }
                let before = self
                    .definitions
                    .names
                    .first_call(&function.name)
                    .is_some_and(|first| first < units.start);
                if function.unsure || before || function.moved != moved_at || self.depth.repeats > 0
                {
                    // The line may have been where it began when the
                    // definition was read.
                    if function.unsure && !starts.contains(&None) {
                        starts.push(None);
                    }
                    unsure.push(function.name.clone());
                }
            }
        }
        if over {
            self.problem(
                Rule::Unknown,
                "redirects calls to more functions that move the line, each from another folder, than it reads",
                None,
            );
        }
        self.problems_once(
            unsure,
            "redirects a call to a function that moves the line from a folder only known when it runs",
        );
        self.cds.called_cache.insert(key, starts.clone());
        starts
    }

    /// Returns where the redirects on a group, a loop or a branch open files
    /// from.
    ///
    /// The body is `units`, and the files are opened before any of it runs.
    /// They open from:
    /// - `start` (see [`Self::opens_here`]) when the body moves the line;
    /// - `stays` when it does not: where the line is when the redirect is read.
    ///   For the last command of a list, it is `Locations::opens_now` before
    ///   it.
    /// - the folder a function the body calls was defined in, when that
    ///   function moves the line.
    ///
    /// `moved_before` is how many `cd`s had been read when the statement
    /// began. `moves_before` is how many this shell had run. The body moves
    /// the line only if it ran one that a subshell did not give back.
    /// `naming` tells how the redirect names its file.
    ///
    /// When the body holds a `cd` that may not have run, the redirect still
    /// opens from where it started. A later run of a file it wrote is also
    /// judged from where the line began (see [`Locations::elsewhere`]).
    pub(crate) fn opens_before(&mut self, before: OpensBefore, naming: FileNaming) -> OpensFrom {
        let OpensBefore {
            start,
            stays,
            units,
            moved_before,
            moves_before,
        } = before;
        let moved = self.cds.in_shell != moves_before;
        let mut dirs = if naming == FileNaming::ByFolder {
            self.function_starts(units, moved_before)
        } else {
            Vec::new()
        };
        if dirs.is_empty() {
            return if moved { start } else { stays };
        }
        if moved {
            match start {
                OpensFrom::Start(start) | OpensFrom::Both(start) => {
                    let Start { dir, others, .. } = *start;
                    dirs.push(dir);
                    dirs.extend(others);
                }
                OpensFrom::Among(more) => dirs.extend(more),
                OpensFrom::Line => {}
            }
        }
        OpensFrom::Among(dirs)
    }

    /// Returns where the redirects on `units` open their files from.
    ///
    /// They open from the folder the first unit that moves the line starts
    /// in (`cd`, `pushd`, `Set-Location`). The shell opens them before it
    /// runs. When no unit moves the line, they open where the line is.
    ///
    /// `naming` tells how the redirect names its file. One not named by folder
    /// (`2>&1`, `> /dev/null`) is not placed from the folder of a call to a
    /// function that moves the line.
    pub(crate) fn starts_in(&mut self, units: Range<usize>, naming: FileNaming) -> OpensFrom {
        let key = (units.start, units.end);
        let mover = self.mover(units);
        let Some((index, unit)) =
            mover.and_then(|index| self.output.units.get(index).map(|unit| (index, unit)))
        else {
            let starts = if naming == FileNaming::ByFolder {
                self.function_starts(key.0..key.1, self.cds.all)
            } else {
                Vec::new()
            };
            if !starts.is_empty() {
                return OpensFrom::Among(starts);
            }
            // Where the first of them started, with the other folders the
            // line may have been in then. The last command of a list after
            // `&&` runs only when a plain `cd` before it did not fail. Once
            // the list has ended, the line no longer says so.
            return self
                .output
                .units
                .get(key.0)
                .filter(|_| key.0 < key.1)
                .map_or(OpensFrom::Line, |unit| {
                    OpensFrom::start(unit.dir.clone(), unit.others(), !unit.elsewhere.is_empty())
                });
        };
        if self.cds.unsure_starts.contains(&index) {
            // While what the command expands is read from where it started
            // (see [`Self::enter_start`]), where it went is set aside.
            let went = self
                .cds
                .entered_starts
                .iter()
                .rev()
                .flatten()
                .find(|moved| moved.mover == index)
                .map_or(Went::Here, |moved| Went::To(moved.dir.clone()));
            OpensFrom::both(unit.dir.clone(), unit.others(), went)
        } else {
            OpensFrom::sure_start(unit.dir.clone(), unit.others())
        }
    }

    /// Returns the first of `units` that moves the line, by its index in
    /// [`Output::units`].
    ///
    /// Such a unit is a `cd`, `pushd` or `Set-Location`. The units are only
    /// added to, so a range holds the same units each time it is asked for. So
    /// each range is read once, however often it is asked for.
    fn mover(&mut self, units: Range<usize>) -> Option<usize> {
        let key = (units.start, units.end);
        if let Some(mover) = self.cds.starts_cache.get(&key) {
            return *mover;
        }
        let start = units.start;
        let mover = self
            .output
            .units
            .get(units)
            .into_iter()
            .flatten()
            .position(|unit| moves_to(unit).is_some())
            .map(|index| start + index);
        self.cds.starts_cache.insert(key, mover);
        mover
    }

    /// Reads what comes next from where the line was before `units` moved it.
    ///
    /// It reads from there before the first of `units` that moves the line,
    /// until [`Self::leave_start`]. The shell expands a command's words,
    /// redirects, here-documents and here-strings before the command runs. So
    /// what a substitution in them runs starts where the `cd` does, not where
    /// it goes (`cd sub <<< "$(cat ../x)"`).
    ///
    /// The `cd` may start from a folder that is not certain. A loop or a
    /// function body runs again from where its last pass went (see
    /// [`Cds::unsure_starts`]). Then the line may also be where it went. When
    /// none of `units` moves the line, or `read` tells what is read holds
    /// nothing that runs (`cd sub`), nothing changes. Kept in the split, not
    /// in the walk's frame, which recurses once for each level of the parse
    /// tree.
    pub(crate) fn enter_start(&mut self, units: &Range<usize>, read: StartRead) {
        if read == StartRead::Plain {
            self.cds.entered_starts.push(None);
            return;
        }
        let moved = self.mover(units.clone()).and_then(|mover| {
            let unit = self.output.units.get(mover)?;
            let (dir, mut elsewhere, stayed, adrift) = (
                unit.dir.clone(),
                unit.elsewhere.clone(),
                unit.stayed.clone(),
                unit.standing.adrift,
            );
            if self.cds.unsure_starts.contains(&mover) {
                elsewhere.extend(self.locations.places());
            }
            // `$PWD` is plain text only when it is so in both folders.
            let code = self.locations.dir_holds_code || self.cds.code_starts.contains(&mover);
            let moved = Moved {
                mover,
                moves: self.cds.in_shell,
                dir: std::mem::replace(&mut self.locations.dir, dir),
                dir_code: std::mem::replace(&mut self.locations.dir_holds_code, code),
                elsewhere: std::mem::take(&mut self.locations.elsewhere),
                stayed: std::mem::replace(&mut self.locations.stayed, stayed),
                adrift: std::mem::replace(&mut self.locations.adrift, adrift),
                last_stayed: std::mem::take(&mut self.locations.last_cd_stayed),
            };
            self.locations.set_elsewhere(elsewhere);
            Some(moved)
        });
        self.cds.entered_starts.push(moved);
    }

    /// Puts the line back where the command the last [`Self::enter_start`] read
    /// from moved it to.
    ///
    /// When what was read in between moved the line itself (see
    /// `Cds::moved_since_start`), the command moves it on from there, and may
    /// not have moved it at all.
    pub(crate) fn leave_start(&mut self) {
        if let Some(mover) = self.step_out() {
            self.move_on(mover);
        }
    }

    /// Reads what comes next from the folders `from` names, until [`Self::leave_from`].
    ///
    /// A redirect read now opens its file from them (see
    /// [`Self::redirect_dirs`]). The shell expands a here-string or a
    /// here-document on a group, a loop or a branch before the body runs. So
    /// what a substitution in it runs starts where the statement begins, not
    /// where the body left the line. An example is
    /// `if true; then cd sub || exit; fi <<< "$(rm -rf ../x)"`. `$PWD` there
    /// is plain text only when it is so wherever the line has been.
    pub(crate) fn enter_from(&mut self, from: &OpensFrom) {
        let (dir, elsewhere) = match from {
            OpensFrom::Line => {
                self.cds.entered_starts.push(None);
                return;
            }
            OpensFrom::Start(start) => (start.dir.clone(), start.others.clone()),
            OpensFrom::Both(start) => {
                let mut others = start.others.clone();
                others.push(match &start.went {
                    Went::Here => self.locations.dir.clone(),
                    Went::To(dir) => dir.clone(),
                });
                (start.dir.clone(), others)
            }
            OpensFrom::Among(dirs) => {
                let mut others: Vec<Dir> = dirs.iter().skip(1).cloned().collect();
                others.push(self.locations.dir.clone());
                (
                    dirs.first()
                        .cloned()
                        .unwrap_or_else(|| self.locations.dir.clone()),
                    others,
                )
            }
        };
        let code = self.locations.dir_holds_code || self.locations.pwd.unplain;
        let moved = Moved {
            mover: usize::MAX,
            moves: self.cds.in_shell,
            dir: std::mem::replace(&mut self.locations.dir, dir),
            dir_code: std::mem::replace(&mut self.locations.dir_holds_code, code),
            elsewhere: std::mem::take(&mut self.locations.elsewhere),
            stayed: std::mem::take(&mut self.locations.stayed),
            adrift: std::mem::replace(&mut self.locations.adrift, false),
            last_stayed: std::mem::take(&mut self.locations.last_cd_stayed),
        };
        self.locations.set_elsewhere(elsewhere);
        self.cds.entered_starts.push(Some(moved));
    }

    /// Puts the line back where it was before the last [`Self::enter_from`].
    ///
    /// What was read in between is a POSIX substitution, which runs in a
    /// subshell of its own and moves no later command.
    pub(crate) fn leave_from(&mut self) {
        if let Some(moved) = self.cds.entered_starts.pop().flatten() {
            self.locations.dir = moved.dir;
            self.locations.dir_holds_code = moved.dir_code;
            self.locations.elsewhere = moved.elsewhere;
            self.locations.stayed = moved.stayed;
            self.locations.adrift = moved.adrift;
            self.locations.last_cd_stayed = moved.last_stayed;
        }
    }

    /// Ends the last [`Self::enter_start`] as [`Self::leave_start`] does, or steps out.
    ///
    /// What was read in between may have moved the line itself. Then the
    /// line is left where that left it. The answer is the command that moves
    /// it on, for [`Self::move_on`] once the rest of what the command expands
    /// is read. A PowerShell command's later arguments run where an earlier
    /// `$()` left the session, before the command does.
    pub(crate) fn step_out(&mut self) -> Option<usize> {
        let moved_inside = self.cds.moved_since_start();
        let moved = self.cds.entered_starts.pop().flatten()?;
        if moved_inside {
            return Some(moved.mover);
        }
        self.locations.dir = moved.dir;
        self.locations.dir_holds_code = moved.dir_code;
        self.locations.elsewhere = moved.elsewhere;
        self.locations.stayed = moved.stayed;
        self.locations.adrift = moved.adrift;
        self.locations.last_cd_stayed = moved.last_stayed;
        None
    }

    /// Moves the line on from where it is by `mover`.
    ///
    /// The function [`Self::step_out`] gave `mover` back. The move may fail and
    /// leave the line there.
    pub(crate) fn move_on(&mut self, mover: usize) {
        if let Some((target, shell)) = self.output.moved_on_to(mover) {
            self.move_line(&target, shell, CdRan::Maybe);
        }
    }

    /// Returns where a redirect read before [`Self::move_on`] opens its file from.
    ///
    /// It returns where the line is, and where `mover` will move it on to from
    /// there.
    pub(crate) fn opens_moved_on(&self, mover: usize) -> OpensFrom {
        let Some((target, shell)) = self.output.moved_on_to(mover) else {
            return OpensFrom::Line;
        };
        let went = self.moved_to(self.locations.dir.as_deref(), &target, shell);
        let mut others: Vec<Dir> = self
            .locations
            .elsewhere
            .iter()
            .chain(&self.locations.stayed)
            .map(|from| Some(Rc::new(self.moved_to(from.as_deref(), &target, shell))))
            .collect();
        others.extend(self.locations.others());
        OpensFrom::both(Some(Rc::new(went)), others, Went::Here)
    }

    /// Returns the folders a redirect read now opens its file from.
    ///
    /// There is one, or two when it is not certain where the unit it is on
    /// starts. The other folders the line may be in then come after those
    /// (see [`Unit::others`]). Each is marked with whether it is one of
    /// these others.
    pub(super) fn redirect_dirs(&self) -> Vec<RedirectDir> {
        let (dirs, also) = match &self.redirections.opens_from {
            OpensFrom::Line => (vec![self.locations.dir.clone()], self.locations.others()),
            OpensFrom::Start(start) => (vec![start.dir.clone()], start.others.clone()),
            OpensFrom::Both(start) => (
                vec![
                    start.dir.clone(),
                    match &start.went {
                        Went::Here => self.locations.dir.clone(),
                        Went::To(dir) => dir.clone(),
                    },
                ],
                start.others.clone(),
            ),
            OpensFrom::Among(dirs) => (
                dirs.iter()
                    .cloned()
                    .chain(std::iter::once(self.locations.dir.clone()))
                    .collect(),
                Vec::new(),
            ),
        };
        let mut placed: Vec<RedirectDir> = dirs
            .into_iter()
            .map(|dir| RedirectDir {
                dir,
                in_other_folder: false,
            })
            .collect();
        for dir in also {
            if !placed.iter().any(|known| known.dir == dir) {
                placed.push(RedirectDir {
                    dir,
                    in_other_folder: true,
                });
            }
        }
        placed
    }

    /// Returns where a redirect on a group, loop or branch beginning now opens its
    /// file.
    ///
    /// It opens it from the folder the line is in now.
    ///
    /// The body may then run again from where its last pass left the line.
    /// Or an earlier `cd` may not have moved the line. Then either may be
    /// the one, and the redirect is also placed from where the line is when
    /// it is read.
    pub(crate) fn opens_here(&self) -> OpensFrom {
        if self.locations.maybe_moved {
            // The `cd` that may not have run could have left the line where
            // it began.
            OpensFrom::Among(vec![self.locations.dir.clone(), None])
        } else if self.depth.repeats > 0 {
            OpensFrom::both(
                self.locations.dir.clone(),
                self.locations.others(),
                Went::Here,
            )
        } else {
            OpensFrom::sure_start(self.locations.dir.clone(), self.locations.others())
        }
    }
}
