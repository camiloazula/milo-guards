//! Holds fuzz targets for every entry point of the guards.
//!
//! It also holds the runner that seeds and runs them.
//!
//! See `just fuzz`, and docs/maintainers.md.
//!
//! Each target is a program of two lines in `src/bin`. cargo-fuzz builds it
//! with `libFuzzer` and a nightly Rust, which `rust-toolchain.toml` here names.
//! It hands each input `libFuzzer` makes to [`promises::check`]. That function
//! panics on an input that breaks a promise of its entry point.
//!
//! The promises are the gate's own. This package includes
//! `crates/guards/tests/common/promises.rs` by its path. The gate's
//! `tests/promises.rs` holds them on case lines changed at random. So both hold
//! one list. The seeds of a target are the text of every case of the guard it
//! fuzzes ([`seeds`], included the same way). A run starts from at most
//! [`run::MOST_SEEDS`] of them.
//!
//! It is a tool of the repository, not a guard. [`run`] starts cargo-fuzz,
//! which no crate under `crates/` may do, and it is never published. It never
//! runs an input in a shell or an interpreter. A target only calls the guards'
//! functions, which run nothing.

#[path = "../../../crates/guards/tests/common/promises.rs"]
pub mod promises;
pub mod run;
#[path = "../../../crates/guards/tests/common/seeds.rs"]
pub mod seeds;
