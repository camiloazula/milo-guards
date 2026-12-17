//! The add layer: the driver that applies a [`Launch`] to the split.
//!
//! - `wrapper_loop.rs` takes the wrappers off a unit one at a time. For
//!   each, it asks `read/` what the program runs.
//! - `outcomes.rs` adds what the last launch says: the program itself, a
//!   script, inline code, or commands from its input.
//! - `scripts.rs` splits a script in its own grammar.
//! - `alias.rs` reads the aliases a line defines and the uses of them.
//! - `program_steps.rs` holds the steps for one program that need the
//!   split.
//!
//! Every file here works on `&mut Split`. It names each reader by its path in
//! `read/` (`crate::launch::read::sudo::sudo`), and `read/` never imports from
//! here.
//!
//! [`Launch`]: super::Launch

mod alias;
mod outcomes;
mod program_steps;
mod scripts;
pub(super) mod wrapper_loop;
