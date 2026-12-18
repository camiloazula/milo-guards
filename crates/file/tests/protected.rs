//! What the caller gates with: a write to it breaks `write_protected`.
//!
//! The finding carries the caller's words, wherever the path sits and however
//! it is spelled. A read of it is safe. The cases are in
//! `tests/cases/protected.cases`.

use crate::common;

#[test]
fn a_protected_path_is_the_callers_whatever_it_is_spelled() {
    common::cases::check("protected");
}
