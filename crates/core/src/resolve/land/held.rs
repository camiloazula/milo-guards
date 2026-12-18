//! What each folder holds through the links at or below it.
//!
//! It also answers the questions asked of that.

use super::walk::{find, landed_root, LocNodes};
use super::{Held, Target, Tree, MOST_ROUNDS};
use crate::resolve::mount::Budget;
use crate::resolve::{Depth, Holding, Loc, Resolver};
use crate::spelling::glob::Dotglob;
use crate::{Paths, Place};

/// Whether a name lent is lent to again, for
/// [`names_lent`](Tree::names_lent).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Lending {
    /// A path as it is written.
    First,
    /// A name another link lent already.
    Again,
}

impl Tree {
    /// Whether a link lands at, below or above `folder` (already landed).
    ///
    /// Then a name in it may be one a link lends. The link may land on a
    /// folder it holds, or on one that holds it: `~/.config` may be a link
    /// to the `dotfiles/config` the workspace is in.
    pub(in crate::resolve) fn lands_around(&self, folder: &Loc, budget: &Budget) -> bool {
        let Some(mut at) = landed_root(&self.landed_roots, &folder.root) else {
            return false;
        };
        for part in &folder.parts {
            if !budget.spend(1) || !self.aliases[at as usize].is_empty() {
                return true;
            }
            let Some(child) = find(
                &self.landed[at as usize].children,
                &self.key(part, &folder.root),
            ) else {
                return false;
            };
            at = child;
        }
        true
    }

    /// Returns the names other links lend `loc`.
    ///
    /// For each place at or above it that a link lands on, it is the link's own
    /// place with the rest of `loc` below it.
    pub(super) fn names_of(&self, loc: &Loc, budget: &Budget) -> Vec<Loc> {
        self.names_lent(loc, budget, Lending::First)
    }

    /// Answers [`names_of`](Self::names_of) for `loc`, itself a name lent before.
    ///
    /// For [`Lending::Again`] it leaves out the links named below where they
    /// land themselves (`up`, a link to `..`). Those would lend every name
    /// below them again, without end.
    pub(super) fn names_lent(&self, loc: &Loc, budget: &Budget, lending: Lending) -> Vec<Loc> {
        let mut names = Vec::new();
        let Some(mut at) = landed_root(&self.landed_roots, &loc.root) else {
            return names;
        };
        for (depth, part) in loc.parts.iter().enumerate() {
            if !budget.spend(1) {
                return names;
            }
            let Some(child) = find(
                &self.landed[at as usize].children,
                &self.key(part, &loc.root),
            ) else {
                return names;
            };
            at = child;
            for alias in &self.aliases[at as usize] {
                if !budget.spend(1) {
                    return names;
                }
                let below_itself = alias.root.same(&loc.root)
                    && alias.parts.len() > depth
                    && alias.parts[..=depth]
                        .iter()
                        .zip(&loc.parts[..=depth])
                        .all(|(a, b)| self.key(a, &loc.root) == self.key(b, &loc.root));
                if lending == Lending::Again && below_itself {
                    continue;
                }
                let mut name = alias.clone();
                name.parts.extend(loc.parts[depth + 1..].iter().cloned());
                names.push(name);
            }
        }
        names
    }

