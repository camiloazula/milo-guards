//! Two small records of what a variable holds.
//!
//! They are the values of `NODE_OPTIONS`, and the attributes `declare` gives a
//! variable.

use crate::inline_code;
use crate::unit::Arg;

/// The values `NODE_OPTIONS` is given for the program being added.
///
/// They are in the order the line gives them.
///
/// Each value also keeps where the first value that loads a module is, up to it
/// (see [`inline_code::preloads`]). Every program the line starts asks for
/// that, so it is a lookup, not a read of every value.
#[derive(Debug, Default)]
pub(crate) struct NodeOptions {
    values: Vec<Arg>,
    /// For each value, the first of the values up to it that loads a module.
    preloads: Vec<Option<usize>>,
}

impl NodeOptions {
    /// Notes one more value.
    ///
    /// A dynamic value is not noted right after another one. What reads the
    /// values asks only whether any is unknown. Noting each would grow the list
    /// for every unit that sets one.
    pub(crate) fn push(&mut self, value: Arg) {
        if value.known().is_none()
            && self
                .values
                .last()
                .is_some_and(|last| last.known().is_none())
        {
            return;
        }
        let first = self
            .preloads
            .last()
            .copied()
            .flatten()
            .or_else(|| inline_code::preloads(&value).then_some(self.values.len()));
        self.values.push(value);
        self.preloads.push(first);
    }

    pub(crate) fn extend(&mut self, values: impl IntoIterator<Item = Arg>) {
        for value in values {
            self.push(value);
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.values.len()
    }

    pub(crate) fn truncate(&mut self, len: usize) {
        self.values.truncate(len);
        self.preloads.truncate(len);
    }

    pub(crate) fn values(&self) -> &[Arg] {
        &self.values
    }

    /// Returns the first value that loads a module before any script node runs.
    pub(crate) fn preload(&self) -> Option<&Arg> {
        self.preloads
            .last()
            .copied()
            .flatten()
            .and_then(|at| self.values.get(at))
    }
}

/// What the attributes of `declare` may make of the values a variable is
/// given.
#[derive(Debug, Clone, Copy, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each attribute is a separate fact `declare` gives a variable"
)]
pub(crate) struct Attributes {
    /// Says whether `-l` lowers the value.
    pub(crate) lower: bool,
    /// Says whether `-u` raises the value.
    pub(crate) upper: bool,
    /// Says whether `-i`, `-A`, `-c`, `-n` or a dynamic option is given.
    ///
    /// With these the value becomes another one, which is dynamic.
    pub(crate) other: bool,
    /// Says whether `-n` makes the variable another name for the one it is
    /// given.
    ///
    /// An assignment to it names that one.
    pub(crate) reference: bool,
}

impl Attributes {
    /// Returns the attributes of `self` and `other` together.
    pub(in crate::unit) fn with(self, other: Self) -> Self {
        Self {
            lower: self.lower || other.lower,
            upper: self.upper || other.upper,
            other: self.other || other.other,
            reference: self.reference || other.reference,
        }
    }
}
