//! Inline Perl, parsed with ts-parser-perl (behind the crate's `perl`
//! feature).
//!
//! The reader finds no act in Perl yet: [`read`] gives an `Unread` alone,
//! even for code that parses, and nothing is understood (see
//! [`crate::strict`]). What is here is what a later reading stands on: the
//! parse, with the scan that refuses the code the grammar's scanner cannot
//! hold or reads by the host's C library (see [`scan::perl`]).

use super::Reading;
use crate::scan;
use crate::unit::{self, Budget, Parsed, Refusal, MAX_TREE_DEPTH};

/// The reading of Perl `code`: an `Unread` alone, as the code is not read
/// yet, whether it parses or not. It is parsed all the same, so that code
/// the parse stops on spends the budget (and says why it is not read) as it
/// does in every language, and the work a later reading will start from is
/// counted.
pub(super) fn read(code: &str, budget: &Budget) -> Reading {
    let _ = parse(budget, code);
    let mut reading = Reading::default();
    reading.unread(code);
    reading
}

/// Whether `code` parses whole.
///
/// Code whose parse is stopped (see [`Budget`]) is not said to parse.
pub(super) fn parses(code: &str, budget: &Budget) -> bool {
    matches!(parse(budget, code), Parsed::Tree(_))
}

/// Whether `code` may hand a program it starts something to read on its
/// input. Perl is not read yet, so it may.
pub(super) fn gives_input(_code: &str, _budget: &Budget) -> bool {
    true
}

/// Whether `code` may hand a shell a list of words. Perl is not read yet,
/// so it may.
pub(super) fn gives_shell_a_list(_code: &str, _budget: &Budget) -> bool {
    true
}

/// Parse `code` with ts-parser-perl, within `budget`.
///
/// Code that nests deeper than the reader allows (counted on its bytes
/// alone, so that no reading of its strings can hide it), that goes past
/// what the grammar's scanner holds, or that holds a character the scanner
/// reads by the host's C library (see [`scan::perl`]), is not read.
pub(super) fn parse(budget: &Budget, code: &str) -> Parsed {
    unit::parse(budget, &ts_parser_perl::LANGUAGE.into(), code, |code| {
        let scanned = scan::perl(code);
        let refused = scanned.depth > MAX_TREE_DEPTH
            || scanned.raw_depth > MAX_TREE_DEPTH
            || scanned.marks > 0
            || scanned.classed > 0;
        (scanned, refused.then_some(Refusal::Stopped))
    })
}
