//! What the line does to shell variables.
//!
//! It holds which it sets, reads into, makes read-only or gives attributes.

use std::collections::{HashMap, HashSet};

use crate::unit::variables::Attributes;
use crate::unit::Arg;
use crate::unit::Split;

/// What the line does to shell variables.
///
/// It holds which it sets, reads into, makes read-only or gives attributes.
#[derive(Debug, Default)]
pub(crate) struct Variables {
    /// Variables the line sets, unsets or reads into, in lower case.
    ///
    /// A path built from one of them is no longer the place its name says.
    pub(in crate::unit) reassigned: Vec<String>,
    /// Whether a POSIX declaration has a word whose name the guard does not read.
    ///
    /// The declaration is `export`, `declare` or the like. In such a word, as
    /// written, the part before its `=` is not a plain name:
    /// `export "PATH=./bin"`, `export PA''TH=./bin`, `export {PATH,X}=./bin`,
    /// `export "$v=./bin"`. So it may set any variable.
    pub(in crate::unit) declares_unread: bool,
    /// Variables a `for` loop or a `read` sets, in lower case.
    ///
    /// Each holds one item of what the loop walks. So a rule that counts what
    /// a command reaches reads `"$c"` as every item, not one.
    pub(in crate::unit) loop_variables: Vec<String>,
    /// What a POSIX line sets its variables to.
    ///
    /// It is for the places bash reads a value again as code (arithmetic,
    /// `${!x}`, `${x@P}`).
    pub(in crate::unit) values: crate::variable_values::Values,
    /// The variables the line made read-only (`readonly`, `declare -r`).
    ///
    /// Their later assignments fail. So what an assignment gives one is not
    /// surely what it holds after.
    pub(in crate::unit) locked: HashSet<String>,
    /// The variables the line gave an attribute that changes what an
    /// assignment gives them.
    ///
    /// The attributes are `declare -l`, `-u`, `-i`, `-A` and `-n`. What is
    /// assigned to one is one more value it may hold, next to the value as
    /// written (see [`Self::attributed`]).
    pub(in crate::unit) attributes: HashMap<String, Attributes>,
    /// Whether a declaration named a dynamic variable.
    ///
    /// Such a variable may be any variable of the two lists above.
    pub(in crate::unit) locked_unknown: bool,
}

impl Variables {
    /// Returns what a POSIX line sets its variables to.
    ///
    /// It is for the places bash reads a value again as code.
    pub(in crate::unit) fn values(&self) -> &crate::variable_values::Values {
        &self.values
    }

    /// Returns what a POSIX line sets its variables to, to note values in.
    ///
    /// The POSIX walk notes each value as it reads it.
    pub(in crate::unit) fn values_mut(&mut self) -> &mut crate::variable_values::Values {
        &mut self.values
    }

    /// Whether a POSIX declaration has a word whose name the guard does not
    /// read.
    ///
    /// Such a declaration may set any variable.
    pub(in crate::unit) fn declares_unread(&self) -> bool {
        self.declares_unread
    }

    /// Notes that a POSIX declaration has a word whose name the guard cannot
    /// read.
    ///
    /// It is noted when `unread` is true.
    pub(in crate::unit) fn note_declares_unread(&mut self, unread: bool) {
        self.declares_unread |= unread;
    }
    /// Records that the line sets the variable `name`.
    pub(in crate::unit) fn reassign(&mut self, name: &str) {
        let name = name.to_ascii_lowercase();
        if !self.reassigned.contains(&name) {
            self.reassigned.push(name);
        }
    }

    /// Records that a loop or a `read` sets the variable `name`.
    pub(in crate::unit) fn loop_variable(&mut self, name: &str) {
        let name = name.to_ascii_lowercase();
        if !self.loop_variables.contains(&name) {
            self.loop_variables.push(name);
        }
    }

    /// Whether a loop or a `read` in the line sets the variable `name`.
    pub(in crate::unit) fn looped(&self, name: &str) -> bool {
        self.loop_variables
            .iter()
            .any(|known| known.eq_ignore_ascii_case(name))
    }

    /// Whether the line sets the variable `name` anywhere.
    pub(in crate::unit) fn reassigned(&self, name: &str) -> bool {
        self.reassigned
            .iter()
            .any(|known| known.eq_ignore_ascii_case(name))
    }

    /// Whether the line sets, anywhere, a variable (in lower case) that
    /// `pick` says yes to.
    pub(in crate::unit) fn reassigned_any(&self, pick: impl Fn(&str) -> bool) -> bool {
        self.reassigned.iter().any(|name| pick(name))
    }

    /// Whether an assignment to `name` may not set what it is given.
    pub(in crate::unit) fn is_locked(&self, name: &str) -> bool {
        self.locked_unknown || self.locked.contains(name) || self.attributes_of(name).is_some()
    }

    /// Whether the line made `name` a nameref, or a dynamic variable that may
    /// be it.
    ///
    /// A nameref is made by `declare -n`, `typeset -n` or `local -n`.
    pub(in crate::unit) fn is_reference(&self, name: &str) -> bool {
        self.attributes_of(name)
            .is_some_and(|attributes| attributes.reference)
    }

