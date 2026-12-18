//! The options of the shell reading the line that change what a word reaches.
//!
//! They are `dotglob`, `extendedglob`, `autocd` and `cdablevars`.

use crate::unit::walk_types::DotglobFlags;
use crate::unit::Split;
use crate::words::dotglob::DotglobOption;

/// The options of the shell reading the line that change what a word reaches.
#[derive(Debug, Default)]
pub(crate) struct ShellOptions {
    /// What the line did with the option that lets a wildcard match a
    /// leading dot.
    pub(in crate::unit) dotglob: DotglobUse,
    /// What the line did with zsh's `extendedglob`.
    pub(in crate::unit) extended: ExtendedGlob,
    /// What the line did with `autocd`.
    pub(in crate::unit) autocd: Autocd,
    /// Whether the shell has turned on an option letting a wildcard match a
    /// dot.
    ///
    /// The option is bash's or zsh's, and the dot is a leading one.
    ///
    /// Once on, it stays on. A subshell or a script in a process of its own
    /// gives it back as it was. Only a certain off switch turns it off.
    pub(in crate::unit) dotglob_flags: DotglobFlags,
    /// Whether the line may have turned on bash's `cdable_vars` or zsh's `cdablevars`.
    ///
    /// A `cd` to a name that is not a folder then goes to the folder the
    /// variable of that name holds. Like a `cd` by `CDPATH`, it goes to a
    /// dynamic place (see [`by_cdpath`]).
    pub(in crate::unit) cdable: bool,
}

/// What the line did with the option that lets a wildcard match a leading dot.
#[derive(Debug, Default)]
pub(crate) struct DotglobUse {
    /// Whether the command being added hands the option to a shell it starts.
    ///
    /// It does not then hand it to itself: `GLOBIGNORE=x bash -c '…'`. The
    /// shell that expands the command's own wildcards has run them before it
    /// applies.
    pub(in crate::unit) scoped: bool,
    /// Whether the line ever turned the option on, even if it turned it off
    /// again.
    ///
    /// It counts in this shell or in a script it ran.
    pub(in crate::unit) ever: bool,
    /// Whether the command being added has a word with zsh's `(D)` glob
    /// qualifier.
    ///
    /// The qualifier lets that command's wildcards match a leading dot without
    /// any option on: `rm -rf *git(D)`. It belongs to the command alone, so it
    /// is not part of [`ShellOptions::dotglob_flags`].
    pub(in crate::unit) qualified: bool,
}

/// What the line did with zsh's `extendedglob`.
#[derive(Debug, Default)]
pub(crate) struct ExtendedGlob {
    /// Whether the line ever turned zsh's `extendedglob` on, even if then off.
    ///
    /// It counts in this shell or in a script it ran, even if it turned it off
    /// again.
    pub(in crate::unit) ever: bool,
    /// Whether the line is read a second time for `extendedglob`.
    ///
    /// It is read again when the line turns `extendedglob` on and has a
    /// function body or a loop, which may run after that. What they hold is
    /// read with it on (see [`split`]).
    pub(in crate::unit) bodies: bool,
}

/// What the line did with `autocd`.
#[derive(Debug, Default)]
pub(crate) struct Autocd {
    /// Whether the line may have turned on zsh's `autocd`.
    ///
    /// Then a command of one word may run as a `cd` (`/etc`, `..`, `src`). The
    /// word is no builtin, and no function or alias the line defines. It runs
    /// as a `cd` to it when it names a folder, and as itself when it does not.
    /// So it is read as a plain `cd` that may fail (see [`Unit::autocd`]).
    ///
    /// zsh reads the option only from commands it reads on its input. Bash
    /// (`shopt -s autocd`) reads it only in an interactive shell, which may
    /// be how the line is given. Turning it off is not read, so once on it
    /// stays on.
    pub(crate) on: bool,
    /// Whether the line ever turned `autocd` on.
    ///
    /// It counts in this shell or in a script it ran (see
    /// [`Self::turn_autocd_on`]).
    pub(in crate::unit) ever: bool,
    /// Whether the line is read a second time for `autocd`.
    ///
    /// It is read again when the line turns `autocd` on and has a function
    /// body, a loop, an alias or a trap, which may run after that. What they
    /// hold is read with it on (see [`split`]).
    pub(in crate::unit) bodies: bool,
}

impl Autocd {
    /// Turns `autocd` on for the rest of the shell, and notes the line did.
    pub(in crate::unit) fn turn_on(&mut self) {
        self.on = true;
        self.ever = true;
    }

