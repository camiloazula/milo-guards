//! The one test binary of this crate's folded tests.
//!
//! Each file of `tests/` named below is a module of it, so the crate is linked
//! once, not once per file. Add a new test file here.
//!
//! A test that must stay a binary of its own is a `[[test]]` of `Cargo.toml`
//! and is not listed here.

mod common;
mod drives;
mod limits;
mod named_secrets;
mod names;
mod posix;
mod protected;
mod resolved_links;
mod startup;
mod windows;
