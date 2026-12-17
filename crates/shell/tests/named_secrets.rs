//! The secrets a caller names (`Paths::secrets`), in every shell.
//!
//! A read of one is `read_secret`, and sending one is `send_secret`, in the
//! caller's words. That holds inside the workspace too, however it is spelled,
//! and through a wildcard that can pick it. `effect` reads it as beyond the
//! workspace. A path that is also protected keeps its protected finding for a
//! write or a delete. The cases are in `tests/cases/named_secrets.cases`.

use crate::common;

#[test]
fn every_case_holds() {
    common::cases::check("named_secrets");
}
