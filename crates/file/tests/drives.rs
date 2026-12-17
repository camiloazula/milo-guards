//! How the machine spells another system's drives (`Paths::drive_mounts`).
//!
//! A read or a write through WSL's `/mnt/c` is judged where `C:\` lands. The
//! Windows home the caller names counts as a home directory. The cases are in
//! `tests/cases/drives.cases`.

use crate::common;

#[test]
fn a_path_through_a_drive_mount_is_judged_on_the_drive() {
    common::cases::check("drives");
}
