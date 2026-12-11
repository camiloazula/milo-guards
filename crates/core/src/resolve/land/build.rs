//! Building the link tree: each link placed where it lands, under both of its spellings.

use super::walk::split;
use super::{
    weight, Machine, Node, Start, Target, Tree, MOST_BUILD, MOST_LINKS, MOST_PARTS, MOST_ROUNDS,
    MOST_TARGET, NONE,
};
use crate::resolve::mount::{letter, Budget, Mounts};
use crate::resolve::windows::prefix;
use crate::resolve::windows::{verbatim, windows_root};
use crate::resolve::{is_mac, mount, MAC_LINKS};
use crate::resolve::{Flavour, Loc, Root};
use crate::spelling::glob::WILDCARDS;
use crate::Paths;
use std::collections::HashMap;
use std::path::Path;

impl Tree {
    /// The tree for `paths`, and where its mounts' folders land: each link
    /// placed where it lands (a link named below another one is placed
    /// through it, whichever way it is named and in whatever order), kept
    /// under both of its spellings.
    #[expect(
        clippy::too_many_lines,
        reason = "logic over the line limit, to be split into named steps"
    )]
    pub(super) fn new(paths: &Paths) -> (Self, Vec<Loc>) {
        let home = Loc::absolute(&paths.home.to_string_lossy()).firm();
        let mac = is_mac(&home);
        let windows = home.windows();
        let flavour = if windows {
            Flavour::Windows
        } else {
            Flavour::Posix
        };
        let empty = Self {
            machine: Machine { mac, windows },
            ..Self::default()
        };
        if paths.links.len() > MOST_LINKS {
            return (empty.overflowed(), Vec::new());
        }
        // A relative link is read from the first workspace folder, or the
        // home directory when there is none: never from the working
        // directory, which the caller may change from call to call.
        let base = paths.workspaces.first().map_or_else(
            || home.clone(),
            |folder| Loc::absolute(&folder.to_string_lossy()),
        );
        let base = if mac { base.firm() } else { base };
        // What the tree keeps grows with the parts of the names and the
        // targets: they are counted as they are read, and past
        // `MOST_PARTS` none is held.
        let mut kept = 0_usize;
        let mut named: Vec<(Loc, Target)> = Vec::new();
        for link in &paths.links {
            let one = (|| {
                let text = link.path.to_string_lossy();
                if text.is_empty() {
                    return None;
                }
                let rooted =
                    windows_root(&text).is_some() || text.starts_with(flavour.separators());
                let homed = text
                    .strip_prefix('~')
                    .filter(|rest| rest.is_empty() || rest.starts_with(flavour.separators()));
                let loc = if let Some(rest) = homed {
                    home.clone().walk(rest, flavour)
                } else if rooted {
                    Loc::absolute(&text)
                } else {
                    base.clone().walk(&text, flavour)
                };
                let loc = if mac { loc.firm() } else { loc };
                if loc.parts.is_empty() {
                    return None;
                }
                let target = empty.target(link.target.as_deref(), &loc);
                Some((loc, target))
            })();
            let Some((loc, target)) = one else {
                continue;
            };
            kept = loc
                .parts
                .iter()
                .chain(&target.parts)
                .fold(kept, |kept, part| kept.saturating_add(weight(part)));
            if kept > MOST_PARTS {
                return (empty.overflowed(), Vec::new());
            }
            named.push((loc, target));
        }
        let wild = named.iter().any(|(loc, _)| {
            loc.parts
                .iter()
                .any(|part| part.contains(WILDCARDS) || part.contains(['{', '}']))
        });
        let slash = Root::Unix;
        let mounts = Mounts::new(&paths.drive_mounts, &slash, mac);
        let budget = Budget::new(MOST_BUILD);
        // Each round places every link through the tree of the round before,
        // all at once, each from its own name: the answer is the same for
        // every order of the list. A link whose place cannot be worked out
        // is lost.
        let mut places: Vec<Option<Loc>> = named.iter().map(|(loc, _)| Some(loc.clone())).collect();
        let mut lost = vec![false; named.len()];
        let mut tree = empty.build(&named, &places, &lost, &mounts, wild);
        let mut settled = false;
        for _ in 0..MOST_ROUNDS {
            let mut next = Vec::with_capacity(named.len());
            for (spelled, _) in &named {
                let mut parent = spelled.clone();
                let name = parent.parts.pop().unwrap_or_default();
                let mapping = matches!(parent.root, Root::Unix).then_some(Root::Unix);
                let at = tree.land(&mounts, parent, mapping, None, &budget);
                if budget.spent() {
                    return (empty.overflowed(), Vec::new());
                }
                next.push(at.map(|landed| {
                    let mut at = landed.loc;
                    at.parts.push(name);
                    at
                }));
            }
            let same = next.iter().zip(&places).all(|(a, b)| match (a, b) {
                (Some(a), Some(b)) => a.is(b) && a.root.same(&b.root),
                (None, None) => true,
                _ => false,
            });
            if same {
                settled = true;
                break;
            }
            places = next;
            tree = empty.build(&named, &places, &lost, &mounts, wild);
        }
        if !settled {
            // The links still moving are not placed: a round more would move
            // them again, and the guard reads no further.
            let mut next = Vec::with_capacity(named.len());
            for (spelled, _) in &named {
                let mut parent = spelled.clone();
                let name = parent.parts.pop().unwrap_or_default();
                let mapping = matches!(parent.root, Root::Unix).then_some(Root::Unix);
                next.push(
                    tree.land(&mounts, parent, mapping, None, &budget)
                        .map(|landed| {
                            let mut at = landed.loc;
                            at.parts.push(name);
                            at
                        }),
                );
            }
            if budget.spent() {
                return (empty.overflowed(), Vec::new());
            }
            // A link still moving is lost where it is named and where it
            // would be placed next.
            for ((place, moved), lost) in places.iter_mut().zip(next).zip(&mut lost) {
                let same = match (&*place, &moved) {
                    (Some(a), Some(b)) => a.is(b) && a.root.same(&b.root),
                    _ => false,
                };
                if !same {
                    *place = moved;
                    *lost = true;
                }
            }
            tree = empty.build(&named, &places, &lost, &mounts, wild);
        }
        // Where each link lands: its name is lent to what is there.
        let mut lands: Vec<Option<Loc>> = Vec::with_capacity(named.len());
        for (((_, target), place), lost) in named.iter().zip(&places).zip(&lost) {
            let landed = place.as_ref().filter(|_| !lost).and_then(|place| {
                let mut parent = place.clone();
                parent.parts.pop();
                tree.through(&mounts, &parent, target, &[], None, &budget)
                    .map(|(loc, _)| loc)
            });
            lands.push(landed);
        }
        if budget.spent() {
            return (empty.overflowed(), Vec::new());
        }
        let mut lent: Vec<(&Loc, &Loc)> = Vec::new();
        for (((spelled, _), place), landed) in named.iter().zip(&places).zip(&lands) {
            if let (Some(landed), Some(place)) = (landed, place) {
                lent.push((landed, spelled));
                lent.push((landed, place));
            }
        }
        tree.alias_all(&lent);
        // Each mount's folder where it lands through the links.
        let mut mount_places = Vec::new();
        for folder in &paths.drive_mounts {
            let Some(loc) = mount::folder(&folder.to_string_lossy()) else {
                continue;
            };
            if let Some(landed) = tree.land(&Mounts::default(), loc.clone(), None, None, &budget) {
                if !(landed.loc.is(&loc) && landed.loc.root.same(&loc.root)) {
                    mount_places.push(landed.loc);
                }
            }
        }
        tree.hold(paths, &named, &places, &lands, &mounts, &budget);
        (tree, mount_places)
    }

    /// No link held: every path is only known when it runs.
    pub(super) fn overflowed(mut self) -> Self {
        self.overflow = true;
        self
    }

    /// The tree of the links `named`, each at its own name and at its place
    /// in `places` (`None` for one with none), with every spelling a Mac or a
    /// drive mount gives it: one with no place, or lost in `lost_links`, is
    /// lost at each.
    pub(super) fn build(
        &self,
        named: &[(Loc, Target)],
        places: &[Option<Loc>],
        lost_links: &[bool],
        mounts: &Mounts,
        wild: bool,
    ) -> Self {
        let mut tree = Self {
            machine: self.machine,
            wild,
            ..Self::default()
        };
        let mut building = Building::default();
        let mut indices: HashMap<Target, u32> = HashMap::new();
        let lost = Target {
            start: Start::Lost,
            parts: Vec::new(),
            posix: false,
        };
        let key = |name: &str, root: &Root| self.key(name, root);
        for (((spelled, target), place), gone) in named.iter().zip(places).zip(lost_links) {
            let target = if place.is_some() && !gone {
                target
            } else {
                &lost
            };
            let index = intern(&mut tree.targets, &mut indices, target);
            for at in std::iter::once(spelled).chain(place.iter()) {
                for spelling in self.spellings(at, mounts) {
                    let node = building.insert(&spelling, &key) as usize;
                    let set = match building.targets[node] {
                        NONE => index,
                        known if known == index => index,
                        _ => intern(&mut tree.targets, &mut indices, &lost),
                    };
                    building.targets[node] = set;
                }
            }
        }
        let (nodes, roots) = building.finish();
        tree.nodes = nodes;
        tree.roots = roots;
        tree.mark_links();
        tree
    }

    /// The tree of where each link lands, each `(lands, place)` keeping
    /// `place`, a link, as a name of `lands`: built in one pass, each name's
    /// children sorted once, so the cost is the same for each link.
    pub(super) fn alias_all(&mut self, lent: &[(&Loc, &Loc)]) {
        let mut building = Building::default();
        let mut aliases: HashMap<u32, Vec<Loc>> = HashMap::new();
        let key = |name: &str, root: &Root| self.key(name, root);
        for (lands, place) in lent {
            let node = building.insert(lands, &key);
            let known = aliases.entry(node).or_default();
            if !known
                .iter()
                .any(|alias| alias.is(place) && alias.root.same(&place.root))
            {
                known.push((*place).clone());
            }
        }
        let (nodes, roots) = building.finish();
        let mut list = vec![Vec::new(); nodes.len()];
        for (node, names) in aliases {
            list[node as usize] = names;
        }
        self.landed = nodes;
        self.landed_roots = roots;
        self.aliases = list;
    }

    /// Mark each name a link is at or below.
    pub(super) fn mark_links(&mut self) {
        // Children always come after their parents in `nodes`, so one pass
        // from the end carries each mark up.
        for at in (0..self.nodes.len()).rev() {
            let below = self.nodes[at].target != NONE
                || self.nodes[at]
                    .children
                    .iter()
                    .any(|&(_, child)| self.nodes[child as usize].links);
            self.nodes[at].links = below;
        }
    }

    /// The spellings a link at `at` is kept under: on a Mac, also through
    /// each of its links to the root (`/System/Volumes/Data`) and the other
    /// side of its link into `/private` (`/tmp` and `/private/tmp`), so a
    /// path spelled either way goes through it; on a machine with drive
    /// mounts, a link on a drive also under each mount's folder (`C:\x` is
    /// `/mnt/c/x`), and one under a mount's folder also on the drive.
    pub(super) fn spellings(&self, at: &Loc, mounts: &Mounts) -> Vec<Loc> {
        let mut spellings = vec![at.clone()];
        if let Some(drive) = self.on_drive(at, mounts) {
            spellings.push(drive);
        }
        for folder in mounts.folders() {
            if let Root::Drive(letter) = at.root {
                let mut parts = folder.parts.clone();
                parts.push(letter.to_ascii_lowercase().to_string());
                parts.extend(at.parts.iter().cloned());
                spellings.push(Loc {
                    root: folder.root.clone(),
                    parts,
                });
            }
        }
        if !self.machine.mac || !matches!(at.root, Root::Unix) {
            return spellings;
        }
        spellings.extend(at.other_spelling());
        let plain = spellings.clone();
        for spelling in &plain {
            for link in MAC_LINKS {
                let mut parts: Vec<String> = link.iter().map(|part| (*part).to_string()).collect();
                parts.extend(spelling.parts.iter().cloned());
                spellings.push(Loc {
                    root: Root::Unix,
                    parts,
                });
            }
        }
        spellings
    }

    /// `at` on the drive a mount's folder shows, when it is under one.
    pub(super) fn on_drive(&self, at: &Loc, mounts: &Mounts) -> Option<Loc> {
        if !matches!(at.root, Root::Unix) {
            return None;
        }
        let budget = Budget::new(at.parts.len() * 2 + 2);
        let mut node = mounts.root_node(&at.root)?;
        for (depth, part) in at.parts.iter().enumerate() {
            if mounts.is_mount(node) {
                if let Some(letter) = letter(part) {
                    return Some(Loc {
                        root: Root::Drive(letter),
                        parts: at.parts[depth + 1..].to_vec(),
                    });
                }
            }
            node = mounts.child_node(node, part, &at.root, &budget)?;
        }
        None
    }

    /// The target `text` of a link at `link`, spelled as the machine spells
    /// paths: on a POSIX machine a POSIX path (from `/`, or from the folder
    /// the link is in), a link on a mounted drive included; on Windows a
    /// Windows one, the raw forms a junction holds read too (`\??\C:\x`,
    /// `\\?\C:\x`), a root with no drive the link's own drive. `None`, an
    /// empty text, one longer than any system keeps, and one that names no
    /// drive or share (a volume, a device) are lost.
    pub(super) fn target(&self, text: Option<&Path>, link: &Loc) -> Target {
        let lost = Target {
            start: Start::Lost,
            parts: Vec::new(),
            posix: false,
        };
        let Some(text) = text.map(|text| text.to_string_lossy().into_owned()) else {
            return lost;
        };
        if text.is_empty() || text.len() > MOST_TARGET {
            return lost;
        }
        if !self.machine.windows {
            // On WSL, a link on a Windows drive Windows made holds a Windows
            // path: a drive and a separator.
            if link.windows() {
                if let Some((root @ Root::Drive(_), rest)) = windows_root(&text) {
                    if rest.starts_with(Flavour::Windows.separators()) {
                        return Target {
                            start: Start::Root(root),
                            parts: split(rest, Flavour::Windows),
                            posix: false,
                        };
                    }
                }
            }
            let start = if text.starts_with('/') {
                Start::Root(Root::Unix)
            } else {
                Start::Parent
            };
            return Target {
                start,
                parts: split(&text, Flavour::Posix),
                posix: true,
            };
        }
        // The NT prefix a junction holds is the object namespace a long
        // path's `\\?\` is.
        let text = match text.strip_prefix(r"\??\") {
            Some(rest) => format!(r"\\?\{rest}"),
            None => text,
        };
        // The device namespace, which names no drive or share.
        if prefix(&text, '.').is_some() {
            return lost;
        }
        if let Some((root, rest)) = windows_root(&text) {
            // `C:x` is from that drive's own working directory, which no link
            // shows.
            if matches!(root, Root::Drive(_))
                && !rest.is_empty()
                && !rest.starts_with(Flavour::Windows.separators())
            {
                return lost;
            }
            return Target {
                start: Start::Root(root),
                parts: split(rest, Flavour::Windows),
                posix: false,
            };
        }
        // A long path to no drive or share.
        if verbatim(&text).is_some() {
            return lost;
        }
        let start = if text.starts_with(Flavour::Windows.separators()) {
            Start::Root(link.root.clone())
        } else {
            Start::Parent
        };
        Target {
            start,
            parts: split(&text, Flavour::Windows),
            posix: false,
        }
    }
}

