//! What a line holds that only `effect` reads.

use crate::programs::option_effects::OptionKind;
use crate::unit::Split;

/// What a line holds that only the `effect` answer reads.
#[derive(Debug, Default)]
pub(crate) struct EffectOnly {
    /// Whether the line is read for `effect`: nothing below is kept if not.
    pub(in crate::unit) on: bool,
    /// The variables the line sets or unsets, as written (`PATH`, `env:TEMP`).
    ///
    /// One can change which program runs or what it does.
    pub(in crate::unit) sets: Vec<String>,
    /// The variables of `for` loops that could be one of those.
    ///
    /// A loop's own variable is only a name for each of its words.
    pub(in crate::unit) loops: Vec<String>,
    /// Whether the line holds something opaque.
    ///
    /// That is something that runs or changes without being a unit (a method
    /// call in PowerShell), or that cannot be told.
    pub(in crate::unit) opaque: bool,
    /// Whether a wrapper the line uses writes (`time -o FILE`).
    pub(in crate::unit) changes: bool,
}

impl EffectOnly {
    /// Whether the line is read for `effect`.
    pub(in crate::unit) fn is_on(&self) -> bool {
        self.on
    }

    /// Returns the variables the line sets or unsets, as written.
    pub(in crate::unit) fn sets(&self) -> &[String] {
        &self.sets
    }

    /// Returns the variables of `for` loops that could be one the line sets.
    pub(in crate::unit) fn loops(&self) -> &[String] {
        &self.loops
    }

    /// Whether the line holds something opaque.
    ///
    /// That is something that runs or changes without being a unit, or that
    /// cannot be told.
    pub(in crate::unit) fn holds_opaque(&self) -> bool {
        self.opaque
    }

    /// Whether a wrapper the line uses writes.
    pub(in crate::unit) fn wrapper_changes(&self) -> bool {
        self.changes
    }

    /// Records that the line sets or unsets the variable `name`, for `effect`.
    pub(in crate::unit) fn set(&mut self, name: &str) {
        if self.on {
            self.sets.push(name.to_string());
        }
    }

    /// Records the variable of a `for` loop, for `effect`.
    pub(in crate::unit) fn kept_loop(&mut self, name: &str) {
        if self.on {
            self.loops.push(name.to_string());
        }
    }

    /// Records that the line runs or changes something that is not a unit,
    /// for `effect`.
    pub(in crate::unit) fn opaque(&mut self) {
        self.opaque |= self.on;
    }

    /// Records what a wrapper's own options do, for `effect`.
    pub(in crate::unit) fn wrapped(&mut self, effect: OptionKind) {
        match effect {
            OptionKind::Reads => {}
            OptionKind::Changes => self.changes |= self.on,
            OptionKind::Unknown => self.opaque(),
        }
    }
}

/// What the rest of the crate may read and change of the group `effect_only`.
impl Split {
    /// Returns the variables of `for` loops that could be one the line sets.
    pub(crate) fn effect_loops(&self) -> &[String] {
        self.effect_only.loops()
    }

    /// Returns the variables the line sets or unsets, as written.
    pub(crate) fn effect_sets(&self) -> &[String] {
        self.effect_only.sets()
    }

    /// Whether the line runs or changes something that is not a unit.
    pub(crate) fn holds_opaque(&self) -> bool {
        self.effect_only.holds_opaque()
    }

    /// Whether the line is read for `effect`.
    pub(crate) fn is_read_for_effect(&self) -> bool {
        self.effect_only.is_on()
    }

    /// Records the variable of a `for` loop, for `effect`.
    pub(crate) fn keep_loop_for_effect(&mut self, name: &str) {
        self.effect_only.kept_loop(name);
    }

    /// Records, for `effect`, that the line runs or changes something not a unit.
    pub(crate) fn note_opaque(&mut self) {
        self.effect_only.opaque();
    }

    /// Records that the line sets or unsets the variable `name`, for `effect`.
    pub(crate) fn note_set_for_effect(&mut self, name: &str) {
        self.effect_only.set(name);
    }

    /// Records what a wrapper's own options do, for `effect`.
    pub(crate) fn note_wrapper_effect(&mut self, effect: OptionKind) {
        self.effect_only.wrapped(effect);
    }

    /// Whether a wrapper the line uses writes.
    pub(crate) fn wrapper_changes(&self) -> bool {
        self.effect_only.wrapper_changes()
    }
}
