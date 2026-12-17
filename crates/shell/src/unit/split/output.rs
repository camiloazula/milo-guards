//! What the walk collects of a line besides its units: loops' bindings,
//! redirects' reads and inline Python that imports.

use std::ops::Range;
use std::rc::Rc;

use crate::located::Placed;
use crate::unit::cd_target::Dir;
use crate::unit::walk_types::{Assigned, Nested};
use crate::unit::Arg;
use crate::unit::{Stage, Unit, Write};
use crate::{Finding, Shell};
use std::collections::{HashMap, HashSet};

/// A `for` variable and the words it takes, over the units of the body.
#[derive(Debug, Clone)]
pub(crate) struct Binding {
    pub(crate) variable: String,
    pub(crate) words: Vec<String>,
    /// What an unquoted expansion of the variable is split at.
    pub(crate) ifs: Rc<crate::variable_values::Splits>,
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
/// [`Output::importing`]).
#[derive(Debug, Clone)]
pub(crate) struct Importing {
    /// The folder the line had moved to when the code ran.
    pub(crate) dir: Dir,
    /// When the code runs, which no one fact settles.
    pub(crate) runs: Runs,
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
    /// Whether the folder the code runs in matters: it does for Python's
    /// imports and a project file, not for code that imports nothing.
    pub(crate) folder: bool,
}

/// When inline code runs, besides where the line has it. Each flag says one
/// thing, and neither follows from the other.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Runs {
    /// Whether the code sits in a function body or a loop, which runs again
    /// after any `cd` of the line.
    pub(crate) repeated: bool,
    /// Whether the code is in a body that runs later (a loop, a function, a
    /// trap), so the environment it is given is the line's last: it is read
    /// whole only when the line sets none.
    pub(crate) late: bool,
}

/// What the walk collects of the line: its units, the files they write and
/// read, and what it found.
#[derive(Debug, Default)]
pub(crate) struct Output {
    /// The programs the line runs, in the order the walk read them.
    pub(crate) units: Vec<Unit>,
    /// The files the line's redirects write, in the order the walk read them.
    pub(crate) writes: Vec<Write>,
    /// The redirects' writes made where the line may be in more than one
    /// folder, because a `cd` before them may not have run (see
    /// [`Locations::elsewhere`]): when it did not, the file is in a folder the
    /// walk
    /// may no longer have once a later `cd` moves the line on, so a later
    /// run of a script of its name, from any folder, may be it. Only that
    /// judgement reads these.
    pub(crate) unsure_writes: Vec<Write>,
    /// The files redirected from (`< file`), where the line was.
    pub(crate) reads: Vec<Read>,
    /// What runs for a command inside its own arguments.
    pub(crate) nested: Vec<Nested>,
    /// The variables set from a substitution.
    pub(crate) assigned: Vec<Assigned>,
    /// The `for` loops over words written out, whose variable the body does
    /// not set: a rule reads the body with each word in place.
    pub(crate) bindings: Vec<Binding>,
    /// What splitting itself found: what could not be read, scripts known
    /// only when they run.
    pub(crate) findings: Vec<Finding>,
    /// For a unit that reads a file the code names without the guard knowing
    /// the whole path (`open(n + '/x')`), by its place in `units`: the
    /// finding that stands unless the unit finds a key in the part of the
    /// path that is known, as `read_secret` then says it more exactly.
    pub(crate) loose_reads: HashMap<usize, Finding>,
    /// What inline code the guard found nothing in comes to when it is not
    /// read whole (see [`crate::inline_code`]): `unknown`, said once, and only
    /// when the line has no finding of its own, which already asks.
    pub(crate) unread: Vec<Finding>,
    /// The inline Python read whole that imports a module, with the folder
    /// it runs in: Python puts that folder first where an import looks, so
    /// outside the workspace (or where it is not known) a `json.py` there is
    /// what `import json` loads. Judged with the directories, where the
    /// line is judged.
    pub(crate) importing: Vec<Importing>,
    /// The process substitutions of the line whose commands download, as
    /// written (`<(curl -s https://x)`): run as a script, each is a download.
    pub(crate) downloads: HashSet<String>,
    /// How many pipelines the walk has read.
    pub(in crate::unit) pipeline_count: usize,
    /// The stage of an outer pipeline that a pipeline runs in, when it runs
    /// in a stage of another: `(a | b) | c` runs `a | b` in the first stage.
    pub(crate) pipeline_parents: HashMap<usize, Stage>,
}
