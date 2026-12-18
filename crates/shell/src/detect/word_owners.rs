//! Where each word of a line is in memory, and which word each finding is about.
//!
//! This tells which of the split's words a rule was handed. [`FindingWords`]
//! keeps, for each finding, the word its rule judged.

use std::collections::HashMap;

use super::{Arg, Finding, Ident, Owned, Split, Unit};

/// The word of the line each finding's rule judged, noted while the rules run.
///
/// It is on only when the line is read for its ranges ([`Split::is_locating`]).
/// When it is off, it notes nothing and finds no word.
#[derive(Default)]
pub(super) struct FindingWords {
    /// Where in memory each unit's arguments and program, and each redirect's file, are.
    owners: Owners,
    /// Where in memory the words of the unit being judged are.
    current_unit: Option<CurrentUnit>,
    /// The word each finding is about, if any.
    ///
    /// It is `Some` only when the line is read for its ranges.
    words: Option<HashMap<Finding, Option<Ident>>>,
    /// The arguments rules are judging by what they expand to, innermost last.
    ///
    /// Examples are `{a,b}`, a pattern and a variable's values (see
    /// [`Checker::judge_values_of`]).
    expanding_args: Vec<ExpandingArg>,
}

/// An argument a rule is judging by what it expands to.
struct ExpandingArg {
    /// Which word of the line the argument is.
    word: Option<Owned>,
    /// The argument's text.
    text: String,
}

impl FindingWords {
    /// Returns the finding words of `split`, on when the line is read for its ranges.
    pub(super) fn of(split: &Split) -> Self {
        if !split.is_locating() {
            return Self::default();
        }
        Self {
            owners: Owners::of(split),
            words: Some(HashMap::new()),
            ..Self::default()
        }
    }

    /// Whether the line is read for its ranges, so findings get their words.
    pub(super) fn is_on(&self) -> bool {
        self.words.is_some()
    }

    /// Returns which word of the line `arg` is, found by its address in memory.
    ///
    /// It is `None` when this is off.
    pub(super) fn word_of(&self, arg: &Arg) -> Option<Owned> {
        self.words.as_ref()?;
        let arg_address = address(arg);
        self.current_unit
            .and_then(|current| current.ident(arg_address))
            .or_else(|| self.owners.ident(arg_address))
    }

    /// Returns the word a finding about `target` points at.
    ///
    /// `target` is found by its address in memory. A value the rule made
    /// itself has no such address. While a rule judges what an argument
    /// expands to, such a value points at that argument instead.
    pub(super) fn word_for_target(&self, target: Option<&Arg>) -> Option<Ident> {
        let arg = target?;
        let arg_address = address(arg);
        self.current_unit
            .and_then(|current| current.ident(arg_address))
            .or_else(|| self.owners.ident(arg_address))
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
    }

    /// Returns the word a finding about a value read from the word `owned` points at.
    pub(super) fn word_for_read_from(&self, owned: Option<Owned>) -> Option<Ident> {
        let at = self.current_unit.map(|current| current.at);
        // The flow says which word it read the secret from. It does not
        // say that the command it belongs to reads it, since it takes a
        // program's operands for what it reads. A word of the sending
        // command, or a redirect's file, is that word. One of another
        // command points the finding at both commands.
        owned.map(|owned| match owned {
            Owned::Arg { unit, .. } | Owned::Program(unit) if Some(unit) != at => {
                Ident::Spans(unit)
            }
            owned => Ident::Is(owned),
        })
    }

    /// Notes that `finding` is about `word`, unless it already has a word.
    pub(super) fn note(&mut self, finding: &Finding, word: Option<Ident>) {
        if let Some(words) = self.words.as_mut() {
            words.entry(finding.clone()).or_insert(word);
        }
    }

    /// Points `changed` at the same word as `was`.
    pub(super) fn point_at_same_word(&mut self, was: &Finding, changed: &Finding) {
        if let Some(words) = self.words.as_mut() {
            let word = words.get(was).copied().flatten();
            words.entry(changed.clone()).or_insert(word);
        }
    }

    /// Makes `unit`, the one at `at`, the unit being judged, and returns the one before.
    pub(super) fn enter_unit(&mut self, at: usize, unit: &Unit) -> Option<CurrentUnit> {
        let outer = self.current_unit;
        if self.is_on() {
            self.current_unit = Some(CurrentUnit {
                args: unit.args.first().map_or(0, address),
                len: unit.args.len(),
                program: address(&unit.program),
                at,
            });
        }
        outer
    }