    /// Returns the attributes the line gave `name`, or a dynamic variable that may be
    /// it.
    fn attributes_of(&self, name: &str) -> Option<Attributes> {
        match (self.attributes.get(name), self.attributes.get("")) {
            (Some(one), Some(any)) => Some(one.with(*any)),
            (one, any) => one.or(any).copied(),
        }
    }

    /// Returns the values an assignment of `value`, written `source`, may give `name`.
    ///
    /// The value as written stays one it may hold. The attributes of the
    /// variable may make others of it:
    /// - `declare -l` lowers it;
    /// - `-u` raises it;
    /// - the others give a dynamic value.
    pub(in crate::unit) fn attributed(&self, name: &str, value: Arg, source: &str) -> Vec<Arg> {
        let Some(attributes) = self.attributes_of(name) else {
            return vec![value];
        };
        let mut values = Vec::new();
        if let Arg::Known(text) = &value {
            if attributes.lower {
                values.push(Arg::Known(text.to_lowercase()));
            }
            if attributes.upper {
                values.push(Arg::Known(text.to_uppercase()));
            }
        }
        if attributes.other {
            values.push(Arg::Unknown(source.to_string()));
        }
        values.retain(|made| *made != value);
        values.insert(0, value);
        values.dedup();
        values
    }

    /// The most variables a line makes read-only or gives an attribute one by
    /// one.
    ///
    /// Past it a variable may be any of them.
    const MOST_LOCKED: usize = 256;

    /// Notes that from here on an assignment to `name` may not set its value.
    ///
    /// The assignment may not set what it is given.
    ///
    /// `readonly NAME` and `declare -r` make it fail. With `attributes`, the
    /// ones of `declare` (`-l`, `-u`, `-i`, `-A`, `-n`) make it another value
    /// too (see [`Self::attributed`]). A dynamic `name` is any variable.
    pub(in crate::unit) fn lock(&mut self, name: Option<&str>, attributes: Option<Attributes>) {
        let held = if attributes.is_some() {
            self.attributes.len()
        } else {
            self.locked.len()
        };
        let Some(name) = name.filter(|_| held < Self::MOST_LOCKED) else {
            self.locked_unknown = true;
            if let Some(attributes) = attributes {
                self.add_attributes(String::new(), attributes);
            }
            return;
        };
        match attributes {
            Some(attributes) => self.add_attributes(name.to_string(), attributes),
            None => {
                self.locked.insert(name.to_string());
            }
        }
    }

    fn add_attributes(&mut self, name: String, attributes: Attributes) {
        let held = self.attributes.entry(name).or_default();
        *held = held.with(attributes);
    }
}

/// What the rest of the crate may read and change of the group `variables`.
impl Split {
    /// Returns the values an assignment of `value`, written `source`, may give `name`.
    pub(crate) fn attributed_values(&self, name: &str, value: Arg, source: &str) -> Vec<Arg> {
        self.variables.attributed(name, value, source)
    }

    /// Whether a POSIX declaration has a name the guard cannot read.
    pub(crate) fn declares_unread(&self) -> bool {
        self.variables.declares_unread()
    }

    /// Whether the line sets, anywhere, a variable that `pick` says yes to.
    pub(crate) fn is_any_reassigned(&self, pick: impl Fn(&str) -> bool) -> bool {
        self.variables.reassigned_any(pick)
    }

    /// Whether a loop or a `read` in the line sets the variable `name`.
    pub(crate) fn is_looped(&self, name: &str) -> bool {
        self.variables.looped(name)
    }

    /// Whether `name` may be a nameref (`declare -n`), or a dynamic name may be it.
    pub(crate) fn is_nameref(&self, name: &str) -> bool {
        self.variables.is_reference(name)
    }

    /// Whether the line sets the variable `name` anywhere.
    pub(crate) fn is_reassigned(&self, name: &str) -> bool {
        self.variables.reassigned(name)
    }

    /// Whether an assignment to `name` may not set what it is given.
    pub(crate) fn is_variable_locked(&self, name: &str) -> bool {
        self.variables.is_locked(name)
    }

    /// Notes that assignments to `name` may not set their value from here on.
    pub(crate) fn lock_variable(&mut self, name: Option<&str>, attributes: Option<Attributes>) {
        self.variables.lock(name, attributes);
    }

    /// Notes, when `unread`, that a POSIX declaration has a name the guard cannot read.
    pub(crate) fn note_declares_unread(&mut self, unread: bool) {
        self.variables.note_declares_unread(unread);
    }

    /// Records that a loop or a `read` sets the variable `name`.
    pub(crate) fn note_loop_variable(&mut self, name: &str) {
        self.variables.loop_variable(name);
    }

    /// Records that the line sets the variable `name`.
    pub(crate) fn reassign(&mut self, name: &str) {
        self.variables.reassign(name);
    }

    /// Returns what a POSIX line sets its variables to.
    pub(crate) fn variable_values(&self) -> &crate::variable_values::Values {
        self.variables.values()
    }

    /// Returns what a POSIX line sets its variables to, for the walk to add to.
    pub(crate) fn variable_values_mut(&mut self) -> &mut crate::variable_values::Values {
        self.variables.values_mut()
    }
}
