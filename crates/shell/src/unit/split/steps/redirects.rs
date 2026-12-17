//! What the walk notes of redirects, of the files a unit writes and reads, and
//! of the text fed to a unit.

use std::ops::Range;

use crate::unit::cd_target::Dir;
use crate::unit::split::{Binding, Read, Split};
use crate::unit::walk_types::{Nested, Opening, OpensFrom, Redirect, Written};
use crate::unit::{Arg, Write};
use crate::Shell;

impl Split {
    /// Note that `inside`, a run of units, ran for the command whose own units
    /// are `command`.
    pub(crate) fn nest(&mut self, command: Range<usize>, inside: Range<usize>) {
        if !inside.is_empty() && !command.is_empty() {
            self.output.nested.push(Nested { command, inside });
        }
    }

    /// Note that the file `target` is redirected onto `units`.
    pub(crate) fn redirect(&mut self, units: Range<usize>, target: Arg, input: bool) {
        self.redirect_at(units, target, input, None);
    }

    /// [`Self::redirect`], of a file the walk kept as `spot`.
    pub(crate) fn redirect_at(
        &mut self,
        units: Range<usize>,
        target: Arg,
        input: bool,
        spot: Option<usize>,
    ) {
        self.redirect_on(units, target, input, spot, Written::default());
    }

    /// [`Self::redirect_at`], of a redirect written as `written` says (on the
    /// descriptor `3` in `3< file`).
    pub(crate) fn redirect_on(
        &mut self,
        units: Range<usize>,
        target: Arg,
        input: bool,
        spot: Option<usize>,
        written: Written,
    ) {
        self.hold_redirect(units.clone());
        if let Some(number) = written.descriptor {
            self.note_opening(Opening {
                units: written.placed.unwrap_or_else(|| units.clone()),
                number,
                width: written.width,
                redirect: Some(self.redirections.files.len()),
                from: written.from,
            });
        }
        self.redirections.files.push(Redirect {
            units,
            target,
            input,
            text: false,
            spot,
        });
    }

    /// Note that the text `target` (a here-string, a here-document) is fed
    /// to `units`.
    pub(crate) fn feed(&mut self, units: Range<usize>, target: Arg) {
        self.hold_redirect(units.clone());
        self.redirections.files.push(Redirect {
            units,
            target,
            input: true,
            text: true,
            spot: None,
        });
    }

    /// Note that a here-string or a here-document is fed to `units` on the
    /// descriptor `written` says, if it names one; so is a copy or a close
    /// (`3<&4`, `3<&-`), which leaves the descriptor on what the line does
    /// not show.
    pub(crate) fn opens_text(&mut self, units: Range<usize>, written: Written) {
        if let Some(number) = written.descriptor {
            self.note_opening(Opening {
                units: written.placed.unwrap_or(units),
                number,
                width: written.width,
                redirect: None,
                from: Vec::new(),
            });
        }
    }

    /// Add `opening`, and note the descriptor when it is the redirect of an
    /// `exec` with no command (`exec 3< x`): that opens it in the shell
    /// itself, for every command after it, whatever a group's redirect
    /// opened (see [`Redirections::reopened`]).
    fn note_opening(&mut self, opening: Opening) {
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

    /// The folders a redirect read now opens its file from, as
    /// [`Opening::from`] holds them.
    pub(crate) fn opening_dirs(&self) -> Vec<Dir> {
        self.redirect_dirs()
            .into_iter()
            .map(|(dir, _)| dir)
            .collect()
    }

    /// Note that the text `text`, a here-string or a here-document, is fed to
    /// `units`, as written.
    pub(crate) fn text_fed(&mut self, units: Range<usize>, text: Arg) {
        let index = self.redirections.fed_texts.len();
        for unit in units {
            self.redirections
                .fed_by_unit
                .entry(unit)
                .or_default()
                .push(index);
        }
        self.redirections.fed_texts.push(text);
    }

    /// The text fed to the unit at `at` by a here-string or a here-document.
    pub(crate) fn fed_to(&self, at: usize) -> impl Iterator<Item = &Arg> {
        self.redirections
            .fed_by_unit
            .get(&at)
            .into_iter()
            .flatten()
            .filter_map(|&index| self.redirections.fed_texts.get(index))
    }

    /// Add a redirect's write, made where the line has moved to, or from
    /// where the unit it is on started (see [`Self::open_from`]).
    pub(crate) fn write(&mut self, shell: Shell, target: Arg) {
        self.write_at(shell, target, None);
    }

    /// [`Self::write`], of a redirect whose file the walk kept as `spot`
    /// (see [`crate::located`]).
    pub(crate) fn write_at(&mut self, shell: Shell, target: Arg, spot: Option<usize>) {
        let hidden = self.hidden();
        let place = self.placed_here();
        for (dir, also) in self.redirect_dirs() {
            if self.depth.bodies > 0 {
                self.bodies.write_in_body.push(self.output.writes.len());
            }
            let valued =
                also && self.readings.valued_other && self.locations.elsewhere.contains(&dir);
            self.output.writes.push(Write {
                shell,
                target: target.clone(),
                dir,
                hidden,
                place: place.clone(),
                spot,
                also,
                valued,
            });
        }
        // Whether the line may be in more than one folder where the redirect
        // opens: a group's, loop's or branch's opens before its body runs,
        // and one from the folder a unit started in only when that was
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
                hidden,
                place,
                spot,
                also: false,
                valued: false,
            });
        }
    }

    /// Record a `for` loop over `words` whose body, the units and the
    /// redirects from `start` on, does not set `variable`.
    pub(crate) fn bind(&mut self, variable: &str, words: Vec<String>, start: (usize, usize)) {
        self.output.bindings.push(Binding {
            variable: variable.to_string(),
            words,
            ifs: self.variables.values.splits(),
            units: start.0..self.output.units.len(),
            reads: start.1..self.output.reads.len(),
        });
    }

    /// Add a redirect's read, made where the line has moved to, or from
    /// where the unit it is on started (see [`Self::open_from`]).
    pub(crate) fn read(&mut self, shell: Shell, target: Arg) {
        self.read_at(shell, target, None);
    }

    /// [`Self::read`], of a redirect whose file the walk kept as `spot`.
    pub(crate) fn read_at(&mut self, shell: Shell, target: Arg, spot: Option<usize>) {
        let hidden = self.hidden();
        let place = self.placed_here();
        for (dir, _) in self.redirect_dirs() {
            if self.depth.bodies > 0 {
                self.bodies.read_in_body.push(self.output.reads.len());
            }
            self.output.reads.push(Read {
                shell,
                target: target.clone(),
                dir,
                hidden,
                place: place.clone(),
                spot,
            });
        }
    }
}
