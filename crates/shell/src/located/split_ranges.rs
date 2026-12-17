//! The methods of the split that place each unit, redirect and finding in
//! the line.

use std::ops::Range;
use std::rc::Rc;

use super::{Cut, Fit, From, Here, Kind, Launcher, Placing, Source};
use crate::unit::Split;

impl Split {
    /// Say that the script or code about to be read is what `source` says
    /// of the arguments of the unit at `unit` of the split (see
    /// [`Placing::launched`]), until `Ranges::launch_done`.
    #[inline(never)]
    pub(crate) fn launch(&mut self, unit: usize, source: Source) {
        let (Some(placing), Some(unit), Some(cut)) = (
            self.placing.as_deref_mut(),
            self.output.units.get(unit),
            source.0,
        ) else {
            if let Some(placing) = self.placing.as_deref_mut() {
                placing.launcher = None;
            }
            return;
        };
        let words = unit.words.0.as_deref();
        let spot = |at: usize| words.and_then(|words| words.of(&unit.args, at, &placing.spots));
        let from = match cut {
            Cut::Arg { at, offset } => Source::index(at, &unit.args)
                .and_then(spot)
                .map(|spot| From::At(spot, offset)),
            Cut::Join { first, count } => Source::index(first, &unit.args).map(|first| {
                let end = (first + count).min(unit.args.len());
                From::Join(
                    (first..end)
                        .map(|at| (unit.args[at].text().to_string(), spot(at)))
                        .collect(),
                )
            }),
        };
        placing.work += 1 + match &from {
            Some(From::Join(words)) => words.len(),
            _ => 0,
        };
        placing.launcher = from.map(|from| Launcher {
            level: placing.texts.len(),
            from,
        });
    }

    /// Say that the script about to be read is the part of the argument at
    /// `at` of the unit at `unit`, from `offset` on (see
    /// [`Placing::launched`]).
    #[inline(never)]
    pub(crate) fn launch_at(&mut self, unit: usize, at: usize, offset: usize) {
        let (Some(placing), Some(unit)) =
            (self.placing.as_deref_mut(), self.output.units.get(unit))
        else {
            return;
        };
        let spot = unit
            .words
            .0
            .as_deref()
            .and_then(|words| words.of(&unit.args, at, &placing.spots));
        placing.work += 1;
        placing.launcher = spot.map(|spot| Launcher {
            level: placing.texts.len(),
            from: From::At(spot, offset),
        });
    }

    /// Note where the finding about to be added to [`Self::findings`] was
    /// found, and where its target is when the target is a part of the
    /// text being read.
    #[inline(never)]
    pub(crate) fn place_finding(&mut self, target: Option<&str>) {
        let len = self.output.findings.len();
        let Some(placing) = self.placing.as_deref_mut() else {
            return;
        };
        let mut here = placing.here();
        if let (Some(target), Some(text)) = (target, placing.texts.last()) {
            let at = target.as_ptr() as usize;
            if text.len > 0
                && !target.is_empty()
                && at >= text.at
                && at + target.len() <= text.at + text.len
            {
                let from = at - text.at;
                let (range, fit) = text
                    .map
                    .locate_counted((from, from + target.len()), &mut placing.work);
                here.target_range = Some((range, fit == Fit::Exact && !text.broken));
            }
        }
        // A finding added another way is placed at the whole line.
        if placing.findings.len() < len {
            let line = Rc::new(Here {
                range: 0..placing.line,
                kind: Kind::Line,
                target_range: None,
            });
            placing.findings.resize(len, line);
        }
        placing.findings.truncate(len);
        placing.findings.push(Rc::new(here));
    }

    /// Note where the finding about to be added to [`Self::unread`] was
    /// found: at the word that holds the code.
    #[inline(never)]
    pub(crate) fn place_unread(&mut self) {
        let len = self.output.unread.len();
        if let Some(placing) = self.placing.as_deref_mut() {
            let here = Rc::new(code_here(placing));
            placing.unread.truncate(len);
            placing.unread.resize(len + 1, here);
        }
    }
}

/// The part of the line `code` is read in.
///
/// It is the word of the unit being launched that holds it, as its launcher
/// said (see [`Placing::launched`]). Otherwise it is the part being read.
pub(super) fn code_here(placing: &mut Placing) -> Here {
    let here = placing.here();
    let level = placing.texts.len();
    let found = match placing
        .launcher
        .as_ref()
        .filter(|launcher| launcher.level == level)
        .map(|launcher| &launcher.from)
    {
        Some(From::At(at, _)) => placing.spots.get(*at).map(|spot| spot.range.clone()),
        Some(From::Join(words)) => {
            let ranges: Option<Vec<Range<usize>>> = words
                .iter()
                .map(|(_, at)| Some(placing.spots.get((*at)?)?.range.clone()))
                .collect();
            ranges.and_then(|ranges| Some(ranges.first()?.start..ranges.last()?.end))
        }
        None => None,
    };
    placing.work += 1;
    match found {
        Some(range) => Here {
            range,
            kind: Kind::Part,
            target_range: None,
        },
        None => here,
    }
}
