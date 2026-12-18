//! The word type every module shares: one argument as the program receives
//! it, and the readers of a list of them.
//!
//! It is the bottom layer of the crate. It names no other module, so
//! `words/`, `path/` and `programs/` can read words without the walks.
//!
//! - [`readers`]: a list's flags, the values of its options, its operands
//!   and its switches.
//! - [`option_spec`]: the one reader of a program's options.

mod option_spec;
mod readers;

pub(crate) use option_spec::{
    after_options, has_flag, option_values, OptionArgs, OptionSpec, OptionValue,
};
pub(crate) use readers::{
    could_be, dashed, flagged, has_switch, is_switch, long_named, may_be_option, may_split,
    operands, operands_clustered, operands_split, option_start, plain, shape, starts_as_option,
    switch_names, switch_value, unknown_attached, unknown_joined, unknown_start, unread_option,
    written_after, written_option, Flagged,
};

/// What stands for an expansion in a template.
///
/// It is a variable the guard cannot name. So a script read from the
/// template finds a value known only when it runs, where the expansion was.
pub(crate) const OPAQUE: &str = "$__v";

/// One argument as the program receives it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Arg {
    /// Its value is in the text: `target`, `~/x`, `"a b"`.
    Known(String),
    /// Only known when it runs (`$VAR`, `$(…)`, `%X%`): its source text.
    Unknown(String),
    /// A string known except for the expansions in it, which stand as they
    /// are written: `"rm -rf $d"` is the text `rm -rf $d` and `"$x"` is
    /// `$x`. Not a value, but its text can be read as a script, whose own
    /// grammar then finds what it expands.
    Template {
        /// The text, with each expansion as written.
        text: String,
        /// The argument as written, quotes and all.
        ///
        /// It is a boxed `str`, not a `String`, so that with `runs` an `Arg`
        /// stays the size of two strings. The walk of a deeply nested line holds
        /// many on the stack. A bigger one overflows it before the depth limit.
        source: Box<str>,
        /// Whether an expansion in it runs a command (`$(…)`, a backtick):
        /// it prints what it likes, where a variable stands for a value.
        runs: bool,
    },
    /// What the previous stage of its pipeline hands it: `xargs`, a
    /// cmdlet's pipeline input, `$_`.
    Input,
    /// PowerShell's `$null`, the null value: handed to a file parameter it is
    /// the null device, or no value at all. Its own form, since no quoted
    /// literal (`'$null'`, a file named that) is it; in cmd it is a file name,
    /// and in a POSIX shell the variable `null`.
    Null,
}

impl Arg {
    pub(crate) fn known(&self) -> Option<&str> {
        match self {
            Self::Known(text) => Some(text),
            Self::Unknown(_) | Self::Template { .. } | Self::Input | Self::Null => None,
        }
    }

    /// Whether the value is only known when it runs, however much of its
    /// text is readable.
    pub(crate) fn is_unknown(&self) -> bool {
        matches!(self, Self::Unknown(_) | Self::Template { .. })
    }

    /// The value, or the source text of what is only known when it runs.
    pub(crate) fn text(&self) -> &str {
        match self {
            Self::Known(text) | Self::Unknown(text) => text,
            Self::Template { source, .. } => source,
            Self::Input => "<input>",
            Self::Null => "$null",
        }
    }
}
