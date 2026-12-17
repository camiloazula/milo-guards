//! The methods of the split that place each unit, redirect and finding in
//! the line.

use std::ops::Range;
use std::rc::Rc;

use super::{
    Cut, Edit, Fit, From, Here, Kind, Launcher, Map, Placed, Placing, Source, Spot, Text,
    Uncompared,
};
use crate::unit::{Arg, Split};

impl Split {
    /// Begin reading the text a grammar is handed, which the guard made
    /// from `text` in `steps`: each the text it made and the edits that
    /// made it of the one before. The last is what the grammar reads.
    #[inline(never)]
    pub(crate) fn begin_text(&mut self, text: &str, steps: &[(&str, Vec<Edit>)]) {
        let Some(placing) = self.placing.as_deref_mut() else {
            return;
        };
        let nested = !placing.texts.is_empty();
        // What a text the grammar did not read in full hands on is not read
        // in full either.
        let broken = placing.texts.last().is_some_and(|text| text.broken);
        let outer = placing.here();
        let mut map = placing.map_of(text);
        let mut prepared = text;
        for (made, edits) in steps {
            if !edits.is_empty() || made.len() != prepared.len() {
                map = map.edited(edits, made.len());
                placing.work += 1 + edits.len() + map.pieces.len();
            }
            prepared = made;
        }
        placing.work += 1;
        let (mut range, _) = map.locate_counted((0, prepared.len()), &mut placing.work);
        // An empty script is placed where what runs it is; the line itself
        // is the whole line, whatever the guard cut off it.
        if range.is_empty() || !nested {
            range = if nested { outer.range } else { 0..placing.line };
        }
        placing.texts.push(Text {
            at: prepared.as_ptr() as usize,
            len: prepared.len(),
            map,
            broken,
        });
        placing.heres.push(Here {
            range,
            kind: if nested { Kind::Part } else { Kind::Line },
            target_range: None,
        });
    }

    /// Say whether the grammar read the text being read in full (see
    /// [`Text::broken`]).
    #[inline(never)]
    pub(crate) fn text_read(&mut self, in_full: bool) {
        if let Some(text) = self
            .placing
            .as_deref_mut()
            .and_then(|placing| placing.texts.last_mut())
        {
            text.broken |= !in_full;
        }
    }

    /// The text [`Self::begin_text`] began is read.
    #[inline(never)]
    pub(crate) fn end_text(&mut self) {
        if let Some(placing) = self.placing.as_deref_mut() {
            placing.texts.pop();
            placing.heres.pop();
        }
    }

    /// Begin reading a command at `range` of the text being read: what is
    /// found in it until [`Self::leave_command`] is placed there.
    #[inline(never)]
    pub(crate) fn enter_command(&mut self, range: Range<usize>) {
        let Some(placing) = self.placing.as_deref_mut() else {
            return;
        };
        let Some(text) = placing.texts.last() else {
            return;
        };
        let (mut range, _) = text
            .map
            .locate_counted((range.start, range.end), &mut placing.work);
        // A command the grammar reads as missing (a node of no width) is
        // placed where the walk is.
        if range.is_empty() {
            range = placing.here().range;
        }
        placing.heres.push(Here {
            range,
            kind: Kind::Part,
            target_range: None,
        });
    }

    /// The command [`Self::enter_command`] began is read.
    #[inline(never)]
    pub(crate) fn leave_command(&mut self) {
        if let Some(placing) = self.placing.as_deref_mut() {
            if placing.heres.len() > placing.texts.len() {
                placing.heres.pop();
            }
        }
    }

    /// Say that the script or code about to be read is what `source` says
    /// of the arguments of the unit at `unit` of the split (see
    /// [`Placing::launched`]), until [`Self::launch_done`].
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

    /// The script or code [`Self::launch`] named is read.
    #[inline(never)]
    pub(crate) fn launch_done(&mut self) {
        if let Some(placing) = self.placing.as_deref_mut() {
            placing.launcher = None;
        }
    }

