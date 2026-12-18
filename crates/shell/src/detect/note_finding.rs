//! How the checker notes a finding: about the line or about one of its words.

use milo_guards_core::reasons::MOVED_OFF;

use super::{address, hedged, Arg, Checker, Finding, Flagged, Ident, Message, Owned, Rule};

impl Checker<'_> {
    /// Note a finding of `rule` about the whole line.
    ///
    /// The step of a unit says it (see [`Checker::whole`]).
    pub(super) fn add_whole(&mut self, rule: Rule, said: impl Into<Message>) {
        let finding = said.into().finding(rule, None);
        self.whole.push(finding.clone());
        self.found.push(finding);
    }

    /// Note a finding of `rule` about `target`.
    ///
    /// The finding has its reason, and what to do instead where there is a
    /// real way out (see [`Message`]). When the line is read for its ranges,
    /// `target` is told by where it is in memory. It is an argument, the
    /// program or a redirect's file of the split, or of the unit being judged
    /// (see [`Owners`]). Anything else, such as a value the rule made, is no
    /// word of the line.
    pub(super) fn add(&mut self, rule: Rule, said: impl Into<Message>, target: Option<&Arg>) {
        let finding = said
            .into()
            .finding(rule, target.map(|arg| arg.text().to_string()));
        if let Some(idents) = self.idents.as_mut() {
            let ident = target.and_then(|arg| {
                let at = address(arg);
                self.current
                    .and_then(|current| current.ident(at))
                    .or_else(|| self.owners.ident(at))
                    .map(Ident::Is)
                    .or_else(|| {
                        // A value the argument being judged expands to: that
                        // argument, which holds it, or is it.
                        let (ident, text) = self.standing.last()?;
                        let ident = (*ident)?;
                        Some(if text == arg.text() {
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

    /// What `arg` is, by where it is in memory.
    ///
    /// It is known when the line is read for its ranges.
    pub(super) fn ident_of(&self, arg: &Arg) -> Option<Owned> {
        self.idents.as_ref()?;
        let at = address(arg);
        self.current
            .and_then(|current| current.ident(at))
            .or_else(|| self.owners.ident(at))
    }

    /// Run `judge`, which judges `arg` by what it expands to.
    ///
    /// A finding about one of those values is about `arg` (see
    /// [`Checker::add`]).
    pub(super) fn judging<R>(&mut self, arg: &Arg, judge: impl FnOnce(&mut Self) -> R) -> R {
        if self.idents.is_none() {
            return judge(self);
        }
        let ident = self.ident_of(arg);
        self.standing.push((ident, arg.text().to_string()));
        let result = judge(self);
        self.standing.pop();
        result
    }

    /// [`Checker::add`] of a finding about `target`, a value read from the
    /// argument `owned`. That argument is what it judged. An example of
    /// `target` is a secret a flow traced from the word that names it, told
    /// when the flow read it.
    pub(super) fn add_from(
        &mut self,
        rule: Rule,
        said: impl Into<Message>,
        target: &Arg,
        owned: Option<Owned>,
    ) {
        let finding = said.into().finding(rule, Some(target.text().to_string()));
        if let Some(idents) = self.idents.as_mut() {
            let at = self.current.map(|current| current.at);
            // The flow says which word it read the secret from. It does not
            // say that the command it belongs to reads it, since it takes a
            // program's operands for what it reads. A word of the sending
            // command, or a redirect's file, is that word. One of another
            // command places the finding at both commands.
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

    /// `changed`, what a finding became, keeps what `was` judged.
    pub(super) fn same_ident(&mut self, was: &Finding, changed: &Finding) {
        if let Some(idents) = self.idents.as_mut() {
            let ident = idents.get(was).copied().flatten();
            idents.entry(changed.clone()).or_insert(ident);
        }
    }

    /// Hedge each finding from `before` on with an option the line does not show.
    ///
    /// Each then says that only such an option makes the program do it (see
    /// [`hedged`]).
    pub(super) fn hedge_findings_since(&mut self, before: usize) {
        let mut changes = Vec::new();
        for finding in self.found.iter_mut().skip(before) {
            let was = self.idents.is_some().then(|| finding.clone());
            finding.reason = hedged(&finding.reason);
            changes.extend(was.map(|was| (was, finding.clone())));
        }
        for (was, changed) in changes {
            self.same_ident(&was, &changed);
        }
    }

    /// What `act` finds, when an option that turns it on is given. It is as
    /// found when the option is written out. When only a dynamic argument may
    /// be it, it is said as what the program may do (see [`hedged`]).
    pub(super) fn when_flagged(&mut self, flagged: Flagged, act: impl FnOnce(&mut Self)) {
        let before = self.found.len();
        match flagged {
            Flagged::Absent => {}
            Flagged::Written => act(self),
            Flagged::Unread => {
                act(self);
                self.hedge_findings_since(before);
            }
        }
    }

    /// Judges a read of a file whose whole path the guard does not know.
    ///
    /// The unit at `at` reads a file the code names (see [`Output::loose`]). The
    /// read is `unknown`, unless the unit found a key in the part that is known,
    /// from `before` on.
    pub(super) fn judge_loose_read(&mut self, at: usize, before: usize) {
        let Some(finding) = self.split.loose_read(at) else {
            return;
        };
        if !self.found[before..]
            .iter()
            .any(|found| found.rule == Rule::ReadSecret)
        {
            self.found.push(finding.clone());
        }
    }

    /// The findings from `own` on were judged from another folder.
    ///
    /// A `cd` before the unit may have left the line in that folder (see
    /// [`Unit::others`]). A finding the unit also made from where the walk has
    /// the line (from `before`) stays as it was. Any other says where it comes from,
    /// so a caller sees what to change (`&&` after the `cd`, or `|| exit`).
    pub(super) fn moved_off(&mut self, before: usize, own: usize) {
        let mine = self.found[before..own].to_vec();
        self.moved_off_from(&mine, own);
    }

    /// Keep each finding from `mine` on once: drop the ones already found
    /// from `before` on.
    pub(super) fn keep_new_findings_once(&mut self, before: usize, mine: usize) {
        let found = self.found.split_off(mine);
        for finding in found {
            if !self.found[before..].contains(&finding) {
                self.found.push(finding);
            }
        }
    }

    /// As [`Self::moved_off`], given what was found from the walk's folder.
    ///
    /// `mine` holds what was found from where the walk has the line.
    pub(super) fn moved_off_from(&mut self, mine: &[Finding], own: usize) {
        let others = self.found.split_off(own);
        for mut finding in others {
            if mine.contains(&finding) {
                continue;
            }
            let was = self.idents.is_some().then(|| finding.clone());
            finding.reason.push_str(MOVED_OFF);
            if let Some(was) = was {
                self.same_ident(&was, &finding);
            }
            if !self.found[own..].contains(&finding) {
                self.found.push(finding);
            }
        }
    }
}