/// A tree being built: its edges in a map until the names are all in.
#[derive(Default)]
pub(super) struct Building {
    names: Vec<Box<str>>,
    edges: HashMap<(u32, String), u32>,
    targets: Vec<u32>,
    roots: Vec<(Root, u32)>,
}

impl Building {
    pub(super) fn root(&mut self, root: &Root) -> u32 {
        if let Some((_, node)) = self.roots.iter().find(|(known, _)| known.same(root)) {
            return *node;
        }
        self.names.push("".into());
        self.targets.push(NONE);
        let node = to_u32(self.names.len() - 1);
        self.roots.push((root.clone(), node));
        node
    }

    pub(super) fn insert(&mut self, loc: &Loc, key: &dyn Fn(&str, &Root) -> String) -> u32 {
        let mut at = self.root(&loc.root);
        for part in &loc.parts {
            let edge = (at, key(part, &loc.root));
            at = if let Some(&child) = self.edges.get(&edge) {
                child
            } else {
                self.names.push(part.as_str().into());
                self.targets.push(NONE);
                let child = to_u32(self.names.len() - 1);
                self.edges.insert(edge, child);
                child
            };
        }
        at
    }

    /// The nodes, each with its children in order of their keys.
    pub(super) fn finish(self) -> (Vec<Node>, Vec<(Root, u32)>) {
        let mut children: Vec<Vec<(Box<str>, u32)>> = vec![Vec::new(); self.names.len()];
        for ((parent, key), child) in self.edges {
            children[parent as usize].push((key.into_boxed_str(), child));
        }
        let nodes = self
            .names
            .into_iter()
            .zip(children)
            .zip(self.targets)
            .map(|((name, mut children), target)| {
                children.sort_unstable_by(|a, b| a.0.cmp(&b.0));
                Node {
                    name,
                    children: children.into_boxed_slice(),
                    target,
                    links: false,
                    held: None,
                }
            })
            .collect();
        (nodes, self.roots)
    }
}

/// The index of `target` in `targets`, kept once.
pub(super) fn intern(
    targets: &mut Vec<Target>,
    indices: &mut HashMap<Target, u32>,
    target: &Target,
) -> u32 {
    if let Some(&index) = indices.get(target) {
        return index;
    }
    targets.push(target.clone());
    let index = to_u32(targets.len() - 1);
    indices.insert(target.clone(), index);
    index
}

/// `at` as a node index.
pub(super) fn to_u32(at: usize) -> u32 {
    u32::try_from(at).unwrap_or(NONE)
}
