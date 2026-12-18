//! Where the line is.
//!
//! It holds the folder the `cd`s read so far moved it to, and the others it may
//! be in.

use std::rc::Rc;

use crate::unit::cd_target::{add_folder, folder_key, others, Dir};
use crate::unit::limits::MAX_ELSEWHERE;
use crate::unit::split::{BodyStart, Pwd, SavedLocation};
use crate::unit::walk_types::OpensFrom;
use crate::unit::Arg;
use crate::unit::Split;
use crate::Shell;

/// Where the line is.
///
/// It holds the folder the `cd`s read so far moved it to, and the others it may
/// be in.
#[derive(Debug, Default)]
pub(crate) struct Locations {
    /// Where the `cd`s read so far moved to.
    pub(in crate::unit) dir: Dir,
    /// Whether `dir` is a place the line moved to that may hold code.
    ///
    /// It may when its name may hold code (see [`holds_code`]), or when it is
    /// dynamic. It is kept as the `cd`s are read, so the folder's whole name is
    /// not read again after each one.
    pub(in crate::unit) dir_holds_code: bool,
    /// Whether a `cd` read so far may not have moved the line.
    ///
    /// It may not have when it sits in a branch, a loop, a function body, a
    /// pipeline stage or the background, or is the left side of `||`. Where the
    /// next `cd` starts is then not certain.
    pub(in crate::unit) maybe_moved: bool,
    /// Whether a failed plain `cd` once left more than [`MAX_ELSEWHERE`] folders.
    ///
    /// These are the folders a plain `cd` that failed may have left the line
    /// in. From then on a later command's paths are also judged from a dynamic
    /// folder (see [`Unit::others`]). That folder stands for every folder such
    /// a `cd` may leave the line in. So none is kept (see `Split::set_stayed`).
    pub(in crate::unit) adrift: bool,
    /// The other folders the line may be in now, besides [`Locations::dir`].
    ///
    /// Each is where the line was before a `cd` that may not have run. Such
    /// a `cd` is:
    /// - in a branch, but not in an `if true` body;
    /// - after `&&` or `||`, or on the left of `||`;
    /// - in a loop or a function body;
    /// - in a pipeline stage or behind a wrapper.
    ///
    /// Each folder is moved on by every `cd` read since. A list of `&&` keeps
    /// the folders it may have stopped in until it ends (see
    /// [`Chain::stops`]).
    ///
    /// A later command's paths and redirects are judged from each of them as
    /// well (see [`Unit::others`]). So is a run of a file the line wrote (see
    /// [`Unit::elsewhere`]). A file written before such a `cd` and run after it
    /// may be the one the line runs. At most [`MAX_ELSEWHERE`] are kept. Past
    /// that, they are one dynamic folder.
    pub(in crate::unit) elsewhere: Vec<Dir>,
    /// The folders the line is still in when a plain `cd` failed.
    ///
    /// A plain `cd` is not in a branch, a loop, a function body or a pipeline
    /// stage, nor behind a wrapper. Those are [`Locations::elsewhere`]'s.
    ///
    /// A `cd` to a folder that is not there prints an error. The shell
    /// (POSIX, cmd, PowerShell) then runs the next command where it was. So
    /// a later command's paths and redirects are judged from each of these
    /// as well (see [`Unit::others`]). A file written before the `cd` and
    /// run after it may be the one the line runs (see [`Unit::stayed`]).
    ///
    /// Each is moved on by every `cd` read since. A command on the right side
    /// of `&&` after the `cd` runs only when it ran. So the list keeps them
    /// until it ends (see [`Chain::stayed`]). A `cd` that only steps up
    /// (`cd ..`) goes back through a folder the line came through, and is
    /// taken as run. There are at most [`MAX_ELSEWHERE`]. Past that, each
    /// file written so far is judged by its name (see
    /// `Split::written_by_name`). None are kept, and the line is
    /// [`Locations::adrift`].
    pub(in crate::unit) stayed: Vec<Dir>,
    /// The folders the last unit added to [`Locations::stayed`], if a plain
    /// `cd`.
    ///
    /// The right side of `&&` after such a `cd` runs only when it ran.
    pub(in crate::unit) last_cd_stayed: Vec<Dir>,
    /// How many of `writes`, and of `units`, have been judged by their name.
    ///
    /// They were judged so when the folders in [`Locations::stayed`] were too
    /// many.
    pub(in crate::unit) named_writes: usize,
    pub(in crate::unit) named_units: usize,
    /// The shell of the last unit the walk added.
    ///
    /// [`Self::distinct`] folds a folder as this shell spells it. It is `None`
    /// before the first unit.
    pub(in crate::unit) last_unit_shell: Option<Shell>,
    /// What the line does to `PWD` (see [`Pwd`]).
    pub(in crate::unit) pwd: Pwd,
    /// Every folder the line may be in when it ends.
    ///
    /// See [`Self::note_end`]. It is where zsh runs a `TRAPEXIT` function.
    pub(in crate::unit) at_end: Vec<Dir>,
    /// Where the line was before each folder a wrapper started its program in.
    ///
    /// See `Split::start_in`. The line is put back there once that program is
    /// read.
    pub(in crate::unit) wrapped_from: Vec<SavedLocation>,
}

