//! The values a unit takes, and the problems the walk reports about a line.

use crate::finding_message::Message;
use crate::located::Worded;
use crate::unit::split::state::{MOST_VALUED, MOST_VALUED_BYTES, MOST_VALUED_WORK};
use crate::unit::split::{Binding, Notice, Split};
use crate::unit::Unit;
use crate::{Finding, Rule, Shell};

impl Split {
    /// Notes a word the guard reads as two.
    ///
    /// The grammar cut such a word apart at an escaped blank. It is noted once
    /// for the line.
    pub(crate) fn read_as_two(&mut self, target: Option<&str>) {
        if self.notices.first(Notice::TwoWords) {
            self.problem(Rule::Unknown, "has a word the guard reads as two", target);
        }
    }

    /// Returns the command `unit` read with the values the line gives its variables.
    ///
    /// The values stand in place of the variables the command expands. There is
    /// one reading for each combination of values. A variable the line sets to
    /// a text is that text where the command expands it. Every value the line
    /// gives it is read, wherever in the line it is set. The command as written
    /// is read as well, as a dynamic variable. More readings than a line may
    /// make are `unknown`. So is a word read with fewer values than the line
    /// gives.
    pub(crate) fn valued_units(&mut self, unit: &Unit) -> Vec<Unit> {
        // A program a variable names (`x=rm; $x -rf ~`) is read with its
        // values too. Its words are put in front of the arguments, and the
        // first word of each copy is the program it runs.
        let program = unit.shell == Shell::Posix && unit.program.is_unknown();
        let whole;
        let unit = if program {
            whole = Unit {
                args: std::iter::once(unit.program.clone())
                    .chain(unit.args.iter().cloned())
                    .collect(),
                arg_marks: unit.arg_marks.with_lookalikes(Vec::new()),
                words: Worded::default(),
                ..unit.clone()
            };
            &whole
        } else {
            unit
        };
        let copies = self.valued_copies(unit);
        if !program {
            return copies;
        }
        copies
            .into_iter()
            .filter_map(|mut copy| {
                if copy.args.is_empty() {
                    return None;
                }
                copy.program = copy.args.remove(0);
                copy.arg_marks.set_lookalikes(Vec::new());
                copy.words = Worded::default();
                Some(copy)
            })
            .collect()
    }

    /// Returns the copies of `unit` that [`Self::valued_units`] reads.
    ///
    /// They have the values put in place of the variables its arguments expand.
    fn valued_copies(&mut self, unit: &Unit) -> Vec<Unit> {
        let held = crate::variable_values::held(&self.variables.values, &unit.args);
        if held.lost {
            self.too_many_values(Some(unit.program.text()));
        }
        if held.split_unknown && self.notices.first(Notice::UnknownIfs) {
            self.problem(
                Rule::Unknown,
                "splits a value at characters only known when it runs",
                Some(unit.program.text()),
            );
        }
        let mut copies = Vec::new();
        for group in &held.groups {
            if !self.spend_on_values(unit, group) {
                self.too_many_values(Some(unit.program.text()));
                return Vec::new();
            }
            let enclosing: Vec<&Binding> = group.iter().collect();
            copies
                .extend(crate::variable_values::substituted(unit, &enclosing).unwrap_or_default());
        }
        self.work.valued_readings += copies.len();
        if self.work.valued_readings > MOST_VALUED {
            self.too_many_values(Some(unit.program.text()));
            return Vec::new();
        }
        copies
    }

    /// Counts what reading `unit` again with the values of `group` costs.
    ///
    /// It tells whether the line may still spend it.
    fn spend_on_values(&mut self, unit: &Unit, group: &[Binding]) -> bool {
        // What reading the command again costs is in the words it comes
        // to once the values are split. So what a line may spend on it is
        // counted in those before any copy is made.
        let readings = group.iter().fold(1_usize, |count, binding| {
            count.saturating_mul(binding.words.len())
        });
        // Each is read split at the default `IFS` and at the ones the
        // line sets.
        let readings = readings.saturating_mul(
            group
                .first()
                .map_or(1, |binding| binding.ifs.texts.len() + 1),
        );
        // The bytes are counted before the words: a long value that a command
        // uses many times is copied, and read for its words, in full for
        // each use.
        let bytes = unit.args.iter().fold(0_usize, |count, arg| {
            count.saturating_add(crate::variable_values::most_bytes(arg, group, readings))
        });
        self.work.valued_bytes = self.work.valued_bytes.saturating_add(bytes);
        if self.work.valued_bytes > MOST_VALUED_BYTES {
            return false;
        }
        let posix = unit.shell == Shell::Posix;
        let words = unit.args.iter().fold(1_usize, |count, arg| {
            count.saturating_add(crate::variable_values::most_words(arg, group, posix))
        });
        self.work.valued_words = self
            .work
            .valued_words
            .saturating_add(readings.saturating_mul(words));
        self.work.valued_words <= MOST_VALUED_WORK
    }

    /// Notes that the line gives its commands too many valued readings.
    ///
    /// Too many means more readings with the values of their variables than the
    /// guard makes. It is noted once for the line.
    pub(crate) fn too_many_values(&mut self, target: Option<&str>) {
        if self.notices.first(Notice::ValuedReadings) {
            self.problem(
                Rule::Unknown,
                "reads more values of variables than the guard reads",
                target,
            );
        }
    }

    /// Notes a word the guard does not spell out.
    ///
    /// Such a word is a brace list it cannot read, or one in a command it reads
    /// as written only. It is noted once for the line.
    pub(crate) fn unspelled(&mut self, target: Option<&str>) {
        if self.notices.first(Notice::UnspelledBraces) {
            self.problem(
                Rule::Unknown,
                "holds a brace list the guard does not spell out",
                target,
            );
        }
    }

    /// Notes a finding of `rule` about `target`, as [`Message`] gives it.
    pub(crate) fn problem(&mut self, rule: Rule, said: impl Into<Message>, target: Option<&str>) {
        self.locate_finding(target);
        self.output
            .findings
            .push(said.into().finding(rule, target.map(str::to_string)));
    }

    /// Adds `finding` to what splitting found, located where the walk is.
    #[cfg_attr(
        not(feature = "inline"),
        allow(
            dead_code,
            reason = "only the reader of inline code adds a finding whole"
        )
    )]
    pub(crate) fn add_finding(&mut self, finding: Finding) {
        self.locate_finding(None);
        self.output.findings.push(finding);
    }
}
