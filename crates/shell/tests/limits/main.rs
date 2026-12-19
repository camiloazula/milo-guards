//! The limits the shell guard keeps, each found by searching for its edge.
//!
//! Each limit is held there.
//!
//! Each search reads a great many long lines, so these live in a binary of
//! their own. Cargo runs test binaries one after another. So nothing here loads
//! the machine while another binary's tests run.

#[path = "../common/mod.rs"]
mod common;
#[path = "../noise/mod.rs"]
mod noise;

use common::{posix, windows};
use milo_guards_shell::{judge, Rule, Shell};
use noise::paths_for;

mod folders_and_copies;
mod lines_and_nesting;
mod pipes;
mod plain_lines;
mod wrappers_and_finds;

/// Finds the largest `n` in `1..limit` that `reads` accepts, by halving the
/// range.
///
/// It is checked from both sides: `reads` takes `1` and not `limit`, and takes
/// the edge but not one past it.
fn edge(limit: usize, reads: impl Fn(usize) -> bool) -> usize {
    assert!(reads(1), "even 1 is not read");
    assert!(!reads(limit), "{limit} is read: the limit is further off");
    let (mut low, mut high) = (1, limit);
    while high - low > 1 {
        let middle = low + (high - low) / 2;
        if reads(middle) {
            low = middle;
        } else {
            high = middle;
        }
    }
    assert!(reads(low) && !reads(low + 1));
    low
}

fn unreadable(line: &str, shell: Shell) -> bool {
    let paths = if shell == Shell::Posix {
        posix()
    } else {
        windows()
    };
    judge(line, shell, &paths)
        .findings()
        .iter()
        .any(|finding| finding.rule == Rule::Unreadable)
}

/// Whether `line` is unreadable for the reason `why` names.
///
/// `why` is a part of the reason the finding gives.
///
/// A limit is pinned by its own reason. So the line need not read once the
/// limit is not in the way.
fn stopped_by(line: &str, shell: Shell, why: &str) -> bool {
    judge(line, shell, &paths_for(shell))
        .findings()
        .iter()
        .any(|finding| finding.rule == Rule::Unreadable && finding.reason.contains(why))
}
