//! Building the link tree: each link placed where it lands, under both of its spellings.

use super::walk::{split, WalkResources};
use super::{
    weight, LinkNode, Machine, Start, Target, Tree, MOST_BUILD, MOST_LINKS, MOST_PARTS,
    MOST_ROUNDS, MOST_TARGET, NONE,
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

/// How the names of links are read, and the machine the links are on.
///
/// It says from where a `~` and a relative name start.
struct LinkReading {
    home: Loc,
    /// A relative link is read from the first workspace folder.
    ///
    /// It is read from the home directory when there is none.
    ///
    /// It is never read from the working directory, which the caller may
    /// change from call to call.
    base: Loc,
    flavour: Flavour,
    mac: bool,
}

impl LinkReading {
    fn of(paths: &Paths) -> Self {
        let home = Loc::absolute(&paths.home.to_string_lossy()).firm();
        let mac = is_mac(&home);
        let flavour = if home.windows() {
            Flavour::Windows
        } else {
            Flavour::Posix
        };
        let base = paths.workspaces.first().map_or_else(
            || home.clone(),
            |folder| Loc::absolute(&folder.to_string_lossy()),
        );
        Self {
            base: if mac { base.firm() } else { base },
            home,
            flavour,
            mac,
        }
    }

    /// Returns where the link named `text` is, when it names a place.
    fn locate(&self, text: &str) -> Option<Loc> {
        if text.is_empty() {
            return None;
        }
        let flavour = self.flavour;
        let rooted = windows_root(text).is_some() || text.starts_with(flavour.separators());
        let homed = text
            .strip_prefix('~')
            .filter(|rest| rest.is_empty() || rest.starts_with(flavour.separators()));
        let loc = if let Some(rest) = homed {
            self.home.clone().walk(rest, flavour)
        } else if rooted {
            Loc::absolute(text)
        } else {
            self.base.clone().walk(text, flavour)
        };
        let loc = if self.mac { loc.firm() } else { loc };
        (!loc.parts.is_empty()).then_some(loc)
    }
}

/// What placing the links of a build works on and spends.
struct Placement<'a> {
    named: &'a [(Loc, Target)],
    mounts: &'a Mounts,
    budget: &'a Budget,
    /// Whether a link's name holds a character a pattern reads as a wildcard.
    wild: bool,
}

/// The links of a build once placed.
///
/// They are the tree, where each link is, and which are lost.
struct PlacedLinks {
    tree: Tree,
    places: Vec<Option<Loc>>,
    lost: Vec<bool>,
}

/// Whether a link's name holds a character a pattern reads as a wildcard.
///
/// Examples are `[x]`, `a*b` and `{a,b}`.
fn names_a_wildcard(named: &[(Loc, Target)]) -> bool {
    named.iter().any(|(loc, _)| {
        loc.parts
            .iter()
            .any(|part| part.contains(WILDCARDS) || part.contains(['{', '}']))
    })
}

/// Whether `next` puts every link where `places` has it.
fn same_places(next: &[Option<Loc>], places: &[Option<Loc>]) -> bool {
    next.iter().zip(places).all(|(a, b)| match (a, b) {
        (Some(a), Some(b)) => a.is(b) && a.root.same(&b.root),
        (None, None) => true,
        _ => false,
    })
}

/// Marks as lost each link that one more round would move.
///
/// It is marked where it is named and where it would be placed next.
fn lose_moving_links(places: &mut [Option<Loc>], lost: &mut [bool], next: Vec<Option<Loc>>) {
    for ((place, moved), lost) in places.iter_mut().zip(next).zip(lost) {
        let same = match (&*place, &moved) {
            (Some(a), Some(b)) => a.is(b) && a.root.same(&b.root),
            _ => false,
        };
        if !same {
            *place = moved;
            *lost = true;
        }
    }
}

impl Tree {
    /// Returns the tree for `paths`, and where its mounts' folders land.
    ///
    /// Each link is placed where it lands, and kept under both of its
    /// spellings. A link named below another one is placed through it,
    /// whichever way it is named and in whatever order.
    pub(super) fn new(paths: &Paths) -> (Self, Vec<Loc>) {
        let reading = LinkReading::of(paths);
        let empty = Self {
            machine: Machine {
                mac: reading.mac,
                windows: reading.flavour == Flavour::Windows,
            },
            ..Self::default()
        };
        match empty.placed_links(paths, &reading) {
            Some(placed) => placed,
            None => (empty.overflowed(), Vec::new()),
        }
    }

