//! The secrets a caller names (`Paths::secrets`).
//!
//! A read of one breaks `read_secret`, in the caller's words. That holds inside
//! the workspace too, however the path is spelled. A write to one breaks
//! `write_sensitive`. A path that is also protected keeps `write_protected` for
//! a write. The cases are in `tests/cases/named_secrets.cases`.

use crate::common;

#[test]
fn a_read_of_a_named_secret_is_a_read_of_a_key() {
    common::cases::check("named_secrets");
}
