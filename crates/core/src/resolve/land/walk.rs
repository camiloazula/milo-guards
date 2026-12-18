//! Walking a path through the link tree and the mount tree, part by part.

use super::held::Lending;
use super::{Landed, LinkPicked, Start, Target, Tree, MOST_HOPS, NONE};
use crate::canonical;
use crate::resolve::matching::{fold, is_globstar};
use crate::resolve::mount::{letter, Budget, Mounts, Pattern};
use crate::resolve::windows::{short_name, windows_name, WhichPart};
use crate::resolve::{Flavour, Loc, Root};
use crate::spelling::glob::WILDCARDS;
use std::collections::VecDeque;

/// What a walk through the links reads and spends: the mounts and the
/// budget.
#[derive(Clone, Copy)]
pub(super) struct WalkResources<'a> {
    pub(super) mounts: &'a Mounts,
    pub(super) budget: &'a Budget,
}

impl<'a> PartAt<'a> {
    /// Returns the part of `tail` at `depth`, with `**` read as `*`.
    ///
    /// That `*` may also take more names: the parts after it start at it again.
    fn of(
        tail: &'a [String],
        depth: usize,
        windows: bool,
        matches: &'a dyn Fn(&str, &str, bool) -> bool,
    ) -> Self {
        let part = tail[depth].as_str();
        let globstar = is_globstar(part);
        let from = if globstar { depth } else { depth + 1 };
        Self {
            pattern: if globstar { "*" } else { part },
            from,
            rest: &tail[from..],
            windows,
            matches,
        }
    }
}

/// One place the walk of [`Tree::picked_once`] has come to.
struct PickStep {
    /// The node of the tree of links it is at.
    link: Option<u32>,
    /// The node of the tree of mounts it is at.
    mount: Option<usize>,
    /// How many parts of the pattern it has read.
    depth: usize,
    /// The folder it is in.
    folder: Loc,
}

/// What makes two [`PickStep`]s the same, so each is walked once.
#[derive(PartialEq, Eq, Hash)]
struct PickKey {
    link: Option<u32>,
    mount: Option<usize>,
    depth: usize,
}

impl PickStep {
    /// Returns what makes this step the same as another.
    fn key(&self) -> PickKey {
        PickKey {
            link: self.link,
            mount: self.mount,
            depth: self.depth,
        }
    }
}

/// What [`Tree::pick_below`] reads with, for one part of a pattern.
#[derive(Clone, Copy)]
struct PickWalk<'a> {
    /// The mounts, and the budget the walk spends.
    resources: WalkResources<'a>,
    /// Where a POSIX path is read as a drive's.
    mapping: Option<&'a Root>,
    /// The part of the pattern matched.
    part: &'a PartAt<'a>,
}

/// One part of a pattern, as a walk matches it at one folder.
struct PartAt<'a> {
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

/// The tree nodes a location's root and parts are at.
pub(super) struct LocNodes {
    /// The node of the root, if the tree has one.
    pub(super) root: Option<u32>,
    /// The node of each part, in order; `None` from the first part with none.
    pub(super) parts: Vec<Option<u32>>,
}

