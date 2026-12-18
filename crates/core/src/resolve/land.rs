//! Where a path lands once the links the caller has resolved are followed.
//!
//! The links are `Paths::links`. They are followed part by part, as the
//! system follows them, through the drive mounts it names too (see `mount`).
//!
//! Nothing here reads the disk. The links are a tree of names. It is built
//! once for the directories a `Paths` holds (all but the working directory),
//! the first time a guard judges with them. So each part of a path costs one
//! lookup, whatever the number of links.
//!
//! Every walk of one resolver spends from one budget of counted work
//! (`MOST_WORK`). A path the walk cannot finish is dynamic. Such a path goes
//! through more links than any system follows, through a link that cannot be
//! read or placed, or past the budget.
//!
//! The build spends from a budget of its own, [`MOST_BUILD`]. It holds at most
//! [`MOST_LINKS`] links of at most [`MOST_PARTS`] parts in all. Past any, no
//! link is held and every path is dynamic, whatever the order of the list.

mod build;
mod held;
mod walk;

use std::path::PathBuf;

use super::severity::Severity;
use super::{Loc, Root};
use crate::{Paths, Place, Protected, Secret};

/// The most links followed to place one path: what Windows follows (63).
///
/// This is the most of any system (Linux follows 40, macOS 32). A path through
/// more is one the system itself refuses. To the guard it is dynamic, never a
/// place.
pub(crate) const MOST_HOPS: usize = 63;

/// The longest target a link is read for, in bytes.
///
/// It is what Linux keeps for a link (`PATH_MAX`), more than any system does. A
/// longer one is no link a system made, and a path through it is dynamic.
pub(crate) const MOST_TARGET: usize = 4_096;

/// The most links held.
///
/// Past it no link is held, and every path is dynamic.
pub(crate) const MOST_LINKS: usize = 1 << 18;

/// The most parts the names and targets of the links held may have, all
/// together.
///
/// A part counts once more for each [`PART_BYTES`] bytes in it. What the tree
/// keeps, and the work and memory of its build, grow with the parts. Past it no
/// link is held, and every path is dynamic. A link of ten parts with a target
/// of four (`node_modules/pkg` to `.pnpm/pkg@1.0.0/node_modules/pkg`) counts
/// 14: 74,898 of them fit.
pub(crate) const MOST_PARTS: usize = 1 << 20;

/// The bytes of a part that count as one part more toward [`MOST_PARTS`].
pub(crate) const PART_BYTES: usize = 64;

/// Returns what `part` counts toward [`MOST_PARTS`].
fn weight(part: &str) -> usize {
    1 + part.len() / PART_BYTES
}

/// The counted work the build of the tree may spend.
///
/// Each part of a link's name and target walked to place it counts, each round.
/// Past it no link is held, and every path is dynamic.
pub(crate) const MOST_BUILD: usize = 1 << 25;

/// The most rounds in which nested links are placed.
///
/// These are links named below other links. Each round places a link one level
/// of nesting deeper. A link still moving after the last is not placed, and
/// every path through it is dynamic.
pub(crate) const MOST_ROUNDS: usize = 8;

/// No node, in the `u32` indices of the tree.
///
/// A sentinel, not an `Option`, which would double the size of every node of a
/// tree of up to a million names.
const NONE: u32 = u32::MAX;

/// Where a link's target starts from.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Start {
    /// The folder the link is in: a relative target.
    Parent,
    /// A root: an absolute target.
    Root(Root),
    /// Nowhere the guard can say.
    ///
    /// The guard cannot say where a link lands when its target cannot be
    /// placed, or the caller could not read it. Nor can it for a link named
    /// with two targets, or one it cannot place among the others.
    Lost,
}

/// A link's target as the link holds it: where it starts, and its parts.
///
/// Each `..` is kept where it is written; the system applies it as it walks.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Target {
    start: Start,
    parts: Vec<String>,
    /// Whether the target is a POSIX path, whose drive mounts are read.
    posix: bool,
}

/// What a folder holds through the links at or below it.
///
/// It is for a tool that follows the links it meets.
///
/// It is the most serious place one of them lands on, and whether what it
/// lands on, read all the way down, reaches a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Held {
    pub(crate) place: Place,
    pub(crate) reaches: bool,
}

impl Held {
    /// Returns the more serious of the two, the same in any order.
    ///
    /// It compares by the place, then by whether it reaches a key, then by the
    /// words.
    pub(super) fn max(&self, other: &Self) -> Self {
        fn rank(held: &Held) -> (Severity, bool, &str) {
            (Severity::of(&held.place), held.reaches, held.place.words())
        }
        if rank(other) > rank(self) {
            other.clone()
        } else {
            self.clone()
        }
    }

    /// Whether it says anything.
    ///
    /// A link that lands on a harmless place that reaches no key holds nothing.
    fn matters(&self) -> bool {
        self.reaches || !self.place.harmless()
    }
}

/// One name of the tree of links.
#[derive(Debug, Clone)]
struct LinkNode {
    /// The name as the caller spelled it, which a pattern is matched against.
    name: Box<str>,
    /// The names below it, by the key [`Tree::key`] gives them, in order of the
    /// key.
    ///
    /// So every walk of them is the same.
    children: Box<[(Box<str>, u32)]>,
    /// The target, when this name is a link.
    target: u32,
    /// Whether a link is at or below this name.
    links: bool,
    /// What the links at or below it hold (see [`Held`]).
    held: Option<Held>,
}

