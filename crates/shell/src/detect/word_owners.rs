//! Where each word of a line is in memory.
//!
//! This tells which of the split's words a rule was handed.

use super::{Arg, Owned, Split};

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
