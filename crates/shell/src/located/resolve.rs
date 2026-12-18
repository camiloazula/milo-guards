//! Resolving a finding to the places in the line it covers.

use std::ops::Range;
use std::rc::Rc;

use super::{FindingRanges, Here, Spot, WordKind};
use crate::unit::Split;
use crate::{Finding, JudgedLine};

/// An argument of the split, by its index.
///
/// It is the program or an argument of a unit, or the file of a redirect.
/// [`crate::detect`] tells which one a rule was handed by where it is in
/// memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Owned {
    Arg {
        unit: usize,
        at: usize,
    },
    Program(usize),
    Write(usize),
    Read(usize),
    /// A file redirected onto units, by its index in `Split::redirects`.
    Redirect(usize),
}

/// What the rule behind a finding judged, when it was a word in the line.
///
/// It is the argument the rule was handed. Or it is the one the rule was
/// judging by what it expands to (`{/etc,/usr}`, a pattern, a variable's
/// values), when the target is one of those values. The argument's word
/// holds that value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ident {
    Is(Owned),
    Holds(Owned),
    /// The finding is about what two units do together.
    ///
    /// The two are the one at this index in `Split::units`, and the one it was
    /// found in.
    ///
    /// For example one reads a secret and the other sends it. It holds both.
    Spans(usize),
}

/// Where a finding of the line came from: the step of [`crate::detect`].
///
/// It gives the finding's range when no word in the line is what it judged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Origin {
    /// What splitting found, by its index in [`Split::findings`].
    Line(usize),
    /// What the unit at this index in [`Split::units`] found.
    Unit(usize),
    /// What the read through `<` at this index in [`Split::redirect_reads`] found.
    Read(usize),
    /// What the write at this index in [`Split::writes`] found.
    Write(usize),
    /// Inline code not read whole, at this index in [`Split::unread_findings`].
    Unread(usize),
    /// Inline Python that imports, at this index in [`Split::importing_code`].
    Importing(usize),
    /// What a unit's step said of the whole line.
    Whole,
}

/// What part of the line a [`Located`](crate::Located) range covers.
///
/// `#[non_exhaustive]`: a finer kind may be added, so a caller's `match`
/// needs a fallback arm.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Covers {
    /// The finding's target as the line writes it.
    ///
    /// It is the very word the rule judged: an operand, a flag, a program,
    /// or a redirect's file. The word comes with its quotes, escapes, tilde,
    /// braces or variable. So reading that word as the guard reads one word
    /// gives the target. Or it is the part of the line, as written, that the
    /// guard passed on as the target.
    Target,
    /// A part of the line that holds what the finding is about.
    ///
    /// No word of it is known to be what the rule judged. It is one of:
    ///
    /// - the word that holds a nested script whose words are not the line's
    ///   bytes one for one;
    /// - the word of inline code;
    /// - the command the finding was found in.
    ///
    /// A finding with no target and one whose target has no word of its own
    /// are both `Part`.
    Part,
    /// The whole line, when the finding is about no one part of it.
    ///
    /// This is the range when the line cannot be read, is too long, or is
    /// empty.
    Line,
}

/// What each finding of one line is located with.
#[derive(Clone, Copy)]
pub(super) struct Locating<'a> {
    /// The line as the caller gave it.
    pub(super) line: &'a str,
    /// The line, split and judged.
    pub(super) judged_line: &'a JudgedLine,
    /// Where each word and part of the line is.
    pub(super) ranges: &'a FindingRanges,
    /// For each unit, the part that holds its redirects (see [`held`]).
    pub(super) held: &'a [Option<Range<usize>>],
}

