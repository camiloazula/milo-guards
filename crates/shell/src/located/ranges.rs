//! The `ranges` group of the split, which places the line's findings.
//!
//! It holds what the walk keeps for the ranges of the findings, and the methods
//! that need only it.

use std::ops::Range;
use std::rc::Rc;

use super::split_ranges::code_here;
use super::{Edit, FindingRanges, Fit, Here, LinePart, Map, Spot, Text, Uncompared, WordKind};
use crate::unit::Arg;

/// What the walk keeps for the ranges of the line's findings.
///
/// It is kept when [`crate::locate`] asks for the ranges. Otherwise it is
/// `None`, and the walk keeps nothing.
#[derive(Debug, Default)]
pub(crate) struct KeptRanges(pub(crate) Option<Box<FindingRanges>>);

impl KeptRanges {
    /// Whether the walk keeps the ranges: [`crate::locate`] asked for them.
    pub(crate) fn is_some(&self) -> bool {
        self.0.is_some()
    }

    /// Returns what the walk keeps, when it keeps anything.
    pub(crate) fn as_deref(&self) -> Option<&FindingRanges> {
        self.0.as_deref()
    }

    /// Returns what the walk keeps, when it keeps anything (as [`Self::as_deref`]).
    pub(crate) fn as_ref(&self) -> Option<&FindingRanges> {
        self.0.as_deref()
    }

    /// Returns what the walk keeps, to change, when it keeps anything.
    pub(crate) fn as_deref_mut(&mut self) -> Option<&mut FindingRanges> {
        self.0.as_deref_mut()
    }

    /// Begins reading the text a grammar is handed.
    ///
    /// The guard made it from `text` in `steps`.
    ///
    /// Each step is the text it made and the edits that made it of the one
    /// before. The last is what the grammar reads.
    #[inline(never)]
    pub(crate) fn begin_text(&mut self, text: &str, steps: &[(&str, Vec<Edit>)]) {
        let Some(ranges) = self.as_deref_mut() else {
            return;
        };
        let nested = !ranges.texts.is_empty();
        // What a text the grammar did not read in full passes on is not read
        // in full either.
        let broken = ranges.texts.last().is_some_and(|text| text.broken);
        let outer = ranges.here();
        let mut map = ranges.map_of(text);
        let mut prepared = text;
        for (made, edits) in steps {
            if !edits.is_empty() || made.len() != prepared.len() {
                map = map.edited(edits, made.len());
                ranges.work += 1 + edits.len() + map.pieces.len();
            }
            prepared = made;
        }
        ranges.work += 1;
        let (mut range, _) = map.locate_counted((0, prepared.len()), &mut ranges.work);
        // An empty script is located where what runs it is; the line itself
        // is the whole line, whatever the guard cut off it.
        if range.is_empty() || !nested {
            range = if nested { outer.range } else { 0..ranges.line };
        }
        ranges.texts.push(Text {
            address: prepared.as_ptr() as usize,
            len: prepared.len(),
            map,
            broken,
        });
        ranges.heres.push(Here {
            range,
            kind: if nested {
                WordKind::Part
            } else {
                WordKind::Line
            },
            target_range: None,
        });
    }

    /// Records whether the grammar read the text being read in full (see
    /// [`Text::broken`]).
    #[inline(never)]
    pub(crate) fn text_read(&mut self, in_full: bool) {
        if let Some(text) = self
            .as_deref_mut()
            .and_then(|ranges| ranges.texts.last_mut())
        {
            text.broken |= !in_full;
        }
    }

    /// Marks the text [`Self::begin_text`] began as read.
    #[inline(never)]
    pub(crate) fn end_text(&mut self) {
        if let Some(ranges) = self.as_deref_mut() {
            ranges.texts.pop();
            ranges.heres.pop();
        }
    }

    /// Begins reading a command at `range` of the text being read.
    ///
    /// Each finding made before [`Self::leave_command`] is located at this
    /// command.
    #[inline(never)]
    pub(crate) fn enter_command(&mut self, range: Range<usize>) {
        let Some(ranges) = self.as_deref_mut() else {
            return;
        };
        let Some(text) = ranges.texts.last() else {
            return;
        };
        let (mut range, _) = text
            .map
            .locate_counted((range.start, range.end), &mut ranges.work);
        // A command the grammar reads as missing (a node of no width) is
        // located where the walk is.
        if range.is_empty() {
            range = ranges.here().range;
        }
        ranges.heres.push(Here {
            range,
            kind: WordKind::Part,
            target_range: None,
        });
    }

    /// Marks the command [`Self::enter_command`] began as read.
    #[inline(never)]
    pub(crate) fn leave_command(&mut self) {
        if let Some(ranges) = self.as_deref_mut() {
            if ranges.heres.len() > ranges.texts.len() {
                ranges.heres.pop();
            }
        }
    }

    /// Marks the script or code `Split::launch` named as read.
    #[inline(never)]
    pub(crate) fn launch_done(&mut self) {
        if let Some(ranges) = self.as_deref_mut() {
            ranges.launcher = None;
        }
    }

