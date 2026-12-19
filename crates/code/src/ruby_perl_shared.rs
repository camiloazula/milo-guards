//! What the Ruby and Perl readers share.
//!
//! They share reading the text of a node, adding an act, and the paths an
//! argument names.

use tree_sitter::Node;

use crate::arg::Arg;
use crate::parse_budget::{self, Budget, MAX_TREE_DEPTH};
use crate::{path, read_path, Act, Parts, Reading};

/// How an act takes the paths of its argument.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum TakenBy {
    /// A read: a path whose start alone is known is the folder it starts.
    Read,
    /// A delete or a write: a path is known whole or not at all.
    Change,
}

/// A reader that builds its arguments' paths from the strings in them.
///
/// It calls them as written.
pub(crate) trait ScriptReader<'s> {
    /// Returns the code the reader reads.
    fn src(&self) -> &'s str;

    /// Returns the work the parses of this code may do.
    fn budget(&self) -> &Budget;

    /// Returns the reading the acts go to.
    fn reading_mut(&mut self) -> &mut Reading;

    /// Returns how deep the evaluation of a string is (see [`Self::parts`]).
    fn nesting_mut(&mut self) -> &mut usize;

    /// Returns the string `node` is made of, found one level of the tree down.
    fn parts_of(&mut self, node: Node<'_>, level: usize) -> Parts;

    /// Returns each path `node` names: the elements of a list, or the one path.
    ///
    /// The paths a read takes are folders when only their start is known.
    fn paths(&mut self, node: Node<'_>, taken: TakenBy) -> Vec<Arg>;

    /// Returns the text of `node` in the code.
    fn text(&self, node: Node<'_>) -> &'s str {
        parse_budget::text(&node, self.src())
    }

    /// Adds `act` to the reading.
    fn act(&mut self, act: Act) {
        self.reading_mut().acts.push(act);
    }

    /// Returns what `node` is as a string, as far as the reader knows it.
    ///
    /// However the evaluation goes back into itself (an interpolation, a join,
    /// a call), it goes no deeper than [`MAX_TREE_DEPTH`], so no code overflows
    /// the stack.
    fn parts(&mut self, node: Node<'_>, level: usize) -> Parts {
        if level > MAX_TREE_DEPTH || *self.nesting_mut() > MAX_TREE_DEPTH || !self.budget().walk(1)
        {
            return Parts::unknown();
        }
        *self.nesting_mut() += 1;
        let parts = self.parts_of(node, level);
        *self.nesting_mut() -= 1;
        parts
    }

    /// Returns the path `node` names, as a delete or a write takes it.
    fn arg(&mut self, node: Node<'_>) -> Arg {
        let parts = self.parts(node, 1);
        path(parts.value(), self.text(node))
    }

    /// Returns the path `node` names, as a read takes it.
    ///
    /// It is a folder when only its start is known.
    fn read_arg(&mut self, node: Node<'_>) -> Arg {
        let parts = self.parts(node, 1);
        read_path(parts, self.text(node))
    }

    /// Returns the paths from the argument `at` on, each made into an act.
    fn each(&mut self, args: &[Node<'_>], at: usize, taken: TakenBy, act: fn(Arg) -> Act) {
        let Some(arg) = args.get(at) else {
            return;
        };
        for path in self.paths(*arg, taken) {
            self.act(act(path));
        }
    }
}