impl Tree {
    /// Returns the node of a root, when anything is below it.
    pub(super) fn root(&self, root: &Root) -> Option<u32> {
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
    pub(super) fn key(&self, name: &str, root: &Root) -> String {
        if !self.machine.mac && matches!(root, Root::Unix) {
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
    /// (`MYSECR~1` for `mysecretkeys`). Each name below is counted against
    /// the budget.
    pub(super) fn child(&self, node: u32, name: &str, root: &Root, budget: &Budget) -> Option<u32> {
        let children = &self.nodes[node as usize].children;
        if let Some(child) = find(children, &self.key(name, root)) {
            return Some(child);
        }
        if !matches!(root, Root::Unix) && name.contains('~') {
            for &(_, child) in children {
                if !budget.spend(1) {
                    return None;
                }
                if short_name(name, &self.nodes[child as usize].name) {
                    return Some(child);
                }
            }
        }
        None
    }

    /// Returns the node of the root of `loc` and of each of its parts.
    ///
    /// A part's node is `None` from the first name that has none.
    pub(super) fn nodes_of(&self, loc: &Loc, budget: &Budget) -> LocNodes {
        let base = self.root(&loc.root);
        let mut nodes = Vec::with_capacity(loc.parts.len());
        let mut node_here = base;
        for part in &loc.parts {
            node_here = node_here.and_then(|node| self.child(node, part, &loc.root, budget));
            nodes.push(node_here);
        }
        LocNodes {
            root: base,
            parts: nodes,
        }
    }

    /// Returns where `raw` lands: its parts walked in order from its root.
    ///
    /// Each `..` is kept where it was written, and each name is looked up as it
    /// comes.
    ///
    /// A link is replaced by its target, whose parts are walked next. A `..`
    /// after it climbs from there, as a POSIX system climbs. Under a mount
    /// (see `mount`), a folder of one letter is that drive. The argument
    /// `mapping` says where a POSIX path is read. A `..` above the drive's
    /// root is the mount's folder again. The flag `entered` says the walk
    /// starts on a drive read through that folder, as a relative path in Git
    /// Bash does. It is `None` for a path through more links than
    /// [`MOST_HOPS`], through a lost link, or past the budget.
    pub(in crate::resolve) fn land(
        &self,
        mounts: &Mounts,
        raw: Loc,
        mapping: Option<Root>,
        entered: Option<(Loc, Root)>,
        budget: &Budget,
    ) -> Option<Landed> {
        if self.overflow {
            return None;
        }
        let mut path = Following::start(self, mounts, raw, mapping, entered, budget);
        while let Some(part) = path.queue.pop_front() {
            path.step(part)?;
        }
        let lent = self.lent_names(&path.out, &path.names, budget);
        Some(Landed {
            loc: path.out,
            hopped: path.hopped,
            itself: path.itself,
            names: path.names,
            lent,
            first_hop: path.first_hop,
        })
    }

    /// Returns the names other links lend a path that landed at `out`.
    ///
    /// It landed there by way of the places `names`.
    ///
    /// Where it lands may be where a link lands too. Then that link's name is
    /// lent to it, and to each name it has on the way.
    fn lent_names(&self, out: &Loc, names: &[Loc], budget: &Budget) -> Vec<Loc> {
        if self.landed.is_empty() {
            return Vec::new();
        }
        let mut lent = self.names_of(out, budget);
        for name in names {
            lent.extend(self.names_of(name, budget));
        }
        // A name lent may itself be where another link lands, named there:
        // that link lends the name its own name too, one hop after another,
        // each once.
        let mut seen: std::collections::HashSet<String> = lent.iter().map(Loc::key).collect();
        // At most as many as the links a path is followed through: a link to
        // a folder above itself lends every name below it again, without end.
        let mut next = 0;
        while next < lent.len() && lent.len() <= MOST_HOPS {
            let more = self.names_lent(&lent[next], budget, Lending::Again);
            next += 1;
            for name in more {
                if lent.len() > MOST_HOPS {
                    break;
                }
                if seen.insert(name.key()) {
                    lent.push(name);
                }
            }
        }
        lent
    }

    /// Returns the readings of a pattern that can pick a link or a mounted
    /// drive.
    ///
    /// The pattern's parts are `tail`. They start in the folder `folder`,
    /// already landed.
    ///
    /// A part is matched against a link's name. `matches` says how, with
    /// whether the name is on Windows. One part matches one name, and a part
    /// of two or more stars (`**`) any number of them. The link's target then
    /// lands with the plain parts that follow. What is left of the pattern,
    /// from its next wildcard part, is read again for the links below where
    /// it lands.
    ///
    /// A drive is read as each of `letters`, where `mapping` says a POSIX
    /// path is read. Each name is matched once for each part. Every match and
    /// landing is counted against the budget: past it, the reading is `None`.
    pub(in crate::resolve) fn picked(
        &self,
        mounts: &Mounts,
        pattern: &Pattern<'_>,
        matches: &dyn Fn(&str, &str, bool) -> bool,
        budget: &Budget,
    ) -> Vec<LinkPicked> {
        let mut readings = Vec::new();
        let letters = pattern.letters;
        let mut patterns: Vec<(Loc, Vec<String>, Option<Root>, usize)> = vec![(
            pattern.folder.clone(),
            pattern.tail.to_vec(),
            pattern.mapping.cloned(),
            0,
        )];
        while let Some((folder, tail, mapping, level)) = patterns.pop() {
            let again = Pattern {
                folder: &folder,
                tail: &tail,
                mapping: mapping.as_ref(),
                letters,
            };
            for (reading, mapping) in self.picked_once(mounts, &again, matches, budget) {
                if let Some((loc, Some(rest))) = &reading {
                    if level < MOST_HOPS {
                        patterns.push((loc.clone(), rest.clone(), mapping, level + 1));
                    }
                }
                readings.push(reading);
            }
        }
        readings
    }

    pub(super) fn picked_once(
        &self,
        mounts: &Mounts,
        pattern: &Pattern<'_>,
        matches: &dyn Fn(&str, &str, bool) -> bool,
        budget: &Budget,
    ) -> Vec<(LinkPicked, Option<Root>)> {
        let Pattern {
            folder,
            tail,
            mapping,
            letters,
        } = *pattern;
        let mut readings = Vec::new();
        let Some(first) = self.first_pick_step(mounts, folder, mapping, budget) else {
            return readings;
        };
        let windows = folder.windows();
        let mut seen: std::collections::HashSet<PickKey> = std::collections::HashSet::new();
        let mut picked: std::collections::HashSet<(char, usize)> = std::collections::HashSet::new();
        let mut stack = vec![first];
        while let Some(step) = stack.pop() {
            if !seen.insert(step.key()) {
                continue;
            }
            let Some(part) = tail.get(step.depth) else {
                continue;
            };
            if is_globstar(part) {
                // The stars may take no name at all.
                stack.push(PickStep {
                    depth: step.depth + 1,
                    folder: step.folder.clone(),
                    ..step
                });
            }
            let part = PartAt::of(tail, step.depth, windows, matches);
            let resources = WalkResources { mounts, budget };
            if step.mount.is_some_and(|node| mounts.is_mount(node))
                && !self.pick_drive_letters(resources, letters, &part, &mut picked, &mut readings)
            {
                return readings;
            }
            let walk = PickWalk {
                resources,
                mapping,
                part: &part,
            };
            if !self.pick_below(&walk, &step, &mut stack, &mut readings) {
                return readings;
            }
        }
        readings
    }

    /// Returns where the walk of [`picked_once`](Self::picked_once) starts.
    ///
    /// The start is the folder's nodes in the trees of links and of mounts. A
    /// mount counts only on the root a POSIX path is read on. It is `None` when
    /// it is in neither tree.
    fn first_pick_step(
        &self,
        mounts: &Mounts,
        folder: &Loc,
        mapping: Option<&Root>,
        budget: &Budget,
    ) -> Option<PickStep> {
        let start = LinkWalk::of(self, mounts, folder, budget);
        let (link, mount) = (start.link(), start.mount());
        if link.is_none() && mount.is_none() {
            return None;
        }
        let on_mapping = mapping.is_some_and(|root| folder.root.same(root));
        Some(PickStep {
            link,
            mount: mount.filter(|_| on_mapping),
            depth: 0,
            folder: folder.clone(),
        })
    }

    /// Matches each name below the folder of `step` against the pattern part.
    ///
    /// A link it matches is followed. Any other name it matches is one more
    /// step on `stack`. It is `false` once the budget is spent.
    fn pick_below(
        &self,
        walk: &PickWalk<'_>,
        step: &PickStep,
        stack: &mut Vec<PickStep>,
        readings: &mut Vec<(LinkPicked, Option<Root>)>,
    ) -> bool {
        let PickWalk {
            resources,
            mapping,
            part,
        } = *walk;
        for below in self.names_below(step.link, step.mount, resources.mounts, &step.folder.root) {
            let Below { name, link, mount } = below;
            if self.is_harmless_link(link, mount) {
                continue;
            }
            if !resources.budget.spend(1) {
                readings.push((None, None));
                return false;
            }
            if !(part.matches)(part.pattern, name, part.windows) {
                continue;
            }
            if let Some(target) = self.link_target(link) {
                readings.push(self.follow(resources, &step.folder, target, part.rest, mapping));
                continue;
            }
            let mut folder = step.folder.clone();
            folder.parts.push(name.to_string());
            stack.push(PickStep {
                link,
                mount,
                depth: part.from,
                folder,
            });
        }
        true
    }

    /// Returns where the link node `link` points, when it is a link with a
    /// target.
    fn link_target(&self, link: Option<u32>) -> Option<&Target> {
        link.map(|child| self.nodes[child as usize].target)
            .filter(|&target| target != NONE)
            .map(|target| &self.targets[target as usize])
    }

    /// Reads each drive letter a mount may hold that `part` picks.
    ///
    /// Each is read once for each place in the pattern. It returns `false`
    /// once the budget is spent. The readings then end with one that is not
    /// known.
    fn pick_drive_letters(
        &self,
        resources: WalkResources<'_>,
        letters: &[char],
        part: &PartAt<'_>,
        picked: &mut std::collections::HashSet<(char, usize)>,
        readings: &mut Vec<(LinkPicked, Option<Root>)>,
    ) -> bool {
        for &letter in letters {
            if !resources.budget.spend(1) {
                readings.push((None, None));
                return false;
            }
            let name = letter.to_ascii_lowercase().to_string();
            if (part.matches)(part.pattern, &name, part.windows)
                && picked.insert((letter, part.from))
            {
                readings.push((
                    self.reading(
                        WalkResources {
                            mounts: resources.mounts,
                            budget: resources.budget,
                        },
                        Loc::of_root(Root::Drive(letter)),
                        part.rest,
                        None,
                    ),
                    None,
                ));
            }
        }
        true
    }

    /// Returns where the link `target` lands, with `rest` after it.
    ///
    /// It also gives where a POSIX path is read from there: from `mapping`,
    /// unless the link's target starts at a root of its own.
    fn follow(
        &self,
        resources: WalkResources<'_>,
        folder: &Loc,
        target: &Target,
        rest: &[String],
        mapping: Option<&Root>,
    ) -> (LinkPicked, Option<Root>) {
        let mapping = match &target.start {
            Start::Root(root) => target.posix.then(|| root.clone()),
            _ => mapping.cloned(),
        };
        (
            self.through(resources, folder, target, rest, mapping.clone()),
            mapping,
        )
    }

    /// Returns the names below a link tree node and a mount tree node, each
    /// once.
    fn names_below<'a>(
        &'a self,
        link: Option<u32>,
        mount: Option<usize>,
        mounts: &'a Mounts,
        root: &Root,
    ) -> Vec<Below<'a>> {
        let mut below: Vec<Below<'a>> = Vec::new();
        if let Some(node) = link {
            for &(_, child) in &self.nodes[node as usize].children {
                if self.nodes[child as usize].links {
                    below.push(Below {
                        name: &self.nodes[child as usize].name,
                        link: Some(child),
                        mount: None,
                    });
                }
            }
        }
        if let Some(node) = mount {
            for (name, child) in mounts.children_of(node) {
                match below
                    .iter_mut()
                    .find(|known| self.key(known.name, root) == self.key(name, root))
                {
                    Some(entry) => entry.mount = Some(child),
                    None => below.push(Below {
                        name,
                        link: None,
                        mount: Some(child),
                    }),
                }
            }
        }
        below
    }

    /// Whether a name below is a link that lands somewhere harmless.
    ///
    /// Nothing serious may be at or below where it lands.
    ///
    /// The build worked that out. Such a link gives a reading no answer is
    /// more serious for. So it is not matched or read again, and costs the
    /// budget nothing.
    fn is_harmless_link(&self, link: Option<u32>, mount: Option<usize>) -> bool {
        mount.is_none()
            && link.is_some_and(|child| {
                let node = &self.nodes[child as usize];
                node.target != NONE && node.held.is_none()
            })
    }

    /// Returns where the link with the target `target` lands.
    ///
    /// The rest of the path, `rest`, comes after it.
    pub(super) fn through(
        &self,
        resources: WalkResources<'_>,
        folder: &Loc,
        target: &Target,
        rest: &[String],
        mapping: Option<Root>,
    ) -> LinkPicked {
        let (from, mapping) = match &target.start {
            Start::Lost => return None,
            Start::Parent => (folder.clone(), mapping),
            Start::Root(root) => (
                Loc::of_root(root.clone()),
                target.posix.then(|| root.clone()),
            ),
        };
        let mut raw = from;
        raw.parts.extend(target.parts.iter().cloned());
        self.reading(resources, raw, rest, mapping)
    }

    /// Returns `raw` with the plain parts of `rest` landed, and the parts after.
    ///
    /// The plain parts go up to the next wildcard part. The parts from that one
    /// on are kept as they are.
    pub(super) fn reading(
        &self,
        resources: WalkResources<'_>,
        mut raw: Loc,
        rest: &[String],
        mapping: Option<Root>,
    ) -> LinkPicked {
        let WalkResources { mounts, budget } = resources;
        if !budget.spend(rest.len()) {
            return None;
        }
        let wild = rest
            .iter()
            .position(|part| part.contains(WILDCARDS))
            .unwrap_or(rest.len());
        raw.parts.extend(rest[..wild].iter().cloned());
        let landed = self.land(mounts, raw, mapping, None, budget)?;
        let left = (wild < rest.len()).then(|| rest[wild..].to_vec());
        Some((landed.loc, left))
    }
}

/// A name below a link tree node and a mount tree node.
///
/// It holds the node of each tree it is in.
struct Below<'a> {
    name: &'a str,
    link: Option<u32>,
    mount: Option<usize>,
}

