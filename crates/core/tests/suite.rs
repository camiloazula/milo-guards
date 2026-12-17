//! The one test binary of this crate's folded tests.
//!
//! Each file of `tests/` named below is a module of it, so the crate is linked
//! once, not once per file. Add a new test file here.
//!
//! A test that must stay a binary of its own is a `[[test]]` of `Cargo.toml`
//! and is not listed here.

mod absolute;
mod common;
mod drives;
mod holds_protected;
mod judged_on;
mod most_serious;
mod named_secrets;
mod opened;
mod picks;
mod places;
mod reaches_secret;
mod resolved_links;
mod sensitive;
mod shares;
mod startup;
mod workspace_of;
