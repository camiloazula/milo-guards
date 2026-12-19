//! Holds what the tests of the guards share.
//!
//! They share the case files, the loop over their cases and a seeded generator.
//! It is a tool of the repository, never published; each crate names it under
//! `[dev-dependencies]`.

#![allow(
    clippy::must_use_candidate,
    clippy::implicit_hasher,
    clippy::should_implement_trait,
    reason = "these helpers were private to each test file; a test calls them for what they do, \
              with the maps and the generator it has"
)]

pub mod cases;
pub mod guard_runner;
pub mod lcg;
