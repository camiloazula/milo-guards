//! The steps of `ranges`, the ranges [`crate::locate`] asks for.
//!
//! They cover how the rest of the crate reaches the group, and the steps that
//! join it with `output`.
//!
//! The group's type, [`KeptRanges`], is in `located/`, with the code that
//! measures ranges. The four steps that need `output` hand it a unit or a
//! count from there (`located/split_ranges.rs`).

use std::ops::Range;

use crate::located::{Edit, FindingRanges, Source};
use crate::unit::{Arg, Split};

/// The steps that place launched code and findings, which need `output`.
impl Split {
    /// Notes that the code about to be read is what `source` says.
    ///
    /// `source` says it of the unit at `unit`.
    ///
    /// It lasts until [`Split::launch_done`] (see [`FindingRanges::launched`]).
    pub(crate) fn launch(&mut self, unit: usize, source: Source) {
        self.ranges.launch(self.output.unit(unit), source);
    }

    /// Notes that the script about to be read is part of an argument.
    ///
    /// It is part of an argument of the unit at `unit`.
    ///
    /// The part is the argument at index `arg`, from its byte `byte` on (see
    /// [`FindingRanges::launched`]).
    pub(crate) fn launch_at(&mut self, unit: usize, arg: usize, byte: usize) {
        self.ranges.launch_at(self.output.unit(unit), arg, byte);
    }

    /// Notes where the finding about to be added to [`Split::findings`] was found.
    ///
    /// It also notes where the finding's target is, when the target is a
    /// part of the text being read.
    pub(crate) fn locate_finding(&mut self, target: Option<&str>) {
        self.ranges
            .locate_finding(self.output.findings().len(), target);
    }

    /// Notes where the finding about to be added to [`Split::unread_findings`] was found.
    ///
    /// It is at the word that holds the code.
    pub(crate) fn locate_unread(&mut self) {
        self.ranges.locate_unread(self.output.unread().len());
    }
}

/// What the rest of the crate may read and change of the group `ranges`.
impl Split {
    /// Begins reading the text a grammar is handed, made from `text` in `steps`.
    pub(crate) fn begin_located_text(&mut self, text: &str, steps: &[(&str, Vec<Edit>)]) {
        self.ranges.begin_text(text, steps);
    }

    /// Marks the text [`Split::begin_located_text`] began as read.
    pub(crate) fn end_located_text(&mut self) {
        self.ranges.end_text();
    }

    /// Begins reading inline code the unit being launched hands its interpreter.
    #[cfg_attr(
        not(feature = "inline"),
        allow(dead_code, reason = "only the reader of inline code reads code")
    )]
    pub(crate) fn enter_located_code(&mut self) {
        self.ranges.enter_code();
    }

    /// Begins reading, for its ranges, a command at `range` of the text being read.
    pub(crate) fn enter_located_command(&mut self, range: Range<usize>) {
        self.ranges.enter_command(range);
    }

    /// Whether the walk keeps the ranges: [`crate::locate`] asked for them.
    pub(crate) fn is_locating(&self) -> bool {
        self.ranges.is_some()
    }

    /// Keeps the word at `range` of `source` when the line is read for ranges.
    pub(crate) fn keep_word_spot(
        &mut self,
        source: &str,
        range: Range<usize>,
        arg: &Arg,
        whole: bool,
    ) -> Option<usize> {
        self.ranges.spot_in(source, range, arg, whole)
    }

    /// Marks the script or code `Split::launch` named as read.
    pub(crate) fn launch_done(&mut self) {
        self.ranges.launch_done();
    }

    /// Finishes reading the inline code [`Split::enter_located_code`] began.
    #[cfg_attr(
        not(feature = "inline"),
        allow(dead_code, reason = "only the reader of inline code reads code")
    )]
    pub(crate) fn leave_located_code(&mut self) {
        self.ranges.leave_code();
    }

    /// Marks the command [`Split::enter_located_command`] began as read.
    pub(crate) fn leave_located_command(&mut self) {
        self.ranges.leave_command();
    }

    /// Records whether the grammar read the text being read in full (see [`Text::broken`]).
    pub(crate) fn located_text_read(&mut self, in_full: bool) {
        self.ranges.text_read(in_full);
    }

    /// Returns what the walk keeps, when it keeps anything.
    pub(crate) fn ranges(&self) -> Option<&FindingRanges> {
        self.ranges.as_deref()
    }

    /// Stretches the spot at index `spot` over what the guard cut off after it.
    ///
    /// The word ended at the byte `word_end` of the text being read.
    pub(crate) fn stretch_spot_past_cut(&mut self, spot: Option<usize>, word_end: usize) {
        self.ranges.spot_past_cut(spot, word_end);
    }
}
