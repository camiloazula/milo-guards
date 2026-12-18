//! The values a line gives the variables programs read, in a list the units
//! share.

use std::rc::Rc;

use super::known_names::{git_config_variable, SETTINGS_VARIABLES};
use super::pwd::written_from_pwd;
use super::ruby::matters_to_ruby;
use crate::unit::{Arg, Certainty};

/// What the lists of the variables a program reads held at one point.
///
/// The point is one of the walk (see `ProgramEnv::variables_mark`).
pub(crate) struct VariablesMark {
    pub(in crate::unit) variables: usize,
    pub(in crate::unit) overflow: RubyOverflow,
    pub(in crate::unit) node_options: usize,
    pub(in crate::unit) python_path: usize,
    pub(in crate::unit) zip: crate::programs::zip_env_options::ZipEnv,
}

/// Whether the line set more of the values Ruby's tools read than are noted.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RubyOverflow {
    /// More values of names in the case every machine reads.
    pub(crate) same_case: bool,
    /// More values of names in other cases.
    ///
    /// Only a machine that reads names in any case reads them.
    pub(crate) other_case: bool,
}

/// What a script run in this shell set (see `ProgramEnv::carry_since`).
#[derive(Debug, Default)]
pub(in crate::unit) struct Carried {
    /// Each value with its name and whether the line surely gave it.
    pub(in crate::unit) variables: Vec<(String, Arg, Certainty)>,
    /// Whether the script set more of the values Ruby's tools read than are
    /// noted ([`ArgumentVariables::ruby_overflow`]).
    pub(in crate::unit) overflow: RubyOverflow,
    pub(in crate::unit) node_options: Vec<Arg>,
    pub(in crate::unit) python_path: Vec<Arg>,
    pub(in crate::unit) zip: Option<crate::programs::zip_env_options::ZipEnv>,
}

impl Carried {
    pub(in crate::unit) fn is_empty(&self) -> bool {
        self.variables.is_empty()
            && self.node_options.is_empty()
            && self.python_path.is_empty()
            && self.zip.is_none()
            && self.overflow == RubyOverflow::default()
    }
}

/// The values the line gives the variables a program reads.
///
/// See [`read_as_arguments`](super::read_as_arguments). They are a list the
/// units share.
///
/// Each unit keeps the list as it was where the unit runs. The list is
/// persistent: a unit holds it by a pointer, and one more value shares what is
/// there. So a line that sets a variable at every command copies nothing:
/// `PAGER=a1; git log; PAGER=a2; git log; …`. A copy at each value made the
/// work grow with the square of the line.
#[derive(Debug, Clone, Default)]
pub(crate) struct ArgumentVariables(Option<Rc<ArgumentVariable>>);

/// One value of [`ArgumentVariables`], as its readers see it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct GivenValue<'a> {
    /// The variable's name.
    pub(crate) name: &'a String,
    /// The value the line gave it.
    pub(crate) value: &'a Arg,
    /// Whether the line surely gave the variable the value.
    pub(crate) sure: bool,
}