    /// Returns the tree of the links in `paths`, and where its mounts' folders
    /// land.
    ///
    /// It is `None` when more is held, or more work spent, than a build allows.
    fn placed_links(&self, paths: &Paths, reading: &LinkReading) -> Option<(Self, Vec<Loc>)> {
        let named = self.named_links(paths, reading)?;
        let mounts = Mounts::new(&paths.drive_mounts, &Root::Unix, reading.mac);
        let budget = Budget::new(MOST_BUILD);
        let work = Placement {
            named: &named,
            mounts: &mounts,
            budget: &budget,
            wild: names_a_wildcard(&named),
        };
        let PlacedLinks {
            mut tree,
            places,
            lost,
        } = self.settle(&work)?;
        let lands = tree.landings(&work, &places, &lost)?;
        let mut lent: Vec<(&Loc, &Loc)> = Vec::new();
        for (((spelled, _), place), landed) in named.iter().zip(&places).zip(&lands) {
            if let (Some(landed), Some(place)) = (landed, place) {
                lent.push((landed, spelled));
                lent.push((landed, place));
            }
        }
        tree.alias_all(&lent);
        let mount_places = tree.mount_places(paths, &budget);
        tree.hold(paths, &named, &places, &lands, &budget);
        Some((tree, mount_places))
    }

    /// Returns each link of `paths` that names a place, with its target.
    ///
    /// It is `None` when they are more than are held. What the tree keeps grows
    /// with the parts of the names and the targets. They are counted as they
    /// are read, and past `MOST_PARTS` none is held.
    fn named_links(&self, paths: &Paths, reading: &LinkReading) -> Option<Vec<(Loc, Target)>> {
        if paths.links.len() > MOST_LINKS {
            return None;
        }
        let mut kept = 0_usize;
        let mut named: Vec<(Loc, Target)> = Vec::new();
        for link in &paths.links {
            let Some(loc) = reading.locate(&link.path.to_string_lossy()) else {
                continue;
            };
            let target = self.target(link.target.as_deref(), &loc);
            kept = loc
                .parts
                .iter()
                .chain(&target.parts)
                .fold(kept, |kept, part| kept.saturating_add(weight(part)));
            if kept > MOST_PARTS {
                return None;
            }
            named.push((loc, target));
        }
        Some(named)
    }

    /// Places every link, round after round, until none moves.
    ///
    /// Each round places every link through the tree of the round before,
    /// all at once, each from its own name. So the answer is the same for
    /// every order of the list. A link whose place cannot be worked out is
    /// lost. `None` when the work is spent.
    fn settle(&self, work: &Placement<'_>) -> Option<PlacedLinks> {
        let mut places: Vec<Option<Loc>> = work
            .named
            .iter()
            .map(|(loc, _)| Some(loc.clone()))
            .collect();
        let mut lost = vec![false; work.named.len()];
        let mut tree = self.build(work.named, &places, &lost, work.mounts, work.wild);
        for _ in 0..MOST_ROUNDS {
            let next = tree.placed_again(work)?;
            if same_places(&next, &places) {
                return Some(PlacedLinks { tree, places, lost });
            }
            places = next;
            tree = self.build(work.named, &places, &lost, work.mounts, work.wild);
        }
        // The links still moving are not placed: a round more would move
        // them again, and the guard reads no further.
        let next = tree.placed_again(work)?;
        lose_moving_links(&mut places, &mut lost, next);
        let tree = self.build(work.named, &places, &lost, work.mounts, work.wild);
        Some(PlacedLinks { tree, places, lost })
    }

