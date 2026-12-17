//! The read layer: what a program does with its arguments, as a [`Launch`].
//!
//! Each file reads one program or one family of programs. A reader takes a
//! unit's words and gives back a `Launch`. The program may be the one the
//! rules judge. Or it runs another program, a script, inline code or its
//! input.
//! `families.rs` holds [`launch`](families::launch), which picks the reader by
//! the program's name.
//!
//! Nothing here changes the walk, and no file in this folder names `Split`.
//! A reader imports from `read/`, from `crate::launch` (`Launch` and the
//! limits) and from the rest of the crate, never from `add/`.
//!
//! [`Launch`]: super::Launch

pub(super) mod alias_words;
pub(super) mod commands;
pub(super) mod families;
pub(super) mod find;
pub(super) mod fish_files;
pub(super) mod git;
pub(super) mod interpreters;
pub(super) mod launchers;
pub(super) mod named_commands;
pub(super) mod nix;
pub(super) mod npm;
pub(super) mod option_readers;
pub(super) mod packages;
pub(super) mod parallel;
pub(super) mod programs;
pub(super) mod simple;
pub(super) mod split_output_files;
pub(super) mod sudo;
pub(super) mod tools;
pub(super) mod wrappers;
