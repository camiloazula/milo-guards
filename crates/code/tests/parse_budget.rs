//! The code the reader does not read, or reads only so far.
//!
//! It is held to counts and never to the clock.
//!
//! One count is of the work its readings do within a `Budget`, in
//! `src/parse_budget.rs`. That work is:
//! - `REPORT_BYTES`, `HANDED_BYTES` and `LOGGED_WEIGHT`;
//! - the drops and merges of versions over the code (`TANGLE_RATE` and
//!   `TANGLE_BASE`);
//! - the choices between the trees of two ways (`MAX_SELECTED`,
//!   `SELECTED_IN_ALL`);
//! - `MAX_QUIET` and `QUIET_IN_ALL`;
//! - `WALK_BYTES`.
//!
//! Another count is of the stars where Python allows none
//! (`MAX_STARS_AFTER_OPERATORS`, in `src/python.rs`). The code is also held to
//! the rule that code is not read through an error. The counts depend on the
//! code only. So they are the same on every machine, and this runs in every
//! build.
//!
//! Each shape is read at each size, from a kilobyte to 64 KiB. These tests lift
//! the reader's `MAX_LEN` (64 KiB) to the same length (see `MAX_LEN` below).
//! Each shape is held to the count that stops it, written out here rather than
//! read from the budget. So a bound made ten times larger, or taken away, fails
//! here.
//!
//! The check is that the count is past its bound, so it stopped the reading.
//! The work must also stay within a ceiling far below what reading the code to
//! its end costs. The answer is pinned: code whose reading is stopped, or that
//! meets an error, is an `Unread` act alone, and is not understood.
//!
//! The counts hold for the tree-sitter runtime and grammars of `Cargo.lock`.
//! Another release may stop elsewhere. The test
//! `the_log_is_read_as_tree_sitter_writes_it` fails when the words of the log
//! the counts read change.

mod common;

use crate::common::shown;
use milo_guards_code::testing::{self, Work};
use milo_guards_code::Language::{self};
use milo_guards_code::{Budget, Understanding};

#[path = "parse_budget/errors.rs"]
mod errors;
#[path = "parse_budget/merges.rs"]
mod merges;
#[path = "parse_budget/perl.rs"]
mod perl;
#[path = "parse_budget/ruby.rs"]
mod ruby;
#[path = "parse_budget/scan.rs"]
mod scan;
#[path = "parse_budget/walk.rs"]
mod walk;

/// The longest code read here.
///
/// The reader reads no code longer than its `MAX_LEN` (64 KiB). These tests
/// lift that limit to the length the budget was measured to, which is the same.
/// So the budget stays held to every shape it stops, at every length it was
/// measured at. It is held within the limit, and would be past it should the
/// limit rise.
const MAX_LEN: usize = testing::MEASURED_LEN;

/// The sizes, in KB, each row is read at.
const SIZES: [usize; 7] = [1, 2, 4, 8, 16, 32, 64];

/// The shape that keeps tree-sitter-javascript's error recovery from looping.
///
/// Without it, the recovery goes round the same tokens with no end.
const ROUND: &str = "c(.c(''.(X%'''\"';c(=";

/// The bounds, as this file holds them (see `src/parse_budget.rs` for each).
const REPORT_BYTES: usize = 6;
const REPORT_BASE: usize = 64;
const MAX_QUIET: usize = 32;
const QUIET_IN_ALL: usize = 64;
const TANGLE_BASE: usize = 384;
const MAX_STARS_AFTER_OPERATORS: usize = 4;
const MAX_AWAITED_SLASHES: usize = 4;
const MAX_SELECTED: usize = 512;
const SELECTED_IN_ALL: usize = 1024;
const HANDED_BYTES: usize = 64;
const HANDED_BASE: usize = 16 * 1024 * 1024;
const LOGGED_WEIGHT: usize = 12;
const WALK_BYTES: usize = 16;
const WALK_BASE: usize = 64 * 1024;
const WALK_NAME_BYTES: usize = 256;
const NAMES_KEPT: usize = 32 * 1024 * 1024;
const LISTED_BYTES: usize = 16;
const LISTED_BASE: usize = 256 * 1024;

