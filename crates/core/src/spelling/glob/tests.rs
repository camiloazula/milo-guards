//! Tests of wildcard patterns, in two files by topic.

use super::*;

/// The `hidden` argument that lets a wildcard match a leading dot.
const DOTGLOB_ON: bool = true;

/// The `hidden` argument for the POSIX rule on a leading dot.
///
/// Under it only a literal `.` at the start of a pattern matches one.
const DOTGLOB_OFF: bool = false;

/// The `fold` argument that compares a path without case (`-ipath`).
const IGNORING_CASE: bool = true;

/// The `fold` argument that compares a path with case (`-path`).
const WITH_CASE: bool = false;

mod git;
mod matching;
