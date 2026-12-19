//! What the programs the line starts are given in their environment.
//!
//! The code they run does not show it.

use std::rc::Rc;

use crate::programs::zip_env_options::{Names, ZipEnv};
use crate::shell_startup::Startup;
use crate::unit::variables::{
    is_ruby_name, matters_to_ruby, ruby_parts, writes_folder, ArgumentVariables, Carried,
    NodeOptions, RubyOverflow, RubyValue, VariablesMark, MOST_LOOKED_AT, MOST_OTHER_BYTES,
    MOST_OTHER_VALUES, MOST_RUBY_BYTES, MOST_RUBY_PARTS, MOST_RUBY_PARTS_IN_ALL,
    MOST_RUBY_PROJECTS, MOST_RUBY_VALUES, OVERFLOW_MAIN, OVERFLOW_OTHER,
};
use crate::unit::Split;
use crate::unit::{Arg, Certainty};

/// What the programs the line starts are given in their environment.
///
/// The code they run does not show it.
#[derive(Debug, Default)]
pub(crate) struct ProgramEnv {
    /// The values `NODE_OPTIONS` is given for the program being added.
    ///
    /// They come from a prefix assignment, `env NODE_OPTIONS=…`, or an `export`
    /// earlier in the line. Node reads them as its own options, and a script it
    /// starts gets them too.
    pub(in crate::unit) node_options: NodeOptions,
    /// The values `PYTHONPATH` is given for the program being added, noted as
    /// `node_options` is.
    ///
    /// Python puts each folder in it where an import looks, and runs its
    /// `sitecustomize` before any code it is given.
    pub(in crate::unit) python_path: Vec<Arg>,
    /// What `ZIPOPT` and `ZIP` hold for the program being added.
    ///
    /// `zip` reads them as options before its own. It holds each value the line
    /// may give either (see [`crate::programs::zip_env_options::ZipEnv`]).
    pub(in crate::unit) zip_env: ZipEnv,
    /// What a script that runs in this shell (`eval`) set of the variables above.
    ///
    /// The unit that ran the script passes it on. The script's own wrappers'
    /// values are put back off after it. These stay for the rest of the
    /// line.
    pub(in crate::unit) carried: Option<Carried>,
    /// The values of the [`read_as_arguments`] variables for the program being added.
    ///
    /// They are kept by name, and noted as `node_options` is:
    /// - terraform reads `TF_CLI_ARGS` and `TF_CLI_ARGS_<command>` as
    ///   arguments of its command;
    /// - npm reads `npm_config_call` as the command `npx` and `npm exec` run;
    /// - `psql` runs `PAGER`, `EDITOR` and the like as command lines.
    ///
    /// Each unit shares the list (see [`Split::note_argument_variable`]).
    pub(in crate::unit) argument_variables: ArgumentVariables,
    /// How many assignments and wrappers hand the program being added an
    /// environment of its own.
    ///
    /// Examples are `FOO=1 python3 -c …`, `env` and `sudo`. The interpreter
    /// loads what that environment tells it to, which the code does not show.
    pub(in crate::unit) own_environments: usize,
    /// Whether an earlier part of the line set or unset a variable on its own.
    ///
    /// It did so by an assignment, a read into, or an unset on a line of its
    /// own (`NODE_OPTIONS=x; node -e …`). If the variable is already exported,
    /// as `PATH` and `HOME` always are, the assignment changes what the
    /// interpreter is given.
    pub(in crate::unit) assigned_earlier: bool,
    /// Whether any part of the line, wherever it stands, set a variable.
    ///
    /// It counts when the line:
    /// - assigned, read into or unset a variable on a line of its own;
    /// - set a loop's variable (`for` and `select`), whatever its name,
    ///   since zsh ties `path` to `PATH`;
    /// - put an assignment in front of a call to a function it defines.
    ///
    /// It is [`ProgramEnv::assigned_earlier`] without the definition of a
    /// function. It is for code that runs later than where it stands: a
    /// loop's body, a trap, a function.
    pub(in crate::unit) assigned_anywhere: bool,
    /// Whether a unit pushed so far sets the environment (see
    /// [`sets_environment`]).
    ///
    /// It is asked once for every unit that reads inline code. So it is noted
    /// as each unit is pushed, not found by a scan of them all.
    pub(in crate::unit) sets_environment: bool,
    /// The files `BASH_ENV` has been set to anywhere in the line.
    ///
    /// It is set as a statement or after `export`. Each shell the line starts
    /// reads these, wherever the shell sits. A trap action, the next pass of
    /// a loop or a function body may run after the assignment.
    pub(in crate::unit) startup: Rc<Vec<Startup>>,
    /// The first value of a Ruby tool variable that holds the line's folder.
    ///
    /// Ruby's tools read the variable. See [`Self::note_ruby_pwd`].
    ///
    /// It also counts how many programs the line starts in a folder of their
    /// own.
    pub(in crate::unit) ruby_pwd: Option<String>,
    pub(in crate::unit) elsewhere_starts: usize,
}

