//! The values a line gives the variables programs read, in a list the units
//! share.

use std::rc::Rc;

use super::known_names::{git_config_variable, SETTINGS_VARIABLES};
use super::pwd::written_from_pwd;
use super::ruby::matters_to_ruby;
use crate::unit::Arg;

/// What the lists of the variables a program reads held at a point of the
/// walk (see `ProgramEnv::variables_mark`).
pub(crate) struct VariablesMark {
    pub(in crate::unit) variables: usize,
    pub(in crate::unit) overflow: (bool, bool),
    pub(in crate::unit) node_options: usize,
    pub(in crate::unit) python_path: usize,
    pub(in crate::unit) zip: crate::zip_env_options::ZipEnv,
}

/// What a script that runs in this shell set (see `ProgramEnv::carry_since`).
#[derive(Debug, Default)]
pub(in crate::unit) struct Carried {
    /// Each value with whether the line surely gave it.
    pub(in crate::unit) variables: Vec<(String, Arg, bool)>,
    /// Whether the script set more of the values Ruby's tools read than are
    /// noted ([`Noted::ruby_overflow`]).
    pub(in crate::unit) overflow: (bool, bool),
    pub(in crate::unit) node_options: Vec<Arg>,
    pub(in crate::unit) python_path: Vec<Arg>,
    pub(in crate::unit) zip: Option<crate::zip_env_options::ZipEnv>,
}

impl Carried {
    pub(in crate::unit) fn is_empty(&self) -> bool {
        self.variables.is_empty()
            && self.node_options.is_empty()
            && self.python_path.is_empty()
            && self.zip.is_none()
            && self.overflow == (false, false)
    }
}

/// The values the line gives the variables a program reads (see
/// [`read_as_arguments`]), as a list each unit keeps as it was where the
/// unit runs. It is persistent: a unit holds the list by a pointer, and
/// noting one more value shares what is there, so a line that sets a
/// variable at every command (`PAGER=a1; git log; PAGER=a2; git log; …`)
/// copies nothing, where a copy at each value made the work grow with the
/// square of the line.
#[derive(Debug, Clone, Default)]
pub(crate) struct Noted(Option<Rc<NotedValue>>);

/// One value of [`Noted`], with the ones noted before it.
#[derive(Debug)]
struct NotedValue {
    name: String,
    value: Arg,
    /// Whether the line surely gave the variable the value: not in a branch,
    /// a subshell, a function body, a loop or after `&&` or `||`, and not as
    /// a command's own (see `Depth::sure`). An append joins what a variable
    /// holds only when the line surely gave it something to hold.
    sure: bool,
    /// How many values the list holds up to this one.
    len: usize,
    before: Option<Rc<NotedValue>>,
    /// Whether the value is one Ruby's tools read for every program (see
    /// [`matters_to_ruby`]).
    ruby: bool,
    /// The nearest value before this one that is (so a reader of those only
    /// follows them, and is no read of every value).
    ruby_before: Option<Rc<NotedValue>>,
    /// Whether the value makes every program load a library first (see
    /// [`crate::launch::loads_library`]).
    library: bool,
    /// The nearest value before this one that does, so asking for the library
    /// a program loads follows those only, and is no read of every value: a
    /// line of assignments with a command after each asked once for each of
    /// them, and read all that came before.
    library_before: Option<Rc<NotedValue>>,
    /// The nearest value before this one that is, so asking for the config a
    /// program reads follows those only, and is no read of every value: a line
    /// of assignments with a `git` after each asked once for each of them, and
    /// read all that came before.
    settings_before: Option<Rc<NotedValue>>,
    /// The nearest value before this one of a variable that names a command
    /// a program runs (see [`crate::launch::is_command_variable`]), so asking
    /// for those follows them only.
    command_before: Option<Rc<NotedValue>>,
    /// The nearest value before this one of a variable git reads config
    /// from (see [`git_config_variable`]), so asking for those follows them
    /// only.
    git_config_before: Option<Rc<NotedValue>>,
    /// Whether the line set more of those than are noted one by one, up to
    /// this value ([`OVERFLOW_MAIN`], [`OVERFLOW_OTHER`]).
    overflow: u8,
}

/// The line set more values of the variables Ruby's tools read, in the case
/// their names are read in on every machine, than are noted one by one.
pub(in crate::unit) const OVERFLOW_MAIN: u8 = 1;

/// The same for the names in another case, which a Windows machine reads.
pub(in crate::unit) const OVERFLOW_OTHER: u8 = 2;

