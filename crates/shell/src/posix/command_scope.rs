//! What a command changes in the split for itself, and gives back once it has
//! been added.

use std::ops::Range;

use super::Walker;
use crate::unit::{OpensFrom, Split, StartRead, VariablesMark};

/// Which reading of a command the units being added are.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum UnitReading {
    /// The command as the line writes it.
    AsWritten,
    /// The command with the words its brace lists make, or with the values
    /// of its variables.
    Spelled,
}

/// What a command takes of the split while it is added.
///
/// That is the environment its assignments give it, the values its wrappers
/// note, the `(D)` qualifier of its words, and the glob option it hands on.
/// The method [`Self::close`] puts all of it back, at one place, so that none
/// is missed.
pub(super) struct CommandScope {
    /// Whether the command handed its shell the option that shows hidden
    /// files, before this one (see `ShellOptions::scope_hidden`).
    hidden: bool,
    /// The values noted before the command's own (what its assignments and
    /// the builtin it runs note), which are taken off at the end.
    values: VariablesMark,
    /// How many assignments in front of the command set its environment.
    environed: usize,
    /// Where the command's words start, once they are entered.
    words: Option<WordsScope>,
}

/// What a command's words take of the split, from where its words start.
struct WordsScope {
    /// The values noted when the words start: what a script this command
    /// runs in this shell sets after it stays set past the command.
    boundary: VariablesMark,
    /// Whether an outer command's words had a `(D)` qualifier.
    qualified: bool,
}

impl CommandScope {
    /// Open the scope of a command with `environed` assignments in front of
    /// it, which hands its shell the option that shows hidden files when
    /// `hides`. The assignments are in its environment until [`Self::close`].
    pub(super) fn open(split: &mut Split, hides: bool, environed: usize) -> Self {
        let hidden = split.options.scope_hidden(hides);
        let values = split.program_env.variables_mark();
        // Inline code is not read whole by a program given an environment.
        split.program_env.enter_own_environments(environed);
        Self {
            hidden,
            values,
            environed,
            words: None,
        }
    }

    /// Enter the command's words, which have a `(D)` qualifier when
    /// `qualified`.
    pub(super) fn enter_words(&mut self, split: &mut Split, qualified: bool) {
        // What a script this command runs in this shell (`eval`) sets stays
        // set past the assignments in front of the command.
        let boundary = split.program_env.variables_mark();
        self.words = Some(WordsScope {
            boundary,
            qualified: split.options.qualify(qualified),
        });
    }

    /// Put back what the command took of `split`.
    pub(super) fn close(self, split: &mut Split) {
        split.program_env.leave_own_environments(self.environed);
        if let Some(words) = &self.words {
            split.options.restore_qualified(words.qualified);
            split.program_env.carry_since(&words.boundary);
        }
        split.program_env.leave_variables(&self.values);
        split.restore_carried();
        split.options.unscope_hidden(self.hidden);
    }
}

impl Walker<'_> {
    /// Run `body` with `count` more redirects that may fail open.
    pub(super) fn with_failing<R>(&mut self, count: usize, body: impl FnOnce(&mut Self) -> R) -> R {
        self.split.depth.enter_failing(count);
        let result = body(self);
        self.split.depth.leave_failing(count);
        result
    }

    /// Run `body` as the reading of a command `reading` names (see
    /// [`Readings::is_spelled`]).
    pub(super) fn with_reading<R>(
        &mut self,
        reading: UnitReading,
        body: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let spelled = reading == UnitReading::Spelled;
        let before = self.split.readings.enter_spelled(spelled);
        let result = body(self);
        self.split.readings.back_to_spelled(before);
        result
    }

    /// Run `body` with `count` more branches the line may not take.
    pub(super) fn with_branches<R>(
        &mut self,
        count: usize,
        body: impl FnOnce(&mut Self) -> R,
    ) -> R {
        self.split.depth.enter_branches(count);
        let result = body(self);
        self.split.depth.leave_branches(count);
        result
    }

    /// Run `body` reading from where the commands in `units` start, and put
    /// the line back after it (see [`Split::enter_start`]). `read` says
    /// whether what `body` reads holds anything that runs.
    pub(super) fn with_start<R>(
        &mut self,
        units: &Range<usize>,
        read: StartRead,
        body: impl FnOnce(&mut Self) -> R,
    ) -> R {
        self.split.enter_start(units, read);
        let result = body(self);
        self.split.leave_start();
        result
    }
}

impl Walker<'_> {
    /// Run `body` reading from the folders `from` names, when it is given
    /// (see [`Split::enter_from`]), and from where the commands in `units`
    /// start (see [`Self::with_start`]) otherwise.
    pub(super) fn with_expansion_from<R>(
        &mut self,
        from: Option<&OpensFrom>,
        units: &Range<usize>,
        plain: bool,
        body: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let Some(from) = from else {
            return self.with_start(units, StartRead::plain_if(plain), body);
        };
        self.split.enter_from(from);
        let result = body(self);
        self.split.leave_from();
        result
    }
}
