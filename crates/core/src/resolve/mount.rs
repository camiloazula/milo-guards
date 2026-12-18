//! Where a POSIX path lands when the drives in a named mount count.
//!
//! The drives in a mount the caller names are read as drives.
//!
//! The mounts are `Paths::drive_mounts`. Under a mount's folder, a folder
//! named for one letter is that drive: `/mnt/c` is read as `C:\`. A `..`
//! above the drive's root is the mount's folder again.
//!
//! Nothing here reads the disk. The mounts' folders are a tree of names, built
//! with the resolver. So each part of a path costs one lookup, whatever the
//! number of mounts. Every walk of one resolver spends from one budget of
//! counted work ([`MOST_WORK`]). Past it, a path is dynamic.

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::{fold, is_globstar, short_name, Loc, Root};
use crate::canonical;

/// The counted work one resolver may spend walking paths through drive mounts.
///
/// It counts each part a walk reads, and each name a pattern is matched
/// against. Past it, a path is dynamic. An everyday line spends a few hundred.
pub(crate) const MOST_WORK: usize = 1 << 20;

/// The work a resolver may still spend (see [`MOST_WORK`]).
#[derive(Debug)]
pub(super) struct Budget {
    left: AtomicUsize,
    /// Whether a spend was refused.
    out: AtomicBool,
}

impl Budget {
    pub(super) fn new(work: usize) -> Self {
        Self {
            left: AtomicUsize::new(work),
            out: AtomicBool::new(false),
        }
    }

    /// Spends `work`: `false`, spending nothing, when not that much is left.
    pub(super) fn spend(&self, work: usize) -> bool {
        let left = self.left.load(Ordering::Relaxed);
        let Some(rest) = left.checked_sub(work) else {
            self.out.store(true, Ordering::Relaxed);
            return false;
        };
        self.left.store(rest, Ordering::Relaxed);
        true
    }

    /// Whether a spend was refused: some walk was not finished.
    pub(super) fn spent(&self) -> bool {
        self.out.load(Ordering::Relaxed)
    }

    /// Returns how much is left.
    #[cfg(any(feature = "__testing", test))]
    pub(super) fn left(&self) -> usize {
        self.left.load(Ordering::Relaxed)
    }
}

impl Clone for Budget {
    fn clone(&self) -> Self {
        let budget = Self::new(self.left.load(Ordering::Relaxed));
        budget.out.store(self.spent(), Ordering::Relaxed);
        budget
    }
}

/// A reading of a pattern that picks a drive in a mount.
///
/// It is where the drive lands with the plain parts after the one that
/// picks it. With it go the parts of the pattern still to match there
/// (`None` when none is left). It is `None` past the budget.
pub(super) type MountPicked = Option<(Loc, Option<Vec<String>>)>;

/// One name of the tree of mounts' folders.
#[derive(Debug, Clone)]
struct MountNode {
    /// The name as the caller spelled it, which a pattern is matched against.
    name: String,
    /// The names below it, by the key [`Mounts::key`] gives them, in order.
    ///
    /// So every walk of them is the same.
    children: BTreeMap<String, usize>,
    /// Whether a drive is a folder of this one, named for its letter.
    mount: bool,
}

/// The folders drives are mounted in, as trees of names.
///
/// There is one tree from each root a POSIX `/` is read on.
///
/// The roots are the POSIX root and, on Windows, the working directory's
/// drive. Git Bash's `/` is in the folder it is installed in, which the
/// guard reads as the root of that drive.
#[derive(Debug, Clone, Default)]
pub(super) struct Mounts {
    nodes: Vec<MountNode>,
    roots: Vec<(Root, usize)>,
    /// Each mount's folder, on the POSIX root.
    folders: Vec<Loc>,
    /// Whether names on a POSIX root compare without case: a Mac's.
    mac: bool,
}

/// A pattern that may pick a drive below a mount.
///
/// It holds where it starts, its parts from there, where a POSIX path is read,
/// and the drive letters.
#[derive(Clone, Copy)]
pub(super) struct Pattern<'a> {
    /// The folder the pattern starts in, already landed.
    pub(super) folder: &'a Loc,
    /// The pattern's parts from there.
    pub(super) tail: &'a [String],
    /// Where a POSIX path is read as a drive's.
    pub(super) mapping: Option<&'a Root>,
    /// The drive letters a mount may hold.
    pub(super) letters: &'a [char],
}

