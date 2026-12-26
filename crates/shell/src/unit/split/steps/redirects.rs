//! What the walk notes of redirects.
//!
//! It notes the files a unit writes and reads, and the text fed to a unit.

use std::ops::Range;

use super::opens_from::RedirectDir;
use crate::unit::cd_target::Dir;
use crate::unit::split::{Binding, RedirectRead, Split};
use crate::unit::walk_types::{Opening, OpensFrom, Redirect, RedirectFlow, RedirectForm};
use crate::unit::{Arg, Write};
use crate::Shell;

/// Where a loop's body starts in the output, for [`Split::bind`].
#[derive(Clone, Copy)]
pub(crate) struct LoopStart {
    /// The count of units before the body.
    units: usize,
    /// The count of redirect reads before the body.
    reads: usize,
}

impl Split {
    /// Returns where a loop whose body is walked next starts (see [`Self::bind`]).
    pub(crate) fn loop_start(&self) -> LoopStart {
        LoopStart {
            units: self.output.units.len(),
            reads: self.output.reads.len(),
        }
    }

    /// Notes that `units` read their input from the file `target`.
    pub(crate) fn redirect_input(&mut self, units: Range<usize>, target: Arg) {
        self.redirect_input_at(units, target, None);
    }

    /// Runs [`Self::redirect_input`] for a file the walk kept as `spot`.
    pub(crate) fn redirect_input_at(
        &mut self,
        units: Range<usize>,
        target: Arg,
        spot: Option<usize>,
    ) {
        self.redirect_on(
            units,
            target,
            RedirectFlow::Input,
            spot,
            RedirectForm::default(),
        );
    }

    /// Notes that the file `target` is redirected onto `units`.
    ///
    /// It is their input or takes their output, as `flow` sets. The redirect is
    /// written as `written` sets, such as on the descriptor `3` in `3< file`.
    pub(crate) fn redirect_on(
        &mut self,
        units: Range<usize>,
        target: Arg,
        flow: RedirectFlow,
        spot: Option<usize>,
        written: RedirectForm,
    ) {
        self.ranges.hold_redirect(units.clone());
        if let Some(number) = written.descriptor {
            self.note_opening(Opening {
                units: written.placed.unwrap_or_else(|| units.clone()),
                number,
                width: written.width,
                redirect: Some(self.redirections.files.len()),
                copies: written.copies,
                once: false,
                from: written.from,
            });
        }
        self.redirections.files.push(Redirect {
            units,
            target,
            input: flow == RedirectFlow::Input,
            once: self.depth.runs_once_here(),
            text: false,
            spot,
        });
    }

    /// Notes that the text `target` (a here-string, a here-document) is fed
    /// to `units`.
    pub(crate) fn feed(&mut self, units: Range<usize>, target: Arg) {
        self.ranges.hold_redirect(units.clone());
        self.redirections.files.push(Redirect {
            units,
            target,
            input: true,
            once: self.depth.runs_once_here(),
            text: true,
            spot: None,
        });
    }

    /// Notes that a here-string or a here-document is fed to `units`.
    ///
    /// It is fed on the descriptor `written` says, if it names one. So is a
    /// copy or a close (`3<&4`, `3<&-`), which leaves the descriptor on what
    /// the line does not show.
    pub(crate) fn opens_text(&mut self, units: Range<usize>, written: RedirectForm) {
        if let Some(number) = written.descriptor {
            self.note_opening(Opening {
                units: written.placed.unwrap_or(units),
                number,
                width: written.width,
                redirect: None,
                copies: written.copies,
                once: false,
                from: Vec::new(),
            });
        }
    }