/// One walk of a path through the trees.
///
/// It holds where it is, what is left of it to walk, and the links it has
/// followed.
struct Following<'t> {
    tree: &'t Tree,
    mounts: &'t Mounts,
    budget: &'t Budget,
    /// Where the walk is so far.
    out: Loc,
    walk: LinkWalk,
    /// The parts still to walk, the targets of the links met put in front.
    queue: VecDeque<String>,
    /// How many of the path's own parts are still to walk.
    raw_left: usize,
    raw_len: usize,
    /// Where a POSIX path is read as a drive's.
    mapping: Option<Root>,
    /// Where the walk entered a drive from, for a `..` above its root.
    entered: Option<(Loc, Root)>,
    /// The link the path ends at, when it does.
    itself: Option<Loc>,
    /// The path as it reads at each link, the rest applied by its spelling.
    names: Vec<Loc>,
    hops: usize,
    hopped: bool,
    first_hop: Option<usize>,
}

impl<'t> Following<'t> {
    fn start(
        tree: &'t Tree,
        mounts: &'t Mounts,
        raw: Loc,
        mapping: Option<Root>,
        entered: Option<(Loc, Root)>,
        budget: &'t Budget,
    ) -> Self {
        let raw_len = raw.parts.len();
        let out = Loc::of_root(raw.root);
        Self {
            tree,
            mounts,
            budget,
            walk: LinkWalk::of(tree, mounts, &out, budget),
            out,
            queue: raw.parts.into(),
            raw_left: raw_len,
            raw_len,
            mapping,
            entered,
            itself: None,
            names: Vec::new(),
            hops: 0,
            hopped: false,
            first_hop: None,
        }
    }