    /// Works out what each folder holds through the links at or below it.
    ///
    /// It is for a tool that follows the links.
    ///
    /// For each link it is what the link lands on, judged on the directories
    /// without the links. It is also what the links at or below where it lands
    /// hold. This goes round after round until nothing changes. A link still
    /// changing after [`MOST_ROUNDS`] holds a dynamic place.
    pub(super) fn hold(
        &mut self,
        paths: &Paths,
        named: &[(Loc, Target)],
        places: &[Option<Loc>],
        lands: &[Option<Loc>],
        budget: &Budget,
    ) {
        let mut plain = paths.clone();
        plain.links = crate::paths::Links::default();
        let resolver = Resolver::new(&plain);
        let flavour = resolver.flavour();
        let unknown = Held {
            place: Place::Unknown,
            reaches: false,
        };
        // Each link's node, and what it lands on.
        let mut links: Vec<(u32, Held, Option<Loc>)> = Vec::with_capacity(named.len());
        for (((spelled, _), place), landed) in named.iter().zip(places).zip(lands) {
            let at = place.as_ref().unwrap_or(spelled);
            let Some(node) = self.node_of(at, budget) else {
                continue;
            };
            let own = match landed {
                Some(loc) => Held {
                    place: resolver.judge(loc, flavour, Holding::Judged),
                    reaches: resolver.reaches_at(loc, &[], flavour, Dotglob::On, Depth::Deep),
                },
                None => unknown.clone(),
            };
            links.push((node, own, landed.clone()));
        }
        let mut held: Vec<Held> = links.iter().map(|(_, own, _)| own.clone()).collect();
        let mut settled = false;
        for _ in 0..MOST_ROUNDS {
            self.gather(&links, &held);
            let next: Vec<Held> = links
                .iter()
                .map(|(_, own, landed)| {
                    let below = landed
                        .as_ref()
                        .and_then(|loc| self.node_of(loc, budget))
                        .and_then(|node| self.nodes[node as usize].held.as_ref());
                    below.map_or_else(|| own.clone(), |below| own.max(below))
                })
                .collect();
            if next == held {
                settled = true;
                break;
            }
            held = next;
        }
        // Still changing after the last round: what each folder holds is
        // dynamic, and it may reach a key.
        if !settled {
            held.fill(Held {
                place: Place::Unknown,
                reaches: true,
            });
        }
        self.gather(&links, &held);
    }

    /// Sets what each node holds from what each link holds.
    pub(super) fn gather(&mut self, links: &[(u32, Held, Option<Loc>)], held: &[Held]) {
        for node in &mut self.nodes {
            node.held = None;
        }
        for ((node, _, _), each) in links.iter().zip(held) {
            if each.matters() {
                let node = &mut self.nodes[*node as usize];
                node.held = Some(
                    node.held
                        .as_ref()
                        .map_or_else(|| each.clone(), |known| known.max(each)),
                );
            }
        }
        // Children always come after their parents in `nodes`, so one pass
        // from the end carries each up.
        for at in (0..self.nodes.len()).rev() {
            let mut held = self.nodes[at].held.clone();
            for &(_, child) in &self.nodes[at].children {
                if let Some(below) = &self.nodes[child as usize].held {
                    held = Some(held.map_or_else(|| below.clone(), |known| known.max(below)));
                }
            }
            self.nodes[at].held = held;
        }
    }

    /// Returns the node `loc` (already landed) is, when it is in the tree.
    pub(super) fn node_of(&self, loc: &Loc, budget: &Budget) -> Option<u32> {
        let mut at = self.root(&loc.root)?;
        for part in &loc.parts {
            at = self.child(at, part, &loc.root, budget)?;
        }
        Some(at)
    }

    /// Returns what the links at or below `loc` (already landed) hold.
    pub(in crate::resolve) fn held(&self, loc: &Loc, budget: &Budget) -> Option<Held> {
        if self.overflow {
            return Some(Held {
                place: Place::Unknown,
                reaches: false,
            });
        }
        let node = self.node_of(loc, budget)?;
        self.nodes[node as usize].held.clone()
    }

    /// Whether a link's name holds a wildcard character.
    pub(in crate::resolve) fn wild(&self) -> bool {
        self.wild
    }

    /// Whether no link is held, so every path is dynamic.
    pub(in crate::resolve) fn overflow(&self) -> bool {
        self.overflow
    }

    /// Whether a link is at or below `loc` (already landed).
    pub(in crate::resolve) fn links_at_or_below(&self, loc: &Loc, budget: &Budget) -> bool {
        let LocNodes { root, parts } = self.nodes_of(loc, budget);
        match parts.last() {
            Some(node) => node.is_some_and(|node| self.nodes[node as usize].links),
            None => root.is_some_and(|node| self.nodes[node as usize].links),
        }
    }
}