/// What the rest of the crate reads of [`ProgramEnv`].
///
/// It also holds the values the walkers note in it as the line sets them.
impl ProgramEnv {
    /// Returns the values `NODE_OPTIONS` holds for the program being added.
    pub(in crate::unit) fn node_options(&self) -> &NodeOptions {
        &self.node_options
    }

    /// Notes a value the line gives `NODE_OPTIONS`.
    pub(in crate::unit) fn add_node_option(&mut self, value: Arg) {
        self.node_options.push(value);
    }

    /// Notes the values a wrapper gives `NODE_OPTIONS`.
    pub(in crate::unit) fn add_node_options(&mut self, values: impl IntoIterator<Item = Arg>) {
        self.node_options.extend(values);
    }

    /// Returns the values `PYTHONPATH` holds for the program being added.
    pub(in crate::unit) fn python_path(&self) -> &[Arg] {
        &self.python_path
    }

    /// Notes a value the line gives `PYTHONPATH`.
    pub(in crate::unit) fn add_python_path(&mut self, value: Arg) {
        self.python_path.push(value);
    }

    /// Notes the values a wrapper gives `PYTHONPATH`.
    pub(in crate::unit) fn add_python_paths(&mut self, values: impl IntoIterator<Item = Arg>) {
        self.python_path.extend(values);
    }

    /// Returns what `ZIPOPT` and `ZIP` hold for the program being added.
    pub(in crate::unit) fn zip_env(&self) -> &ZipEnv {
        &self.zip_env
    }

    /// Notes that the line sets `name`, one of `ZIPOPT` and `ZIP`, to `value`.
    pub(in crate::unit) fn set_zip_variable(
        &mut self,
        name: &str,
        value: &Arg,
        names: Names,
        certainty: Certainty,
    ) {
        self.zip_env.set(name, value, names, certainty.is_sure());
    }

    /// Notes that the line appends `value` to `name`, one of `ZIPOPT` and `ZIP`.
    pub(in crate::unit) fn append_zip_variable(
        &mut self,
        name: &str,
        value: &Arg,
        names: Names,
        certainty: Certainty,
    ) {
        self.zip_env.append(name, value, names, certainty.is_sure());
    }

    /// Notes that the line exports `name`, written as `source`.
    pub(in crate::unit) fn export_zip_variable(&mut self, name: &str, source: &str) {
        self.zip_env.export(name, source);
    }

    /// Returns the values of the [`read_as_arguments`] variables for the program
    /// being added.
    pub(in crate::unit) fn argument_variables(&self) -> &ArgumentVariables {
        &self.argument_variables
    }

    /// Counts the assignments and wrappers giving the program being added its
    /// own environment.
    pub(in crate::unit) fn own_environments(&self) -> usize {
        self.own_environments
    }

    /// Notes `count` more assignments or wrappers that give the program its own
    /// env.
    ///
    /// Each hands the program being added an environment of its own.
    pub(in crate::unit) fn enter_own_environments(&mut self, count: usize) {
        self.own_environments += count;
    }

    /// Takes off `count` of what [`Self::enter_own_environments`] noted.
    pub(in crate::unit) fn leave_own_environments(&mut self, count: usize) {
        self.own_environments -= count;
    }

    /// Goes back to `count`, what [`Self::own_environments`] gave before a
    /// program was added.
    pub(in crate::unit) fn back_to_own_environments(&mut self, count: usize) {
        self.own_environments = count;
    }

