//! The settings of the machine on macOS and Linux.
//!
//! These are `system_settings`: security switches, the firewall, the services
//! the system runs, Time Machine backups and machine-wide preferences. These
//! are not: reading a setting, a user's own services, and an application's own
//! preferences.
//!
//! The lines and their answers are in `tests/cases/system_settings.cases`.
//! There is one section per tool, then the reason a prompt can show.

use crate::common;

#[test]
fn every_case_holds() {
    common::cases::check("system_settings");
}