/// One value of [`ArgumentVariables`], with the values noted before it.
#[derive(Debug)]
struct ArgumentVariable {
    name: String,
    value: Arg,
    /// Whether the line surely gave the variable the value.
    ///
    /// It did not in a branch, a subshell, a function body or a loop, nor after
    /// `&&` or `||`, nor as a command's own (see `Depth::sure`). An append
    /// joins what a variable holds only when the line surely gave it something.
    sure: bool,
    /// How many values the list holds up to this one.
    len: usize,
    before: Option<Rc<ArgumentVariable>>,
    /// Whether the value is one Ruby's tools read for every program (see
    /// [`matters_to_ruby`]).
    ruby: bool,
    /// The nearest value before this one that Ruby's tools read.
    ///
    /// A reader of those follows these links only, not every value.
    ruby_before: Option<Rc<ArgumentVariable>>,
    /// Whether the value makes every program load a library first (see
    /// [`crate::launch::loads_library`]).
    library: bool,
    /// The nearest value before this one that loads a library.
    ///
    /// Asking for the library a program loads follows these links only. Reading
    /// every value was slow: on a line of assignments, each with a command
    /// after it, each command read every earlier value.
    library_before: Option<Rc<ArgumentVariable>>,
    /// The nearest value before this one of a [`SETTINGS_VARIABLES`] variable.
    ///
    /// Asking for the config a program reads follows these links only. Reading
    /// every value was slow: on a line of assignments, each with a `git` after
    /// it, each `git` read every earlier value.
    settings_before: Option<Rc<ArgumentVariable>>,
    /// The nearest value before this one of a command variable.
    ///
    /// That is a variable that names a command a program runs (see
    /// [`crate::launch::is_command_variable`]). Asking for those follows these
    /// links only.
    command_before: Option<Rc<ArgumentVariable>>,
    /// The nearest value before this one of a variable git reads config from
    /// (see [`git_config_variable`]).
    ///
    /// Asking for those follows these links only.
    git_config_before: Option<Rc<ArgumentVariable>>,
    /// Whether the line set more Ruby tool values than are noted one by one.
    ///
    /// These are values of the variables Ruby's tools read, up to this value
    /// ([`OVERFLOW_MAIN`], [`OVERFLOW_OTHER`]).
    overflow: u8,
}

/// A bit of an overflow mark.
///
/// The line set more values of the variables Ruby's tools read than are noted
/// one by one. This bit is for names in the case every machine reads.
pub(in crate::unit) const OVERFLOW_MAIN: u8 = 1;

/// The same bit for names in another case, which a Windows machine reads.
pub(in crate::unit) const OVERFLOW_OTHER: u8 = 2;

impl ArgumentVariable {
    /// Returns the value as its readers see it.
    fn given(&self) -> GivenValue<'_> {
        GivenValue {
            name: &self.name,
            value: &self.value,
            sure: self.sure,
        }
    }

    /// Whether the value is one of [`SETTINGS_VARIABLES`].
    fn is_settings(&self) -> bool {
        SETTINGS_VARIABLES.contains(&self.name.as_str())
    }

    /// Whether the value is of a variable that names a command a program
    /// runs.
    fn is_command(&self) -> bool {
        crate::launch::is_command_variable(&self.name)
    }

    /// Whether the value is of a variable git reads config from.
    fn is_git_config(&self) -> bool {
        git_config_variable(&self.name)
    }
}

impl Drop for ArgumentVariable {
    /// Drops the values before this one in a loop, never by recursion.
    ///
    /// The list may be as long as the line has assignments.
    fn drop(&mut self) {
        // Every chain is followed with a stack: a value is in each of them,
        // and a chain dropped by recursion is as deep as it is long.
        let mut stack: Vec<Rc<ArgumentVariable>> = Vec::new();
        let take = |value: &mut ArgumentVariable, stack: &mut Vec<Rc<ArgumentVariable>>| {
            stack.extend(
                [
                    value.before.take(),
                    value.ruby_before.take(),
                    value.library_before.take(),
                    value.settings_before.take(),
                    value.command_before.take(),
                    value.git_config_before.take(),
                ]
                .into_iter()
                .flatten(),
            );
        };
        take(self, &mut stack);
        while let Some(value) = stack.pop() {
            if let Ok(mut value) = Rc::try_unwrap(value) {
                take(&mut value, &mut stack);
            }
        }
    }
}

impl PartialEq for ArgumentVariables {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.newest_first().eq(other.newest_first())
    }
}

impl ArgumentVariables {
    /// Returns how many values the list holds.
    pub(crate) fn len(&self) -> usize {
        self.0.as_ref().map_or(0, |value| value.len)
    }