/// The links the caller has resolved, as trees of names.
///
/// The names are one tree from each root. Where each link lands is a tree of
/// its own.
#[derive(Debug, Clone, Default)]
pub(super) struct Tree {
    nodes: Vec<LinkNode>,
    roots: Vec<(Root, u32)>,
    targets: Vec<Target>,
    /// The machine the links are on.
    machine: Machine,
    /// Where each link lands, as a tree of names of its own.
    ///
    /// A path at or below where a link lands also has the link's name. That
    /// name counts for what the path means by name (see `Landed::lent`).
    landed: Vec<LinkNode>,
    landed_roots: Vec<(Root, u32)>,
    /// The links each node of `landed` is where they land, by their place.
    aliases: Vec<Vec<Loc>>,
    /// Whether a link's name holds a character a pattern reads as a wildcard.
    ///
    /// Examples are `[x]`, `a*b` and `{a,b}`. Then a pattern is also read as
    /// the path its text spells.
    wild: bool,
    /// Whether no link is held: more than [`MOST_LINKS`], or past
    /// [`MOST_BUILD`].
    ///
    /// Every path is then dynamic.
    overflow: bool,
}

/// The machine a tree's links are on.
#[derive(Debug, Clone, Copy, Default)]
struct Machine {
    /// Whether names on a POSIX root compare without case: a Mac's.
    mac: bool,
    /// Whether this is a Windows machine, where a link holds a Windows path.
    ///
    /// On a POSIX one (WSL included) a link holds a POSIX path, wherever it is.
    windows: bool,
}

/// What a tree was built for: every field of the directories but the
/// working directory.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Key {
    home: PathBuf,
    workspaces: Vec<PathBuf>,
    protected: Vec<Protected>,
    secrets: Vec<Secret>,
    mounts: Vec<PathBuf>,
    windows_home: Option<PathBuf>,
    links: usize,
}

/// The tree of the links a [`Paths`] names, and where drive mounts land.
///
/// The tree is built for the directories the paths hold. Each folder drives are
/// mounted in lands through the links.
#[derive(Debug)]
pub(crate) struct Prepared {
    key: Key,
    tree: Tree,
    /// Each drive mount's folder where it lands through the links, if
    /// elsewhere.
    ///
    /// A drive is a folder of it there too.
    mounts: Vec<Loc>,
}

impl Prepared {
    pub(crate) fn new(paths: &Paths) -> Self {
        let (tree, mounts) = Tree::new(paths);
        Self {
            key: key(paths),
            tree,
            mounts,
        }
    }

    /// Returns the tree.
    pub(super) fn tree(&self) -> &Tree {
        &self.tree
    }

    /// Returns where the drive mounts' folders land through the links.
    pub(super) fn mount_places(&self) -> &[Loc] {
        &self.mounts
    }

    /// Whether it was built for these directories.
    pub(crate) fn is_for(&self, paths: &Paths) -> bool {
        self.key == key(paths)
    }
}

fn key(paths: &Paths) -> Key {
    Key {
        home: paths.home.clone(),
        workspaces: paths.workspaces.clone(),
        protected: paths.protected.clone(),
        secrets: paths.secrets.clone(),
        mounts: paths.drive_mounts.clone(),
        windows_home: paths.windows_home.clone(),
        links: paths.links.len(),
    }
}

/// A path once it has landed.
///
/// It holds:
///
/// - where it landed;
/// - whether any link or mount moved it;
/// - the link itself, when the path ends at one;
/// - the path as it reads at each link it went through;
/// - the names of the links that land where it lands.
#[derive(Debug, Clone)]
pub(super) struct Landed {
    pub(super) loc: Loc,
    pub(super) hopped: bool,
    /// Where the link the path ends at is, if it ends at one.
    ///
    /// A delete or a rename acts on that link, where a read or a write opens
    /// `loc`.
    pub(super) itself: Option<Loc>,
    /// The path as it reads where each link it goes through is.
    ///
    /// The rest of it is applied by its spelling. Each is a name of the same
    /// file (`~/.ssh/id_rsa` through a `~/.ssh` that is a link into the
    /// workspace).
    pub(super) names: Vec<Loc>,
    /// The name each link that lands at or above the path gives it.
    ///
    /// An example is `~/.ssh/id_rsa` for `dotfiles/ssh/id_rsa`, with `~/.ssh`
    /// a link to `dotfiles/ssh`. Such a name counts only for what it means by
    /// name, never as a place beyond the workspace.
    pub(super) lent: Vec<Loc>,
    /// How many parts of the path were read before the first link it went
    /// through.
    ///
    /// A `..` after them may be applied as the text spells it, or as the
    /// system climbs (see `Resolver::landings`).
    pub(super) first_hop: Option<usize>,
}

impl Landed {
    /// Returns `loc` as landed with no link on its way.
    pub(super) fn plain(loc: Loc) -> Self {
        Self {
            loc,
            hopped: false,
            itself: None,
            names: Vec::new(),
            lent: Vec::new(),
            first_hop: None,
        }
    }
}

/// A reading of a pattern that picks a link or a drive.
///
/// It is where the reading lands, and the parts of the pattern still to
/// match there (`None` when none is left). It is `None` for one that goes
/// through more links than are followed, or past the budget.
pub(super) type LinkPicked = Option<(Loc, Option<Vec<String>>)>;