/// How far past a bound a count may go before the reading sees it. The parse
/// looks at its counts at each report (each 100 steps) and at each piece of
/// text handed. A piece is 256 bytes, and three more to end where a character
/// does, counted twelve times with the log on. The walk looks at each unit.
const OVER_REPORTS: usize = 1;
const OVER_HANDED: usize = 259 * LOGGED_WEIGHT;
const OVER_TANGLED: usize = 16;
const OVER_SELECTED: usize = 4096;
/// The lists of one call, which the budget sees after it builds them. They are
/// at most the bytes of one call's lists (`MAX_LISTED_BYTES`), plus the
/// shortened text of each word it replaced by a dynamic one. That text is up to
/// 243 bytes each, for as many words as the names' expansions allow. The worst
/// shape measured spends some 11 KiB past the base.
const OVER_LISTED: usize = 256 * 1024 + 64 * 32 * 1024;

/// Whether the reading was stopped by too many merges or tree choices.
///
/// The merges are the drops and merges of versions over the code. The choices
/// are between the trees of two ways.
fn held(work: Work) -> bool {
    work.stopped && (work.tangled > TANGLE_BASE || work.selected > MAX_SELECTED)
}

/// `unit` repeated between `head` and `tail` to fill `size` bytes.
fn fit(head: &str, unit: &str, tail: &str, size: usize) -> String {
    let count = (size - head.len() - tail.len()) / unit.len();
    format!("{head}{}{tail}", unit.repeat(count))
}

/// The work of the readings within a budget for `len` bytes is within bounds.
///
/// It is within every bound.
fn within(len: usize, work: Work, at: &str) {
    let len = len.min(MAX_LEN);
    let bounds = [
        (
            "reports",
            work.reports,
            len / REPORT_BYTES + REPORT_BASE + OVER_REPORTS,
        ),
        ("quiet", work.quiet, QUIET_IN_ALL + OVER_REPORTS),
        ("tangled", work.tangled, TANGLE_BASE + OVER_TANGLED),
        ("selected", work.selected, SELECTED_IN_ALL + OVER_SELECTED),
        (
            "handed",
            work.handed,
            len * HANDED_BYTES + HANDED_BASE + OVER_HANDED,
        ),
        ("walked", work.walked, len * WALK_BYTES + WALK_BASE + len),
        ("names", work.names, NAMES_KEPT),
        (
            "listed",
            work.listed,
            len * LISTED_BYTES + LISTED_BASE + OVER_LISTED,
        ),
    ];
    for (what, count, most) in bounds {
        assert!(count <= most, "{at}: {what} {count}, over {most}: {work:?}");
    }
}

/// Read and ask of `code` in `language`, each within a budget of its own. The
/// work of both is within it. When `stopped`, each was stopped and the answer
/// is that the code is not read. When not, neither was.
fn check(language: Language, code: &str, stopped: bool, at: &str) -> (Work, Work) {
    assert!(code.len() <= MAX_LEN, "{at}: {} bytes", code.len());
    let (reading, read) = testing::read(language, code);
    let (understood, asked) = testing::understand(language, code);
    within(code.len(), read, at);
    within(code.len(), asked, at);
    assert_eq!(read.stopped, stopped, "{at}: read {read:?}");
    assert_eq!(asked.stopped, stopped, "{at}: understand {asked:?}");
    if stopped {
        assert_eq!(shown(&reading.acts), "unread", "{at}");
        assert_eq!(understood, Understanding::NotUnderstood, "{at}");
    }
    (read, asked)
}

/// `code` meets an error and is not read through it. It gives an `Unread`
/// alone, is not understood and not parsed, and may give input and hand a shell
/// a list. It spends nothing past the reports that led to the error, and does
/// not spend the budget.
fn not_read_for_an_error(language: Language, code: &str, at: &str) -> Work {
    assert!(code.len() <= MAX_LEN, "{at}: {} bytes", code.len());
    let budget = Budget::new(code.len());
    let reading = budget.read(language, code);
    let work = testing::spent(&budget);
    within(code.len(), work, at);
    assert!(!work.stopped, "{at}: {work:?}");
    assert_eq!(work.errors, 1, "{at}: {work:?}");
    assert_eq!(shown(&reading.acts), "unread", "{at}");
    assert_eq!(
        budget.understand(language, code),
        Understanding::NotUnderstood,
        "{at}"
    );
    assert!(!budget.parses(language, code), "{at}");
    assert!(budget.gives_input(language, code), "{at}");
    assert!(budget.gives_shell_a_list(language, code), "{at}");
    // The other questions are answered from what the budget kept.
    assert_eq!(testing::spent(&budget), work, "{at}");
    work
}
