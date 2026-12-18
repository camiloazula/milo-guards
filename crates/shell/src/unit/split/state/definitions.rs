//! The functions and aliases the line defines, and the calls of them.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use crate::unit::limits::MAX_BODIES;
use crate::unit::walk_types::{AliasCommands, Reaching};
use crate::unit::FunctionNames;
use crate::unit::Split;

/// The functions and aliases the line defines, and the calls of them.
#[derive(Debug, Default)]
pub(crate) struct Definitions {
    /// Each function the line defines, by name, with the units of its body.
    ///
    /// A call runs those units, handed the call's input.
    pub(in crate::unit) function_bodies: Vec<(String, Range<usize>)>,
    /// The functions the line defines, for a `GLOBIGNORE=x f` in front of a
    /// call.
    pub(in crate::unit) functions: Vec<String>,
    /// The units of each function body and alias the line defines, by name.
    ///
    /// They are what a call of the name runs (see [`Self::bodies_of`]).
    pub(in crate::unit) called_bodies: HashMap<String, Vec<Range<usize>>>,
    /// The names among [`Definitions::bodies`] that an `alias` defines.
    ///
    /// A call of such a name is its value followed by the call's words (see
    /// [`Self::is_alias`]).
    pub(in crate::unit) aliases: HashSet<String>,
    /// For each name an `alias` defines, the last command of each value, by its unit.
    ///
    /// A use of the name with words of its own runs that command with them
    /// after its own words. It is `None` once the name is defined more times
    /// than [`MAX_BODIES`] (see [`Split::alias_command`]).
    pub(in crate::unit) alias_commands: HashMap<String, Option<Vec<usize>>>,
    /// How many words alias uses have taken from the aliases' commands so far.
    ///
    /// See [`MAX_ALIAS_WORDS`].
    pub(in crate::unit) alias_words: usize,
    /// The units of the last command the last POSIX script read ran.
    ///
    /// They are its own units, not those of its substitutions. They are an
    /// alias's value's last command (see [`Split::alias_command`]).
    pub(in crate::unit) last_read: Range<usize>,
    /// The functions a call reaches from a folder the walk cannot always name.
    ///
    /// These are functions whose body moves the line, or whose definition is
    /// redirected.
    pub(in crate::unit) reaching: Vec<Reaching>,
    /// Where each of them is by name, and where each name is first called.
    pub(in crate::unit) names: FunctionNames,
    /// How many definitions of them have a body that moves the line.
    pub(in crate::unit) moving_definitions: usize,
    /// Whether a unit added so far may change what a builtin's name stands for.
    ///
    /// See [`Self::renames_builtins`]. It is noted as each unit is added.
    pub(in crate::unit) renaming: bool,
    /// The first words of each command that has an assignment in front of it.
    ///
    /// They are the program, and the words after a wrapper. One of them may
    /// be a function the line defines further on, which the assignment is
    /// set for.
    pub(in crate::unit) prefix_words: Vec<String>,
    /// Whether one of [`Definitions::prefix_words`] is a function the line
    /// defines.
    ///
    /// It is worked out once the line is read.
    pub(in crate::unit) prefix_calls_function: std::cell::Cell<Option<bool>>,
}

impl Definitions {
    /// Returns each function the line defines, by name, with the units of its body.
    pub(in crate::unit) fn function_bodies(&self) -> &[(String, Range<usize>)] {
        &self.function_bodies
    }

    /// Counts `words` more that alias uses took from the aliases' commands.
    ///
    /// It returns `false` once past `most`.
    pub(in crate::unit) fn count_alias_words(&mut self, words: usize, most: usize) -> bool {
        self.alias_words += words;
        self.alias_words <= most
    }

    /// Notes `units`, those of the last command the POSIX script just read ran.
    pub(in crate::unit) fn note_last_read(&mut self, units: Range<usize>) {
        self.last_read = units;
    }

    /// Takes the units of the last command the last POSIX script read ran.
    ///
    /// It also forgets them.
    pub(in crate::unit) fn take_last_read(&mut self) -> Range<usize> {
        std::mem::take(&mut self.last_read)
    }

    /// Notes that `units` are the body of the function or alias `name`.
    ///
    /// A call may run any body of its name the line defines. Past
    /// [`MAX_BODIES`] for one name, the first two are kept as one range. It
    /// runs from the start of the first to the end of the second. So it holds
    /// both, and whatever the line runs between them.
    pub(in crate::unit) fn body(&mut self, name: &str, units: Range<usize>) {
        if units.is_empty() {
            return;
        }
        let bodies = self.called_bodies.entry(name.to_string()).or_default();
        if bodies.len() >= MAX_BODIES {
            let first = bodies.remove(0);
            if let Some(second) = bodies.first_mut() {
                *second = first.start.min(second.start)..first.end.max(second.end);
            }
        }
        bodies.push(units);
    }

