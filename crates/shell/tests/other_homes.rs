//! Another user's home directory (`~user`): a folder the spelling does not
//! place, read as each place it may be (`/home/user`, `/Users/user`, and
//! the root user's `/root` and `/var/root`), so a script under it is beyond
//! the workspace, a delete or a write there is what it is at any of them,
//! and what only reads it is still only known when it runs. The cases are in
//! `tests/cases/other_homes.cases`.

use crate::common;

#[test]
fn every_case_holds() {
    common::cases::check("other_homes");
}
