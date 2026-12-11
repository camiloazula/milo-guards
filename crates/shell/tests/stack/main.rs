//! The shell guard's judging of a line's inline code at the bounds of the code reader's scan before a parse fit a
//! thread of a small stack. tree-sitter's parser goes back through its
//! stack by recursion as it merges the ways it reads code, and the reader
//! walks the tree it builds by recursion too: within the bounds of the scan,
//! a reading needs less than 0.7 MiB (the most measured, 0.64 MiB: Python
//! nested 399 deep, `-c` of a line inside seven shells in shells of 11
//! `if`s each), against the 2 MiB a thread Rust or tokio starts is given.
//! `just timing` runs this in an optimized build too, where the thread has
//! 1 MiB.
//!
//! The same holds of the walk of the line itself, which a script the line
//! starts (`sh -c '…'`, `eval`, `trap`, a command a variable sets, `iex`,
//! `cmd /c`) walks again on top of the frames of the line around it: the
//! levels of both count against one budget, and the most measured over every
//! nesting construct at the edge of what reads (each held at its edge, and
//! the ones that read at every count listed in `FLAT`), scripts in scripts to
//! eight levels, each inside 397 levels and inside as many as the budget
//! leaves each of up to eight, and code under shells is 0.64 MiB (657 KiB) in
//! an optimized build and 1.73 MiB (1,770 KiB) in a debug one (a line of
//! eight shells of 397 subshells each took 6.5 and 9.2 MiB before).

#[path = "../common/mod.rs"]
mod common;

use common::{posix, windows};
use milo_guards_shell::{classify, effect, explain, locate, Paths, Shell};

mod at_the_bounds;
mod nested;
mod tables;

/// The code reader's own bounds (`milo_guards_code::MAX_TREE_DEPTH` and
/// `MAX_LEN`, 64 KiB, the line's own limit too), written out so that this builds
/// without the reader too; the code here is held 64 bytes within the limit,
/// for the words of the line around it.
const MAX_TREE_DEPTH: usize = 400;
const MAX_LEN: usize = 64 * 1024 - 64;

/// The longest line the shell guard reads (64 KiB): the
/// brace lists below are held to it, and not to the shorter code of the reader.
const MAX_LINE: usize = 64 * 1024;

/// The most stack a reading may take: a thread of 1 MiB in an optimized
/// build, as a caller runs it; 2 MiB in a debug build, whose frames are
/// larger (the most measured there 1.73 MiB), and 4 MiB in the instrumented
/// one of `just coverage`.
const STACK: usize = if cfg!(coverage) {
    4 << 20
} else if cfg!(debug_assertions) {
    2 << 20
} else {
    1 << 20
};

/// `middle` inside `count` of `open` and `close`.
fn nest(open: &str, middle: &str, close: &str, count: usize) -> String {
    format!("{}{middle}{}", open.repeat(count), close.repeat(count))
}

/// A line of a nesting construct of `shell` in the form its grammar reads:
/// arithmetic inside `$(( … ))` and a test inside `[[ … ]]`.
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

/// Every reading of `line` the guard offers, as a caller makes them.
fn read_every_way(line: &str, shell: Shell) {
    let paths = paths_of(shell);
    let _ = classify(line, shell, &paths);
    let _ = effect(line, shell, &paths);
    let _ = explain(line, shell, &paths);
    let _ = locate(line, shell, &paths);
}

/// Whether the guard stops at `line` for nesting too deeply.
fn too_deep(line: &str, shell: Shell) -> bool {
    classify(line, shell, &paths_of(shell))
        .findings()
        .iter()
        .any(|finding| finding.reason.contains("too deeply"))
}
