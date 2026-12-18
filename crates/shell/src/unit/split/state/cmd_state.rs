//! What the walk knows of cmd.
//!
//! It holds the drive cmd is on and whether command extensions are on.

use crate::arg::is_switch;
use crate::unit::cd_target::cmd_drive_switch;
use crate::unit::Split;
use crate::unit::{Arg, Unit};

/// What the walk knows of cmd.
///
/// It holds the drive cmd is on and whether command extensions are on.
#[derive(Debug, Default)]
pub(crate) struct CmdState {
    /// In cmd, the drive the line is on, in upper case.
    ///
    /// It is where the line started, then where a drive switch, `cd /d` or
    /// `pushd` took it. It is `None` when the line is on no drive, or the drive
    /// is dynamic.
    pub(in crate::unit) current: Option<char>,
    /// Whether `drive` is only a guess.
    ///
    /// The move that put the line there (`cd /d`, `pushd`, `D:`) may not have
    /// run.
    pub(in crate::unit) guess: bool,
    /// The drive the home directory is on.
    pub(in crate::unit) home: Option<char>,
    /// Whether the line may start a cmd that has command extensions off.
    ///
    /// An example is `cmd /e:off`. There the variables cmd defines itself are
    /// not defined.
    pub(in crate::unit) extensions_off: bool,
}

impl CmdState {
    /// Whether the line may start a cmd that has command extensions off.
    pub(in crate::unit) fn extensions_off(&self) -> bool {
        self.extensions_off
    }

    /// Returns where the cmd unit `unit`, which moves to `target`, takes the line.
    ///
    /// `None` when it leaves the line where it was. A `cd` or `chdir`
    /// without `/d` sets the working directory of the drive it names. It does
    /// not change the drive the line is on. So a path on another drive does
    /// not move the line. A `/d`, a `pushd` and a drive switch (`D:`) change
    /// the drive.
    ///
    /// A move to another drive may not have run (a branch, a failed
    /// `cd /d`). So the drive the line is then on is only a guess. When the
    /// drive is not known or only guessed, and the path names another drive,
    /// the path may or may not have moved the line. So the place is not
    /// known either.
    pub(in crate::unit::split) fn cmd_target(&mut self, unit: &Unit, target: Arg) -> Option<Arg> {
        if let Some(letter) = cmd_drive_switch(unit) {
            self.change_drive(Some(letter.to_ascii_uppercase()));
            return Some(target);
        }
        let key = unit.key().unwrap_or_default();
        match key.as_str() {
            "popd" => {
                self.change_drive(None);
                return Some(target);
            }
            "cd" | "chdir" | "pushd" => {}
            // `cd..`, `cd\`: no drive in the name.
            _ => return Some(target),
        }
        let Some(text) = target.known() else {
            // A dynamic path may carry `/d`.
            self.change_drive(None);
            return Some(target);
        };
        // `/dD:\x` written together is read by cmd as `/d` and a path.
        let glued = unit
            .args
            .iter()
            .filter_map(Arg::known)
            .any(glued_drive_switch);
        if glued {
            self.change_drive(None);
            return Some(Arg::Unknown(text.to_string()));
        }
        let switch = unit
            .args
            .first()
            .and_then(Arg::known)
            .is_some_and(|arg| arg.eq_ignore_ascii_case("/d"));
        let named = self.drive_named(text);
        if switch || key == "pushd" {
            // A network path is mapped to a drive letter the line does not
            // name.
            if text.starts_with(r"\\") || text.starts_with("//") {
                self.change_drive(None);
            } else if let DriveNamed::Named(there) = named {
                self.change_drive(there);
            }
            return Some(target);
        }
        match named {
            // Only the drive's own working directory is shown: nothing moves.
            DriveNamed::Named(Some(_)) if text.len() == 2 => None,
            DriveNamed::Unnamed => Some(target),
            DriveNamed::Named(there) if there.is_some() && there == self.current => Some(target),
            DriveNamed::Named(_) if self.current.is_some() && !self.guess => None,
            DriveNamed::Named(_) => Some(Arg::Unknown(text.to_string())),
        }
    }

    /// Returns the drive a path `text` names: its own letter, or home's for `~`.
    fn drive_named(&self, text: &str) -> DriveNamed {
        if let Some(letter) = crate::path::drive_of(text) {
            DriveNamed::Named(Some(letter))
        } else if text
            .strip_prefix('~')
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(['\\', '/']))
        {
            DriveNamed::Named(self.home)
        } else {
            DriveNamed::Unnamed
        }
    }

    /// Moves the line to the drive `to` (`None`: not known).
    ///
    /// It is surely there only when it surely was, and the move did not change
    /// the drive.
    pub(in crate::unit::split) fn change_drive(&mut self, to: Option<char>) {
        self.guess = !(to.is_some() && to == self.current && !self.guess);
        self.current = to;
    }
}

/// The drive a path names, by [`CmdState::drive_named`].
enum DriveNamed {
    /// It names none.
    Unnamed,
    /// It names this drive, `None` when the drive is not known.
    Named(Option<char>),
}

/// Whether `arg` is `/d` written together with a path (`/dD:\x`).
fn glued_drive_switch(arg: &str) -> bool {
    arg.get(..2)
        .is_some_and(|start| start.eq_ignore_ascii_case("/d"))
        && arg.len() > 2
        && !is_switch(arg)
}

/// What the rest of the crate may read and change of the group `cmd`.
impl Split {
    /// Whether the line may start a cmd that has command extensions off.
    pub(crate) fn cmd_extensions_off(&self) -> bool {
        self.cmd.extensions_off()
    }
}
