//! The links the caller has resolved (`Paths::links`).
//!
//! A read or a write through one is judged where it lands. That includes a
//! write into a protected or a sensitive place there. The cases are in
//! `tests/cases/resolved_links.cases`.

use crate::common;

#[test]
fn a_path_through_a_link_is_judged_where_it_lands() {
    common::cases::check("resolved_links");
}