/// Where a loop may end once its body has run (see [`Locations::ends_elsewhere`]).
pub(in crate::unit::split) struct LoopEnd {
    /// Whether it may end in a folder new to it.
    pub(in crate::unit::split) new: bool,
    /// Each such folder the walk knows, which is where the next pass starts.
    pub(in crate::unit::split) from: Vec<Dir>,
    /// Whether one of those folders is dynamic.
    pub(in crate::unit::split) unknown: bool,
}

impl Locations {
    /// Returns the folder the `cd`s read so far moved the line to.
    pub(in crate::unit) fn directory(&self) -> Dir {
        self.dir.clone()
    }

    /// Whether the line makes the shell keep the physical path.
    ///
    /// Examples are `cd -P` and `set -P`. The physical path follows a link
    /// before it applies a `..`.
    pub(in crate::unit) fn physical(&self) -> bool {
        self.pwd.physical
    }

    /// Returns where a loop that began at `start` may end, once its body has run.
    ///
    /// A new folder is one the line may not have been in when the loop began.
    pub(in crate::unit::split) fn ends_elsewhere(&self, start: &BodyStart) -> LoopEnd {
        let folds = self.folds();
        let began: Vec<_> = start
            .places
            .iter()
            .map(|place| folder_key(place.as_deref(), folds))
            .collect();
        let lost = self.adrift && !start.adrift;
        let (mut new, mut unknown) = (lost, lost);
        let mut from = Vec::new();
        for place in std::iter::once(&self.dir)
            .chain(&self.elsewhere)
            .chain(&self.stayed)
        {
            if !began.contains(&folder_key(place.as_deref(), folds)) {
                new = true;
                unknown |= place
                    .as_deref()
                    .is_some_and(|place| place.known().is_none());
                add_folder(&mut from, place);
            }
        }
        LoopEnd { new, from, unknown }
    }

    /// Notes where the line ends: every folder it may be in then.
    ///
    /// This is done once the line itself is read, and before the walk puts it
    /// back where it began (see [`Locations::at_end`]).
    pub(in crate::unit) fn note_end(&mut self) {
        self.at_end = std::iter::once(&self.dir)
            .chain(&self.elsewhere)
            .chain(&self.stayed)
            .cloned()
            .collect();
    }

    /// Notes a `PS4` or `BASH_ENV` value written with `$PWD` in it.
    ///
    /// The shell expands it again where it runs, not where it is written.
    pub(in crate::unit) fn pwd_used(&mut self, value: &str) {
        if self.pwd.used.is_none() {
            self.pwd.used = Some(value.to_string());
        }
    }

    /// Notes that the line may also be in each of `folders` (see
    /// [`Locations::elsewhere`]).
    ///
    /// Each is kept once, and not where the walk has the line. More than
    /// [`MAX_ELSEWHERE`] is one dynamic folder.
    pub(in crate::unit::split) fn set_elsewhere(&mut self, folders: Vec<Dir>) {
        let mut kept = self.distinct(folders);
        if kept.len() > MAX_ELSEWHERE {
            kept = vec![Some(Rc::new(Arg::Unknown(
                "where a cd that may not have run left the line".to_string(),
            )))];
        }
        self.elsewhere = kept;
    }