    /// Notes, when `set` is true, an earlier variable change or function.
    ///
    /// An earlier part of the line set or unset a variable on its own, or
    /// defined a function.
    pub(in crate::unit) fn note_assigned_earlier(&mut self, set: bool) {
        self.assigned_earlier |= set;
    }

    /// Returns the files `BASH_ENV` has been set to anywhere in the line.
    pub(in crate::unit) fn startup(&self) -> &[Startup] {
        &self.startup
    }
}

/// How the walk keeps [`ProgramEnv`] up to date.
impl ProgramEnv {
    /// Whether a program started now may get an environment the line does not show.
    ///
    /// It may when an assignment or a wrapper hands it one. It may too when
    /// an earlier unit exported a variable, turned them all on (`set -a`) or
    /// read a file that may set them.
    #[cfg_attr(
        not(feature = "inline"),
        allow(dead_code, reason = "only the reader of inline code asks")
    )]
    pub(in crate::unit) fn environment_set(&self) -> bool {
        self.own_environments > 0 || self.assigned_earlier || self.sets_environment
    }

    /// Notes that a part of the line assigns, reads into or unsets a variable.
    ///
    /// This is for what comes after it and for code that runs later.
    pub(in crate::unit) fn note_assignment(&mut self) {
        self.assigned_earlier = true;
        self.assigned_anywhere = true;
    }

    /// Notes an assignment as [`Self::note_assignment`] does, when `assigned`.
    pub(in crate::unit) fn note_assigned(&mut self, assigned: bool) {
        if assigned {
            self.note_assignment();
        }
    }

    /// Returns the values the line gave Ruby's code-loading variables after its first
    /// ones.
    ///
    /// These are the variables Ruby loads code through. The values are those
    /// after its first `from` values, in order.
    ///
    /// Past what is looked through, a dynamic value stands in their place.
    pub(in crate::unit) fn ruby_values_since(&self, from: usize) -> Vec<RubyValue> {
        let count = self.argument_variables.len().saturating_sub(from);
        let mut found: Vec<RubyValue> = self
            .argument_variables
            .newest_marked_first()
            .take(count.min(MOST_LOOKED_AT))
            // An entry with no name marks a value the line set past what is
            // noted ([`ArgumentVariables::mark_ruby_overflow`]). The value is
            // not held, so it is a dynamic value. It is named as the class of
            // names that overflowed; the lower case is one a POSIX machine
            // does not read.
            .filter(|(name, _, _)| name.is_empty() || matters_to_ruby(name))
            .map(|(name, value, overflow)| {
                if name.is_empty() {
                    let name = if overflow & OVERFLOW_MAIN == 0 {
                        "rubyopt"
                    } else {
                        "RUBYOPT"
                    };
                    (
                        name.to_string(),
                        Arg::Unknown("variables set past what is read".to_string()),
                    )
                } else {
                    (name.clone(), value.clone())
                }
            })
            .collect();
        found.reverse();
        if count > MOST_LOOKED_AT || found.len() > MOST_RUBY_VALUES {
            found.truncate(MOST_RUBY_VALUES);
            found.push((
                "RUBYOPT".to_string(),
                Arg::Unknown("variables set past what is read".to_string()),
            ));
        }
        found
    }

    /// Notes a value of a Ruby tools' variable written from the line's folder.
    ///
    /// The variable is `name`, written as `source`. It counts when its value
    /// holds the folder the line is in: `$PWD`, `${PWD}`, `~+`, `$(pwd)`, or
    /// cmd's `%CD%` and `%^CD%`. For the commands after it, the value is the
    /// folder it was written in, not where they run. The line may move its
    /// folder anywhere, which is only known once the line is read. Then the
    /// value is dynamic (see `Split::settle_ruby_pwd`).
    pub(in crate::unit) fn note_ruby_pwd(&mut self, name: &str, source: &str) {
        if self.ruby_pwd.is_none() && matters_to_ruby(name) && writes_folder(source) {
            self.ruby_pwd = Some(source.to_string());
        }
    }

    /// Notes a word of a command as [`Self::note_ruby_pwd`] notes a value.
    ///
    /// Examples are `env RUBYLIB=$PWD` and `export RUBYOPT=-r$PWD/x`. The
    /// `value` is as the shell reads it, and `source` as it was written. Its
    /// name is the one it is read as (`R\UBYOPT`, `"RUBYLIB"`). A dynamic name
    /// (`RUBY$X`) may be any.
    pub(in crate::unit) fn note_ruby_pwd_word(&mut self, value: &Arg, source: &str) {
        if !writes_folder(source) || !source.contains('=') {
            return;
        }
        match value.known() {
            Some(text) => {
                if let Some((name, _)) = text.split_once('=') {
                    self.note_ruby_pwd(name.trim_end_matches('+'), source);
                }
            }
            None => {
                if self.ruby_pwd.is_none() {
                    self.ruby_pwd = Some(source.to_string());
                }
            }
        }
    }

    /// Notes that a program starts in a folder of its own.
    ///
    /// Examples are `env -C`, `ruby -C` and `find -execdir`. That moves the
    /// folder its commands run in.
    pub(in crate::unit) fn starts_elsewhere(&mut self) {
        self.elsewhere_starts += 1;
    }

    /// Notes a value of a variable Ruby's tools read for every program.
    ///
    /// The answer is `false` when the list can still hold it for them to judge
    /// one by one. A value the list holds already adds nothing. Past what it
    /// holds, the list is marked, and no more is noted. Past means more values,
    /// more bytes, a value of more parts or words than are judged, or more
    /// values of a project's file. Then every reader of them answers `unknown`.
    ///
    /// Some names are in another case than they are read in on every
    /// machine. An example is `location`: a shell variable of that name is
    /// not Ruby's, but a Windows machine reads it so. These names have
    /// limits of their own, so a plain variable cannot make the others
    /// unknown.
    pub(in crate::unit::split) fn note_ruby_value(&mut self, name: &str, value: &Arg) -> bool {
        let main = is_ruby_name(name);
        let overflow = self.argument_variables.ruby_overflow();
        if overflow.same_case || (!main && overflow.other_case) {
            return true;
        }
        let held = self.argument_variables.ruby_values();
        if held
            .iter()
            .any(|(noted, last)| *noted == name && *last == value)
        {
            return true;
        }
        let class: Vec<(&String, &Arg)> = held
            .iter()
            .copied()
            .filter(|(noted, _)| is_ruby_name(noted) == main)
            .collect();
        let bytes: usize = class.iter().map(|(_, noted)| noted.text().len()).sum();
        let projects = class
            .iter()
            .filter(|(noted, _)| {
                ["BUNDLE_GEMFILE", "RUBYGEMS_GEMDEPS", "LOCATION"]
                    .iter()
                    .any(|project| noted.eq_ignore_ascii_case(project))
            })
            .count();
        let text = value.known().unwrap_or_default();
        let parts = ruby_parts(name, text);
        // The parts all the held values come to, for each is judged for every
        // command.
        let held_parts: usize = class
            .iter()
            .map(|(noted, last)| ruby_parts(noted, last.known().unwrap_or_default()))
            .sum();
        let (values, bytes_most) = if main {
            (MOST_RUBY_VALUES, MOST_RUBY_BYTES)
        } else {
            (MOST_OTHER_VALUES, MOST_OTHER_BYTES)
        };
        let over = class.len() >= values
            || bytes + text.len() > bytes_most
            || parts > MOST_RUBY_PARTS
            || held_parts + parts > MOST_RUBY_PARTS_IN_ALL
            || (main && projects >= MOST_RUBY_PROJECTS);
        if over {
            self.argument_variables.mark_ruby_overflow(if main {
                OVERFLOW_MAIN
            } else {
                OVERFLOW_OTHER
            });
        }
        over
    }

    /// Notes that the variable `name` is no longer what the line set it to.
    ///
    /// Or it is no longer given to programs (`unset`, `export -n`, `env -u`).
    /// An example is `zip`, which reads `ZIP` instead of an unset `ZIPOPT`. So
    /// what either holds is dynamic. A dynamic name (`None`) may be one.
    /// `certainty` is [`Certainty::Sure`] when the line surely does it, for the
    /// program only.
    pub(in crate::unit) fn forget(&mut self, name: Option<&str>, certainty: Certainty) {
        let sure = certainty.is_sure();
        for zip in ["ZIPOPT", "ZIP"] {
            if name.is_none_or(|name| name == zip) {
                let value = Arg::Unknown(format!("unset {zip}"));
                self.zip_env.set(zip, &value, Names::Exact, sure);
            }
        }
    }

    /// Returns how many values each of the lists above holds now.
    ///
    /// This tells the ones a script sets (see [`Self::carry_since`]).
    pub(in crate::unit) fn variables_mark(&self) -> VariablesMark {
        VariablesMark {
            variables: self.argument_variables.len(),
            overflow: self.argument_variables.ruby_overflow(),
            node_options: self.node_options.len(),
            python_path: self.python_path.len(),
            zip: self.zip_env.clone(),
        }
    }

    /// Keeps what the script that runs in this shell set since `mark`.
    ///
    /// Its values stay for the rest of the line, past the wrappers of the
    /// command that ran it (see `Split::restore_carried`).
    pub(in crate::unit) fn carry_since(&mut self, mark: &VariablesMark) {
        let set = self.argument_variables.len().saturating_sub(mark.variables);
        let mut variables: Vec<(String, Arg, Certainty)> = self
            .argument_variables
            .newest_sure_first()
            .take(set)
            .map(|given| {
                (
                    given.name.clone(),
                    given.value.clone(),
                    Certainty::of(given.sure),
                )
            })
            .collect();
        variables.reverse();
        let node_options = self
            .node_options
            .values()
            .get(mark.node_options..)
            .unwrap_or_default()
            .to_vec();
        let python_path = self
            .python_path
            .get(mark.python_path..)
            .unwrap_or_default()
            .to_vec();
        let zip = (self.zip_env != mark.zip).then(|| self.zip_env.clone());
        let now = self.argument_variables.ruby_overflow();
        let was = mark.overflow;
        let kept = self.carried.get_or_insert_with(Carried::default);
        kept.variables.extend(variables);
        kept.overflow = RubyOverflow {
            same_case: kept.overflow.same_case || (now.same_case && !was.same_case),
            other_case: kept.overflow.other_case || (now.other_case && !was.other_case),
        };
        kept.node_options.extend(node_options);
        kept.python_path.extend(python_path);
        if let Some(zip) = zip {
            match &mut kept.zip {
                Some(held) => held.merge(&zip),
                none => *none = Some(zip),
            }
        }
        if kept.is_empty() {
            self.carried = None;
        }
    }

    /// Takes off the values noted since `mark`: those a command was handed
    /// for itself.
    pub(in crate::unit) fn leave_variables(&mut self, mark: &VariablesMark) {
        self.truncate_argument_variables(mark.variables);
        self.node_options.truncate(mark.node_options);
        self.python_path.truncate(mark.python_path);
        self.zip_env = mark.zip.clone();
    }

    /// Keeps the first `len` of [`ProgramEnv::argument_variables`]: those noted
    /// after are the program's that was added.
    pub(in crate::unit) fn truncate_argument_variables(&mut self, len: usize) {
        self.argument_variables.truncate(len);
    }
}