    /// Whether a command of one word that names a folder runs as a `cd`.
    ///
    /// It does when `autocd` is on. It does too when the line turns it on
    /// somewhere and the command is in a body (`in_body`), which may run
    /// after.
    pub(in crate::unit) fn applies(&self, in_body: bool) -> bool {
        self.on || (self.bodies && in_body)
    }
}

impl ShellOptions {
    /// Whether what comes next is read as zsh reads it with `extendedglob` on.
    ///
    /// They are when it is on. They are too when the line turns it on
    /// somewhere and the words are in a body (`in_body`), which may run after.
    pub(in crate::unit) fn extended_glob(&self, in_body: bool) -> bool {
        self.dotglob_flags.extended || (self.extended.bodies && in_body)
    }

    /// Whether a wildcard in what comes next may match a leading dot.
    pub(in crate::unit) fn dotglob_on(&self) -> bool {
        self.dotglob_flags.any() || self.dotglob.qualified
    }

    /// Notes that the command being added has a word with a `(D)` glob qualifier.
    ///
    /// It tells what it was, for the caller to put back after the command.
    ///
    /// A command that is read while another is being added keeps the outer
    /// one's qualifier. Such a command comes from the words of `eval`,
    /// `watch` or `trap` turned into a script. The shell expands the
    /// pattern, with the qualifier, before it passes on what it matched. So a
    /// script that is made of those names reads them as hidden ones too.
    pub(in crate::unit) fn qualify(&mut self, on: bool) -> bool {
        let before = self.dotglob.qualified;
        self.dotglob.qualified = on || before;
        before
    }

    /// Puts back what [`Self::qualify`] said, once the command is added.
    pub(in crate::unit) fn restore_qualified(&mut self, before: bool) {
        self.dotglob.qualified = before;
    }

    /// Whether the command being added hands the option to a shell it
    /// starts.
    pub(in crate::unit) fn is_dotglob_handed_on(&self) -> bool {
        self.dotglob.scoped
    }

    /// Returns the options as the shell has them, to put back afterwards.
    ///
    /// They are put back after a subshell or a script in a process of its
    /// own, whose change must not reach the rest of the line.
    pub(in crate::unit) fn dotglob_flags(&self) -> DotglobFlags {
        self.dotglob_flags
    }

    pub(in crate::unit) fn restore_dotglob_flags(&mut self, dotglob: DotglobFlags) {
        self.dotglob_flags = dotglob;
    }

    /// Turns the option of `flag` on for the rest of the shell.
    pub(in crate::unit::split) fn turn_flag_on(&mut self, flag: DotglobOption) {
        match flag {
            DotglobOption::Bash => self.dotglob_flags.bash = true,
            DotglobOption::Zsh => self.dotglob_flags.zsh = true,
        }
        self.dotglob.ever = true;
    }

    /// Turns bash's option on for the rest of the shell: `GLOBIGNORE`,
    /// `BASHOPTS`.
    pub(in crate::unit) fn turn_bash_dotglob_on(&mut self) {
        self.turn_flag_on(DotglobOption::Bash);
    }

    /// Turns the option on for a script started with it.
    ///
    /// That script is not this shell's own. The shell is not known, and a
    /// function body the line exports may run in it, so both flags go on.
    pub(in crate::unit) fn turn_dotglob_on_for_script(&mut self) {
        self.dotglob_flags = self.dotglob_flags.or(DotglobFlags::ON);
        self.dotglob.ever = true;
    }

    /// Turns zsh's `extendedglob` on for the rest of the shell, or for a script.
    ///
    /// The script is one started with it (`zsh -o extendedglob -c '…'`).
    pub(in crate::unit) fn extend_glob(&mut self) {
        self.dotglob_flags.extended = true;
        self.extended.ever = true;
    }

    /// Turns `autocd` on for the rest of the shell (see [`Autocd::on`]).
    pub(in crate::unit) fn turn_autocd_on(&mut self) {
        self.autocd.turn_on();
    }

    /// Whether `autocd` is on.
    ///
    /// It is put back with [`Self::back_to_autocd`] after a script that may
    /// turn it on.
    pub(in crate::unit) fn autocd_on(&self) -> bool {
        self.autocd.on
    }

    /// Puts `autocd` back as [`Self::autocd_on`] said it was.
    pub(in crate::unit) fn back_to_autocd(&mut self, on: bool) {
        self.autocd.on = on;
    }

