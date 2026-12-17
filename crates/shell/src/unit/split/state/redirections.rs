//! What the walk keeps of the line's redirects, here-strings and the
//! descriptors they open.

use std::collections::{HashMap, HashSet};

use crate::unit::walk_types::{Opening, OpensFrom, Redirect};
use crate::unit::Arg;

/// What the walk keeps of the line's redirects, here-strings and the
/// descriptors they open.
#[derive(Debug, Default)]
pub(crate) struct Redirections {
    /// The redirects of files onto units, for the rules that follow a
    /// secret from a file to where it is sent.
    pub(crate) files: Vec<Redirect>,
    /// The redirects written on a descriptor by number, in the order the
    /// walk read them.
    pub(crate) openings: Vec<Opening>,
    /// The descriptors an `exec` with no command opened or closed (`exec 3<
    /// x`): they stay so for the commands after it, in place of what any
    /// other redirect opened on them, so what a command is given on one is
    /// only known when it runs.
    pub(crate) reopened: HashSet<u64>,
    /// The text fed to units by a here-string or a here-document, as
    /// written: the statements a database client reads from its input.
    pub(in crate::unit) fed_texts: Vec<Arg>,
    /// For each unit that is fed text, which of `texts` feed it, in order.
    pub(in crate::unit) fed_by_unit: HashMap<usize, Vec<usize>>,
    /// Where the redirects being read open their files from (see
    /// [`OpensFrom`]).
    pub(in crate::unit) opens_from: OpensFrom,
}