    /// Returns where each link's name lands through this tree.
    ///
    /// A name lands at the place of its folder, then its own name. It is `None`
    /// when the work is spent.
    fn placed_again(&self, work: &Placement<'_>) -> Option<Vec<Option<Loc>>> {
        let mut next = Vec::with_capacity(work.named.len());
        for (spelled, _) in work.named {
            let mut parent = spelled.clone();
            let name = parent.parts.pop().unwrap_or_default();
            let mapping = matches!(parent.root, Root::Unix).then_some(Root::Unix);
            let landed_parent = self.land(work.mounts, parent, mapping, None, work.budget);
            if work.budget.spent() {
                return None;
            }
            next.push(landed_parent.map(|landed| {
                let mut loc = landed.loc;
                loc.parts.push(name);
                loc
            }));
        }
        Some(next)
    }

    /// Returns where each link lands, so that its name is lent to what is
    /// there.
    ///
    /// It is `None` when the work is spent.
    fn landings(
        &self,
        work: &Placement<'_>,
        places: &[Option<Loc>],
        lost: &[bool],
    ) -> Option<Vec<Option<Loc>>> {
        let mut lands: Vec<Option<Loc>> = Vec::with_capacity(work.named.len());
        for (((_, target), place), lost) in work.named.iter().zip(places).zip(lost) {
            let landed = place.as_ref().filter(|_| !lost).and_then(|place| {
                let mut parent = place.clone();
                parent.parts.pop();
                self.through(
                    WalkResources {
                        mounts: work.mounts,
                        budget: work.budget,
                    },
                    &parent,
                    target,
                    &[],
                    None,
                )
                .map(|(loc, _)| loc)
            });
            lands.push(landed);
        }
        (!work.budget.spent()).then_some(lands)
    }

    /// Returns where each mount's folder of `paths` lands through the links, if
    /// elsewhere.
    fn mount_places(&self, paths: &Paths, budget: &Budget) -> Vec<Loc> {
        let mut mount_places = Vec::new();
        for folder in &paths.drive_mounts {
            let Some(loc) = mount::folder(&folder.to_string_lossy()) else {
                continue;
            };
            if let Some(landed) = self.land(&Mounts::default(), loc.clone(), None, None, budget) {
                if !(landed.loc.is(&loc) && landed.loc.root.same(&loc.root)) {
                    mount_places.push(landed.loc);
                }
            }
        }
        mount_places
    }

    /// Returns the build with no link held, so every path is dynamic.
    pub(super) fn overflowed(mut self) -> Self {
        self.overflow = true;
        self
    }