    /// Returns each of `folders` once, and not where the walk has the line.
    ///
    /// Two spellings of a folder whose `..` fold to the same one are one
    /// folder, as a `cd` folds them (`a/..` is where `a` is). This does not
    /// hold when a `cd` may have followed a link physically (see
    /// `Split::moved_to`).
    pub(in crate::unit::split) fn distinct(&self, folders: Vec<Dir>) -> Vec<Dir> {
        let folds = self.folds();
        let here = folder_key(self.dir.as_deref(), folds);
        let keys: Vec<_> = folders
            .iter()
            .map(|folder| folder_key(folder.as_deref(), folds))
            .collect();
        let mut keep = vec![false; keys.len()];
        for (at, folded) in keys.iter().enumerate() {
            let seen = keys
                .iter()
                .zip(&keep)
                .take(at)
                .any(|(earlier, kept)| *kept && earlier == folded);
            keep[at] = *folded != here && !seen;
        }
        folders
            .into_iter()
            .zip(keep)
            .filter_map(|(folder, kept)| kept.then_some(folder))
            .collect()
    }

    /// Returns the shell whose spelling of a folder [`folder_key`] folds.
    ///
    /// It is `None` when a `cd` may have followed a link physically (see
    /// `Split::moved_to`).
    pub(in crate::unit::split) fn folds(&self) -> Option<Shell> {
        self.last_unit_shell
            .filter(|shell| *shell != Shell::Posix || !(self.pwd.physical || self.pwd.climbed))
    }

    /// Returns how many folders the line is still in that wrappers started programs in.
    ///
    /// The count is given to `Split::leave_folders`.
    pub(in crate::unit) fn folders_mark(&self) -> usize {
        self.wrapped_from.len()
    }

    /// Notes that a statement begins, or that one that negates what it runs ends.
    ///
    /// A negating statement is one like `! cd s` or `-not (Set-Location s)`.
    /// The right side of an `&&` after the statement runs when it succeeded.
    /// That says nothing of a plain `cd` before it
    /// (`cd s; [ -d b ] && rm -rf ../x`). So that right side is judged from
    /// the folders that `cd` may have stayed in too (see
    /// `Split::link_start`).
    pub(in crate::unit) fn statement(&mut self) {
        self.last_cd_stayed.clear();
    }

    /// Returns the other folders the line may be in now, besides the walk's
    /// one.
    ///
    /// They are what [`Unit::others`] says for a unit added now.
    pub(in crate::unit::split) fn others(&self) -> Vec<Dir> {
        others(
            self.dir.as_deref(),
            &self.elsewhere,
            &self.stayed,
            self.adrift,
        )
    }

    /// Returns every folder the line may be in now.
    ///
    /// They are where the walk has it, then the others (see
    /// [`Locations::elsewhere`]).
    pub(in crate::unit::split) fn places(&self) -> Vec<Dir> {
        std::iter::once(self.dir.clone())
            .chain(self.elsewhere.iter().cloned())
            .collect()
    }

    /// Returns where the line is now, with the other folders it may be in.
    ///
    /// See [`Unit::others`].
    ///
    /// This is where a redirect on the last command of a list opens, when
    /// that command does not move the line. The list itself may have stopped
    /// elsewhere, or a plain `cd` before `&&` failed. But then its last
    /// command does not run.
    pub(in crate::unit) fn opens_now(&self) -> OpensFrom {
        OpensFrom::start(self.dir.clone(), self.others(), !self.elsewhere.is_empty())
    }
}

/// What the rest of the crate may read and change of the group `locations`.
impl Split {
    /// Returns the folder the `cd`s read so far moved the line to.
    pub(crate) fn current_dir(&self) -> Dir {
        self.locations.directory()
    }

    /// Whether the line makes the shell keep the physical path (`cd -P`, `set -P`).
    pub(crate) fn keeps_physical_path(&self) -> bool {
        self.locations.physical()
    }

    /// Notes a `PS4` or `BASH_ENV` value written with `$PWD` in it.
    pub(crate) fn note_pwd_used(&mut self, value: &str) {
        self.locations.pwd_used(value);
    }

    /// Notes that a statement begins, or that one that negates what it runs ends.
    pub(crate) fn note_statement(&mut self) {
        self.locations.statement();
    }

    /// Returns where the line is now, with the other folders it may be in.
    pub(crate) fn opens_now(&self) -> OpensFrom {
        self.locations.opens_now()
    }

    /// Returns how many wrapper folders the line is in, for `Split::leave_folders`.
    pub(crate) fn wrapper_folders_mark(&self) -> usize {
        self.locations.folders_mark()
    }
}
