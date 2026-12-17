//! The one test binary of this crate's folded tests.
//!
//! Each file of `tests/` named below is a module of it, so the crate is linked
//! once, not once per file. Add a new test file here.
//!
//! A test that must stay a binary of its own is a `[[test]]` of `Cargo.toml`
//! and is not listed here.

mod built_paths;
mod common;
mod delete;
mod directories;
mod drives;
mod machines;
mod names;
mod open_modes;
mod overwrite;
mod permissions;
mod protected;
mod read_secret;
mod resolved_links;
mod run_downloaded;
mod run_program;
mod safe;
mod unknown;
mod unreadable;
mod windows_programs;
mod work;