    /// Returns the tree of the links `named`.
    ///
    /// Each is at its own name and at its place in `places`.
    ///
    /// A place is `None` for a link with none. Each is kept with every
    /// spelling a Mac or a drive mount gives it. A link with no place, or
    /// lost in `lost_links`, is lost at each.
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
            for loc in std::iter::once(spelled).chain(place.iter()) {
                for spelling in self.spellings(loc, mounts) {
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

    /// Builds the tree of where each link lands.
    ///
    /// Each `(lands, place)` keeps `place`, a link, as a name of `lands`. The
    /// tree is built in one pass, and each name's children are sorted once.
    /// So the cost is the same for each link.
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

    /// Marks each name a link is at or below.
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

    /// Returns the spellings a link at `loc` is kept under.
    ///
    /// - On a Mac, it is also kept through each of its links to the root
    ///   (`/System/Volumes/Data`). It is kept at the other side of its link
    ///   into `/private` too (`/tmp` and `/private/tmp`). So a path spelled
    ///   either way goes through it.
    /// - On a machine with drive mounts, a link on a drive is also kept under
    ///   each mount's folder (`C:\x` is `/mnt/c/x`). One under a mount's
    ///   folder is also kept on the drive.
    pub(super) fn spellings(&self, loc: &Loc, mounts: &Mounts) -> Vec<Loc> {
        let mut spellings = vec![loc.clone()];
        if let Some(drive) = self.on_drive(loc, mounts) {
            spellings.push(drive);
        }
        for folder in mounts.folders() {
            if let Root::Drive(letter) = loc.root {
                let mut parts = folder.parts.clone();
                parts.push(letter.to_ascii_lowercase().to_string());
                parts.extend(loc.parts.iter().cloned());
                spellings.push(Loc {
                    root: folder.root.clone(),
                    parts,
                });
            }
        }
        if !self.machine.mac || !matches!(loc.root, Root::Unix) {
            return spellings;
        }
        spellings.extend(loc.other_spelling());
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

    /// Returns `loc` on the drive a mount's folder shows, when it is under one.
    pub(super) fn on_drive(&self, loc: &Loc, mounts: &Mounts) -> Option<Loc> {
        if !matches!(loc.root, Root::Unix) {
            return None;
        }
        let budget = Budget::new(loc.parts.len() * 2 + 2);
        let mut node = mounts.root_node(&loc.root)?;
        for (depth, part) in loc.parts.iter().enumerate() {
            if mounts.is_mount(node) {
                if let Some(letter) = letter(part) {
                    return Some(Loc {
                        root: Root::Drive(letter),
                        parts: loc.parts[depth + 1..].to_vec(),
                    });
                }
            }
            node = mounts.child_node(node, part, &loc.root, &budget)?;
        }
        None
    }

    /// Returns the target `text` of a link at `link`, spelled as the machine
    /// spells paths.
    ///
    /// - On a POSIX machine it is a POSIX path, from `/` or from the folder
    ///   the link is in. A link on a mounted drive is read so too.
    /// - On Windows it is a Windows one. The raw forms a junction holds are
    ///   read too (`\??\C:\x`, `\\?\C:\x`). A root with no drive is the
    ///   link's own drive.
    ///
    /// These targets are lost: `None`, an empty text, one longer than any
    /// system keeps, and one that names no drive or share (a volume, a
    /// device).
    pub(super) fn target(&self, text: Option<&Path>, link: &Loc) -> Target {
        let Some(text) = text.map(|text| text.to_string_lossy().into_owned()) else {
            return Target::lost();
        };
        if text.is_empty() || text.len() > MOST_TARGET {
            return Target::lost();
        }
        if self.machine.windows {
            windows_target(text, link)
        } else {
            posix_target(&text, link)
        }
    }
}

impl Target {
    /// Returns a target that is lost: no place it names can be read.
    fn lost() -> Self {
        Self {
            start: Start::Lost,
            parts: Vec::new(),
            posix: false,
        }
    }
}

/// Returns the target `text` of a link at `link` on a POSIX machine.
///
/// It is a POSIX path, from `/` or from the folder the link is in.
fn posix_target(text: &str, link: &Loc) -> Target {
    // On WSL, a link on a Windows drive Windows made holds a Windows path:
    // a drive and a separator.
    if link.windows() {
        if let Some((root @ Root::Drive(_), rest)) = windows_root(text) {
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
    Target {
        start,
        parts: split(text, Flavour::Posix),
        posix: true,
    }
}

/// Returns the target `text` of a link at `link` on Windows.
///
/// The raw forms a junction holds are read too, and a root with no drive is the
/// link's own drive.
fn windows_target(text: String, link: &Loc) -> Target {
    // The NT prefix a junction holds is the object namespace a long path's
    // `\\?\` is.
    let text = match text.strip_prefix(r"\??\") {
        Some(rest) => format!(r"\\?\{rest}"),
        None => text,
    };
    // The device namespace, which names no drive or share.
    if prefix(&text, '.').is_some() {
        return Target::lost();
    }
    if let Some((root, rest)) = windows_root(&text) {
        // `C:x` is from that drive's own working directory, which no link
        // shows.
        if matches!(root, Root::Drive(_))
            && !rest.is_empty()
            && !rest.starts_with(Flavour::Windows.separators())
        {
            return Target::lost();
        }
        return Target {
            start: Start::Root(root),
            parts: split(rest, Flavour::Windows),
            posix: false,
        };
    }
    // A long path to no drive or share.
    if verbatim(&text).is_some() {
        return Target::lost();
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

    /// Returns the nodes, each with its children in order of their keys.
    pub(super) fn finish(self) -> (Vec<LinkNode>, Vec<(Root, u32)>) {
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
                LinkNode {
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

/// Returns the index of `target` in `targets`, kept once.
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

/// Converts `index` to a node index, or [`NONE`] when it does not fit.
pub(super) fn to_u32(index: usize) -> u32 {
    u32::try_from(index).unwrap_or(NONE)
}