    /// Notes one more value, after the others.
    ///
    /// The `certainty` says whether the line surely gives it.
    pub(in crate::unit) fn push(&mut self, name: String, value: Arg, certainty: Certainty) {
        let sure = certainty.is_sure();
        let before = self.0.take();
        let len = before.as_ref().map_or(0, |value| value.len) + 1;
        let ruby_before = match &before {
            Some(last) if last.ruby => Some(Rc::clone(last)),
            Some(last) => last.ruby_before.clone(),
            None => None,
        };
        let library_before = match &before {
            Some(last) if last.library => Some(Rc::clone(last)),
            Some(last) => last.library_before.clone(),
            None => None,
        };
        let settings_before = match &before {
            Some(last) if last.is_settings() => Some(Rc::clone(last)),
            Some(last) => last.settings_before.clone(),
            None => None,
        };
        let command_before = match &before {
            Some(last) if last.is_command() => Some(Rc::clone(last)),
            Some(last) => last.command_before.clone(),
            None => None,
        };
        let git_config_before = match &before {
            Some(last) if last.is_git_config() => Some(Rc::clone(last)),
            Some(last) => last.git_config_before.clone(),
            None => None,
        };
        let overflow = before.as_ref().map_or(0, |value| value.overflow);
        self.0 = Some(Rc::new(ArgumentVariable {
            ruby: matters_to_ruby(&name),
            library: crate::launch::loads_library(&name, &value),
            name,
            value,
            sure,
            len,
            before,
            ruby_before,
            library_before,
            settings_before,
            command_before,
            git_config_before,
            overflow,
        }));
    }

    /// Marks that from here on the line set more Ruby tool values than are
    /// noted.
    ///
    /// These are values of the variables Ruby's tools read ([`OVERFLOW_MAIN`],
    /// [`OVERFLOW_OTHER`]).
    pub(in crate::unit) fn mark_ruby_overflow(&mut self, bits: u8) {
        self.push(String::new(), Arg::Known(String::new()), Certainty::Unsure);
        if let Some(last) = self.0.as_mut().and_then(Rc::get_mut) {
            last.overflow |= bits;
        }
    }

    /// Returns whether the line set more of the values Ruby's tools read than
    /// are noted.
    pub(crate) fn ruby_overflow(&self) -> RubyOverflow {
        let bits = self.0.as_ref().map_or(0, |value| value.overflow);
        RubyOverflow {
            same_case: bits & OVERFLOW_MAIN != 0,
            other_case: bits & OVERFLOW_OTHER != 0,
        }
    }

    /// Keeps the first `len` values.
    pub(in crate::unit) fn truncate(&mut self, len: usize) {
        while self.len() > len {
            self.0 = self.0.as_ref().and_then(|value| value.before.clone());
        }
    }

    /// Returns each value with its name, the last noted first.
    pub(crate) fn newest_first(&self) -> impl Iterator<Item = (&String, &Arg)> {
        self.newest_sure_first()
            .map(|given| (given.name, given.value))
    }

