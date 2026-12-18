//! The words Git Bash and MSYS2 change before a Windows program sees them.

use crate::posix::{msys_drive, msys_switch};
use crate::unit::Arg;

/// How Git Bash and MSYS2 change the slashes of a word for a Windows program.
///
/// A word that is `//` and a name loses one `/`: `cmd //c` is `cmd /c`. The
/// walk reads that word as a switch, whatever the program is. It does so in
/// the words a brace list makes too.
///
/// A word written with one `/` is kept as it is. A Windows program reads it
/// both as a Cygwin option and as the path Git Bash hands it (see
/// [`crate::git_bash`]).
pub(super) struct MsysWords {
    /// Whether the line runs on Windows, where the words are changed.
    pub(super) on_windows: bool,
    /// The words written with one `/`, noted for the platform.
    pub(super) slashed: Vec<String>,
}

impl MsysWords {
    /// Returns the words not yet read of a line, on Windows when `on_windows`
    /// is set.
    pub(super) fn new(on_windows: bool) -> Self {
        MsysWords {
            on_windows,
            slashed: Vec::new(),
        }
    }

    /// Notes the words of `args` written with one `/`.
    ///
    /// On Windows, change each `//name` to its switch and each `//C:/x` to its
    /// drive path.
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