    /// Notes that a function the line defines runs with the option on.
    ///
    /// A `GLOBIGNORE=x f` in front of its call does this.
    pub(in crate::unit) fn turn_dotglob_on_in_functions(&mut self) {
        self.dotglob.ever = true;
    }

    /// Whether the command being added hands the option on, for
    /// [`Self::restore_dotglob_handed_on`] to put back.
    pub(in crate::unit) fn dotglob_handed_on(&self) -> bool {
        self.dotglob.scoped
    }

    /// Notes that the command being added passes the option on.
    pub(in crate::unit) fn hand_dotglob_on(&mut self) {
        self.dotglob.scoped = true;
    }

    /// Notes that the command being added passes the option on when `on`.
    ///
    /// It tells what it was, for [`Self::restore_dotglob_handed_on`] to put back.
    pub(in crate::unit) fn hand_dotglob_on_when(&mut self, on: bool) -> bool {
        let outer = self.dotglob.scoped;
        self.dotglob.scoped |= on;
        outer
    }

    pub(in crate::unit) fn restore_dotglob_handed_on(&mut self, outer: bool) {
        self.dotglob.scoped = outer;
    }
}

/// What the rest of the crate may read and change of the group `options`.
impl Split {
    /// Whether `autocd` is on, to put back with [`Split::back_to_autocd`].
    pub(crate) fn autocd_setting(&self) -> bool {
        self.options.autocd_on()
    }

    /// Puts `autocd` back as [`Split::autocd_setting`] said it was.
    pub(crate) fn back_to_autocd(&mut self, on: bool) {
        self.options.back_to_autocd(on);
    }

    /// Whether the command being added passes dotglob on, for [`Split::unscope_dotglob`].
    pub(crate) fn dotglob_scope(&self) -> bool {
        self.options.dotglob_handed_on()
    }

    /// Returns the dotglob options as the shell has them, to put back afterwards.
    pub(crate) fn dotglob_snapshot(&self) -> DotglobFlags {
        self.options.dotglob_flags()
    }

    /// Notes that the command being added passes dotglob on.
    pub(crate) fn hand_dotglob_on(&mut self) {
        self.options.hand_dotglob_on();
    }

    /// Whether the command being added hands dotglob to a shell it starts.
    pub(crate) fn is_dotglob_scoped(&self) -> bool {
        self.options.is_dotglob_handed_on()
    }

    /// Notes that the command being added has a `(D)` glob qualifier.
    ///
    /// It gives back the old value.
    pub(crate) fn qualify_dotglob(&mut self, on: bool) -> bool {
        self.options.qualify(on)
    }

    /// Puts back the dotglob options [`Split::dotglob_snapshot`] gave.
    pub(crate) fn restore_dotglob(&mut self, dotglob: DotglobFlags) {
        self.options.restore_dotglob_flags(dotglob);
    }

    /// Puts back what [`Split::qualify_dotglob`] said, once the command is added.
    pub(crate) fn restore_dotglob_qualified(&mut self, before: bool) {
        self.options.restore_qualified(before);
    }

    /// Notes that the command being added passes dotglob on when `on`.
    ///
    /// It gives back the old value.
    pub(crate) fn scope_dotglob(&mut self, on: bool) -> bool {
        self.options.hand_dotglob_on_when(on)
    }

    /// Turns `autocd` on for the rest of the shell (see [`Autocd::on`]).
    pub(crate) fn turn_autocd_on(&mut self) {
        self.options.turn_autocd_on();
    }

    /// Turns bash's option on for the rest of the shell: `GLOBIGNORE`, `BASHOPTS`.
    pub(crate) fn turn_dotglob_on(&mut self) {
        self.options.turn_bash_dotglob_on();
    }

    /// Turns dotglob on for a script started with it, not for this shell.
    pub(crate) fn turn_dotglob_on_for_script(&mut self) {
        self.options.turn_dotglob_on_for_script();
    }

    /// Notes that a function the line defines runs with dotglob on.
    pub(crate) fn turn_dotglob_on_in_functions(&mut self) {
        self.options.turn_dotglob_on_in_functions();
    }

    /// Turns zsh's `extendedglob` on for the rest of the shell.
    pub(crate) fn turn_extended_glob_on(&mut self) {
        self.options.extend_glob();
    }

    /// Puts back what [`Split::scope_dotglob`] gave back.
    pub(crate) fn unscope_dotglob(&mut self, outer: bool) {
        self.options.restore_dotglob_handed_on(outer);
    }
}
