//! A `file:` URL is always a finding.
//!
//! Where its path lands only sharpens the words. The path is placed through
//! core's resolver like any other. The cases are in `tests/cases/file.cases`.

use crate::common;

#[test]
fn every_case() {
    common::cases::check("file");
}
