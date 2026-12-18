//! What the walk notes of variables.
//!
//! It notes assigning, appending, locking and forgetting them, and carrying
//! them out of a branch. It also notes the `BASH_ENV` files the line sets, and
//! whether a program's environment may differ from the one the line shows.

use std::collections::HashSet;

use crate::programs::zip_env_options::Names;
use crate::shell_startup::Startup;
use crate::unit::split::{Notice, Split};
use crate::unit::variables::{
    argument_variable, holds_command_line, literal_settings_tilde, matters_to_ruby, names_one_path,
    read_as_arguments, unread, GivenValue, RubyOverflow, MOST_JOINED, MOST_OTHER_BYTES,
    OVERFLOW_MAIN, OVERFLOW_OTHER, SCANNED_PER_VALUE,
};
use crate::unit::Arg;
use crate::unit::Certainty;
use crate::{shell_startup, Rule};

impl Split {
    /// Notes the value `value` the line gives the variable `name`, one of
    /// [`read_as_arguments`]'s.
    ///
    /// The list is shared with every unit that holds it, and noting one more
    /// shares the rest (see
    /// [`ArgumentVariables`](crate::unit::ArgumentVariables)). The same value
    /// given again right after (`export PAGER=cat` repeated) adds nothing. Nor
    /// does a dynamic value, after the last one of the name was too (`Set-Item
    /// Env:$n x` repeated). The readers count every value, so another adds
    /// nothing.
    pub(crate) fn note_argument_variable(&mut self, name: String, value: Arg) {
        let certainty = Certainty::of(self.depth.sure());
        self.note_argument_variable_as(name, value, certainty);
    }

    /// Notes a value as [`Self::note_argument_variable`] does, with how sure
    /// the line is to give it.
    ///
    /// The `certainty` tells whether the line surely gives the value (see
    /// `Depth::sure`).
    ///
    /// A value a command is handed for itself is not sure. It is not what the
    /// variable holds after the command.
    pub(crate) fn note_argument_variable_as(
        &mut self,
        name: String,
        value: Arg,
        certainty: Certainty,
    ) {
        let sure = certainty.is_sure();
        // The variables Ruby loads code through, and the project's file, are
        // read for every unit that follows. Past a count of them set on one
        // line, the next ones are a dynamic value. Such a value is `unknown`
        // for them, and adds nothing after itself.
        if matters_to_ruby(&name) && self.program_env.note_ruby_value(&name, &value) {
            return;
        }
        // The same value again adds nothing, unless it is the first time the
        // line surely gives it.
        if self
            .program_env
            .argument_variables
            .newest_sure_first()
            .next()
            .is_some_and(|last| *last.name == name && *last.value == value && (last.sure || !sure))
        {
            return;
        }
        if unread(&value)
            && self
                .program_env
                .argument_variables
                .newest_sure_first()
                .find(|given| *given.name == name)
                .is_some_and(|last| unread(last.value) && (last.sure || !sure))
        {
            return;
        }
        self.program_env
            .argument_variables
            .push(name, value, certainty);
        self.work.scan_credit = self.work.scan_credit.saturating_add(SCANNED_PER_VALUE);
    }

    /// Notes the value `value` the line gives the variable `name`.
    ///
    /// It is noted wherever the guard keeps it for the programs after.
    ///
    /// The guard keeps it for the file a shell runs first, `NODE_OPTIONS`,
    /// `PYTHONPATH`, `ZIPOPT` and `ZIP`, and the variables of
    /// [`read_as_arguments`]. The name is compared as `names` sets: a Windows
    /// shell reads the names of variables in any case.
    pub(crate) fn note_variable(&mut self, name: &str, value: Arg, names: Names, depth: usize) {
        let is = |full: &str| {
            if names == Names::Folded {
                name.eq_ignore_ascii_case(full)
            } else {
                name == full
            }
        };
        if is("BASH_ENV") || is(shell_startup::SH_ENV) {
            shell_startup::environment(self, Some(name), value, depth);
        } else if shell_startup::function_variable(name, names) {
            shell_startup::function(self, name, &value, depth, names);
        } else if is("NODE_OPTIONS") {
            self.program_env.node_options.push(value);
        } else if is("PYTHONPATH") {
            self.program_env.python_path.push(value);
        } else {
            let sure = self.sure_named(name);
            let argument = if names == Names::Folded {
                argument_variable(name)
            } else {
                read_as_arguments(name).then(|| name.to_string())
            };
            let source = value.text().to_string();
            // A `~` the walk cannot say the shell expanded is a folder of
            // that name (see [`literal_settings_tilde`]).
            let value = match (&value, &argument) {
                (Arg::Known(text), Some(name)) => literal_settings_tilde(name, text),
                _ => value,
            };
            for value in self.variables.attributed(name, value, &source) {
                if self.program_env.zip_env.set(name, &value, names, sure) {
                    continue;
                }
                if let Some(name) = &argument {
                    self.program_env.note_ruby_pwd(name, value.text());
                    self.note_argument_variable_as(name.clone(), value, Certainty::of(sure));
                }
            }
        }
    }