    /// Begin reading inline code the unit being launched hands its
    /// interpreter: what the code does is placed at the word that holds it
    /// (see [`Placing::launched`]), or at the command.
    #[inline(never)]
    #[cfg_attr(
        not(feature = "inline"),
        allow(dead_code, reason = "only the reader of inline code reads code")
    )]
    pub(crate) fn enter_code(&mut self) {
        let Some(placing) = self.placing.as_deref_mut() else {
            return;
        };
        let here = code_here(placing);
        placing.heres.push(here);
        // Counted as a text, so `leave_command` does not take it off; it
        // holds no text of the line a grammar reads, and a script the code
        // runs is placed at the code's word as a whole.
        placing.texts.push(Text {
            at: 0,
            len: 0,
            map: Map::whole(0, 0..0),
            broken: true,
        });
    }

    /// The code [`Self::enter_code`] began is read.
    #[inline(never)]
    #[cfg_attr(
        not(feature = "inline"),
        allow(dead_code, reason = "only the reader of inline code reads code")
    )]
    pub(crate) fn leave_code(&mut self) {
        self.end_text();
    }

    /// Keep the word at `range` of `source`, the text being read, as
    /// [`Self::spot`] does, when the line is read for its ranges.
    pub(crate) fn spot_in(
        &mut self,
        source: &str,
        range: Range<usize>,
        arg: &Arg,
        whole: bool,
    ) -> Option<usize> {
        self.placing.as_ref()?;
        let written = crate::source_text::slice(source, range.clone());
        self.spot(range, arg, written, whole)
    }

    /// Keep the word at `range` of the text being read, written `written`
    /// there, which the guard read as `arg`; its place in the spots. `whole`
    /// says the word is that one argument, not one of several it holds.
    #[inline(never)]
    pub(crate) fn spot(
        &mut self,
        range: Range<usize>,
        arg: &Arg,
        written: &str,
        whole: bool,
    ) -> Option<usize> {
        let placing = self.placing.as_deref_mut()?;
        let text = placing.texts.last()?;
        let (map, broken) = (&text.map, text.broken);
        let work = &mut placing.work;
        let (line, fit) = map.locate_counted((range.start, range.end), work);
        // A word the grammar reads as missing is not one the line writes,
        // nor is what a pipeline hands on (`$_`, `<input>`).
        if line.is_empty() || matches!(arg, Arg::Input) {
            return None;
        }
        let reading = arg.text();
        // A word read as nothing is no word that reads as its target. A word
        // only known when it runs reads as its source text, which is the
        // line's only when each byte of it is the line's.
        let known = matches!(arg, Arg::Known(_));
        let whole = whole
            && !broken
            && !reading.is_empty()
            && (fit == Fit::Exact || known && fit == Fit::Ends);
        // The value is the word's own bytes, or the bytes inside its quotes.
        let offset = if !matches!(arg, Arg::Known(_)) || written == reading {
            (written == reading).then_some(0)
        } else {
            let quote = written.chars().next().filter(|c| matches!(c, '\'' | '"'));
            let inner = quote
                .filter(|quote| written.len() >= 2 && written.ends_with(*quote))
                .and_then(|_| written.get(1..written.len() - 1));
            (inner == Some(reading)).then_some(1)
        };
        let value = offset.and_then(|offset| {
            let from = range.start + offset;
            let (value, fit) = map.locate_counted((from, from + reading.len()), work);
            (fit == Fit::Exact).then_some(value.start)
        });
        placing.spots.push(Spot {
            range: line,
            whole,
            value,
            reading: reading.to_string(),
        });
        Some(placing.spots.len() - 1)
    }

    /// Stretch the end of the spot at `at`, a word that ended at `to` of the
    /// text being read, over what the guard took out of the line right
    /// after it (zsh's `(D)` glob qualifier): the word as written holds it.
    #[inline(never)]
    pub(crate) fn spot_past_cut(&mut self, at: Option<usize>, to: usize) {
        let Some(placing) = self.placing.as_deref_mut() else {
            return;
        };
        let past = placing.map().and_then(|map| map.past_cut(to));
        if let (Some(past), Some(spot)) = (past, at.and_then(|at| placing.spots.get_mut(at))) {
            spot.range.end = spot.range.end.max(past);
        }
    }

    /// Where the walk is now, for a unit, a redirect or a finding read
    /// here.
    #[inline(never)]
    pub(crate) fn placed_here(&self) -> Placed {
        Uncompared(
            self.placing
                .as_deref()
                .map(|placing| Rc::new(placing.here())),
        )
    }

    /// The units at `units` take their input or their output from a
    /// redirect read now: each is placed so that it holds the redirect, as a
    /// command holds its own (`true && nc h 1 < f`: the `nc` is in
    /// `nc h 1 < f`). Kept as the run and the part, and laid over the units
    /// once, when the line is placed (see [`held`]).
    #[inline(never)]
    pub(crate) fn hold_redirect(&mut self, units: Range<usize>) {
        let Some(placing) = self.placing.as_deref_mut() else {
            return;
        };
        if units.is_empty() {
            return;
        }
        let here = placing.here().range;
        // The redirects of one command hold the same units at the same part:
        // `{ a; b; } >f >g` is held once.
        if placing.holds.last() != Some(&(units.clone(), here.clone())) {
            placing.holds.push((units, here));
        }
        placing.work += 1;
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

/// The part of the line `code` is read in: the word of the unit being
/// launched that holds it, as its launcher said (see [`Placing::launched`]),
/// or else the part being read.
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
