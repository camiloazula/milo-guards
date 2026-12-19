//! The rule about a program run as root or administrator.
//!
//! The programs are `sudo`, `runas` and the other elevators.

use super::Checker;
use crate::unit::{Arg, Unit};
use crate::{Rule, Shell};

/// Programs that run what they wrap as root or administrator.
const ELEVATORS: [&str; 12] = [
    "sudo",
    "sudoedit",
    "doas",
    "su",
    "pkexec",
    "gsudo",
    "runas",
    "run0",
    "systemd-run",
    "psexec",
    "psexec64",
    "paexec",
];

impl Checker<'_> {
    /// Judges a unit run as root or administrator, by its program or a wrapper.
    pub(super) fn judge_elevated(&mut self, unit: &Unit, key: &str) {
        let elevator = unit
            .wrappers
            .iter()
            .map(String::as_str)
            .chain(std::iter::once(key))
            .find(|name| ELEVATORS.contains(name));
        if let Some(elevator) = elevator {
            let administrator = unit.shell != Shell::Posix
                || matches!(
                    elevator,
                    "runas" | "gsudo" | "psexec" | "psexec64" | "paexec"
                );
            let reason = if administrator {
                "runs as administrator"
            } else {
                "runs as root"
            };
            self.add_finding(
                Rule::Elevated,
                reason,
                Some(&Arg::Known(elevator.to_string())),
            );
        }
    }
}
