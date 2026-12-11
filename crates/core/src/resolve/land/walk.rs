//! Walking a path through the link tree and the mount tree, part by part.

use super::{Landed, Picked, Start, Target, Tree, MOST_HOPS, NONE};
use crate::canonical;
use crate::resolve::matching::{fold, is_globstar};
use crate::resolve::mount::{letter, Budget, Mounts};
use crate::resolve::windows::{short_name, windows_name};
use crate::resolve::{Flavour, Loc, Root};
use crate::spelling::glob::WILDCARDS;
use std::collections::VecDeque;

impl Tree {
    /// The node of a root, when anything is below it.
    pub(super) fn root(&self, root: &Root) -> Option<u32> {
        self.roots
            .iter()
            .find(|(known, _)| known.same(root))
            .map(|(_, node)| *node)
    }

    /// What a name is looked up by on `root`: itself where names compare
    /// with case, and folded where they do not (a drive or a share, and a
    /// Mac): by the widest fold, in either canonical spelling.
    pub(super) fn key(&self, name: &str, root: &Root) -> String {
        if !self.machine.mac && matches!(root, Root::Unix) {
            return name.to_string();
        }
        if name.is_ascii() {
            return name.to_ascii_lowercase();
        }
        canonical::decomposed(name).into_iter().map(fold).collect()
    }

    /// The node below `node` that `name` is, on `root`: by its key, and on
    /// Windows by its 8.3 short name too (`MYSECR~1` for `mysecretkeys`),
    /// each name below counted against the budget.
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

    /// The node of each part of `loc`, from its root: `None` from the first
    /// name that has none.
    pub(super) fn nodes_of(&self, loc: &Loc, budget: &Budget) -> (Option<u32>, Vec<Option<u32>>) {
        let base = self.root(&loc.root);
        let mut nodes = Vec::with_capacity(loc.parts.len());
        let mut at = base;
        for part in &loc.parts {
            at = at.and_then(|node| self.child(node, part, &loc.root, budget));
            nodes.push(at);
        }
        (base, nodes)
    }