    /// Begins reading inline code that the unit being launched hands its
    /// interpreter.
    ///
    /// What the code does is located at the word that holds it (see
    /// [`FindingRanges::launched`]), or at the command.
    #[inline(never)]
    #[cfg_attr(
        not(feature = "inline"),
        allow(dead_code, reason = "only the reader of inline code reads code")
    )]
    pub(crate) fn enter_code(&mut self) {
        let Some(ranges) = self.as_deref_mut() else {
            return;
        };
        let here = code_here(ranges);
        ranges.heres.push(here);
        // Counted as a text, so `leave_command` does not take it off. It
        // holds no text of the line a grammar reads. A script the code runs
        // is located at the code's word as a whole.
        ranges.texts.push(Text {
            address: 0,
            len: 0,
            map: Map::whole(0, 0..0),
            broken: true,
        });
    }

    /// Marks the code [`Self::enter_code`] began as read.
    #[inline(never)]
    #[cfg_attr(
        not(feature = "inline"),
        allow(dead_code, reason = "only the reader of inline code reads code")
    )]
    pub(crate) fn leave_code(&mut self) {
        self.end_text();
    }

    /// Keeps the word at `range` of `source`, the text being read.
    ///
    /// It does what [`Self::spot`] does, when the line is read for its ranges.
    pub(crate) fn spot_in(
        &mut self,
        source: &str,
        range: Range<usize>,
        arg: &Arg,
        whole: bool,
    ) -> Option<usize> {
        self.as_ref()?;
        let written = crate::words::source_text::slice(source, range.clone());
        self.spot(range, arg, written, whole)
    }

    /// Keeps the word at `range` of the text being read, and returns its spot.
    ///
    /// The return value is its index in the spots. The word is written
    /// `written` there, and the guard read it as `arg`. The flag `whole` says
    /// the word is the whole argument, not one of several it holds.
    #[inline(never)]
    pub(crate) fn spot(
        &mut self,
        range: Range<usize>,
        arg: &Arg,
        written: &str,
        whole: bool,
    ) -> Option<usize> {
        let ranges = self.as_deref_mut()?;
        let text = ranges.texts.last()?;
        let (map, broken) = (&text.map, text.broken);
        let work = &mut ranges.work;
        let (line, fit) = map.locate_counted((range.start, range.end), work);
        // A word the grammar reads as missing is not one the line writes,
        // nor is what a pipeline passes on (`$_`, `<input>`).
        if line.is_empty() || matches!(arg, Arg::Input) {
            return None;
        }
        let read_as = arg.text();
        // A word read as nothing reads as no target. A dynamic word reads as
        // its source text. That text is the line's only when each byte of it is
        // the line's.
        let known = matches!(arg, Arg::Known(_));
        let whole = whole
            && !broken
            && !read_as.is_empty()
            && (fit == Fit::Exact || known && fit == Fit::Ends);
        // The value is the word's own bytes, or the bytes inside its quotes.
        let offset = if !matches!(arg, Arg::Known(_)) || written == read_as {
            (written == read_as).then_some(0)
        } else {
            let quote = written.chars().next().filter(|c| matches!(c, '\'' | '"'));
            let inner = quote
                .filter(|quote| written.len() >= 2 && written.ends_with(*quote))
                .and_then(|_| written.get(1..written.len() - 1));
            (inner == Some(read_as)).then_some(1)
        };
        let value = offset.and_then(|offset| {
            let from = range.start + offset;
            let (value, fit) = map.locate_counted((from, from + read_as.len()), work);
            (fit == Fit::Exact).then_some(value.start)
        });
        ranges.spots.push(Spot {
            range: line,
            whole,
            value,
            read_as: read_as.to_string(),
        });
        Some(ranges.spots.len() - 1)
    }

    /// Stretches the spot at index `spot` over what the guard took out next.
    ///
    /// The spot is a word that ended at the byte `word_end` of the text being
    /// read. The guard took something out of the line right after it, such as
    /// zsh's `(D)` glob qualifier. The word as written holds it.
    #[inline(never)]
    pub(crate) fn spot_past_cut(&mut self, spot: Option<usize>, word_end: usize) {
        let Some(ranges) = self.as_deref_mut() else {
            return;
        };
        let past = ranges.map().and_then(|map| map.past_cut(word_end));
        let spot = spot.and_then(|spot| ranges.spots.get_mut(spot));
        if let (Some(past), Some(spot)) = (past, spot) {
            spot.range.end = spot.range.end.max(past);
        }
    }

    /// Returns where the walk is now, for a unit, redirect or finding read
    /// here.
    #[inline(never)]
    pub(crate) fn placed_here(&self) -> LinePart {
        Uncompared(self.as_deref().map(|ranges| Rc::new(ranges.here())))
    }

    /// Notes that the units at `units` take input or output from a redirect
    /// read now.
    ///
    /// Each is located so that it holds the redirect, as a command holds its
    /// own. In `true && nc h 1 < f`, the `nc` is in `nc h 1 < f`. This is
    /// kept as the run and the part. It is laid over the units once, when
    /// the line is located (see [`held`]).
    #[inline(never)]
    pub(crate) fn hold_redirect(&mut self, units: Range<usize>) {
        let Some(ranges) = self.as_deref_mut() else {
            return;
        };
        if units.is_empty() {
            return;
        }
        let here = ranges.here().range;
        // The redirects of one command hold the same units at the same part:
        // `{ a; b; } >f >g` is held once.
        if ranges.holds.last() != Some(&(units.clone(), here.clone())) {
            ranges.holds.push((units, here));
        }
        ranges.work += 1;
    }
}
