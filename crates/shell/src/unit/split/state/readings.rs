//! Which reading of a command the units being added are.
//!
//! A command is read as written, with its brace lists spelled out, or with the
//! values of variables.

use crate::unit::Split;
use std::collections::HashSet;

/// Which reading of a command the units being added are.
///
/// A command is read as written, with its brace lists spelled out, or with the
/// values of variables.
#[derive(Debug, Default)]
pub(crate) struct Readings {
    /// Whether the units being added read a command with its brace lists
    /// spelled.
    ///
    /// That reading uses the words the shell makes of its brace lists. It is
    /// besides the one as the line writes it.
    pub(in crate::unit) spelled: bool,
    /// Whether the units being added are a reading of a command with values.
    ///
    /// In that reading, the values the line gives the variables stand in
    /// place of them. It is besides the reading as the line writes it, and a
    /// spelled one too. What changes the line or a variable is not read
    /// twice, and says nothing.
    pub(in crate::unit) valued: bool,
    /// Whether the line's other folder comes only from the command as written.
    ///
    /// The other folder is the one the line may be in since its last `cd`.
    /// It counts when only the command as written leads to it. Then a
    /// reading with a value of a `cd` has no other reason to leave the line
    /// where it was.
    pub(in crate::unit) valued_other: bool,
    /// The units the line may be in another folder for, by their place in
    /// `units`.
    ///
    /// They are there only because the command as written leads to that
    /// folder (see [`Readings::valued_other`]). A finding from there does not
    /// say a `cd` failed or did not run.
    pub(in crate::unit) valued_others: HashSet<usize>,
}

impl Readings {
    /// Whether the units being added read a command with its brace lists
    /// spelled.
    ///
    /// That reading uses the words its brace lists make.
    pub(in crate::unit) fn is_spelled(&self) -> bool {
        self.spelled
    }

    /// Whether the units being added read a command with its variables' values.
    pub(in crate::unit) fn is_valued(&self) -> bool {
        self.valued
    }

    /// Turns the reading with brace lists spelled out on or off.
    ///
    /// It gives back what it was, for [`Self::back_to_spelled`].
    pub(in crate::unit) fn enter_spelled(&mut self, on: bool) -> bool {
        std::mem::replace(&mut self.spelled, on)
    }

    /// Puts back what [`Self::enter_spelled`] gave back.
    pub(in crate::unit) fn back_to_spelled(&mut self, before: bool) {
        self.spelled = before;
    }

    /// Turns the reading with the values of variables on.
    ///
    /// It gives back what it was, for [`Self::back_to_valued`].
    pub(in crate::unit) fn enter_valued(&mut self) -> bool {
        std::mem::replace(&mut self.valued, true)
    }

    /// Puts back what [`Self::enter_valued`] gave back.
    pub(in crate::unit) fn back_to_valued(&mut self, before: bool) {
        self.valued = before;
    }

    /// Whether only the command as written may put the unit at `at` elsewhere.
    ///
    /// That is, the unit may be in another folder only because the command as
    /// written leads there.
    pub(in crate::unit) fn in_valued_other(&self, at: usize) -> bool {
        self.valued_others.contains(&at)
    }
}

/// What the rest of the crate may read and change of the group `readings`.
impl Split {
    /// Puts back what [`Split::enter_spelled`] gave back.
    pub(crate) fn back_to_spelled(&mut self, before: bool) {
        self.readings.back_to_spelled(before);
    }

    /// Puts back what [`Split::enter_valued`] gave back.
    pub(crate) fn back_to_valued(&mut self, before: bool) {
        self.readings.back_to_valued(before);
    }

    /// Turns the reading with brace lists spelled out on or off.
    ///
    /// It gives back the old value.
    pub(crate) fn enter_spelled(&mut self, on: bool) -> bool {
        self.readings.enter_spelled(on)
    }

    /// Turns the reading with variable values on; give back the old value.
    pub(crate) fn enter_valued(&mut self) -> bool {
        self.readings.enter_valued()
    }

    /// Whether the units being added are a reading with brace lists spelled out.
    pub(crate) fn in_spelled_reading(&self) -> bool {
        self.readings.is_spelled()
    }

    /// Whether the unit at `at` may be elsewhere only because of its reading with values.
    pub(crate) fn in_valued_other(&self, at: usize) -> bool {
        self.readings.in_valued_other(at)
    }

    /// Whether the units being added are a reading with the values of variables.
    pub(crate) fn in_valued_reading(&self) -> bool {
        self.readings.is_valued()
    }
}
