//! The work a path's walks through mounts and links spend.

use super::{Flavour, Follow, Holding, Resolver, Spelling, Touch, Writes};
use crate::spelling::glob::Dotglob;
use crate::{Paths, Place};
use std::sync::Arc;

impl Resolver {
    /// The work of placing `path` once (see `testing::mount_work`): what
    /// [`place`](Self::place) spends of a fresh resolver's budget, and the
    /// place.
    #[cfg(any(feature = "__testing", test))]
    pub(crate) fn mount_work(
        paths: &Paths,
        path: Spelling<'_>,
        flavour: Flavour,
    ) -> (usize, Place) {
        let resolver = Self::new(paths);
        let before = resolver.budget.left();
        let place = resolver.place(path, flavour);
        (before - resolver.budget.left(), place)
    }

    /// The work of placing `path` once (see `testing::link_work`): what
    /// [`place`](Self::place) spends of a fresh budget, how many places it
    /// reads the path as, and whether the tree of links this resolver reads
    /// is the one kept with the links (not one built for the call).
    #[cfg(any(feature = "__testing", test))]
    pub(crate) fn link_work(
        paths: &Paths,
        path: Spelling<'_>,
        flavour: Flavour,
    ) -> (usize, usize, bool) {
        let resolver = Self::new(paths);
        let kept = match (paths.links.kept(), &resolver.links) {
            (Some(kept), Some(used)) => Arc::ptr_eq(kept, used),
            _ => false,
        };
        let before = resolver.budget.left();
        let readings = resolver
            .readings(
                path,
                flavour,
                Dotglob::Off,
                Touch {
                    holding: Holding::Judged,
                    writes: Writes::No,
                    follow: Follow::Through,
                },
            )
            .len();
        (before - resolver.budget.left(), readings, kept)
    }

    /// The work each call of `place` on one resolver spends, in turn: the
    /// budget is the resolver's, shared by every question asked of it.
    #[cfg(any(feature = "__testing", test))]
    pub(crate) fn work_of_each(
        paths: &Paths,
        spellings: &[&str],
        flavour: Flavour,
    ) -> (Vec<usize>, Vec<Place>) {
        let resolver = Self::new(paths);
        let mut work = Vec::new();
        let mut places = Vec::new();
        for text in spellings {
            let before = resolver.budget.left();
            places.push(resolver.place(Spelling::Plain(text), flavour));
            work.push(before - resolver.budget.left());
        }
        (work, places)
    }

    /// The work each call of `picks_secret` on one resolver spends, in turn,
    /// and the words each picks: the budget is the resolver's, shared by every
    /// question asked of it.
    #[cfg(any(feature = "__testing", test))]
    pub(crate) fn picks_work_of_each(
        paths: &Paths,
        spellings: &[&str],
        flavour: Flavour,
    ) -> (Vec<usize>, Vec<Option<&'static str>>) {
        let resolver = Self::new(paths);
        let mut work = Vec::new();
        let mut picks = Vec::new();
        for text in spellings {
            let before = resolver.budget.left();
            picks.push(resolver.picks_secret(Spelling::Plain(text), flavour, false));
            work.push(before - resolver.budget.left());
        }
        (work, picks)
    }
}
