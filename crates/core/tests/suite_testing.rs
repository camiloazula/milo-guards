//! The folded tests that need the internal `__testing` feature.
//!
//! They are the work counts and the sample paths of `testing`. Core depends on
//! nothing, so this binary is built when the feature is on (`--all-features`,
//! as the gate runs). `cargo test -p milo-guards-core` builds the others as
//! before. A new test file of that kind is added here.

mod climbing_work;
mod link_work;
mod mount_work;
mod own_name;