    /// Walks `part`, taken from the front of the queue.
    ///
    /// It is `None` when the walk cannot go on: the budget is spent, or the
    /// path goes through a lost link or more links than are followed.
    fn step(&mut self, part: String) -> Option<()> {
        if self.queue.len() < self.raw_left {
            self.raw_left -= 1;
        }
        if !self.budget.spend(1) {
            return None;
        }
        if part == ".." {
            return self.climb();
        }
        if self.enters_drive(&part) {
            return Some(());
        }
        let node = self
            .walk
            .push(self.tree, self.mounts, &part, &self.out.root, self.budget);
        self.out.parts.push(part);
        let tree = self.tree;
        let target = node
            .map(|node| tree.nodes[node as usize].target)
            .filter(|&target| target != NONE);
        match target {
            Some(target) => self.follow(target),
            None => Some(()),
        }
    }

    /// Walks a `..`: up a part, or out of a drive to its mount's folder.
    ///
    /// The drive is one entered through a mount's folder, and the walk is at
    /// its root.
    fn climb(&mut self) -> Option<()> {
        if self.out.parts.pop().is_some() {
            self.walk.pop();
        } else if let Some((folder, root)) = self.entered.take() {
            if !self.budget.spend(folder.parts.len()) {
                return None;
            }
            self.walk = LinkWalk::of(self.tree, self.mounts, &folder, self.budget);
            self.out = folder;
            self.mapping = Some(root);
        }
        Some(())
    }

