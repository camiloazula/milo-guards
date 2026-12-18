//! What a command changes in the split for itself.
//!
//! The command gives it back once it has been added.

use std::ops::Range;

use super::PosixWalker;
use crate::unit::{OpensFrom, Split, StartRead, VariablesMark};

/// Which reading of a command the units being added are.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum UnitReading {
    /// The command as the line writes it.
    AsWritten,
    /// The command with the words its brace lists make.
    ///
    /// Or the command with the values of its variables.
    Spelled,
}

/// What a command takes of the split while it is added.
///
/// It takes the environment its assignments give it, the values its wrappers
/// note, the `(D)` qualifier of its words, and the glob option it hands on. The
/// method [`Self::close`] puts all of it back, at one place, so that none is
/// missed.
pub(super) struct CommandScope {
    /// Whether an earlier command handed its shell the option that shows hidden
    /// files.
    ///
    /// That command came before this one (see `Split::scope_dotglob`).
    hidden: bool,
    /// The values noted before the command's own, taken off at the end.
    ///
    /// The command's own are what its assignments and the builtin it runs note.
    values: VariablesMark,
    /// How many assignments in front of the command set its environment.
    environed: usize,
    /// Where the command's words start, once they are entered.
    words: Option<WordsScope>,
}

/// What a command's words take of the split, from where its words start.
struct WordsScope {
    /// The values noted when the words start.
    ///
    /// What a script this command runs in this shell sets after it stays set
    /// past the command.
    boundary: VariablesMark,
    /// Whether an outer command's words had a `(D)` qualifier.
    qualified: bool,
}

impl CommandScope {
    /// Opens the scope of a command with `environed` assignments in front of it.
    ///
    /// When `hides`, it hands its shell the option that shows hidden files. The
    /// assignments are in its environment until [`Self::close`].
    pub(super) fn open(split: &mut Split, hides: bool, environed: usize) -> Self {
        let hidden = split.scope_dotglob(hides);
        let values = split.variables_mark();
        // Inline code is not read whole by a program given an environment.
        split.enter_own_environments(environed);
        Self {
            hidden,
            values,
            environed,
            words: None,
        }
    }

    /// Enters the command's words, which have a `(D)` qualifier when
    /// `qualified`.
    pub(super) fn enter_words(&mut self, split: &mut Split, qualified: bool) {
        // What a script this command runs in this shell (`eval`) sets stays
        // set past the assignments in front of the command.
        let boundary = split.variables_mark();
        self.words = Some(WordsScope {
            boundary,
            qualified: split.qualify_dotglob(qualified),
        });
    }

    /// Puts back what the command took of `split`.
    pub(super) fn close(self, split: &mut Split) {
        split.leave_own_environments(self.environed);
        if let Some(words) = &self.words {
            split.restore_dotglob_qualified(words.qualified);
            split.carry_variables_since(&words.boundary);
        }
        split.leave_variables(&self.values);
        split.restore_carried();
        split.unscope_dotglob(self.hidden);
    }
}

impl PosixWalker<'_> {
    /// Runs `body` with `count` more redirects that may fail open.
    pub(super) fn with_failing<R>(&mut self, count: usize, body: impl FnOnce(&mut Self) -> R) -> R {
        self.split.enter_failing(count);
        let result = body(self);
        self.split.leave_failing(count);
        result
    }

    /// Runs `body` as the reading of a command `reading` names (see
    /// [`Split::in_brace_reading`]).
    pub(super) fn with_reading<R>(
        &mut self,
        reading: UnitReading,
        body: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let spelled = reading == UnitReading::Spelled;
        let before = self.split.set_brace_reading(spelled);
        let result = body(self);
        self.split.restore_brace_reading(before);
        result
    }

    /// Runs `body` with `count` more branches the line may not take.
    pub(super) fn with_branches<R>(
        &mut self,
        count: usize,
        body: impl FnOnce(&mut Self) -> R,
    ) -> R {
        self.split.enter_branches(count);
        let result = body(self);
        self.split.leave_branches(count);
        result
    }

    /// Runs `body` reading from where the commands in `units` start.
    ///
    /// The line is put back after it (see [`Split::enter_start`]). The `read`
    /// flag says whether what `body` reads holds anything that runs.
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

impl PosixWalker<'_> {
    /// Runs `body` reading from the folders `from` names, or where `units`
    /// start.
    ///
    /// It reads from the `from` folders when given (see [`Split::enter_from`]).
    /// Otherwise it reads from where the commands in `units` start (see
    /// [`Self::with_start`]).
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