impl Mounts {
    /// Returns the tree of `folders`, each on the POSIX root and on `slash`.
    ///
    /// The root a POSIX `/` is read on is `slash`. Only an absolute POSIX path
    /// names a folder (see [`folder`]); any other names none.
    pub(super) fn new(folders: &[PathBuf], slash: &Root, mac: bool) -> Self {
        let mut mounts = Self {
            mac,
            ..Self::default()
        };
        for folder in folders {
            let Some(loc) = self::folder(&folder.to_string_lossy()) else {
                continue;
            };
            mounts.folders.push(loc.clone());
            for root in [Root::Unix, slash.clone()] {
                let node = mounts.insert(&Loc {
                    root,
                    parts: loc.parts.clone(),
                });
                mounts.nodes[node].mount = true;
            }
        }
        mounts
    }

    /// Whether any mount is named: without one, every path lands where its
    /// spelling says.
    pub(super) fn any(&self) -> bool {
        !self.roots.is_empty()
    }

    /// Adds the folder `loc` as one more mount's folder.
    ///
    /// It notes where a mount's folder lands through the links the caller
    /// names, on each root a POSIX `/` is read on.
    pub(super) fn add(&mut self, loc: &Loc, slash: &Root) {
        self.folders.push(loc.clone());
        for root in [Root::Unix, slash.clone()] {
            let node = self.insert(&Loc {
                root,
                parts: loc.parts.clone(),
            });
            self.nodes[node].mount = true;
        }
    }

    /// Returns each mount's folder, on the POSIX root.
    pub(super) fn folders(&self) -> &[Loc] {
        &self.folders
    }

    /// Returns the node of `root`, for a walk that follows the tree itself (see
    /// `land`).
    pub(super) fn root_node(&self, root: &Root) -> Option<usize> {
        self.root(root)
    }

    /// Returns the node below `node` that `name` is, on `root`.
    pub(super) fn child_node(
        &self,
        node: usize,
        name: &str,
        root: &Root,
        budget: &Budget,
    ) -> Option<usize> {
        self.child(node, name, root, budget)
    }

    /// Whether a drive is a folder of `node`, named for its letter.
    pub(super) fn is_mount(&self, node: usize) -> bool {
        self.nodes[node].mount
    }

