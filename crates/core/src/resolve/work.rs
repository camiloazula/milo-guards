//! The work a path's walks through mounts and links spend.

use std::borrow::Cow;

use super::{Flavour, Follow, Holding, Resolver, Spelling, Touch, Writes};
use crate::spelling::glob::Dotglob;
use crate::testing::{LinkWork, MountWork};
use crate::{Paths, Place};
use std::sync::Arc;

impl Resolver {
    /// Returns the work of placing `path` once, and the place.
    ///
    /// See `testing::mount_work`. It is what [`place`](Self::place) spends of a
    /// fresh resolver's budget.
    pub(crate) fn mount_work(paths: &Paths, path: Spelling<'_>, flavour: Flavour) -> MountWork {
        let resolver = Self::new(paths);
        let before = resolver.budget.left();
        let place = resolver.place(path, flavour);
        MountWork {
            work: before - resolver.budget.left(),
            place,
        }
    }

    /// Returns the work of placing `path` once (see `testing::link_work`).
    ///
    /// It is what [`place`](Self::place) spends of a fresh budget, and how
    /// many places it reads the path as. It also says whether the tree of
    /// links this resolver reads is the one kept with the links, not one
    /// built for the call.
    pub(crate) fn link_work(paths: &Paths, path: Spelling<'_>, flavour: Flavour) -> LinkWork {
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
        LinkWork {
            work: before - resolver.budget.left(),
            readings,
            kept,
        }
    }

    /// Returns the work each call of `place` on one resolver spends, in turn.
    ///
    /// The budget is the resolver's, shared by every question asked of it.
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

    /// Returns the work each call of `picks_secret` on one resolver spends, and
    /// its words.
    ///
    /// The calls are made in turn. The budget is the resolver's, shared by
    /// every question asked of it.
    pub(crate) fn picks_work_of_each(
        paths: &Paths,
        spellings: &[&str],
        flavour: Flavour,
    ) -> (Vec<usize>, Vec<Option<Cow<'static, str>>>) {
        let resolver = Self::new(paths);
        let mut work = Vec::new();
        let mut picks = Vec::new();
        for text in spellings {
            let before = resolver.budget.left();
            picks.push(resolver.picks_secret_dotglob(Spelling::Plain(text), flavour, Dotglob::Off));
            work.push(before - resolver.budget.left());
        }
        (work, picks)
    }
}
