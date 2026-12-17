//! The words Git Bash and MSYS2 change before a Windows program sees them.

use crate::posix::{msys_drive, msys_switch};
use crate::unit::Arg;

/// The slashes a Windows program is handed by Git Bash and MSYS2.
///
/// A word that is `//` and a name goes to a Windows program with one `/`
/// off (`cmd //c` is `cmd /c`), read as the switch it is for every program,
/// in the words a brace list makes as in the line as written. A word
/// written with one `/` is kept, for a Windows program to be read both as
/// the option it is to Cygwin and as the path Git Bash hands it (see
/// [`crate::git_bash`]).
pub(super) struct MsysWords {
    pub(super) on_windows: bool,
    pub(super) slashed: Vec<String>,
}

impl MsysWords {
    pub(super) fn fix(&mut self, args: &mut [Arg]) {
        for arg in args.iter() {
            if let Some(text) = arg.known().filter(|text| crate::git_bash::slashed(text)) {
                self.slashed.push(text.to_string());
            }
        }
        if self.on_windows {
            for arg in args {
                if let Some(switch) = arg.known().and_then(msys_switch) {
                    *arg = Arg::Known(switch);
                } else if let Some(path) = arg.known().and_then(msys_drive) {
                    *arg = Arg::Known(path);
                }
            }
        }
    }
}