    /// Returns `Depth::sure` for a value the line gives the variable `name`.
    ///
    /// It is not sure either when the line made `name` read-only, or gave it
    /// an attribute (see `Variables::lock`). Its assignments may then fail or
    /// give another value.
    pub(crate) fn sure_named(&self, name: &str) -> bool {
        self.depth.sure() && !self.variables.is_locked(name)
    }

    /// Notes again what a script that ran in this shell set.
    ///
    /// This is done once the wrappers of the command that ran it have taken
    /// their own values off.
    pub(crate) fn restore_carried(&mut self) {
        let Some(carried) = self.program_env.carried.take() else {
            return;
        };
        for (name, value, certainty) in carried.variables {
            self.note_argument_variable_as(name, value, certainty);
        }
        let RubyOverflow {
            same_case: main,
            other_case: other,
        } = carried.overflow;
        if main || other {
            self.program_env.argument_variables.mark_ruby_overflow(
                if main { OVERFLOW_MAIN } else { 0 } | if other { OVERFLOW_OTHER } else { 0 },
            );
        }
        self.program_env.node_options.extend(carried.node_options);
        self.program_env.python_path.extend(carried.python_path);
        if let Some(zip) = &carried.zip {
            self.program_env.zip_env.merge(zip);
        }
    }

    /// Notes `NAME+=appended`, written as `source`, for a [`read_as_arguments`] variable.
    ///
    /// The variable is `name`. The text joins the end of each value the line
    /// gave the variable. So what the two make is read, not the text alone. The
    /// value the line did not give is not known: an append to the one path a
    /// variable holds is dynamic. An `added` of `Appended::Word` (fish's `set -a`)
    /// adds a word: the two are joined by a space.
    ///
    /// The line may not surely give the variable a value before the append.
    /// The ones it gave may be in a branch, a subshell, a function body,
    /// after `||`, or a command's own. Then the variable may hold none of
    /// them when the append runs. So the text alone is one more value. What
    /// a command line holds before it is a command line the guard cannot
    /// read.
    ///
    /// `sure` is whether the line surely gives the values it makes (see
    /// [`Self::note_argument_variable_as`]).
    pub(crate) fn note_append(
        &mut self,
        name: &str,
        appended: Arg,
        source: &str,
        added: Appended,
        sure: bool,
    ) {
        if names_one_path(name) {
            self.note_argument_variable_as(
                name.to_string(),
                Arg::Unknown(source.to_string()),
                Certainty::of(sure),
            );
            return;
        }
        let AppendHeld { held, more, given } = self.held_values(name);
        let mut values: Vec<Arg> = Vec::new();
        // What the variable holds when none of the values the line gave it
        // is the one it has. The append is to what the environment gave it,
        // which the guard cannot read for a command line.
        if !given && holds_command_line(name) {
            values.push(Arg::Unknown(source.to_string()));
        }
        values.extend(
            held.iter()
                .map(|before| joined(before, &appended, added, source)),
        );
        if more {
            values.push(Arg::Unknown(source.to_string()));
        }
        if !given {
            values.push(appended);
        }
        // What an append that surely runs makes replaces the values before
        // it. So the first of them is the one the line surely gives. The
        // others are one more the variable may hold. The next append looks
        // back to the first and no further.
        for (at, value) in values.into_iter().enumerate() {
            let certainty = Certainty::of(sure && at == 0);
            self.note_argument_variable_as(name.to_string(), value, certainty);
        }
    }

    /// Returns the values the line gave `name` that an append joins, newest first.
    ///
    /// They go back to the newest it surely gave (see [`Self::note_append`]).
    fn held_values(&mut self, name: &str) -> AppendHeld {
        let mut held: Vec<&Arg> = Vec::new();
        let mut more = false;
        let mut given = false;
        let mut credit = self.work.scan_credit;
        // Back to the newest value the line surely gave the variable: the
        // ones before it are not what the variable holds. Only its own
        // values count against the most joined; the credit is what is spent
        // looking through the other variables' (see [`SCANNED_PER_VALUE`]).
        for GivenValue {
            name: noted,
            value,
            sure,
        } in self.program_env.argument_variables.newest_sure_first()
        {
            // The newest values may be the same few over and over, since a
            // joined value past the bytes is the same one each time. So the
            // ninth distinct value may be as far back as the line is long.
            // Past the values read, there are more.
            if credit == 0 {
                more = true;
                break;
            }
            credit -= 1;
            if noted == name {
                given |= sure;
                if !held.contains(&value) {
                    if held.len() == MOST_JOINED {
                        more = true;
                        break;
                    }
                    held.push(value);
                }
                if sure {
                    break;
                }
            }
        }
        self.work.scan_credit = credit;
        AppendHeld {
            held: held.into_iter().cloned().collect(),
            more,
            given,
        }
    }

