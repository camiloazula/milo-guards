//! How the checker notes a finding, about the whole line or about one word.
//!
//! It also holds [`FindingsMark`], the position in the findings that a step
//! takes before it runs, and the methods that change what came after one.

use milo_guards_core::reasons::MOVED_OFF;

use super::{
    address, hedged, Arg, Checker, ExpandingArg, Finding, Flagged, Ident, Message, Owned, Rule,
};

/// A position in the checker's findings, taken before a step adds to them.
///
/// Each step only adds findings to the end of the list. So the findings from a
/// mark on are the ones the steps since the mark made. The judging of a unit
/// takes up to three marks, in this order:
/// - `unit_start`, before the unit is judged from the folder the walk has it in;
/// - `others_start`, before it is judged from the other folders the line may be in;
/// - `copy_start`, before one copy of it is judged.
///
/// A copy is the unit in another folder, or as its program parses its words.
/// A rule that changes what it found takes a mark of its own, `since`.
#[derive(Clone, Copy)]
pub(super) struct FindingsMark(usize);

impl Checker<'_> {
    /// Returns a mark at the end of the findings so far.
    pub(super) fn findings_mark(&self) -> FindingsMark {
        FindingsMark(self.found.len())
    }

    /// Returns the findings made since `mark`.
    pub(super) fn findings_since(&self, mark: FindingsMark) -> &[Finding] {
        &self.found[mark.0..]
    }

    /// Removes the findings made since `mark`, and returns them.
    pub(super) fn take_findings_since(&mut self, mark: FindingsMark) -> Vec<Finding> {
        self.found.split_off(mark.0)
    }

    /// Notes a finding of `rule` about the whole line, not about one word.
    ///
    /// The step that judges a unit calls it (see [`Checker::line_findings`]).
    pub(super) fn add_line_finding(&mut self, rule: Rule, message: impl Into<Message>) {
        let finding = message.into().finding(rule, None);
        self.line_findings.push(finding.clone());
        self.found.push(finding);
    }

    /// Notes a finding of `rule` about the word `target`.
    ///
    /// The finding has its reason, and what to do instead where there is a
    /// real way out (see [`Message`]).
    ///
    /// When the line is read for its ranges, `target` is found by its address
    /// in memory. That works for an argument, a program or a redirect's file
    /// of the split or of the unit being judged (see [`Owners`]). A value the
    /// rule made itself has no such address, so it points at no word.
    pub(super) fn add_finding(
        &mut self,
        rule: Rule,
        message: impl Into<Message>,
        target: Option<&Arg>,
    ) {
        let finding = message
            .into()
            .finding(rule, target.map(|arg| arg.text().to_string()));
        if let Some(idents) = self.finding_words.as_mut() {
            let ident = target.and_then(|arg| {
                let arg_address = address(arg);
                self.current_unit
                    .and_then(|current| current.ident(arg_address))
                    .or_else(|| self.word_owners.ident(arg_address))
                    .map(Ident::Is)
                    .or_else(|| {
                        // A value the argument being judged expands to: that
                        // argument, which holds it, or is it.
                        let expanding = self.expanding_args.last()?;
                        let ident = expanding.word?;
                        Some(if expanding.text == arg.text() {
                            Ident::Is(ident)
                        } else {
                            Ident::Holds(ident)
                        })
                    })
            });
            idents.entry(finding.clone()).or_insert(ident);
        }
        self.found.push(finding);
    }

    /// Returns which word of the line `arg` is, found by its address in memory.
    ///
    /// It is `None` unless the line is read for its ranges.
    pub(super) fn word_of(&self, arg: &Arg) -> Option<Owned> {
        self.finding_words.as_ref()?;
        let arg_address = address(arg);
        self.current_unit
            .and_then(|current| current.ident(arg_address))
            .or_else(|| self.word_owners.ident(arg_address))
    }

    /// Runs `judge` on the values `arg` expands to, as findings about `arg`.
    ///
    /// A finding about one of those values has no word of its own in the line.
    /// While `judge` runs, such a finding points at `arg` instead (see
    /// [`Checker::add_finding`]).
    pub(super) fn judge_values_of<R>(
        &mut self,
        arg: &Arg,
        judge: impl FnOnce(&mut Self) -> R,
    ) -> R {
        if self.finding_words.is_none() {
            return judge(self);
        }
        let ident = self.word_of(arg);
        self.expanding_args.push(ExpandingArg {
            word: ident,
            text: arg.text().to_string(),
        });
        let result = judge(self);
        self.expanding_args.pop();
        result
    }

    /// Notes a finding about `target`, a value read from the word `owned`.
    ///
    /// The finding points at `owned`, the word that was judged. For example,
    /// `target` is a secret the flow traced, and `owned` the word naming it.
    pub(super) fn add_finding_read_from(
        &mut self,
        rule: Rule,
        message: impl Into<Message>,
        target: &Arg,
        owned: Option<Owned>,
    ) {
        let finding = message
            .into()
            .finding(rule, Some(target.text().to_string()));
        if let Some(idents) = self.finding_words.as_mut() {
            let at = self.current_unit.map(|current| current.at);
            // The flow says which word it read the secret from. It does not
            // say that the command it belongs to reads it, since it takes a
            // program's operands for what it reads. A word of the sending
            // command, or a redirect's file, is that word. One of another
            // command points the finding at both commands.
            let ident = owned.map(|owned| match owned {
                Owned::Arg { unit, .. } | Owned::Program(unit) if Some(unit) != at => {
                    Ident::Spans(unit)
                }
                owned => Ident::Is(owned),
            });
            idents.entry(finding.clone()).or_insert(ident);
        }
        self.found.push(finding);
    }

    /// Points `changed` at the same word as `was`.
    ///
    /// `changed` is the finding `was` became, such as when it is hedged.
    pub(super) fn point_at_same_word(&mut self, was: &Finding, changed: &Finding) {
        if let Some(idents) = self.finding_words.as_mut() {
            let ident = idents.get(was).copied().flatten();
            idents.entry(changed.clone()).or_insert(ident);
        }
    }

    /// Hedges each finding made since `since`, as done only under an option.
    ///
    /// The option is one the guard cannot see, behind a dynamic argument. Each
    /// finding then says that only such an option makes the program do it (see
    /// [`hedged`]).
    pub(super) fn hedge_findings_since(&mut self, since: FindingsMark) {
        let mut changes = Vec::new();
        for finding in self.found.iter_mut().skip(since.0) {
            let was = self.finding_words.is_some().then(|| finding.clone());
            finding.reason = hedged(&finding.reason);
            changes.extend(was.map(|was| (was, finding.clone())));
        }
        for (was, changed) in changes {
            self.point_at_same_word(&was, &changed);
        }
    }

    /// Runs `act` when the option that turns it on may be given.
    ///
    /// When the option is written out, the findings stand as found. When only
    /// a dynamic argument may be the option, each finding says the program may
    /// do it (see [`hedged`]).
    pub(super) fn judge_when_flagged(&mut self, flagged: Flagged, act: impl FnOnce(&mut Self)) {
        let since = self.findings_mark();
        match flagged {
            Flagged::Absent => {}
            Flagged::Written => act(self),
            Flagged::Unread => {
                act(self);
                self.hedge_findings_since(since);
            }
        }
    }

    /// Judges a read of a file whose whole path the guard does not know.
    ///
    /// The unit at `at` reads a file the code names (see [`Output::loose`]). The
    /// read is `unknown`, unless the unit found a key in the part that is known.
    /// The unit's findings start at `unit_start`.
    pub(super) fn judge_read_of_unknown_path(&mut self, at: usize, unit_start: FindingsMark) {
        let Some(finding) = self.split.loose_read(at) else {
            return;
        };
        if !self
            .findings_since(unit_start)
            .iter()
            .any(|found| found.rule == Rule::ReadSecret)
        {
            self.found.push(finding.clone());
        }
    }

    /// Notes on each finding since `others_start` that a `cd` may have failed.
    ///
    /// A `cd` before the unit may have failed and left the line in another
    /// folder (see [`Unit::others`]). A finding the unit also made from the
    /// walk's folder, between `unit_start` and `others_start`, stays as it was.
    /// Each other finding says where it comes from. So a caller sees what to
    /// change: `&&` after the `cd`, or `|| exit`.
    pub(super) fn note_failed_cd_since(
        &mut self,
        unit_start: FindingsMark,
        others_start: FindingsMark,
    ) {
        let walk_findings = self.found[unit_start.0..others_start.0].to_vec();
        self.note_failed_cd_except(&walk_findings, others_start);
    }

    /// Drops each finding since `copy_start` that was already found since `unit_start`.
    pub(super) fn drop_repeated_findings(
        &mut self,
        unit_start: FindingsMark,
        copy_start: FindingsMark,
    ) {
        let found = self.take_findings_since(copy_start);
        for finding in found {
            if !self.findings_since(unit_start).contains(&finding) {
                self.found.push(finding);
            }
        }
    }

    /// Notes a failed `cd` on each finding since `others_start`, except those in `walk_findings`.
    ///
    /// `walk_findings` holds what was found from the folder the walk has the
    /// line in. A finding is kept once. It is the body of
    /// [`Self::note_failed_cd_since`].
    pub(super) fn note_failed_cd_except(
        &mut self,
        walk_findings: &[Finding],
        others_start: FindingsMark,
    ) {
        let others = self.take_findings_since(others_start);
        for mut finding in others {
            if walk_findings.contains(&finding) {
                continue;
            }
            let was = self.finding_words.is_some().then(|| finding.clone());
            finding.reason.push_str(MOVED_OFF);
            if let Some(was) = was {
                self.point_at_same_word(&was, &finding);
            }
            if !self.findings_since(others_start).contains(&finding) {
                self.found.push(finding);
            }
        }
    }
}
