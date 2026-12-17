//! Two small records of what a variable holds: the values of `NODE_OPTIONS`, and
//! the attributes `declare` gives a variable.

use crate::inline_code;
use crate::unit::Arg;

/// Everything a line was split into.
/// The values `NODE_OPTIONS` is given for the program being added, in the
/// order the line gives them, with where the first that loads a module is
/// (see [`inline_code::preloads`]) as each was added: asked for every program the
/// line starts, that is a lookup, not a read of every value.
#[derive(Debug, Default)]
pub(crate) struct NodeOptions {
    values: Vec<Arg>,
    /// For each value, the first of the values up to it that loads a module.
    preloads: Vec<Option<usize>>,
}

impl NodeOptions {
    /// Note one more value. One only known when it runs right after
    /// another is not noted again: what reads them asks whether any is,
    /// and noting each would grow the list for every unit that sets one.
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

    /// The first value that loads a module before any script node runs.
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
    /// `-l`: the value is lowered.
    pub(crate) lower: bool,
    /// `-u`: the value is raised.
    pub(crate) upper: bool,
    /// `-i`, `-A`, `-c` and `-n`, or an option only known when it runs:
    /// the value is another one, only known when it runs.
    pub(crate) other: bool,
    /// `-n`: the variable is another name for the one it is given, and an
    /// assignment to it names that one.
    pub(crate) reference: bool,
}

impl Attributes {
    /// Both of the attributes.
    pub(in crate::unit) fn with(self, other: Self) -> Self {
        Self {
            lower: self.lower || other.lower,
            upper: self.upper || other.upper,
            other: self.other || other.other,
            reference: self.reference || other.reference,
        }
    }
}
