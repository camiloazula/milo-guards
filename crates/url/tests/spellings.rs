//! Tricky spellings of a URL's host, each a permanent case.
//!
//! Whatever the URL parser reads as the host is the host. A spelling a client
//! could read differently is unreadable. A fix must never silently reopen
//! one. The cases are in `tests/cases/spellings.cases`.

use crate::common;

#[test]
fn every_case() {
    common::cases::check("spellings");
}