    /// Returns the name and node of each node below `node`.
    ///
    /// It is for a walk that matches a pattern against the tree itself.
    pub(super) fn children_of(&self, node: usize) -> impl Iterator<Item = (&str, usize)> + '_ {
        self.nodes[node]
            .children
            .values()
            .map(|&child| (self.nodes[child].name.as_str(), child))
    }

    /// Whether `folder` is, or holds, a mount's folder.
    ///
    /// Every name in the tree is on the way to one.
    pub(super) fn holds_mount(&self, folder: &Loc, budget: &Budget) -> bool {
        self.node_of(folder, budget).is_some()
    }

    /// Returns the node of `loc`, made with every name above it as needed.
    fn insert(&mut self, loc: &Loc) -> usize {
        let mut at = if let Some(node) = self.root(&loc.root) {
            node
        } else {
            self.nodes.push(MountNode::named(String::new()));
            let node = self.nodes.len() - 1;
            self.roots.push((loc.root.clone(), node));
            node
        };
        for part in &loc.parts {
            let key = self.key(part, &loc.root);
            at = if let Some(&child) = self.nodes[at].children.get(&key) {
                child
            } else {
                self.nodes.push(MountNode::named(part.clone()));
                let child = self.nodes.len() - 1;
                self.nodes[at].children.insert(key, child);
                child
            };
        }
        at
    }

    /// Returns the node of a root, when anything is below it.
    fn root(&self, root: &Root) -> Option<usize> {
        self.roots
            .iter()
            .find(|(known, _)| known.same(root))
            .map(|(_, node)| *node)
    }

    /// Returns what a name is looked up by on `root`.
    ///
    /// It is the name itself where names compare with case. Where they do
    /// not, it is folded by the widest fold, in either canonical spelling.
    /// Names do not compare with case on a drive, a share and a Mac.
    fn key(&self, name: &str, root: &Root) -> String {
        if !self.mac && matches!(root, Root::Unix) {
            return name.to_string();
        }
        if name.is_ascii() {
            return name.to_ascii_lowercase();
        }
        canonical::decomposed(name).into_iter().map(fold).collect()
    }

    /// Returns the node below `node` that `name` is, on `root`.
    ///
    /// It is found by its key, and on Windows by its 8.3 short name too
    /// (`PROGRA~1` for `Program Files`). Each name below is counted against
    /// the budget.
    fn child(&self, node: usize, name: &str, root: &Root, budget: &Budget) -> Option<usize> {
        if let Some(&child) = self.nodes[node].children.get(&self.key(name, root)) {
            return Some(child);
        }
        if !matches!(root, Root::Unix) && name.contains('~') {
            for &child in self.nodes[node].children.values() {
                if !budget.spend(1) {
                    return None;
                }
                if short_name(name, &self.nodes[child].name) {
                    return Some(child);
                }
            }
        }
        None
    }

    /// Returns the node of `loc`, from its root: `None` when it has none.
    fn node_of(&self, loc: &Loc, budget: &Budget) -> Option<usize> {
        let mut at = self.root(&loc.root);
        for part in &loc.parts {
            at = at.and_then(|node| self.child(node, part, &loc.root, budget));
        }
        at
    }

    /// Returns where `raw` lands: its parts walked in order from its root.
    ///
    /// Each `..` is kept where it was written.
    ///
    /// Under a mount, a folder of one letter is that drive. `mapping` says
    /// where a POSIX path is read, that is which root `/` is on. A `..` above
    /// the drive's root is the mount's folder again. The flag `entered` says
    /// the walk starts on a drive read through that folder. A relative path in
    /// Git Bash does that. The answer is `None` past the budget.
    pub(super) fn land(
        &self,
        raw: Loc,
        mapping: Option<Root>,
        entered: Option<(Loc, Root)>,
        budget: &Budget,
    ) -> Option<Loc> {
        self.lands(raw, mapping, entered, budget)
            .into_iter()
            .next()
            .flatten()
    }

    /// Returns every place `raw` lands (see [`land`](Self::land)).
    ///
    /// One mount's folder may be below another's (`/mnt` and `/mnt/c`). Then
    /// a folder of one letter in the first is both its drive and the way to
    /// the second, so each is read. A `None` among them is a walk past the
    /// budget.
    pub(super) fn lands(
        &self,
        raw: Loc,
        mapping: Option<Root>,
        entered: Option<(Loc, Root)>,
        budget: &Budget,
    ) -> Vec<Option<Loc>> {
        let base = self.root(&raw.root);
        let start = MountWalk {
            out: Loc::of_root(raw.root.clone()),
            base,
            nodes: Vec::with_capacity(raw.parts.len()),
            mapping,
            entered,
            at: 0,
        };
        let mut found = Vec::new();
        let mut walks = vec![start];
        while let Some(walk) = walks.pop() {
            found.push(self.walk(walk, &raw.parts, budget, &mut walks));
        }
        found
    }

    /// Returns one walk of `parts` from where `walk` is.
    ///
    /// A folder that is both a drive and the way to another mount starts
    /// another walk. Each such walk is put in `more`.
    fn walk(
        &self,
        mut walk: MountWalk,
        parts: &[String],
        budget: &Budget,
        more: &mut Vec<MountWalk>,
    ) -> Option<Loc> {
        for (index, part) in parts.iter().enumerate().skip(walk.at) {
            if !budget.spend(1) {
                return None;
            }
            if part == ".." {
                self.climb(&mut walk, budget)?;
                continue;
            }
            let at = match walk.nodes.last() {
                Some(node) => *node,
                None => walk.base,
            };
            if let Some(drive) = self.drive_at(&walk, at, part) {
                more.extend(self.enter_drive(&mut walk, drive, part, index + 1, budget));
                continue;
            }
            let node = at.and_then(|node| self.child(node, part, &walk.out.root, budget));
            walk.out.parts.push(part.clone());
            walk.nodes.push(node);
        }
        Some(walk.out)
    }

    /// Applies a `..` to `walk`.
    ///
    /// It goes one folder up, or from a drive's root back to the mount's folder
    /// it was entered from. It is `None` past the budget.
    fn climb(&self, walk: &mut MountWalk, budget: &Budget) -> Option<()> {
        if walk.out.parts.pop().is_some() {
            walk.nodes.pop();
        } else if let Some((folder, root)) = walk.entered.take() {
            if !budget.spend(folder.parts.len()) {
                return None;
            }
            walk.base = self.root(&folder.root);
            walk.nodes.clear();
            let mut at = walk.base;
            for part in &folder.parts {
                at = at.and_then(|node| self.child(node, part, &folder.root, budget));
                walk.nodes.push(at);
            }
            walk.out = folder;
            walk.mapping = Some(root);
        }
        Some(())
    }

    /// Returns the drive `part` names, if it is a letter at a mount.
    ///
    /// The mount is node `at`, on the root a POSIX path is read on.
    fn drive_at(&self, walk: &MountWalk, at: Option<usize>, part: &str) -> Option<DriveAt> {
        let (node, root) = (at?, walk.mapping.as_ref()?);
        if !self.nodes[node].mount || !walk.out.root.same(root) {
            return None;
        }
        Some(DriveAt {
            node,
            letter: letter(part)?,
        })
    }

    /// Walks on into the drive `part` names.
    ///
    /// When the folder is also the way to a mount below it, that walk is the
    /// answer, to go on from `next`.
    fn enter_drive(
        &self,
        walk: &mut MountWalk,
        drive: DriveAt,
        part: &str,
        next: usize,
        budget: &Budget,
    ) -> Option<MountWalk> {
        let root = walk.mapping.take()?;
        let below = self.child(drive.node, part, &walk.out.root, budget);
        let other = below.is_some().then(|| {
            let mut folder = walk.out.clone();
            folder.parts.push(part.to_string());
            let mut held = walk.nodes.clone();
            held.push(below);
            MountWalk {
                out: folder,
                base: walk.base,
                nodes: held,
                mapping: Some(root.clone()),
                entered: walk.entered.clone(),
                at: next,
            }
        });
        let out = std::mem::replace(&mut walk.out, Loc::of_root(Root::Drive(drive.letter)));
        walk.entered = Some((out, root));
        walk.base = self.root(&walk.out.root);
        walk.nodes.clear();
        other
    }

    /// Returns the readings of a pattern that can pick a drive under a mount.
    ///
    /// The pattern's parts are `tail`. They start in the folder `folder`,
    /// already landed.
    ///
    /// A part is matched against a folder's name on the way to the mount.
    /// `matches` says how, with whether the name is on Windows. One part
    /// matches one name, and a part of two or more stars (`**`) any number of
    /// them. At the mount a part is matched against each of `letters`, where
    /// `mapping` says a POSIX path is read.
    ///
    /// The drive then lands with the plain parts that follow, and what is
    /// left of the pattern from its next wildcard part. Each name is matched
    /// once for each part, and every match is counted against the budget.
    /// Past it, the reading is `None`.
    pub(super) fn picked(
        &self,
        pattern: &Pattern<'_>,
        matches: &dyn Fn(&str, &str, bool) -> bool,
        budget: &Budget,
    ) -> Vec<MountPicked> {
        let Pattern {
            folder,
            tail,
            mapping,
            letters,
        } = *pattern;
        let mut readings = Vec::new();
        if !mapping.is_some_and(|root| folder.root.same(root)) {
            return readings;
        }
        let Some(start) = self.node_of(folder, budget) else {
            return readings;
        };
        let windows = folder.windows();
        let mut seen: HashSet<(usize, usize)> = HashSet::new();
        // Each drive once for each part the rest of the pattern starts at:
        // every mount that picks it there reads the same.
        let mut picked: HashSet<(char, usize)> = HashSet::new();
        let mut stack: Vec<(usize, usize)> = vec![(start, 0)];
        while let Some((node, depth)) = stack.pop() {
            if !seen.insert((node, depth)) {
                continue;
            }
            let Some(part) = tail.get(depth) else {
                continue;
            };
            let globstar = is_globstar(part);
            if globstar {
                // The stars may take no name at all.
                stack.push((node, depth + 1));
            }
            let pattern = if globstar { "*" } else { part.as_str() };
            // Where a part after the stars or after this one starts.
            let from = if globstar { depth } else { depth + 1 };
            let part = LetterPart {
                pattern,
                from,
                rest: &tail[from..],
                windows,
                matches,
            };
            if self.nodes[node].mount
                && !self.pick_letters(&part, letters, budget, &mut picked, &mut readings)
            {
                return readings;
            }
            for &child in self.nodes[node].children.values() {
                if !budget.spend(1) {
                    readings.push(None);
                    return readings;
                }
                if matches(pattern, &self.nodes[child].name, windows) {
                    stack.push((child, from));
                }
            }
        }
        readings
    }

    /// Matches `part` against each of `letters` at a mount.
    ///
    /// Each drive it picks is read once for each place the rest of the pattern
    /// starts. It is `false` once the budget is spent.
    fn pick_letters(
        &self,
        part: &LetterPart<'_>,
        letters: &[char],
        budget: &Budget,
        picked: &mut HashSet<(char, usize)>,
        readings: &mut Vec<MountPicked>,
    ) -> bool {
        for &letter in letters {
            if !budget.spend(1) {
                readings.push(None);
                return false;
            }
            let name = letter.to_ascii_lowercase().to_string();
            if (part.matches)(part.pattern, &name, part.windows)
                && picked.insert((letter, part.from))
            {
                let drive = Loc::of_root(Root::Drive(letter));
                readings.push(self.reading(drive, part.rest, budget));
            }
        }
        true
    }

    /// Returns `raw` with the plain parts of `rest` landed, and the parts after.
    ///
    /// The plain parts go up to the next wildcard part. The parts from that one
    /// on are kept as they are.
    fn reading(&self, mut raw: Loc, rest: &[String], budget: &Budget) -> MountPicked {
        if !budget.spend(rest.len()) {
            return None;
        }
        let wild = rest
            .iter()
            .position(|part| part.contains(crate::spelling::glob::WILDCARDS))
            .unwrap_or(rest.len());
        raw.parts.extend(rest[..wild].iter().cloned());
        let landed = self.land(raw, None, None, budget)?;
        let left = (wild < rest.len()).then(|| rest[wild..].to_vec());
        Some((landed, left))
    }
}

