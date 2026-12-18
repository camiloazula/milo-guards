//! The flags the walk turns on as it goes, for the rest of the line.
//!
//! They are hidden commands, extended globbing, `autocd` and renamed builtins.

use crate::unit::cd_target::ZSH_BUILTINS;
use crate::unit::split::Split;
use crate::unit::Unit;
use crate::words::dotglob::DotglobOption;
use crate::Shell;

impl Split {
    /// Whether what comes next is read as zsh reads it with `extendedglob` on.
    ///
    /// They are when it is on. They are too when the line turns it on
    /// somewhere and this is a function body or a loop, which may run after.
    pub(crate) fn extended_glob(&self) -> bool {
        self.options.extended_glob(self.depth.bodies > 0)
    }

    /// Whether a one-word command that names a folder runs here as a `cd` to it.
    ///
    /// It does when `autocd` is on. It does too when the line turns it on
    /// somewhere and this is a function body, a loop, an alias or a trap,
    /// which may run after.
    pub(super) fn autocd_on(&self) -> bool {
        self.options.autocd.applies(self.depth.bodies > 0)
    }

    /// Whether zsh, with `autocd` on, may run `unit` as a `cd` to its program.
    ///
    /// It may when `unit` is a POSIX command of one word, written out, and:
    /// - nothing is in front of it but zsh's precommand modifiers that still
    ///   look the word up as a command (`noglob`, `nocorrect`, `-`, `time`;
    ///   `!` is not a wrapper);
    /// - it is not a builtin or a reserved word;
    /// - it is not a function or an alias the line defines, which run as
    ///   themselves.
    pub(super) fn runs_as_cd(&self, unit: &Unit) -> bool {
        unit.shell == Shell::Posix
            && unit.args.is_empty()
            && unit
                .wrappers
                .iter()
                .all(|wrapper| matches!(wrapper.as_str(), "noglob" | "nocorrect" | "-" | "time"))
            && unit.program.known().is_some_and(|program| {
                !program.is_empty()
                    && !ZSH_BUILTINS.contains(&program)
                    && !self.definitions.defines_function(program)
                    && !self.definitions.is_alias(program)
            })
    }

    /// Turns one option off, when the line is `certain` to run that in this
    /// shell.
    ///
    /// A pipeline stage runs in a subshell, and a branch may not run. So
    /// neither can be counted on to. The other shell's option stays.
    pub(crate) fn turn_dotglob_off(&mut self, flag: DotglobOption, certain: bool) {
        if certain && self.depth.branches == 0 {
            match flag {
                DotglobOption::Bash => self.options.dotglob_flags.bash = false,
                DotglobOption::Zsh => self.options.dotglob_flags.zsh = false,
            }
        }
    }

    /// Judges bodies with the option on, after the walk, if the line ever set it.
    ///
    /// A function body or a loop may run after the line has turned the option
    /// on. So what they hold is judged with it on.
    pub(crate) fn turn_dotglob_on_in_bodies(&mut self) {
        if !self.options.dotglob.ever {
            return;
        }
        for &at in &self.bodies.in_body {
            if let Some(unit) = self.output.units.get_mut(at) {
                unit.standing.dotglob = true;
            }
        }
        for &at in &self.bodies.write_in_body {
            if let Some(write) = self.output.writes.get_mut(at) {
                write.dotglob = true;
            }
        }
        for &at in &self.bodies.read_in_body {
            if let Some(read) = self.output.reads.get_mut(at) {
                read.dotglob = true;
            }
        }
    }
}
