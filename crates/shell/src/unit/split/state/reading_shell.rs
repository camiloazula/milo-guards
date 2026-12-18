//! What the walk knows of the shell whose commands it reads, to put back after
//! a script of another shell.

use crate::launch::ShellFamily;

/// What the walk knows of the shell whose commands it reads, to put back after
/// a script of another shell.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct ReadingShell {
    /// The shell whose commands are being read, when the grammar reads them
    /// as POSIX ones and they are csh's, tcsh's or fish's.
    ///
    /// Its `setenv` and `set -x` export a variable as `export` does.
    pub(in crate::unit) family: Option<ShellFamily>,
    /// Whether the commands being read are known to be another shell's than
    /// fish's (`bash -c`, `zsh -c`, csh, tcsh).
    ///
    /// Then fish's builtins and functions (`set -U`, `alias -s`, `abbr`) are
    /// not read in them.
    pub(in crate::unit) other: bool,
    /// Whether the commands being read are of a shell with no `time` word.
    ///
    /// These are dash's or ash's commands. They are also the second reading
    /// of a script handed to a `sh` (`sh -c`, the text `watch` hands to
    /// `sh -c`), which may be dash. There `time` is the program.
    pub(in crate::unit) plain: bool,
    /// Whether the script about to be read is the second reading of one a
    /// `sh` is given (see [`crate::launch`]): `time` in it is the program.
    pub(in crate::unit) plain_reading: bool,
}

impl ReadingShell {
    /// The shell whose commands are being read, when it is csh, tcsh or fish.
    pub(crate) fn family(self) -> Option<ShellFamily> {
        self.family
    }

    /// Whether the commands being read are fish's.
    pub(crate) fn is_fish(self) -> bool {
        self.family == Some(ShellFamily::Fish)
    }

    /// Whether the commands being read are known to be another shell's than
    /// fish's.
    pub(crate) fn is_known_not_fish(self) -> bool {
        self.other
    }

    /// Whether the commands being read are of a shell with no `time` word.
    pub(crate) fn has_no_time_word(self) -> bool {
        self.plain
    }

    /// Note that the next script a `sh` reads is the second reading of it.
    pub(crate) fn note_second_reading(&mut self) {
        self.plain_reading = true;
    }

    /// Whether the script about to be read is a second reading, which the
    /// script takes: the flag is off after.
    pub(crate) fn take_second_reading(&mut self) -> bool {
        std::mem::take(&mut self.plain_reading)
    }

    /// Read the commands of a shell named on the line: `family` when it is
    /// csh, tcsh or fish, and `None` for the others.
    pub(crate) fn read_named_shell(&mut self, family: Option<ShellFamily>) {
        self.family = family;
        self.other = family != Some(ShellFamily::Fish);
    }

    /// Read the commands of the user's own shell, which may be any.
    pub(crate) fn read_users_shell(&mut self) {
        self.family = None;
        self.other = false;
    }

    /// Note whether the commands being read are of a shell with no `time` word.
    pub(crate) fn set_no_time_word(&mut self, plain: bool) {
        self.plain = plain;
    }

    /// Put back what `outer` knew of the shell, after a script of another
    /// shell is read.
    ///
    /// The `plain_reading` flag is left as it is. It is taken by the next
    /// script a `sh` reads, wherever that is, not by this one's end.
    pub(crate) fn restore(&mut self, outer: Self) {
        self.family = outer.family;
        self.other = outer.other;
        self.plain = outer.plain;
    }

    /// Whether `$'…'` in the commands being read is an ANSI-C word.
    ///
    /// The escapes of such a word make its text (see
    /// [`crate::words::brace_expansion::ansi_word`]). It is one in bash and zsh. It
    /// is not in dash or ash, nor in csh, tcsh or fish, which read a `$'`
    /// otherwise.
    pub(crate) fn ansi_c_words(self) -> bool {
        self.family.is_none() && !self.plain
    }
}
