//! What the line does to shell variables: which it sets, reads into, makes
//! read-only or gives attributes.

use std::collections::{HashMap, HashSet};

use crate::unit::variables::Attributes;
use crate::unit::Arg;

/// What the line does to shell variables: which it sets, reads into, makes
/// read-only or gives attributes.
#[derive(Debug, Default)]
pub(crate) struct Variables {
    /// Variables the line sets, unsets or reads into (lower case): a path
    /// built from one of them is no longer the place its name says.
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
    /// What a POSIX line sets its variables to, for the places bash reads a
    /// value again as code (arithmetic, `${!x}`, `${x@P}`).
    pub(in crate::unit) values: crate::variable_values::Values,
    /// The variables the line made read-only, whose later assignments fail
    /// (`readonly`, `declare -r`), so what an assignment gives one is not
    /// surely what it holds after.
    pub(in crate::unit) locked: HashSet<String>,
    /// The variables the line gave an attribute that changes what an
    /// assignment gives them.
    ///
    /// The attributes are `declare -l`, `-u`, `-i`, `-A` and `-n`. What is
    /// assigned to one is one more value it may hold, next to the value as
    /// written (see [`Self::attributed`]).
    pub(in crate::unit) attributes: HashMap<String, Attributes>,
    /// Whether a declaration named a variable only known when it runs, which
    /// may be any variable of the two lists above.
    pub(in crate::unit) locked_unknown: bool,
}

impl Variables {
    /// What a POSIX line sets its variables to, for the places bash reads a
    /// value again as code.
    pub(crate) fn values(&self) -> &crate::variable_values::Values {
        &self.values
    }

    /// What a POSIX line sets its variables to, for the POSIX walk to note
    /// each value as it reads it.
    pub(crate) fn values_mut(&mut self) -> &mut crate::variable_values::Values {
        &mut self.values
    }

    /// Whether a POSIX declaration has a word whose name the guard does not
    /// read, so it may set any variable.
    pub(crate) fn declares_unread(&self) -> bool {
        self.declares_unread
    }

    /// Note that a POSIX declaration has a word whose name the guard does not
    /// read, when `unread` is true.
    pub(crate) fn note_declares_unread(&mut self, unread: bool) {
        self.declares_unread |= unread;
    }
    /// Record that the line sets the variable `name`.
    pub(crate) fn reassign(&mut self, name: &str) {
        let name = name.to_ascii_lowercase();
        if !self.reassigned.contains(&name) {
            self.reassigned.push(name);
        }
    }

    /// Record that a loop or a `read` sets the variable `name`.
    pub(crate) fn loop_variable(&mut self, name: &str) {
        let name = name.to_ascii_lowercase();
        if !self.loop_variables.contains(&name) {
            self.loop_variables.push(name);
        }
    }

    /// Whether a loop or a `read` in the line sets the variable `name`.
    pub(crate) fn looped(&self, name: &str) -> bool {
        self.loop_variables
            .iter()
            .any(|known| known.eq_ignore_ascii_case(name))
    }

    /// Whether the line sets the variable `name` anywhere.
    pub(crate) fn reassigned(&self, name: &str) -> bool {
        self.reassigned
            .iter()
            .any(|known| known.eq_ignore_ascii_case(name))
    }

    /// Whether the line sets, anywhere, a variable (in lower case) that
    /// `pick` says yes to.
    pub(crate) fn reassigned_any(&self, pick: impl Fn(&str) -> bool) -> bool {
        self.reassigned.iter().any(|name| pick(name))
    }

    /// Whether an assignment to `name` may not set what it is given.
    pub(crate) fn is_locked(&self, name: &str) -> bool {
        self.locked_unknown || self.locked.contains(name) || self.attributes_of(name).is_some()
    }

    /// Whether the line made `name` a nameref (`declare -n`, `typeset -n`,
    /// `local -n`), or a variable only known when it runs, which may be it.
    pub(crate) fn is_reference(&self, name: &str) -> bool {
        self.attributes_of(name)
            .is_some_and(|attributes| attributes.reference)
    }

    /// The attributes the line gave `name`, and the ones it gave a variable
    /// only known when it runs, which may be it.
    fn attributes_of(&self, name: &str) -> Option<Attributes> {
        match (self.attributes.get(name), self.attributes.get("")) {
            (Some(one), Some(any)) => Some(one.with(*any)),
            (one, any) => one.or(any).copied(),
        }
    }

    /// The values an assignment of `value`, written `source`, may give `name`.
    ///
    /// The value as written stays one it may hold. The attributes of the
    /// variable may make others of it:
    /// - `declare -l` lowers it;
    /// - `-u` raises it;
    /// - the others give a value only known when it runs.
    pub(crate) fn attributed(&self, name: &str, value: Arg, source: &str) -> Vec<Arg> {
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
    /// one: past it a variable may be any of them.
    const MOST_LOCKED: usize = 256;

    /// Note that from here on an assignment to `name` may not set what it is given.
    ///
    /// `readonly NAME` and `declare -r` make it fail. With `attributes`, the
    /// ones of `declare` (`-l`, `-u`, `-i`, `-A`, `-n`) make it another
    /// value too (see [`Self::attributed`]). A `name` only known when it
    /// runs is any variable.
    pub(crate) fn lock(&mut self, name: Option<&str>, attributes: Option<Attributes>) {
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
