//! What a line holds that only `effect` reads.

use crate::programs::option_effects::OptionKind;

/// What a line holds that only the `effect` answer reads.
#[derive(Debug, Default)]
pub(crate) struct EffectOnly {
    /// Whether the line is read for `effect`: nothing below is kept if not.
    pub(in crate::unit) on: bool,
    /// The variables the line sets or unsets, as written (`PATH`,
    /// `env:TEMP`): one can change which program runs or what it does.
    pub(in crate::unit) sets: Vec<String>,
    /// The variables of `for` loops that could be one of those: a loop's
    /// own variable is only a name for each of its words.
    pub(in crate::unit) loops: Vec<String>,
    /// Whether the line holds something that runs or changes without being
    /// a unit (a method call in PowerShell), or that cannot be told.
    pub(in crate::unit) opaque: bool,
    /// Whether a wrapper the line uses writes (`time -o FILE`).
    pub(in crate::unit) changes: bool,
}

impl EffectOnly {
    /// Whether the line is read for `effect`.
    pub(crate) fn is_on(&self) -> bool {
        self.on
    }

    /// The variables the line sets or unsets, as written.
    pub(crate) fn sets(&self) -> &[String] {
        &self.sets
    }

    /// The variables of `for` loops that could be one the line sets.
    pub(crate) fn loops(&self) -> &[String] {
        &self.loops
    }

    /// Whether the line holds something that runs or changes without being
    /// a unit, or that cannot be told.
    pub(crate) fn holds_opaque(&self) -> bool {
        self.opaque
    }

    /// Whether a wrapper the line uses writes.
    pub(crate) fn wrapper_changes(&self) -> bool {
        self.changes
    }

    /// Record that the line sets or unsets the variable `name`, for `effect`.
    pub(crate) fn set(&mut self, name: &str) {
        if self.on {
            self.sets.push(name.to_string());
        }
    }

    /// Record the variable of a `for` loop, for `effect`.
    pub(crate) fn kept_loop(&mut self, name: &str) {
        if self.on {
            self.loops.push(name.to_string());
        }
    }

    /// Record that the line runs or changes something that is not a unit,
    /// for `effect`.
    pub(crate) fn opaque(&mut self) {
        self.opaque |= self.on;
    }

    /// Record what a wrapper's own options do, for `effect`.
    pub(crate) fn wrapped(&mut self, effect: OptionKind) {
        match effect {
            OptionKind::Reads => {}
            OptionKind::Changes => self.changes |= self.on,
            OptionKind::Unknown => self.opaque(),
        }
    }
}
