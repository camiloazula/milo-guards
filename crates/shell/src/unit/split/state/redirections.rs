//! What the walk keeps about the line's redirects, here-strings and the
//! descriptors they open.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use crate::unit::walk_types::{Opening, OpensFrom, Redirect};
use crate::unit::Arg;
use crate::unit::Split;

/// What the walk keeps about the line's redirects, here-strings and the
/// descriptors they open.
#[derive(Debug, Default)]
pub(crate) struct Redirections {
    /// The redirects of files onto units.
    ///
    /// They are for the rules that follow a secret from a file to where it is
    /// sent.
    pub(in crate::unit) files: Vec<Redirect>,
    /// The redirects written on a descriptor by number, in the order the
    /// walk read them.
    pub(in crate::unit) openings: Vec<Opening>,
    /// The descriptors an `exec` with no command opened or closed (`exec 3< x`).
    ///
    /// They stay so for the commands after it, in place of what any other
    /// redirect opened on them. So what a command is given on one is dynamic.
    pub(in crate::unit) reopened: HashSet<u64>,
    /// Whether a redirect gives some command's input from another descriptor (`<&3`).
    pub(in crate::unit) copies_input: bool,
    /// The text fed to units by a here-string or a here-document, as written.
    ///
    /// It is the statements a database client reads from its input.
    pub(in crate::unit) fed_texts: Vec<Arg>,
    /// For each unit that is fed text, which of `texts` feed it, in order.
    pub(in crate::unit) fed_by_unit: HashMap<usize, Vec<usize>>,
    /// Where the redirects being read open their files from (see
    /// [`OpensFrom`]).
    pub(in crate::unit) opens_from: OpensFrom,
}

impl Redirections {
    /// Returns the redirects of files onto units, in the order the walk read them.
    pub(in crate::unit) fn redirects(&self) -> &[Redirect] {
        &self.files
    }

    /// Returns the redirects written on a descriptor by number, in the order
    /// read.
    pub(in crate::unit) fn openings(&self) -> &[Opening] {
        &self.openings
    }

    /// Whether an `exec` with no command opened or closed the descriptor
    /// `number`.
    ///
    /// Then what a command is given on it is dynamic.
    pub(in crate::unit) fn is_reopened(&self, number: u64) -> bool {
        self.reopened.contains(&number)
    }

    /// Makes the redirects read from now on open their files from `from`.
    ///
    /// It gives back what it was, to put back.
    pub(in crate::unit) fn open_from(&mut self, from: OpensFrom) -> OpensFrom {
        std::mem::replace(&mut self.opens_from, from)
    }

    /// Notes that `text`, a here-string or a here-document, is fed to `units`.
    ///
    /// The text is noted as written.
    pub(in crate::unit) fn text_fed(&mut self, units: Range<usize>, text: Arg) {
        let index = self.fed_texts.len();
        for unit in units {
            self.fed_by_unit.entry(unit).or_default().push(index);
        }
        self.fed_texts.push(text);
    }

    /// Returns the text fed to the unit at `at` by a here-string or a here-document.
    pub(in crate::unit) fn fed_to(&self, at: usize) -> impl Iterator<Item = &Arg> {
        self.fed_by_unit
            .get(&at)
            .into_iter()
            .flatten()
            .filter_map(|&index| self.fed_texts.get(index))
    }
}

/// What the rest of the crate may read and change of the group `redirections`.
impl Split {
    /// Returns the redirects written on a descriptor by number, in the order read.
    pub(crate) fn descriptor_openings(&self) -> &[Opening] {
        self.redirections.openings()
    }

    /// Whether an `exec` with no command opened or closed the descriptor `number`.
    pub(crate) fn is_descriptor_reopened(&self, number: u64) -> bool {
        self.redirections.is_reopened(number)
    }

    /// Notes that `text`, a here-string or here-document, is fed to `units`.
    pub(crate) fn note_text_fed(&mut self, units: Range<usize>, text: Arg) {
        self.redirections.text_fed(units, text);
    }

    /// Makes the redirects read from now on open from `from`; give back the old value.
    pub(crate) fn open_redirects_from(&mut self, from: OpensFrom) -> OpensFrom {
        self.redirections.open_from(from)
    }

    /// Returns the redirects of files onto units, in the order the walk read them.
    pub(crate) fn redirects(&self) -> &[Redirect] {
        self.redirections.redirects()
    }

    /// Returns the text fed to the unit at `at` by a here-string or a here-document.
    pub(crate) fn text_fed_to(&self, at: usize) -> impl Iterator<Item = &Arg> {
        self.redirections.fed_to(at)
    }

    /// Notes that a redirect gives a command's input from another descriptor.
    pub(crate) fn note_input_copied(&mut self) {
        self.redirections.copies_input = true;
    }

    /// Returns whether a redirect of the line gives an input from another descriptor.
    ///
    /// Then a command may not read what its pipeline or here-text hands it.
    pub(crate) fn copies_input(&self) -> bool {
        self.redirections.copies_input
    }

    /// Returns whether a unit beside the one at `at` is fed the same here-text.
    ///
    /// A here-document or here-string on a group feeds every unit of it, and
    /// those are next to each other (`{ read a; sh; } <<EOF`).
    pub(crate) fn shares_text_fed(&self, at: usize) -> bool {
        [at.checked_sub(1), at.checked_add(1)]
            .into_iter()
            .flatten()
            .any(|other| {
                self.text_fed_to(other)
                    .any(|text| self.text_fed_to(at).any(|own| std::ptr::eq(own, text)))
            })
    }
}
