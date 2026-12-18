//! The steps of the walk that join two or more groups of a split.
//!
//! The groups are those of [`Split`](super::Split). The steps are `impl Split`
//! blocks, one file to a kind of step.

mod add_unit;
mod bodies;
mod folders;
mod functions;
mod inline_code_notes;
mod lists_and_pipes;
mod opens_from;
mod placing;
mod problems;
mod redirects;
mod shell_flags;
mod variables;

pub(crate) use opens_from::{FileNaming, OpensBefore, StartRead};
pub(crate) use redirects::LoopStart;
pub(crate) use variables::Appended;