/// Returns the range of `finding`, and what it covers.
///
/// Its rule judged `ident` when it judged a word in the line. It was found at
/// `here`.
pub(super) fn resolve(
    locating: Locating<'_>,
    finding: &Finding,
    ident: Option<Ident>,
    here: Option<&Here>,
) -> (Range<usize>, Covers) {
    let Locating {
        line,
        judged_line,
        ranges,
        held,
    } = locating;
    let split = &judged_line.split;
    let spots = &ranges.spots;
    let target = finding.target.as_deref();
    // The word the rule judged, while it is in step with what it read.
    let (owned, is) = match ident {
        Some(Ident::Is(owned)) => (Some(owned), true),
        Some(Ident::Holds(owned)) => (Some(owned), false),
        Some(Ident::Spans(other)) => {
            if let (Some(other), Some(here)) = (unit_here(split, held, other), here) {
                let range =
                    other.range.start.min(here.range.start)..other.range.end.max(here.range.end);
                return (range, Covers::Part);
            }
            (None, false)
        }
        None => (None, false),
    };
    let spot = owned.and_then(|owned| owned_spot(split, spots, owned));
    if let (Some(spot), Some(target)) = (spot.and_then(|at| spots.get(at)), target) {
        // The word itself, when it is the target as written; else the word
        // that holds it.
        let covers = if is && spot.whole && spot.read_as == target {
            Covers::Target
        } else {
            Covers::Part
        };
        return (spot.range.clone(), covers);
    }
    let Some(here) = here else {
        return (0..line.len(), Covers::Line);
    };
    if let (Some((range, covers)), Some(_)) = (&here.target_range, target) {
        return (range.clone(), *covers);
    }
    match here.kind {
        WordKind::Line => (0..line.len(), Covers::Line),
        WordKind::Part => (here.range.clone(), Covers::Part),
    }
}

/// Returns the spot of the word that `owned` names.
///
/// It is found while that word reads as the word the rule judged.
fn owned_spot(split: &Split, spots: &[Spot], owned: Owned) -> Option<usize> {
    let (spot, text) = match owned {
        Owned::Arg { unit, at } => {
            let unit = split.unit(unit)?;
            return unit.words.0.as_deref()?.of(&unit.args, at, spots);
        }
        Owned::Program(unit) => {
            let unit = split.unit(unit)?;
            (unit.words.0.as_deref()?.program?, unit.program.text())
        }
        Owned::Write(at) => {
            let write = split.writes().get(at)?;
            (write.spot?, write.target.text())
        }
        Owned::Read(at) => {
            let read = split.redirect_reads().get(at)?;
            (read.spot?, read.target.text())
        }
        Owned::Redirect(at) => {
            let redirect = split.redirects().get(at)?;
            (redirect.spot?, redirect.target.text())
        }
    };
    (spots.get(spot)?.read_as == text).then_some(spot)
}

/// Returns each finding of `reading`, with its range in `line`.
pub(crate) fn locate(line: &str, judged_line: &JudgedLine) -> Vec<crate::Located> {
    counted(line, judged_line).0
}

/// Locates as [`locate`] does, and returns the steps it and the walk took.
///
/// The steps are counted as [`FindingRanges::work`] gives. The test
/// `tests/robust/locate_work.rs` holds them to a bound through the `__testing` feature.
pub(crate) fn counted(line: &str, judged_line: &JudgedLine) -> (Vec<crate::Located>, usize) {
    let found = &judged_line.judged.found;
    let Some(ranges) = judged_line.split.ranges() else {
        return (whole_line(line, found), 0);
    };
    let split = &judged_line.split;
    let origins = &judged_line.judged.origins;
    let idents = &judged_line.judged.idents;
    let (held, swept) = held(split.units().len(), &ranges.holds);
    let locating = Locating {
        line,
        judged_line,
        ranges,
        held: &held,
    };
    let located = found
        .iter()
        .enumerate()
        .map(|(at, finding)| {
            let unit;
            let here: Option<&Here> = match origins.get(at).copied() {
                Some(Origin::Line(at)) => ranges.findings.get(at).map(Rc::as_ref),
                Some(Origin::Unit(at)) => {
                    unit = unit_here(split, &held, at);
                    unit.as_ref()
                }
                Some(Origin::Read(at)) => split
                    .redirect_reads()
                    .get(at)
                    .and_then(|read| read.place.0.as_deref()),
                Some(Origin::Write(at)) => split
                    .writes()
                    .get(at)
                    .and_then(|write| write.line_part.0.as_deref()),
                Some(Origin::Unread(at)) => ranges.unread.get(at).map(Rc::as_ref),
                Some(Origin::Importing(at)) => split
                    .importing_code()
                    .get(at)
                    .and_then(|code| code.place.0.as_deref()),
                Some(Origin::Whole) | None => None,
            };
            let ident = idents.get(finding).copied().flatten();
            let (range, covers) = resolve(locating, finding, ident, here);
            crate::Located {
                finding: finding.clone(),
                range: within_line(line, range),
                covers,
            }
        })
        .collect();
    (located, ranges.work + swept + found.len())
}