    /// Returns each value with its name and whether the line surely gave it.
    ///
    /// The last noted comes first.
    pub(crate) fn newest_sure_first(&self) -> impl Iterator<Item = GivenValue<'_>> {
        std::iter::successors(self.0.as_deref(), |value| value.before.as_deref())
            .map(ArgumentVariable::given)
    }

    /// Returns each value as [`Self::newest_sure_first`] gives it, with its overflow
    /// bits ([`OVERFLOW_MAIN`], [`OVERFLOW_OTHER`]).
    ///
    /// The bits say which classes of names the line set more of than are noted,
    /// up to this value. They are what a mark with no name stands for.
    pub(in crate::unit) fn newest_marked_first(&self) -> impl Iterator<Item = (&String, &Arg, u8)> {
        std::iter::successors(self.0.as_deref(), |value| value.before.as_deref())
            .map(|value| (&value.name, &value.value, value.overflow))
    }

    /// Returns the value the line last gave a variable that loads a library first.
    ///
    /// Such a variable makes a program load a library first. It is given if
    /// that value loads one (see [`crate::launch::loads_library`]).
    ///
    /// Only those values are followed, so the cost of asking is not the length
    /// of the list.
    pub(crate) fn loaded_library(&self) -> Option<&Arg> {
        let last = self.0.as_deref()?;
        let found = if last.library {
            last
        } else {
            last.library_before.as_deref()?
        };
        Some(&found.value)
    }

    /// Returns the values of the variables Ruby's tools read for every program.
    ///
    /// They are in the order the line gave them.
    ///
    /// Those are the loaders, `BUNDLE_GEMFILE` and `LOCATION`. A line notes at
    /// most [`MOST_RUBY_VALUES`](super::MOST_RUBY_VALUES) of them one by one.
    /// So the cost of asking is that, not the length of the list.
    pub(crate) fn ruby_values(&self) -> Vec<(&String, &Arg)> {
        let first = self.0.as_deref().and_then(|last| {
            if last.ruby {
                Some(last)
            } else {
                last.ruby_before.as_deref()
            }
        });
        let mut values: Vec<(&String, &Arg)> =
            std::iter::successors(first, |value| value.ruby_before.as_deref())
                .map(|value| (&value.name, &value.value))
                .collect();
        values.reverse();
        values
    }

    /// Returns the values of the variables that name a command a program runs.
    ///
    /// They come with their names, the last noted first (see
    /// [`crate::launch::is_command_variable`]).
    ///
    /// Only those values are followed, so the cost of asking is the values
    /// read, not the length of the list.
    pub(crate) fn commands_newest_first(&self) -> impl Iterator<Item = (&String, &Arg)> {
        let first = self.0.as_deref().and_then(|last| {
            if last.is_command() {
                Some(last)
            } else {
                last.command_before.as_deref()
            }
        });
        std::iter::successors(first, |value| value.command_before.as_deref())
            .map(|value| (&value.name, &value.value))
    }

    /// Returns the values of the variables git reads config from, newest sure
    /// first (see [`git_config_variable`]).
    ///
    /// Only those values are followed.
    pub(crate) fn git_config_newest_sure_first(&self) -> impl Iterator<Item = GivenValue<'_>> {
        let first = self.0.as_deref().and_then(|last| {
            if last.is_git_config() {
                Some(last)
            } else {
                last.git_config_before.as_deref()
            }
        });
        std::iter::successors(first, |value| value.git_config_before.as_deref())
            .map(ArgumentVariable::given)
    }

    /// Returns the last `most` values of [`SETTINGS_VARIABLES`], in the order given.
    ///
    /// It also says whether there were more. The order is the one the line gave
    /// them in.
    ///
    /// The cost of asking is `most`, not the length of the list.
    pub(crate) fn settings_values(&self, most: usize) -> (Vec<(&String, &Arg)>, bool) {
        let first = self.0.as_deref().and_then(|last| {
            if last.is_settings() {
                Some(last)
            } else {
                last.settings_before.as_deref()
            }
        });
        let mut values: Vec<(&String, &Arg)> =
            std::iter::successors(first, |value| value.settings_before.as_deref())
                .take(most.saturating_add(1))
                .map(|value| (&value.name, &value.value))
                .collect();
        let over = values.len() > most;
        values.truncate(most);
        values.reverse();
        (values, over)
    }

    /// Returns each value with its name, in the order the line gave them.
    pub(crate) fn iter(&self) -> std::vec::IntoIter<(&String, &Arg)> {
        let mut values: Vec<(&String, &Arg)> = self.newest_first().collect();
        values.reverse();
        values.into_iter()
    }
}

/// Whether the readers of a variable's values count `value` whole.
///
/// Such a value is dynamic, and so is any other value of its name. A value
/// written from the command's folder is not one: it is a place the readers
/// judge. A value after it is another value, not one more of the same.
pub(in crate::unit) fn unread(value: &Arg) -> bool {
    value.known().is_none()
        && !matches!(value, Arg::Template { text, source, runs: false }
            if written_from_pwd(text, source))
}
