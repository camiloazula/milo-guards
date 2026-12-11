//! What the walk collects of a line besides its units: loops' bindings, redirects' reads and inline Python that imports.

use std::ops::Range;
use std::rc::Rc;

use crate::located::Placed;
use crate::unit::locations::Dir;
use crate::unit::Arg;
use crate::{Finding, Shell};

/// A `for` variable and the words it takes, over the units of the body.
#[derive(Debug, Clone)]
pub(crate) struct Binding {
    pub(crate) variable: String,
    pub(crate) words: Vec<String>,
    /// What an unquoted expansion of the variable is split at.
    pub(crate) ifs: Rc<crate::values::Splits>,
    /// The units added while the loop was read, by index in the split.
    pub(crate) units: Range<usize>,
    /// The redirects from a file added while it was read.
    pub(crate) reads: Range<usize>,
}

/// A read a redirect makes: `< file`.
#[derive(Debug, Clone)]
pub(crate) struct Read {
    pub(crate) shell: Shell,
    pub(crate) target: Arg,
    /// As [`Unit::dir`].
    pub(crate) dir: Dir,
    /// As [`Unit::hidden`].
    pub(crate) hidden: bool,
    /// As [`Write::place`].
    pub(crate) place: Placed,
    /// As [`Write::spot`].
    pub(crate) spot: Option<usize>,
}

/// Inline Python read whole that imports a module (see
/// [`Split::importing`]).
#[derive(Debug, Clone)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each flag says one thing about where the code runs, and none follows from another"
)]
pub(crate) struct Importing {
    /// The folder the line had moved to when the code ran.
    pub(crate) dir: Dir,
    /// Whether the code sits in a function body or a loop, which runs again
    /// after any `cd` of the line.
    pub(crate) repeated: bool,
    /// What it comes to when that folder is not the workspace's.
    pub(crate) finding: Finding,
    /// As [`Unit::place`]: the code.
    pub(crate) place: Placed,
    /// The shell the folder is written for.
    pub(crate) shell: Shell,
    /// Whether the code is only run on a machine that reads the names of
    /// variables in any case (a Windows one), the project being named by a
    /// variable written in another case.
    pub(crate) windows_only: bool,
    /// Whether the code is in a body that runs later (a loop, a function, a
    /// trap), so the environment it is given is the line's last: it is read
    /// whole only when the line sets none.
    pub(crate) late: bool,
    /// Whether the folder the code runs in matters: it does for Python's
    /// imports and a project file, not for code that imports nothing.
    pub(crate) folder: bool,
}
