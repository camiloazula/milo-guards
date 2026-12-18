//! What the caller and the line say of the machine the line runs on.

use crate::unit::Split;
use std::collections::HashSet;

/// What the caller and the line say of the machine the line runs on.
#[derive(Debug, Default)]
pub(crate) struct Platform {
    /// Whether the line runs on Windows.
    ///
    /// It does when the working directory or the home is on a drive.
    pub(in crate::unit) windows: bool,
    /// Whether the caller names a Git Bash or Cygwin root as a drive mount.
    ///
    /// The root is `/` for Git Bash and `/cygdrive` for Cygwin.
    ///
    /// See [`crate::path::mounts_windows`]. It is only for the commands that
    /// run Windows programs and add findings, never for how a word is read.
    pub(in crate::unit) mounted: bool,
    /// Whether the line has a `start` that only a mount makes cmd's.
    ///
    /// Only a host that names the mount reads it as cmd's.
    ///
    /// Without the mount it is a program the guard does not know. So what the
    /// line does is dynamic.
    pub(in crate::unit) mounted_start: bool,
    /// The words the line writes with one `/`.
    ///
    /// Git Bash hands them to a Windows program as a path: `/d` is `D:/`, and
    /// `/etc` is a folder of Git. Cygwin hands them on as written, as an
    /// option or a path (see [`crate::git_bash`]). The words written `//`
    /// are not here, as they are options.
    pub(in crate::unit) slashed: HashSet<String>,
}

impl Platform {
    /// Whether the line runs on Windows (see [`Platform::windows`]).
    pub(in crate::unit) fn on_windows(&self) -> bool {
        self.windows
    }

    /// Whether the caller names a Git Bash or Cygwin root as a drive mount.
    ///
    /// See [`Platform::mounted`].
    pub(in crate::unit) fn mounted(&self) -> bool {
        self.mounted
    }

    /// Notes that the line has a `start` read as cmd's only because of the
    /// mount.
    ///
    /// See [`Platform::mounted_start`].
    pub(in crate::unit) fn note_mounted_start(&mut self) {
        self.mounted_start = true;
    }

    /// Whether the line has a `start` read as cmd's only because of the mount.
    pub(in crate::unit) fn has_mounted_start(&self) -> bool {
        self.mounted_start
    }

    /// Returns the words the line writes with one `/`.
    ///
    /// Git Bash hands such a word to a Windows program as a path.
    pub(in crate::unit) fn slashed(&self) -> &HashSet<String> {
        &self.slashed
    }

    /// Notes `words`, written with one `/`.
    pub(in crate::unit) fn note_slashed(&mut self, words: impl IntoIterator<Item = String>) {
        self.slashed.extend(words);
    }
}

/// What the rest of the crate may read and change of the group `platform`.
impl Split {
    /// Notes that the line has a `start` read as cmd's only because of the mount.
    pub(crate) fn note_mounted_start(&mut self) {
        self.platform.note_mounted_start();
    }

    /// Whether the caller names a root of Git Bash or Cygwin as a drive mount.
    pub(crate) fn drives_mounted(&self) -> bool {
        self.platform.mounted()
    }

    /// Whether the line has a `start` read as cmd's only because of the mount.
    pub(crate) fn has_mounted_start(&self) -> bool {
        self.platform.has_mounted_start()
    }

    /// Notes `words`, written with one `/`.
    pub(crate) fn note_slashed(&mut self, words: impl IntoIterator<Item = String>) {
        self.platform.note_slashed(words);
    }

    /// Whether the line runs on Windows (see [`Platform::windows`]).
    pub(crate) fn on_windows(&self) -> bool {
        self.platform.on_windows()
    }

    /// Returns the words the line writes with one `/`, which Git Bash turns into paths.
    pub(crate) fn slashed_words(&self) -> &HashSet<String> {
        self.platform.slashed()
    }
}
