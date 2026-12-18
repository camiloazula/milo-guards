//! Which reading of a command the units being added are.
//!
//! A command is taken as written, with its brace lists spelled out, or with the
//! values of variables.

use crate::unit::Split;
use std::collections::HashSet;

/// Which reading of a command the units being added are.
///
/// A command is taken as written, with its brace lists spelled out, or with the
/// values of variables.
#[derive(Debug, Default)]
pub(crate) struct Readings {
    /// Whether the units being added read a command with its brace lists
    /// spelled out.
    ///
    /// That reading uses the words the shell makes of its brace lists. The
    /// command is also read as the line writes it.
    pub(in crate::unit) brace_reading: bool,
    /// Whether the units being added read a command with its variables' values.
    ///
    /// In that reading, the values the line gives the variables stand in
    /// place of them. The command is also read as the line writes it, and
    /// with its brace lists spelled out. What changes the line's folder or a
    /// variable is not applied a second time, and makes no finding there.
    pub(in crate::unit) value_reading: bool,
    /// Whether the line's other folder comes only from the command as written.
    ///
    /// The other folder is the one the line may be in since its last `cd`.
    /// It counts when only the command as written leads to it. Then a
    /// reading with a value of a `cd` has no other reason to leave the line
    /// where it was.
    pub(in crate::unit) other_folder_only_as_written: bool,
    /// The units the line may be in another folder for, by their index in
    /// `units`.
    ///
    /// They are there only because the command as written leads to that
    /// folder (see [`Readings::other_folder_only_as_written`]). A finding from
    /// there does not claim a `cd` failed or did not run.
    pub(in crate::unit) units_elsewhere_as_written: HashSet<usize>,
}

impl Readings {
    /// Whether the units being added read a command with its brace lists
    /// spelled out.
    pub(in crate::unit) fn is_brace_reading(&self) -> bool {
        self.brace_reading
    }

    /// Whether the units being added read a command with its variables' values.
    pub(in crate::unit) fn is_value_reading(&self) -> bool {
        self.value_reading
    }

    /// Turns the reading with brace lists spelled out on or off.
    ///
    /// It returns the old setting, for [`Self::restore_brace_reading`].
    pub(in crate::unit) fn set_brace_reading(&mut self, on: bool) -> bool {
        std::mem::replace(&mut self.brace_reading, on)
    }

    /// Restores the setting [`Self::set_brace_reading`] returned.
    pub(in crate::unit) fn restore_brace_reading(&mut self, before: bool) {
        self.brace_reading = before;
    }

    /// Turns the reading with the values of variables on.
    ///
    /// It returns the old setting, for [`Self::restore_value_reading`].
    pub(in crate::unit) fn start_value_reading(&mut self) -> bool {
        std::mem::replace(&mut self.value_reading, true)
    }

    /// Restores the setting [`Self::start_value_reading`] returned.
    pub(in crate::unit) fn restore_value_reading(&mut self, before: bool) {
        self.value_reading = before;
    }

    /// Whether the unit at `at` is in another folder only by the command as written.
    pub(in crate::unit) fn is_elsewhere_only_as_written(&self, at: usize) -> bool {
        self.units_elsewhere_as_written.contains(&at)
    }
}

/// What the rest of the crate may read and change of the group `readings`.
impl Split {
    /// Restores the setting [`Split::set_brace_reading`] returned.
    pub(crate) fn restore_brace_reading(&mut self, before: bool) {
        self.readings.restore_brace_reading(before);
    }

    /// Restores the setting [`Split::start_value_reading`] returned.
    pub(crate) fn restore_value_reading(&mut self, before: bool) {
        self.readings.restore_value_reading(before);
    }

    /// Turns the reading with brace lists spelled out on or off.
    ///
    /// It returns the old setting.
    pub(crate) fn set_brace_reading(&mut self, on: bool) -> bool {
        self.readings.set_brace_reading(on)
    }

    /// Turns the reading with variable values on, and returns the old setting.
    pub(crate) fn start_value_reading(&mut self) -> bool {
        self.readings.start_value_reading()
    }

    /// Whether the units being added are a reading with brace lists spelled out.
    pub(crate) fn in_brace_reading(&self) -> bool {
        self.readings.is_brace_reading()
    }

    /// Whether the unit at `at` is in another folder only by the command as written.
    pub(crate) fn is_elsewhere_only_as_written(&self, at: usize) -> bool {
        self.readings.is_elsewhere_only_as_written(at)
    }

    /// Whether the units being added are a reading with the values of variables.
    pub(crate) fn in_value_reading(&self) -> bool {
        self.readings.is_value_reading()
    }
}
