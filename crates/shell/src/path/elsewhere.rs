//! Where a path lands on another machine, of which the guard knows nothing.
//!
//! No folder there is a workspace, and no path is protected. So only a
//! temporary file and the null device are clear.

use std::path::Path;

use milo_guards_core::{Paths, Place};

use super::{within, Machine, ShellResolver};
use crate::arg::{Arg, OPAQUE};
use crate::Shell;

/// The home folder taken for another machine's, which the line does not show.
const HOME: &str = "/home/remote";

/// The folders of another machine whose files are temporary.
const TEMPORARY: [&str; 2] = ["/tmp", "/var/tmp"];

impl ShellResolver {
    /// Returns a resolver for the paths of another machine.
    pub(crate) fn elsewhere() -> Self {
        let paths = Paths::new(HOME, HOME, Vec::<&str>::new());
        Self {
            machine: Machine::Another,
            ..Self::new(&paths)
        }
    }

    /// Returns how `place`, where `arg` lands from `dir`, counts on another machine.
    ///
    /// A place that is harmless here, or a disk, stays so only when the path is
    /// clear there. Otherwise it is a path outside any workspace.
    pub(super) fn counted_elsewhere(
        &self,
        place: Place,
        dir: Option<&Arg>,
        arg: &Arg,
        shell: Shell,
    ) -> Place {
        let harmless_or_disk = place.harmless() || place == Place::Disk;
        // A PowerShell session's variables are no files.
        if !harmless_or_disk || matches!(place, Place::Session(_)) || matches!(arg, Arg::Null) {
            return place;
        }
        if self.is_clear_elsewhere(&within(dir, arg, shell), shell) {
            place
        } else {
            Place::Outside
        }
    }

    /// Whether `arg`, joined to its folder, is clear on another machine.
    ///
    /// It is the null device, or a path strictly below a temporary folder. It
    /// must be written from `/`. A relative path and `~` are in folders the
    /// line does not show, however many `..` follow them.
    fn is_clear_elsewhere(&self, arg: &Arg, shell: Shell) -> bool {
        let Some(text) = arg.known() else {
            return false;
        };
        if text == "/dev/null" {
            return true;
        }
        if !text.starts_with('/') || text.contains(OPAQUE) {
            return false;
        }
        self.absolute(text, shell).is_some_and(|path| {
            TEMPORARY
                .iter()
                .any(|folder| path.starts_with(folder) && path != Path::new(folder))
        })
    }
}