impl MountNode {
    fn named(name: String) -> Self {
        Self {
            name,
            children: BTreeMap::new(),
            mount: false,
        }
    }
}

/// Where a walk of a path through the mounts is.
///
/// It holds what it has walked, the node of each part, and the part it goes on
/// from.
struct MountWalk {
    /// The path walked so far.
    out: Loc,
    /// The node of the path's root, when it has one.
    base: Option<usize>,
    /// The node of each part walked, when it has one.
    nodes: Vec<Option<usize>>,
    /// Where a POSIX path is read as a drive's; none once on a drive.
    mapping: Option<Root>,
    /// The mount's folder the walk entered a drive from, and its mapping.
    entered: Option<(Loc, Root)>,
    /// The part the walk goes on from.
    at: usize,
}

/// One part of a pattern, as [`Mounts::picked`] matches it at a folder.
struct LetterPart<'a> {
    /// The part, with `**` read as `*`.
    pattern: &'a str,
    /// Where the parts after it start in the pattern.
    from: usize,
    /// The parts after it.
    rest: &'a [String],
    /// Whether names are matched as Windows matches them.
    windows: bool,
    /// Whether a part matches a name.
    matches: &'a dyn Fn(&str, &str, bool) -> bool,
}

/// A drive a walk comes to under a mount.
#[derive(Clone, Copy)]
struct DriveAt {
    /// The mount's node.
    node: usize,
    /// The drive's letter.
    letter: char,
}

/// Returns the folder a drive mount names, an absolute POSIX path.
///
/// Its empty and `.` parts are dropped, and each `..` is applied (`//mnt/./` is
/// `/mnt`). Any other spelling (empty, relative, from `~`, a Windows path)
/// names none.
pub(super) fn folder(text: &str) -> Option<Loc> {
    Some(Loc {
        root: Root::Unix,
        parts: folder_parts(text)?,
    })
}

/// Returns the names of the folder a drive mount names, from the root.
///
/// It reads them as [`folder`] does: `//mnt/./` is `["mnt"]`, and `/` is none.
/// It is `None` when the spelling names no folder.
pub(crate) fn folder_parts(text: &str) -> Option<Vec<String>> {
    if !text.starts_with('/') {
        return None;
    }
    let mut parts: Vec<String> = Vec::new();
    for part in text.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part.to_string()),
        }
    }
    Some(parts)
}

/// Returns the drive a folder name of one letter is, in capitals.
pub(super) fn letter(part: &str) -> Option<char> {
    let mut chars = part.chars();
    let letter = chars.next().filter(char::is_ascii_alphabetic)?;
    chars.next().is_none().then(|| letter.to_ascii_uppercase())
}
