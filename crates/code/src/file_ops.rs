//! The calls that act on paths the same way in Python and JavaScript.
//!
//! Each acts on one path or two.

use crate::act_sink::ActSink;
use crate::arg::Arg;
use crate::Act;

/// A call that deletes, moves, links or changes one or two paths.
///
/// It does nothing else with them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileOp {
    /// Deletes the first argument.
    Remove,
    /// Moves the first argument to the second.
    Move,
    /// Links the second argument to the first.
    Link,
    /// Changes the owner of the first argument.
    Chown,
    /// Makes the first argument the working folder.
    Chdir,
}

/// A reader whose calls name paths in their arguments, of type `A`.
pub(crate) trait PathArgs<A>: ActSink {
    /// Returns the path argument of a call, at position `at` or named one of
    /// `names`.
    ///
    /// Only Python has named arguments: JavaScript ignores `names`. The path
    /// is unknown when a splat may hold it, and `None` when the call has none.
    fn path_target(&mut self, args: &A, at: usize, names: &[&str]) -> Option<Arg>;
}

/// Adds the act that the call `op` of a reader makes with its `args`.
pub(crate) fn apply_file_op<A, R: PathArgs<A>>(reader: &mut R, op: FileOp, args: &A) {
    match op {
        FileOp::Remove => {
            let target = reader.path_target(args, 0, &["path"]);
            reader.act(target.map(Act::Remove));
        }
        FileOp::Move => {
            let from = reader.path_target(args, 0, &["src", "old"]);
            let to = reader.path_target(args, 1, &["dst", "new"]);
            reader.act(from.zip(to).map(|(from, to)| Act::Move { from, to }));
        }
        FileOp::Link => {
            let target = reader.path_target(args, 0, &["src"]);
            let link = reader.path_target(args, 1, &["dst"]);
            reader.act(
                target
                    .zip(link)
                    .map(|(target, link)| Act::Link { target, link }),
            );
        }
        FileOp::Chown => {
            let target = reader.path_target(args, 0, &["path"]);
            reader.act(target.map(Act::Chown));
        }
        FileOp::Chdir => {
            let target = reader.path_target(args, 0, &["path"]);
            reader.act(target.map(Act::Chdir));
        }
    }
}