/// What the rest of the crate may read and change of the group `program_env`.
impl Split {
    /// Notes a value the line gives `NODE_OPTIONS`.
    pub(crate) fn add_node_option(&mut self, value: Arg) {
        self.program_env.add_node_option(value);
    }

    /// Notes the values a wrapper gives `NODE_OPTIONS`.
    pub(crate) fn add_node_options(&mut self, values: impl IntoIterator<Item = Arg>) {
        self.program_env.add_node_options(values);
    }

    /// Notes a value the line gives `PYTHONPATH`.
    pub(crate) fn add_python_path(&mut self, value: Arg) {
        self.program_env.add_python_path(value);
    }

    /// Notes the values a wrapper gives `PYTHONPATH`.
    pub(crate) fn add_python_paths(&mut self, values: impl IntoIterator<Item = Arg>) {
        self.program_env.add_python_paths(values);
    }

    /// Notes that the line appends `value` to `name`, one of `ZIPOPT` and `ZIP`.
    pub(crate) fn append_zip_variable(
        &mut self,
        name: &str,
        value: &Arg,
        names: Names,
        certainty: Certainty,
    ) {
        self.program_env
            .append_zip_variable(name, value, names, certainty);
    }

    /// Returns the values of the [`read_as_arguments`] variables for the program being added.
    pub(crate) fn argument_variables(&self) -> &ArgumentVariables {
        self.program_env.argument_variables()
    }