/// Returns each of `found` as covering the whole of `line`.
///
/// This is for a line whose words were not located.
fn whole_line(line: &str, found: &[Finding]) -> Vec<crate::Located> {
    found
        .iter()
        .map(|finding| crate::Located {
            finding: finding.clone(),
            range: 0..line.len(),
            covers: Covers::Line,
        })
        .collect()
}

/// Returns where the unit at `at` is.
///
/// It is the unit's own range, and the redirects it holds (see [`held`]).
pub(super) fn unit_here(split: &Split, held: &[Option<Range<usize>>], at: usize) -> Option<Here> {
    let place = split.unit(at)?.line_part.0.as_deref()?;
    Some(match held.get(at).cloned().flatten() {
        Some(redirect) => Here {
            range: place.range.start.min(redirect.start)..place.range.end.max(redirect.end),
            kind: WordKind::Part,
            target_range: None,
        },
        None => Here {
            range: place.range.clone(),
            kind: place.kind,
            target_range: place.target_range.clone(),
        },
    })
}

/// Returns, for each of the `units` of the split, the part that holds its redirects.
///
/// The part of the line holds every redirect the unit holds (see
/// `KeptRanges::hold_redirect`). The answer also gives the steps that took. It
/// is one sweep over the units. The runs that hold each unit are kept by
/// where their parts start and end. So a unit inside a thousand groups costs
/// no more than one.
pub(super) fn held(
    units: usize,
    holds: &[(Range<usize>, Range<usize>)],
) -> (Vec<Option<Range<usize>>>, usize) {
    use std::cmp::Reverse;
    use std::collections::BinaryHeap;
    if holds.is_empty() {
        return (Vec::new(), 0);
    }
    let mut order: Vec<&(Range<usize>, Range<usize>)> = holds.iter().collect();
    order.sort_by_key(|(run, _)| run.start);
    let mut starts = BinaryHeap::new();
    let mut ends = BinaryHeap::new();
    let mut next = order.iter().peekable();
    let mut held = Vec::with_capacity(units);
    for unit in 0..units {
        while let Some((run, here)) = next.next_if(|(run, _)| run.start <= unit) {
            starts.push(Reverse((here.start, run.end)));
            ends.push((here.end, run.end));
        }
        while starts.peek().is_some_and(|Reverse((_, end))| *end <= unit) {
            starts.pop();
        }
        while ends.peek().is_some_and(|(_, end)| *end <= unit) {
            ends.pop();
        }
        held.push(match (starts.peek(), ends.peek()) {
            (Some(Reverse((start, _))), Some((end, _))) => Some(*start..*end),
            _ => None,
        });
    }
    let sorted = holds
        .len()
        .checked_ilog2()
        .map_or(0, |log| log as usize + 1);
    (held, units + holds.len() * (4 + sorted))
}

/// Returns `range` held inside `line` and on its character boundaries.
///
/// It is wider where it is not on them.
///
/// A range the walk works out is on them. This keeps a slip from ever making
/// a caller's slice panic.
pub(super) fn within_line(line: &str, range: Range<usize>) -> Range<usize> {
    let mut start = range.start.min(line.len());
    let mut end = range.end.clamp(start, line.len());
    while !line.is_char_boundary(start) {
        start -= 1;
    }
    while !line.is_char_boundary(end) {
        end += 1;
    }
    start..end
}
