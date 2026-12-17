//! How code reaches an interpreter.
//!
//! The tests cover:
//! - every code flag of node and bun, and the operands of `deno eval`;
//! - Python 2's `exec`;
//! - code an interpreter reads from its input: a here-document, `-i`, `repl`, a
//!   debugger;
//! - flags that only print a version or help;
//! - perl, ruby, php and lua options that take the print flag as their value;
//! - runners and bun options in front of the code;
//! - hashbang lines, Python coding declarations and carriage returns;
//! - `data:` URLs and `NODE_OPTIONS`;
//! - code handed to an interpreter under cmd and PowerShell;
//! - the interpreters past python and node: `py`, `pypy`, `ipython`, `tsx`,
//!   `ts-node`;
//! - modules that run what they are given;
//! - the options that take a value before the script;
//! - a script only known when it runs, or downloaded;
//! - `NODE_OPTIONS` that load a module in front of a program.
//!
//! The lines and their answers are in `tests/cases/inline_interpreters.cases`.

use crate::common;

#[test]
fn every_case_holds() {
    common::cases::check("inline_interpreters");
}