    /// Adds `opening`, and notes the descriptor for an `exec` with no command.
    ///
    /// Such an `exec` (`exec 3< x`) opens it in the shell itself, for every
    /// command after it. That holds whatever a group's redirect opened (see
    /// [`Redirections::reopened`]).
    fn note_opening(&mut self, mut opening: Opening) {
        opening.once = self.depth.runs_once_here();
        let bare_exec = opening.units.len() == 1
            && self
                .output
                .units
                .get(opening.units.start)
                .is_some_and(|unit| unit.form.bare_exec);
        if bare_exec {
            self.redirections.reopened.insert(opening.number);
        }
        self.redirections.openings.push(opening);
    }

    /// Returns the folders a redirect read now opens its file from, as
    /// [`Opening::from`] holds them.
    pub(crate) fn opening_dirs(&self) -> Vec<Dir> {
        self.redirect_dirs()
            .into_iter()
            .map(|placed| placed.dir)
            .collect()
    }

    /// Adds a redirect's write.
    ///
    /// It is made where the line has moved to, or from where the unit it is on
    /// started (see `Redirections::open_from`).
    pub(crate) fn write(&mut self, shell: Shell, target: Arg) {
        self.write_at(shell, target, None);
    }

    /// Runs [`Self::write`] for a redirect whose file the walk kept as `spot`.
    ///
    /// See [`crate::located`] for what a spot is.
    pub(crate) fn write_at(&mut self, shell: Shell, target: Arg, spot: Option<usize>) {
        let dotglob = self.options.dotglob_on();
        let line_part = self.ranges.placed_here();
        for RedirectDir {
            dir,
            in_other_folder,
        } in self.redirect_dirs()
        {
            if self.depth.bodies > 0 {
                self.bodies.write_in_body.push(self.output.writes.len());
            }
            let other_folder_by_value = in_other_folder
                && self.readings.other_folder_only_as_written
                && self.locations.elsewhere.contains(&dir);
            self.output.writes.push(Write {
                shell,
                target: target.clone(),
                dir,
                dotglob,
                line_part: line_part.clone(),
                spot,
                in_other_folder,
                other_folder_by_value,
            });
        }
        // Whether the line may be in more than one folder where the redirect
        // opens. A group's, loop's or branch's opens before its body runs.
        // One opens from the folder a unit started in only when that was
        // certain.
        let unsure = match &self.redirections.opens_from {
            OpensFrom::Line => !self.locations.elsewhere.is_empty(),
            OpensFrom::Start(start) => start.unsure,
            OpensFrom::Both(..) | OpensFrom::Among(_) => true,
        };
        if unsure {
            self.output.unsure_writes.push(Write {
                shell,
                target,
                dir: self.locations.dir.clone(),
                dotglob,
                line_part,
                spot,
                in_other_folder: false,
                other_folder_by_value: false,
            });
        }
    }

    /// Records a `for` loop over `words` whose body does not set `variable`.
    ///
    /// The body is the units and the redirects from `start` on.
    pub(crate) fn bind(&mut self, variable: &str, words: Vec<String>, start: LoopStart) {
        self.output.bindings.push(Binding {
            variable: variable.to_string(),
            words,
            ifs: self.variables.values.splits(),
            units: start.units..self.output.units.len(),
            reads: start.reads..self.output.reads.len(),
        });
    }

    /// Adds a redirect's read.
    ///
    /// It is made where the line has moved to, or from where the unit it is on
    /// started (see `Redirections::open_from`).
    pub(crate) fn read(&mut self, shell: Shell, target: Arg) {
        self.read_at(shell, target, None);
    }

    /// Runs [`Self::read`] for a redirect whose file the walk kept as `spot`.
    pub(crate) fn read_at(&mut self, shell: Shell, target: Arg, spot: Option<usize>) {
        let dotglob = self.options.dotglob_on();
        let place = self.ranges.placed_here();
        for RedirectDir { dir, .. } in self.redirect_dirs() {
            if self.depth.bodies > 0 {
                self.bodies.read_in_body.push(self.output.reads.len());
            }
            self.output.reads.push(RedirectRead {
                shell,
                target: target.clone(),
                dir,
                dotglob,
                place: place.clone(),
                spot,
            });
        }
    }
}