    /// Where `raw` lands: its parts walked in order from its root, `..` kept
    /// where it was written, each name looked up as it comes. A link is
    /// replaced by its target, whose parts are walked next, and a `..` after
    /// it climbs from there, as a POSIX system climbs. Under a mount (see
    /// `mount`), a folder of one letter is that drive, where `mapping` says
    /// a POSIX path is read, and a `..` above the drive's root is the
    /// mount's folder again; `entered` says the walk starts on a drive read
    /// through that folder (a relative path in Git Bash). `None` for a path
    /// through more links than [`MOST_HOPS`], through a lost link, or past
    /// the budget.
    pub(in crate::resolve) fn land(
        &self,
        mounts: &Mounts,
        raw: Loc,
        mut mapping: Option<Root>,
        mut entered: Option<(Loc, Root)>,
        budget: &Budget,
    ) -> Option<Landed> {
        if self.overflow {
            return None;
        }
        let raw_len = raw.parts.len();
        let mut out = Loc::at(raw.root);
        let mut walk = Walk::of(self, mounts, &out, budget);
        let mut queue: VecDeque<String> = raw.parts.into();
        let mut raw_left = raw_len;
        let mut itself: Option<Loc> = None;
        let mut names = Vec::new();
        let (mut hops, mut hopped, mut first_hop) = (0, false, None);
        while let Some(part) = queue.pop_front() {
            if queue.len() < raw_left {
                raw_left -= 1;
            }
            if !budget.spend(1) {
                return None;
            }
            if part == ".." {
                if out.parts.pop().is_some() {
                    walk.pop();
                } else if let Some((folder, root)) = entered.take() {
                    if !budget.spend(folder.parts.len()) {
                        return None;
                    }
                    walk = Walk::of(self, mounts, &folder, budget);
                    out = folder;
                    mapping = Some(root);
                }
                continue;
            }
            if let Some(root) = &mapping {
                if walk.at_mount(mounts) && out.root.same(root) {
                    if let Some(letter) = letter(&part) {
                        entered = Some((out, root.clone()));
                        out = Loc::at(Root::Drive(letter));
                        walk = Walk::of(self, mounts, &out, budget);
                        mapping = None;
                        hopped = true;
                        continue;
                    }
                }
            }
            let node = walk.push(self, mounts, &part, &out.root, budget);
            out.parts.push(part);
            let Some(target) = node
                .map(|node| self.nodes[node as usize].target)
                .filter(|&t| t != NONE)
            else {
                continue;
            };
            hops += 1;
            if hops > MOST_HOPS {
                return None;
            }
            if !hopped {
                first_hop = Some(raw_len - raw_left);
            }
            hopped = true;
            // The path as it reads here, the rest applied by its spelling.
            let mut name = out.clone();
            if !budget.spend(queue.len()) {
                return None;
            }
            for part in &queue {
                if part == ".." {
                    name.parts.pop();
                } else {
                    name.parts.push(part.clone());
                }
            }
            names.push(name);
            // The path ends at this link: the first of a chain that does is
            // the link itself.
            if queue.is_empty() && itself.is_none() {
                itself = Some(out.clone());
            }
            let target = &self.targets[target as usize];
            if !budget.spend(target.parts.len()) {
                return None;
            }
            match &target.start {
                Start::Lost => return None,
                Start::Parent => {
                    out.parts.pop();
                    walk.pop();
                }
                Start::Root(root) => {
                    out = Loc::at(root.clone());
                    walk = Walk::of(self, mounts, &out, budget);
                    mapping = target.posix.then(|| root.clone());
                    entered = None;
                }
            }
            for part in target.parts.iter().rev() {
                queue.push_front(part.clone());
            }
        }
        // Where it lands may be where a link lands too: that link's name is
        // lent to it, and to each name it has on the way.
        let mut lent = Vec::new();
        if !self.landed.is_empty() {
            lent = self.names_of(&out, budget);
            for name in &names {
                lent.extend(self.names_of(name, budget));
            }
            // A name lent may itself be where another link lands, named
            // there: that link lends the name its own name too, one hop
            // after another, each once.
            let mut seen: std::collections::HashSet<String> = lent.iter().map(Loc::key).collect();
            // At most as many as the links a path is followed through: a
            // link to a folder above itself lends every name below it again,
            // without end.
            let mut next = 0;
            while next < lent.len() && lent.len() <= MOST_HOPS {
                let more = self.names_lent(&lent[next], budget, true);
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
        }
        Some(Landed {
            loc: out,
            hopped,
            itself,
            names,
            lent,
            first_hop,
        })
    }

    /// The readings of a pattern whose parts `tail`, from the folder it
    /// starts in (`folder`, already landed), can pick a link or a drive
    /// under a mount: a part is matched against a link's name (`matches`
    /// says how, with whether the name is on Windows), one part to one name,
    /// a part of two or more stars (`**`) to any number of them, and the
    /// link's target then lands with the plain parts that follow, and what
    /// is left of the pattern from its next wildcard part, which is read
    /// again for the links below where it lands. A drive is read as each of
    /// `letters`, where `mapping` says a POSIX path is read. Each name is
    /// matched once for each part, and every match and landing is counted
    /// against the budget: past it, the reading is `None`.
    #[allow(
        clippy::too_many_arguments,
        reason = "the pattern, where it is read and how its parts match"
    )]
    pub(in crate::resolve) fn picked(
        &self,
        mounts: &Mounts,
        folder: &Loc,
        tail: &[String],
        mapping: Option<&Root>,
        letters: &[char],
        matches: &dyn Fn(&str, &str, bool) -> bool,
        budget: &Budget,
    ) -> Vec<Picked> {
        let mut readings = Vec::new();
        let mut patterns: Vec<(Loc, Vec<String>, Option<Root>, usize)> =
            vec![(folder.clone(), tail.to_vec(), mapping.cloned(), 0)];
        while let Some((folder, tail, mapping, level)) = patterns.pop() {
            for (reading, mapping) in self.picked_once(
                mounts,
                &folder,
                &tail,
                mapping.as_ref(),
                letters,
                matches,
                budget,
            ) {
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

    #[allow(
        clippy::too_many_arguments,
        reason = "the pattern, where it is read and how its parts match"
    )]
    pub(super) fn picked_once(
        &self,
        mounts: &Mounts,
        folder: &Loc,
        tail: &[String],
        mapping: Option<&Root>,
        letters: &[char],
        matches: &dyn Fn(&str, &str, bool) -> bool,
        budget: &Budget,
    ) -> Vec<(Picked, Option<Root>)> {
        let mut readings = Vec::new();
        let start = Walk::of(self, mounts, folder, budget);
        let (link, mount) = (start.link(), start.mount());
        if link.is_none() && mount.is_none() {
            return readings;
        }
        let windows = folder.windows();
        let on_mapping = mapping.is_some_and(|root| folder.root.same(root));
        let mut seen: std::collections::HashSet<(Option<u32>, Option<usize>, usize)> =
            std::collections::HashSet::new();
        let mut picked: std::collections::HashSet<(char, usize)> = std::collections::HashSet::new();
        let mut stack: Vec<(Option<u32>, Option<usize>, usize, Loc)> =
            vec![(link, mount.filter(|_| on_mapping), 0, folder.clone())];
        while let Some((link, mount, depth, at)) = stack.pop() {
            if !seen.insert((link, mount, depth)) {
                continue;
            }
            let Some(part) = tail.get(depth) else {
                continue;
            };
            let globstar = is_globstar(part);
            if globstar {
                // The stars may take no name at all.
                stack.push((link, mount, depth + 1, at.clone()));
            }
            let pattern = if globstar { "*" } else { part.as_str() };
            let from = if globstar { depth } else { depth + 1 };
            let rest = &tail[from..];
            if mount.is_some_and(|node| mounts.is_mount(node)) {
                for &letter in letters {
                    if !budget.spend(1) {
                        readings.push((None, None));
                        return readings;
                    }
                    let name = letter.to_ascii_lowercase().to_string();
                    if matches(pattern, &name, windows) && picked.insert((letter, from)) {
                        readings.push((
                            self.reading(mounts, Loc::at(Root::Drive(letter)), rest, None, budget),
                            None,
                        ));
                    }
                }
            }
            // The names below, of either tree, each once.
            let mut below: Vec<(&str, Option<u32>, Option<usize>)> = Vec::new();
            if let Some(node) = link {
                for &(_, child) in &self.nodes[node as usize].children {
                    if self.nodes[child as usize].links {
                        below.push((&self.nodes[child as usize].name, Some(child), None));
                    }
                }
            }
            if let Some(node) = mount {
                for (name, child) in mounts.children_of(node) {
                    match below
                        .iter_mut()
                        .find(|(known, ..)| self.key(known, &at.root) == self.key(name, &at.root))
                    {
                        Some(entry) => entry.2 = Some(child),
                        None => below.push((name, None, Some(child))),
                    }
                }
            }
            for (name, link_child, mount_child) in below {
                // A link that lands somewhere harmless, with nothing serious
                // at or below where it lands (what the build worked out),
                // gives a reading no answer is more serious for: it is not
                // matched or read again, and costs the budget nothing.
                if mount_child.is_none()
                    && link_child.is_some_and(|child| {
                        let node = &self.nodes[child as usize];
                        node.target != NONE && node.held.is_none()
                    })
                {
                    continue;
                }
                if !budget.spend(1) {
                    readings.push((None, None));
                    return readings;
                }
                if !matches(pattern, name, windows) {
                    continue;
                }
                let mut next = at.clone();
                next.parts.push(name.to_string());
                match link_child
                    .map(|child| self.nodes[child as usize].target)
                    .filter(|&target| target != NONE)
                {
                    Some(target) => {
                        let target = &self.targets[target as usize];
                        let mapping = match &target.start {
                            Start::Root(root) => target.posix.then(|| root.clone()),
                            _ => mapping.cloned(),
                        };
                        readings.push((
                            self.through(mounts, &at, target, rest, mapping.clone(), budget),
                            mapping,
                        ));
                    }
                    None => stack.push((
                        link_child,
                        mount_child,
                        if globstar { depth } else { depth + 1 },
                        next,
                    )),
                }
            }
        }
        readings
    }

    /// Where the link in the folder `at` with the target `target` lands,
    /// with `rest` after it.
    pub(super) fn through(
        &self,
        mounts: &Mounts,
        at: &Loc,
        target: &Target,
        rest: &[String],
        mapping: Option<Root>,
        budget: &Budget,
    ) -> Picked {
        let (from, mapping) = match &target.start {
            Start::Lost => return None,
            Start::Parent => (at.clone(), mapping),
            Start::Root(root) => (Loc::at(root.clone()), target.posix.then(|| root.clone())),
        };
        let mut raw = from;
        raw.parts.extend(target.parts.iter().cloned());
        self.reading(mounts, raw, rest, mapping, budget)
    }

    /// `raw` with the plain parts of `rest` up to its next wildcard part,
    /// landed, and the parts from that one on.
    pub(super) fn reading(
        &self,
        mounts: &Mounts,
        mut raw: Loc,
        rest: &[String],
        mapping: Option<Root>,
        budget: &Budget,
    ) -> Picked {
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

/// Where a walk is in both trees: the link tree's node of each part of the
/// path so far, and the mount tree's.
pub(super) struct Walk {
    link_base: Option<u32>,
    links: Vec<Option<u32>>,
    mount_base: Option<usize>,
    mounts: Vec<Option<usize>>,
}

impl Walk {
    /// The nodes of `loc` in both trees.
    pub(super) fn of(tree: &Tree, mounts: &Mounts, loc: &Loc, budget: &Budget) -> Self {
        let (link_base, links) = tree.nodes_of(loc, budget);
        let mount_base = mounts.root_node(&loc.root);
        let mut at = mount_base;
        let mut nodes = Vec::with_capacity(loc.parts.len());
        for part in &loc.parts {
            at = at.and_then(|node| mounts.child_node(node, part, &loc.root, budget));
            nodes.push(at);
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

    /// One part more: the link tree's node of it.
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

/// The child `key` names among `children`, in order of their keys.
pub(super) fn find(children: &[(Box<str>, u32)], key: &str) -> Option<u32> {
    children
        .binary_search_by(|(known, _)| known.as_ref().cmp(key))
        .ok()
        .map(|at| children[at].1)
}

/// The parts of a link's target, `.` and empty parts dropped and each `..`
/// kept, a Windows name read as Windows reads it.
pub(super) fn split(text: &str, flavour: Flavour) -> Vec<String> {
    let names: Vec<&str> = text.split(flavour.separators()).collect();
    names
        .iter()
        .enumerate()
        .map(|(at, part)| match flavour {
            Flavour::Windows => windows_name(part, at + 1 == names.len()),
            Flavour::Posix => part,
        })
        .filter(|part| !matches!(*part, "" | "."))
        .map(str::to_string)
        .collect()
}

/// The node of `root` among `roots`, when anything is below it.
pub(super) fn landed_root(roots: &[(Root, u32)], root: &Root) -> Option<u32> {
    roots
        .iter()
        .find(|(known, _)| known.same(root))
        .map(|(_, node)| *node)
}
