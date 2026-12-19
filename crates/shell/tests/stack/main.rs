//! Judging inline code at the bounds of the reader's scan fits a small stack.
//!
//! tree-sitter's parser goes back through its stack by recursion as it merges
//! the ways it reads code. The reader walks the tree it builds by recursion
//! too. Within the bounds of the scan, a reading needs less than 0.7 MiB. A
//! thread that Rust or tokio starts gets 2 MiB. The most measured is 0.64 MiB:
//! Python nested 399 deep, `-c` of a line inside seven shells in shells of 11
//! `if`s each. The `just timing` recipe runs this in an optimized build too,
//! where the thread has 1 MiB.
//!
//! The same holds of the walk over the line itself. A script the line starts
//! walks again on top of the frames of the line around it. Such scripts are
//! `sh -c '…'`, `eval`, `trap`, a command a variable sets, `iex` and `cmd /c`.
//! The levels of both count against one budget.
//!
//! The most measured is 0.64 MiB (657 KiB) in an optimized build, and 1.73 MiB
//! (1,770 KiB) in a debug one. It was measured over:
//! - every nesting construct at the edge of what reads, each held at its edge,
//!   with the ones that read at every count listed in `FLAT`;
//! - scripts in scripts to eight levels, each inside 397 levels;
//! - up to eight scripts, each inside as many levels as the budget leaves it;
//! - code under shells.
//!
//! Without the shared budget, a line of eight shells of 397 subshells each
//! takes 6.5 MiB in an optimized build and 9.2 MiB in a debug one.

#[path = "../common/mod.rs"]
mod common;

use common::{posix, windows};
use milo_guards_shell::{effect, explain, judge, locate, Paths, Shell};

mod at_the_bounds;
mod nested;
mod tables;

/// The code reader's own bounds, written out so that this builds without the
/// reader too.
///
/// They are `milo_guards_code::MAX_TREE_DEPTH` and `MAX_LEN`, 64 KiB, which is
/// the line's own limit too. The code here is held 64 bytes within the limit,
/// for the words in the line around it.
const MAX_TREE_DEPTH: usize = 400;
const MAX_LEN: usize = 64 * 1024 - 64;

/// The longest line the shell guard reads (64 KiB).
///
/// The brace lists below are held to it, and not to the shorter code of the
/// reader.
const MAX_LINE: usize = 64 * 1024;

/// The most stack a reading may take.
///
/// A reading gets a thread of 1 MiB in an optimized build, as a caller runs it.
/// A debug build, whose frames are larger, gets 2 MiB: the most measured there
/// is 1.73 MiB. The instrumented build of `just coverage` gets 4 MiB.
const STACK: usize = if cfg!(coverage) {
    4 << 20
} else if cfg!(debug_assertions) {
    2 << 20
} else {
    1 << 20
};

/// Returns `middle` inside `count` of `open` and `close`.
fn nest(open: &str, middle: &str, close: &str, count: usize) -> String {
    format!("{}{middle}{}", open.repeat(count), close.repeat(count))
}

/// Returns a line of a nesting construct of `shell` in the form its grammar
/// reads.
///
/// Arithmetic is inside `$(( … ))` and a test inside `[[ … ]]`.
fn nested_line(name: &str, open: &str, middle: &str, close: &str, count: usize) -> String {
    let body = nest(open, middle, close, count);
    if name.starts_with("arith-") && !matches!(name, "arith-paren" | "arith-sub" | "arith-cmdsub") {
        format!("echo $(( {body} ))")
    } else if name.starts_with("test-") {
        format!("[[ {body} ]]")
    } else {
        body
    }
}

fn paths_of(shell: Shell) -> Paths {
    if shell == Shell::Posix {
        posix()
    } else {
        windows()
    }
}

/// Reads `line` every way the guard offers, as a caller does.
fn read_every_way(line: &str, shell: Shell) {
    let paths = paths_of(shell);
    let _ = judge(line, shell, &paths);
    let _ = effect(line, shell, &paths);
    let _ = explain(line, shell, &paths);
    let _ = locate(line, shell, &paths);
}

/// Whether the guard stops at `line` for nesting too deeply.
fn too_deep(line: &str, shell: Shell) -> bool {
    judge(line, shell, &paths_of(shell))
        .findings()
        .iter()
        .any(|finding| finding.reason.contains("too deeply"))
}