    /// Whether `part` is a drive's letter in a mount's folder.
    ///
    /// There a POSIX path is read as a drive's, and the walk goes on from that
    /// drive.
    fn enters_drive(&mut self, part: &str) -> bool {
        let on_mount = self
            .mapping
            .as_ref()
            .is_some_and(|root| self.walk.at_mount(self.mounts) && self.out.root.same(root));
        if !on_mount {
            return false;
        }
        let Some(letter) = letter(part) else {
            return false;
        };
        let Some(root) = self.mapping.take() else {
            return false;
        };
        let from = std::mem::replace(&mut self.out, Loc::of_root(Root::Drive(letter)));
        self.entered = Some((from, root));
        self.walk = LinkWalk::of(self.tree, self.mounts, &self.out, self.budget);
        self.hopped = true;
        true
    }

    /// Follows the link just walked, whose target is `target`.
    ///
    /// Its parts are walked next, from where its start says.
    fn follow(&mut self, target: u32) -> Option<()> {
        self.hops += 1;
        if self.hops > MOST_HOPS {
            return None;
        }
        if !self.hopped {
            self.first_hop = Some(self.raw_len - self.raw_left);
        }
        self.hopped = true;
        // The path as it reads here, the rest applied by its spelling.
        let mut name = self.out.clone();
        if !self.budget.spend(self.queue.len()) {
            return None;
        }
        for part in &self.queue {
            if part == ".." {
                name.parts.pop();
            } else {
                name.parts.push(part.clone());
            }
        }
        self.names.push(name);
        // The path ends at this link: the first of a chain that does is the
        // link itself.
        if self.queue.is_empty() && self.itself.is_none() {
            self.itself = Some(self.out.clone());
        }
        let tree = self.tree;
        let target = &tree.targets[target as usize];
        if !self.budget.spend(target.parts.len()) {
            return None;
        }
        match &target.start {
            Start::Lost => return None,
            Start::Parent => {
                self.out.parts.pop();
                self.walk.pop();
            }
            Start::Root(root) => {
                self.out = Loc::of_root(root.clone());
                self.walk = LinkWalk::of(tree, self.mounts, &self.out, self.budget);
                self.mapping = target.posix.then(|| root.clone());
                self.entered = None;
            }
        }
        for part in target.parts.iter().rev() {
            self.queue.push_front(part.clone());
        }
        Some(())
    }
}

