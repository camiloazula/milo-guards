//! Whatever the text, classifying it ends, never panics, and never calls a line
//! it could not read safe.
//!
//! The same holds for:
//! - `effect`, which never calls such a line reads-only;
//! - `explain` and the tree it draws, which do more work than `judge` and are
//!   held to the same limits;
//! - `locate`, whose work beside `judge`'s is held to a count of the text the
//!   line's grammars parse.
//!
//! The counts that guard the grammars' time stop a line too long, too nested or
//! too tangled to read. They do not take everyday lines that hold a lot of `<<`
//! or `&` for tangled ones. The time those lines take, `explain` and its tree
//! included, is in `tests/timing/`.

#[path = "../common/mod.rs"]
mod common;
#[path = "../noise/mod.rs"]
mod noise;

use milo_guards_shell::{explain, Paths, Rule, Shell};

mod locate_work;
mod never_panic;
mod unreadable;

/// Whether `explain` finds `line` unreadable, its tree drawn and saying so.
fn explained_unreadable(line: &str, shell: Shell, paths: &Paths) -> bool {
    let explanation = explain(line, shell, paths);
    let tree = explanation.to_string();
    explanation
        .findings()
        .iter()
        .any(|finding| finding.rule == Rule::Unreadable)
        && tree.contains(Rule::Unreadable.name())
}

/// Pieces of shell syntax, joined at random into lines no grammar expects.
const PIECES: [&str; 40] = [
    "rm",
    "-rf",
    "~",
    "/",
    "\"",
    "'",
    "`",
    "$(",
    ")",
    "${",
    "}",
    "|",
    "&&",
    "||",
    ";",
    "&",
    "\n",
    "<<EOF",
    "EOF",
    ">",
    ">>",
    "2>&1",
    "(",
    "{",
    "[[",
    "]]",
    "%X%",
    "^",
    "$_",
    "-Recurse",
    "C:\\",
    "\\\\.\\PhysicalDrive0",
    "cmd /c",
    "powershell -c",
    "bash -c",
    "sudo",
    "xargs",
    "find . -exec",
    "@'",
    "é",
];