    /// Makes `outer`, which [`Self::enter_unit`] returned, the unit being judged again.
    pub(super) fn leave_unit(&mut self, outer: Option<CurrentUnit>) {
        self.current_unit = outer;
    }

    /// Notes that rules now judge what `arg`, the word `word`, expands to.
    pub(super) fn start_expanding(&mut self, word: Option<Owned>, arg: &Arg) {
        self.expanding_args.push(ExpandingArg {
            word,
            text: arg.text().to_string(),
        });
    }

    /// Notes that rules are done with the argument [`Self::start_expanding`] noted last.
    pub(super) fn stop_expanding(&mut self) {
        self.expanding_args.pop();
    }

    /// Removes the words noted so far, and returns them.
    pub(super) fn take_words(&mut self) -> HashMap<Finding, Option<Ident>> {
        self.words.take().unwrap_or_default()
    }
}

/// Where the arguments and program of the unit being judged are in memory.
///
/// The unit is the one [`Checker::judge_unit_in_each_parsing`] is judging. It may
/// be a copy of the one at `at`, run from another folder.
#[derive(Clone, Copy)]
pub(super) struct CurrentUnit {
    pub(super) args: usize,
    pub(super) len: usize,
    pub(super) program: usize,
    pub(super) at: usize,
}

/// What an argument handed to a rule is, by where it is in memory.
///
/// It holds each unit's arguments, each unit's program and each redirect's
/// file of the split, sorted by where they start. A rule passes on the
/// argument it judged by reference. So its address is that argument's, and
/// no other argument has it. Two equal words are told apart by which one
/// the rule was given, not by their text.
#[derive(Default)]
pub(super) struct Owners {
    /// Where each starts and ends, and what it is.
    pub(super) spans: Vec<(usize, usize, Owner)>,
}

#[derive(Clone, Copy)]
pub(super) enum Owner {
    Args(usize),
    Program(usize),
    Write(usize),
    Read(usize),
    Redirect(usize),
}

/// The size of an [`Arg`], which gives the position of one in a unit's arguments.
const ARG: usize = size_of::<Arg>();

/// Returns where `arg` is in memory.
pub(super) fn address(arg: &Arg) -> usize {
    std::ptr::from_ref(arg) as usize
}

impl Owners {
    pub(super) fn of(split: &Split) -> Self {
        let mut spans = Vec::new();
        for (at, unit) in split.units().iter().enumerate() {
            if let (Some(first), false) = (unit.args.first(), unit.args.is_empty()) {
                let start = address(first);
                spans.push((start, start + unit.args.len() * ARG, Owner::Args(at)));
            }
            let program = address(&unit.program);
            spans.push((program, program + ARG, Owner::Program(at)));
        }
        for (at, write) in split.writes().iter().enumerate() {
            let target = address(&write.target);
            spans.push((target, target + ARG, Owner::Write(at)));
        }
        for (at, read) in split.redirect_reads().iter().enumerate() {
            let target = address(&read.target);
            spans.push((target, target + ARG, Owner::Read(at)));
        }
        for (at, redirect) in split.redirects().iter().enumerate() {
            let target = address(&redirect.target);
            spans.push((target, target + ARG, Owner::Redirect(at)));
        }
        spans.sort_by_key(|(start, _, _)| *start);
        Self { spans }
    }

    /// Returns what the argument at `address` is, when it is one of the split's.
    pub(super) fn ident(&self, address: usize) -> Option<Owned> {
        let at = self
            .spans
            .partition_point(|(start, _, _)| *start <= address);
        let (start, end, owner) = *self.spans.get(at.checked_sub(1)?)?;
        if address >= end || !(address - start).is_multiple_of(ARG) {
            return None;
        }
        Some(match owner {
            Owner::Args(unit) => Owned::Arg {
                unit,
                at: (address - start) / ARG,
            },
            Owner::Program(unit) => Owned::Program(unit),
            Owner::Write(at) => Owned::Write(at),
            Owner::Read(at) => Owned::Read(at),
            Owner::Redirect(at) => Owned::Redirect(at),
        })
    }
}

impl CurrentUnit {
    pub(super) fn ident(self, address: usize) -> Option<Owned> {
        if address == self.program {
            return Some(Owned::Program(self.at));
        }
        let offset = address.checked_sub(self.args)?;
        (offset < self.len * ARG && offset.is_multiple_of(ARG)).then_some(Owned::Arg {
            unit: self.at,
            at: offset / ARG,
        })
    }
}