/// Where a walk is in both trees.
///
/// It holds the link tree's node of each part of the path so far, and the mount
/// tree's.
pub(super) struct LinkWalk {
    link_base: Option<u32>,
    links: Vec<Option<u32>>,
    mount_base: Option<usize>,
    mounts: Vec<Option<usize>>,
}

impl LinkWalk {
    /// Returns the nodes of `loc` in both trees.
    pub(super) fn of(tree: &Tree, mounts: &Mounts, loc: &Loc, budget: &Budget) -> Self {
        let LocNodes {
            root: link_base,
            parts: links,
        } = tree.nodes_of(loc, budget);
        let mount_base = mounts.root_node(&loc.root);
        let mut node_here = mount_base;
        let mut nodes = Vec::with_capacity(loc.parts.len());
        for part in &loc.parts {
            node_here = node_here.and_then(|node| mounts.child_node(node, part, &loc.root, budget));
            nodes.push(node_here);
        }
        Self {
            link_base,
            links,
            mount_base,
            mounts: nodes,
        }
    }

    pub(super) fn link(&self) -> Option<u32> {
        match self.links.last() {
            Some(node) => *node,
            None => self.link_base,
        }
    }

    pub(super) fn mount(&self) -> Option<usize> {
        match self.mounts.last() {
            Some(node) => *node,
            None => self.mount_base,
        }
    }

    /// Whether the walk is at a mount's folder.
    pub(super) fn at_mount(&self, mounts: &Mounts) -> bool {
        self.mount().is_some_and(|node| mounts.is_mount(node))
    }

    /// Walks one part more, to the link tree's node of it.
    pub(super) fn push(
        &mut self,
        tree: &Tree,
        mounts: &Mounts,
        part: &str,
        root: &Root,
        budget: &Budget,
    ) -> Option<u32> {
        let link = self
            .link()
            .and_then(|node| tree.child(node, part, root, budget));
        let mount = self
            .mount()
            .and_then(|node| mounts.child_node(node, part, root, budget));
        self.links.push(link);
        self.mounts.push(mount);
        link
    }

    pub(super) fn pop(&mut self) {
        self.links.pop();
        self.mounts.pop();
    }
}

/// Returns the child `key` names among `children`, in order of their keys.
pub(super) fn find(children: &[(Box<str>, u32)], key: &str) -> Option<u32> {
    children
        .binary_search_by(|(known, _)| known.as_ref().cmp(key))
        .ok()
        .map(|at| children[at].1)
}

/// Returns the parts of a link's target.
///
/// The `.` and empty parts are dropped and each `..` is kept. A Windows name is
/// read as Windows reads it.
pub(super) fn split(text: &str, flavour: Flavour) -> Vec<String> {
    let names: Vec<&str> = text.split(flavour.separators()).collect();
    names
        .iter()
        .enumerate()
        .map(|(at, part)| match flavour {
            Flavour::Windows => windows_name(part, WhichPart::of_index(at, names.len())),
            Flavour::Posix => part,
        })
        .filter(|part| !matches!(*part, "" | "."))
        .map(str::to_string)
        .collect()
}

/// Returns the node of `root` among `roots`, when anything is below it.
pub(super) fn landed_root(roots: &[(Root, u32)], root: &Root) -> Option<u32> {
    roots
        .iter()
        .find(|(known, _)| known.same(root))
        .map(|(_, node)| *node)
}