    /// Notes that `units` are the value of `alias name=…`.
    ///
    /// A call of `name` runs it, with the call's words after its last command.
    pub(in crate::unit) fn alias_body(&mut self, name: &str, units: Range<usize>) {
        self.body(name, units);
        self.aliases.insert(name.to_string());
    }

    /// Returns the units of the last commands of the values an `alias` gives `name`.
    ///
    /// It is `None` when no `alias` on the line defines `name`.
    pub(in crate::unit) fn alias_commands(&self, name: &str) -> Option<AliasCommands<'_>> {
        self.alias_commands
            .get(name)
            .map(|commands| match commands {
                Some(known) => AliasCommands::Known(known),
                None => AliasCommands::Unread,
            })
    }

    /// Whether an `alias` on the line defines `name`.
    pub(in crate::unit) fn is_alias(&self, name: &str) -> bool {
        self.aliases.contains(name)
    }

    /// Returns the units of the bodies a unit that runs the program `name` may run.
    ///
    /// They are the functions and aliases of that name the line defines.
    pub(in crate::unit) fn bodies_of(&self, name: &str) -> &[Range<usize>] {
        self.called_bodies.get(name).map_or(&[], Vec::as_slice)
    }

    /// Notes that the line defines the function `name`.
    pub(in crate::unit) fn define_function(&mut self, name: &str) {
        self.functions.push(name.to_string());
    }

    /// Whether the line defines the function `name`.
    pub(in crate::unit) fn defines_function(&self, name: &str) -> bool {
        self.functions.iter().any(|known| known == name)
    }

    /// Whether a command read so far may change what a builtin's name
    /// stands for.
    ///
    /// Such a command is an alias (`alias true=false`), or `enable` and
    /// `disable`. So `enable -n true` turns the builtin off, and a program of
    /// that name from `PATH` runs.
    ///
    /// It is noted as each unit is added, not read from the units. It is
    /// asked at every `||` whose right side is `exit`. A read of every unit
    /// so far made `cd a || exit; ` repeated to the length limit take half
    /// a second.
    /// A unit's program only turns unknown after it is added, never known,
    /// so what was noted still holds or says more than the units do.
    pub(in crate::unit) fn renames_builtins(&self) -> bool {
        self.renaming
    }
}

/// What the rest of the crate may read and change of the group `definitions`.
impl Split {
    /// Returns the units of the last commands an `alias` of `name` holds, if any.
    pub(crate) fn alias_commands(&self, name: &str) -> Option<AliasCommands<'_>> {
        self.definitions.alias_commands(name)
    }

    /// Returns the units of the functions and aliases named `name` that the line defines.
    pub(crate) fn bodies_run_by(&self, name: &str) -> &[Range<usize>] {
        self.definitions.bodies_of(name)
    }

    /// Counts `words` more taken from aliases' commands; `false` once past `most`.
    pub(crate) fn count_alias_words(&mut self, words: usize, most: usize) -> bool {
        self.definitions.count_alias_words(words, most)
    }

    /// Notes that the line defines the function `name`.
    pub(crate) fn define_function(&mut self, name: &str) {
        self.definitions.define_function(name);
    }

    /// Whether the line defines the function `name`.
    pub(crate) fn defines_function(&self, name: &str) -> bool {
        self.definitions.defines_function(name)
    }

    /// Returns each function the line defines, by name, with the units of its body.
    pub(crate) fn function_bodies(&self) -> &[(String, Range<usize>)] {
        self.definitions.function_bodies()
    }

    /// Whether an `alias` on the line defines `name`.
    pub(crate) fn is_alias(&self, name: &str) -> bool {
        self.definitions.is_alias(name)
    }

    /// Notes that `units` are the value of `alias name=…`, which a call of `name` runs.
    pub(crate) fn note_alias_body(&mut self, name: &str, units: Range<usize>) {
        self.definitions.alias_body(name, units);
    }

    /// Notes `units`, those of the last command the POSIX script just read ran.
    pub(crate) fn note_last_read(&mut self, units: Range<usize>) {
        self.definitions.note_last_read(units);
    }

    /// Whether a command read so far may change what a builtin's name stands for.
    pub(crate) fn renames_builtins(&self) -> bool {
        self.definitions.renames_builtins()
    }

    /// Takes, and forget, the units of the last POSIX script's last command.
    pub(crate) fn take_last_read(&mut self) -> Range<usize> {
        self.definitions.take_last_read()
    }
}