    /// Returns `ProgramEnv::environment_set` for code in a body that runs
    /// later.
    ///
    /// Such a body is a loop, a function or a trap. It holds what the line sets
    /// anywhere in it, once the walk is over.
    pub(crate) fn environment_set_later(&self) -> bool {
        self.program_env.own_environments > 0
            || self.program_env.assigned_anywhere
            || self.program_env.sets_environment
            || self
                .definitions
                .prefix_calls_function
                .get()
                .unwrap_or_else(|| {
                    let defined: HashSet<&str> = self
                        .definitions
                        .functions
                        .iter()
                        .map(String::as_str)
                        .collect();
                    let calls = self.definitions.prefix_words.iter().any(|word| {
                        defined.contains(word.as_str()) || (word == "eval" && !defined.is_empty())
                    });
                    self.definitions.prefix_calls_function.set(Some(calls));
                    calls
                })
    }

    /// Notes a command with an assignment in front of it, of `words`.
    ///
    /// The words are the program and the words after it. It sets a variable
    /// for a function the line has defined, or defines further on, when one
    /// of the first words names it. A wrapper, `noglob` or `time` runs the
    /// word after it.
    pub(crate) fn note_prefixed(&mut self, words: &[&str]) {
        // Words that run the word after them, which the shell takes off
        // before the command (`noglob`, `nocorrect`, `-`, `time`), are not
        // counted among the first.
        const MODIFIERS: [&str; 12] = [
            "noglob",
            "nocorrect",
            "-",
            "command",
            "builtin",
            "exec",
            "nohup",
            "nice",
            "time",
            "!",
            "{",
            "--",
        ];
        for word in words
            .iter()
            .filter(|word| !MODIFIERS.contains(word))
            .take(4)
        {
            // `eval` runs a function by the name it is given, one word on.
            if self.definitions.defines_function(word)
                || (*word == "eval" && !self.definitions.functions.is_empty())
            {
                self.program_env.note_assignment();
            }
            self.definitions.prefix_words.push((*word).to_string());
        }
    }

    /// Notes a `BASH_ENV` file the line sets, for each shell it starts after.
    pub(crate) fn add_startup(&mut self, entry: Startup) {
        if !shell_startup::push(&mut self.program_env.startup, entry) {
            self.startup_overflow();
        }
    }

    /// Notes that the line sets more `BASH_ENV` files than are read.
    ///
    /// Any shell it starts may run one of those left out.
    pub(crate) fn startup_overflow(&mut self) {
        if self.notices.first(Notice::StartupFiles) {
            self.problem(
                Rule::Unknown,
                "sets BASH_ENV to more files than the guard reads",
                None,
            );
        }
    }
}

/// What an append to a variable adds.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Appended {
    /// Text on the end of the value.
    Text,
    /// A word of a fish list (`set -a`), joined by a space when exported.
    Word,
}

/// What [`Split::held_values`] finds of a variable an append joins.
struct AppendHeld {
    /// The values it may hold, newest first.
    held: Vec<Arg>,
    /// Whether it may hold more than these.
    more: bool,
    /// Whether the line surely gave it one of them.
    given: bool,
}

/// Returns what an append of `appended`, written `source`, makes of `before`.
///
/// It is the two joined, by a space when `added` is a word.
fn joined(before: &Arg, appended: &Arg, added: Appended, source: &str) -> Arg {
    let list = added == Appended::Word;
    match (before.known(), appended.known()) {
        // A fish list is joined by a space when it is exported.
        (Some(before), Some(after))
            if before.len() + after.len() + usize::from(list) <= MOST_OTHER_BYTES =>
        {
            let space = if list { " " } else { "" };
            Arg::Known(format!("{before}{space}{after}"))
        }
        // A value joined past the bytes a line may hold in one is dynamic,
        // as the values the line gave. Each append of a line of them joins
        // the ones before it. So the work would grow with the square of the
        // line.
        _ => Arg::Unknown(source.to_string()),
    }
}