    /// Goes back to `count`, what [`Split::own_environments`] gave before a program was added.
    pub(crate) fn back_to_own_environments(&mut self, count: usize) {
        self.program_env.back_to_own_environments(count);
    }

    /// Keeps what the script that runs in this shell set since `mark`.
    pub(crate) fn carry_variables_since(&mut self, mark: &VariablesMark) {
        self.program_env.carry_since(mark);
    }

    /// Notes `count` more assignments or wrappers that give a program its own environment.
    pub(crate) fn enter_own_environments(&mut self, count: usize) {
        self.program_env.enter_own_environments(count);
    }

    /// Whether a program started now may get an environment the line does not show.
    #[cfg_attr(
        not(feature = "inline"),
        allow(dead_code, reason = "only the reader of inline code asks")
    )]
    pub(crate) fn environment_set(&self) -> bool {
        self.program_env.environment_set()
    }

    /// Notes that the line exports `name`, written as `source`.
    pub(crate) fn export_zip_variable(&mut self, name: &str, source: &str) {
        self.program_env.export_zip_variable(name, source);
    }

    /// Notes that the variable `name` is no longer what the line set it to.
    pub(crate) fn forget_variable(&mut self, name: Option<&str>, certainty: Certainty) {
        self.program_env.forget(name, certainty);
    }

    /// Takes off `count` of what [`Split::enter_own_environments`] noted.
    pub(crate) fn leave_own_environments(&mut self, count: usize) {
        self.program_env.leave_own_environments(count);
    }

    /// Takes off the values noted since `mark`: those a command was handed for itself.
    pub(crate) fn leave_variables(&mut self, mark: &VariablesMark) {
        self.program_env.leave_variables(mark);
    }

    /// Returns the values `NODE_OPTIONS` holds for the program being added.
    pub(crate) fn node_options(&self) -> &NodeOptions {
        self.program_env.node_options()
    }

    /// Notes an assignment as [`Split::note_assignment`] does, when `assigned`.
    pub(crate) fn note_assigned(&mut self, assigned: bool) {
        self.program_env.note_assigned(assigned);
    }

    /// Notes, when `set`, that an earlier part of the line set a variable.
    pub(crate) fn note_assigned_earlier(&mut self, set: bool) {
        self.program_env.note_assigned_earlier(set);
    }

    /// Notes that a part of the line assigns, reads into or unsets a variable.
    pub(crate) fn note_assignment(&mut self) {
        self.program_env.note_assignment();
    }

    /// Notes a value of a Ruby tools' variable written from the line's folder.
    pub(crate) fn note_ruby_pwd(&mut self, name: &str, source: &str) {
        self.program_env.note_ruby_pwd(name, source);
    }

    /// Notes a word of a command as [`Split::note_ruby_pwd`] notes a value.
    pub(crate) fn note_ruby_pwd_word(&mut self, value: &Arg, source: &str) {
        self.program_env.note_ruby_pwd_word(value, source);
    }

    /// Returns how many assignments and wrappers give the program being added its own environment.
    pub(crate) fn own_environments(&self) -> usize {
        self.program_env.own_environments()
    }

    /// Returns the values `PYTHONPATH` holds for the program being added.
    pub(crate) fn python_path(&self) -> &[Arg] {
        self.program_env.python_path()
    }

    /// Notes that the line sets `name`, one of `ZIPOPT` and `ZIP`, to `value`.
    pub(crate) fn set_zip_variable(
        &mut self,
        name: &str,
        value: &Arg,
        names: Names,
        certainty: Certainty,
    ) {
        self.program_env
            .set_zip_variable(name, value, names, certainty);
    }

    /// Notes that a program starts in a folder of its own (`env -C`, `ruby -C`).
    pub(crate) fn starts_elsewhere(&mut self) {
        self.program_env.starts_elsewhere();
    }

    /// Returns the files `BASH_ENV` has been set to anywhere in the line.
    pub(crate) fn startup_files(&self) -> &[Startup] {
        self.program_env.startup()
    }

    /// Returns a mark of the values noted so far, for [`Split::carry_variables_since`].
    pub(crate) fn variables_mark(&self) -> VariablesMark {
        self.program_env.variables_mark()
    }

    /// Returns what `ZIPOPT` and `ZIP` hold for the program being added.
    pub(crate) fn zip_env(&self) -> &ZipEnv {
        self.program_env.zip_env()
    }
}
