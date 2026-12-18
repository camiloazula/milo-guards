//! What the caller and the line say of the machine the line runs on.

use std::collections::HashSet;

/// What the caller and the line say of the machine the line runs on.
#[derive(Debug, Default)]
pub(crate) struct Platform {
    /// Whether the line runs on Windows: the working directory or the home is
    /// on a drive.
    pub(in crate::unit) windows: bool,
    /// Whether the caller names the root of Git Bash (`/`) or Cygwin
    /// (`/cygdrive`) as a mount of the drives.
    ///
    /// See [`crate::path::mounts_windows`]. It is only for the commands that
    /// run Windows programs and add findings, never for how a word is read.
    pub(in crate::unit) mounted: bool,
    /// Whether the line has a `start` that only a host that names the mount
    /// reads as cmd's.
    ///
    /// Without the mount it is a program the guard does not know. So what the
    /// line does is only known when it runs.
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
    pub(crate) fn on_windows(&self) -> bool {
        self.windows
    }

    /// Whether the caller names a root of Git Bash or Cygwin as a mount of
    /// the drives (see [`Platform::mounted`]).
    pub(crate) fn mounted(&self) -> bool {
        self.mounted
    }

    /// Note that the line has a `start` read as cmd's only because of the
    /// mount (see [`Platform::mounted_start`]).
    pub(crate) fn note_mounted_start(&mut self) {
        self.mounted_start = true;
    }

    /// Whether the line has a `start` read as cmd's only because of the mount.
    pub(crate) fn has_mounted_start(&self) -> bool {
        self.mounted_start
    }

    /// The words the line writes with one `/`, which Git Bash hands a Windows
    /// program as a path.
    pub(crate) fn slashed(&self) -> &HashSet<String> {
        &self.slashed
    }

    /// Note `words`, written with one `/`.
    pub(crate) fn note_slashed(&mut self, words: impl IntoIterator<Item = String>) {
        self.slashed.extend(words);
    }
}
