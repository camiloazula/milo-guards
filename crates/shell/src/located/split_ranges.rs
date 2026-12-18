//! The steps of [`KeptRanges`] that need a unit or a count from the walk's output.
//!
//! They locate launched code and each finding in the line.
//!
//! The walk calls them through the steps of the same names on `Split`, in
//! `unit/split/steps/ranges.rs`, which hand them what `output` holds.

use std::ops::Range;
use std::rc::Rc;

use super::{Cut, FindingRanges, Fit, From, Here, KeptRanges, Launcher, Source, WordKind};
use crate::unit::Unit;
use crate::Covers;

impl KeptRanges {
    /// Notes that the code about to be read is what `source` says of `unit`'s arguments.
    ///
    /// It lasts until [`KeptRanges::launch_done`] (see [`FindingRanges::launched`]).
    #[inline(never)]
    pub(crate) fn launch(&mut self, unit: Option<&Unit>, source: Source) {
        let (Some(ranges), Some(unit), Some(cut)) = (self.as_deref_mut(), unit, source.0) else {
            if let Some(ranges) = self.as_deref_mut() {
                ranges.launcher = None;
            }
            return;
        };
        let words = unit.words.0.as_deref();
        let spot = |at: usize| words.and_then(|words| words.of(&unit.args, at, &ranges.spots));
        let from = match cut {
            Cut::Arg { address, byte } => Source::index(address, &unit.args)
                .and_then(spot)
                .map(|spot| From::At(spot, byte)),
            Cut::Join { first, count } => Source::index(first, &unit.args).map(|first| {
                let end = (first + count).min(unit.args.len());
                From::Join(
                    (first..end)
                        .map(|at| (unit.args[at].text().to_string(), spot(at)))
                        .collect(),
                )
            }),
        };
        ranges.work += 1 + match &from {
            Some(From::Join(words)) => words.len(),
            _ => 0,
        };
        ranges.launcher = from.map(|from| Launcher {
            level: ranges.texts.len(),
            from,
        });
    }

    /// Notes that the script about to be read is part of an argument of `unit`.
    ///
    /// The part is the argument at index `arg`, from its byte `byte` on (see
    /// [`FindingRanges::launched`]).
    #[inline(never)]
    pub(crate) fn launch_at(&mut self, unit: Option<&Unit>, arg: usize, byte: usize) {
        let (Some(ranges), Some(unit)) = (self.as_deref_mut(), unit) else {
            return;
        };
        let spot = unit
            .words
            .0
            .as_deref()
            .and_then(|words| words.of(&unit.args, arg, &ranges.spots));
        ranges.work += 1;
        ranges.launcher = spot.map(|spot| Launcher {
            level: ranges.texts.len(),
            from: From::At(spot, byte),
        });
    }

    /// Notes where the finding about to be added to the walk's findings was found.
    ///
    /// `len` is how many findings the walk holds now. It also notes where
    /// the finding's target is, when the target is a part of the text being
    /// read.
    #[inline(never)]
    pub(crate) fn locate_finding(&mut self, len: usize, target: Option<&str>) {
        let Some(ranges) = self.as_deref_mut() else {
            return;
        };
        let mut here = ranges.here();
        if let (Some(target), Some(text)) = (target, ranges.texts.last()) {
            let address = target.as_ptr() as usize;
            if text.len > 0
                && !target.is_empty()
                && address >= text.address
                && address + target.len() <= text.address + text.len
            {
                let from = address - text.address;
                let (range, fit) = text
                    .map
                    .locate_counted((from, from + target.len()), &mut ranges.work);
                let covers = if fit == Fit::Exact && !text.broken {
                    Covers::Target
                } else {
                    Covers::Part
                };
                here.target_range = Some((range, covers));
            }
        }
        // A finding added another way is located at the whole line.
        if ranges.findings.len() < len {
            let line = Rc::new(Here {
                range: 0..ranges.line,
                kind: WordKind::Line,
                target_range: None,
            });
            ranges.findings.resize(len, line);
        }
        ranges.findings.truncate(len);
        ranges.findings.push(Rc::new(here));
    }

    /// Notes where the next finding about code not read whole was found.
    ///
    /// It is at the word that holds the code. `len` is how many such
    /// findings the walk holds now.
    #[inline(never)]
    pub(crate) fn locate_unread(&mut self, len: usize) {
        if let Some(ranges) = self.as_deref_mut() {
            let here = Rc::new(code_here(ranges));
            ranges.unread.truncate(len);
            ranges.unread.resize(len + 1, here);
        }
    }
}

/// Returns the part of the line `code` is read in.
///
/// It is the word of the unit being launched that holds it, as its launcher
/// said (see [`FindingRanges::launched`]). Otherwise it is the part being read.
pub(super) fn code_here(ranges: &mut FindingRanges) -> Here {
    let here = ranges.here();
    let level = ranges.texts.len();
    let found = match ranges
        .launcher
        .as_ref()
        .filter(|launcher| launcher.level == level)
        .map(|launcher| &launcher.from)
    {
        Some(From::At(at, _)) => ranges.spots.get(*at).map(|spot| spot.range.clone()),
        Some(From::Join(words)) => {
            let ranges: Option<Vec<Range<usize>>> = words
                .iter()
                .map(|(_, at)| Some(ranges.spots.get((*at)?)?.range.clone()))
                .collect();
            ranges.and_then(|ranges| Some(ranges.first()?.start..ranges.last()?.end))
        }
        None => None,
    };
    ranges.work += 1;
    match found {
        Some(range) => Here {
            range,
            kind: WordKind::Part,
            target_range: None,
        },
        None => here,
    }
}