impl NotedValue {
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

impl Drop for NotedValue {
    /// Drop the values before this one in a loop, never by recursion: the
    /// list may be as long as a line has assignments.
    fn drop(&mut self) {
        // Every chain is followed with a stack: a value is in each of them,
        // and a chain dropped by recursion is as deep as it is long.
        let mut stack: Vec<Rc<NotedValue>> = Vec::new();
        let take = |value: &mut NotedValue, stack: &mut Vec<Rc<NotedValue>>| {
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

impl PartialEq for Noted {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.newest_first().eq(other.newest_first())
    }
}

impl Noted {
    /// How many values the list holds.
    pub(crate) fn len(&self) -> usize {
        self.0.as_ref().map_or(0, |value| value.len)
    }

    /// Note one more value, after the others; whether the line `sure`ly
    /// gives it.
    pub(in crate::unit) fn push(&mut self, name: String, value: Arg, sure: bool) {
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
        self.0 = Some(Rc::new(NotedValue {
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

    /// Mark that the line set more of the values Ruby's tools read than are
    /// noted ([`OVERFLOW_MAIN`], [`OVERFLOW_OTHER`]), from here on.
    pub(in crate::unit) fn mark_ruby_overflow(&mut self, bits: u8) {
        self.push(String::new(), Arg::Known(String::new()), false);
        if let Some(last) = self.0.as_mut().and_then(Rc::get_mut) {
            last.overflow |= bits;
        }
    }

    /// Whether the line set more of the values Ruby's tools read than are
    /// noted, in the names read on every machine, and in the other cases.
    pub(crate) fn ruby_overflow(&self) -> (bool, bool) {
        let bits = self.0.as_ref().map_or(0, |value| value.overflow);
        (bits & OVERFLOW_MAIN != 0, bits & OVERFLOW_OTHER != 0)
    }

    /// Keep the first `len` values.
    pub(in crate::unit) fn truncate(&mut self, len: usize) {
        while self.len() > len {
            self.0 = self.0.as_ref().and_then(|value| value.before.clone());
        }
    }

    /// Each value with its name, the last noted first.
    pub(crate) fn newest_first(&self) -> impl Iterator<Item = (&String, &Arg)> {
        self.newest_sure_first()
            .map(|(name, value, _)| (name, value))
    }

    /// Each value with its name and whether the line surely gave it, the
    /// last noted first.
    pub(crate) fn newest_sure_first(&self) -> impl Iterator<Item = (&String, &Arg, bool)> {
        std::iter::successors(self.0.as_deref(), |value| value.before.as_deref())
            .map(|value| (&value.name, &value.value, value.sure))
    }

    /// Each value as [`Self::newest_sure_first`] gives it, with the classes of
    /// names the line set more of than are noted up to it ([`OVERFLOW_MAIN`],
    /// [`OVERFLOW_OTHER`]): what a mark with no name stands for.
    pub(in crate::unit) fn newest_marked_first(&self) -> impl Iterator<Item = (&String, &Arg, u8)> {
        std::iter::successors(self.0.as_deref(), |value| value.before.as_deref())
            .map(|value| (&value.name, &value.value, value.overflow))
    }

    /// The value the line last gave one of the variables that make a program
    /// load a library first, and that loads one (see
    /// [`crate::launch::loads_library`]): found by following those values
    /// only, so the cost of asking is not the length of the list.
    pub(crate) fn loaded_library(&self) -> Option<&Arg> {
        let last = self.0.as_deref()?;
        let found = if last.library {
            last
        } else {
            last.library_before.as_deref()?
        };
        Some(&found.value)
    }

    /// The values of the variables Ruby's tools read for every program (the
    /// loaders, `BUNDLE_GEMFILE`, `LOCATION`), in the order the line gave
    /// them: at most as many as a line may note one by one
    /// ([`MOST_RUBY_VALUES`]), so the cost of asking is that, not the length
    /// of the list.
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

    /// The values of the variables that name a command a program runs (see
    /// [`crate::launch::is_command_variable`]), with their names, the last
    /// noted first: found by following those values only, so the cost of
    /// asking is the values read, not the length of the list.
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

    /// The values of the variables git reads config from (see
    /// [`git_config_variable`]), as [`Self::newest_sure_first`] gives them:
    /// found by following those values only.
    pub(crate) fn git_config_newest_sure_first(
        &self,
    ) -> impl Iterator<Item = (&String, &Arg, bool)> {
        let first = self.0.as_deref().and_then(|last| {
            if last.is_git_config() {
                Some(last)
            } else {
                last.git_config_before.as_deref()
            }
        });
        std::iter::successors(first, |value| value.git_config_before.as_deref())
            .map(|value| (&value.name, &value.value, value.sure))
    }

    /// The values of [`SETTINGS_VARIABLES`], in the order the line gave them,
    /// and whether there were more than `most`: the `most` last given, so the
    /// cost of asking is that, not the length of the list.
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

    /// Each value with its name, in the order the line gave them.
    pub(crate) fn iter(&self) -> std::vec::IntoIter<(&String, &Arg)> {
        let mut values: Vec<(&String, &Arg)> = self.newest_first().collect();
        values.reverse();
        values.into_iter()
    }
}

/// Whether `value` is one the readers of a variable's values count whole: it
/// is only known when it runs, and so is any other of its name. A value
/// written from the command's folder is a place the readers judge, so one that
/// follows it is another value, not one more of the same.
pub(in crate::unit) fn unread(value: &Arg) -> bool {
    value.known().is_none()
        && !matches!(value, Arg::Template { text, source, runs: false }
            if written_from_pwd(text, source))
}
