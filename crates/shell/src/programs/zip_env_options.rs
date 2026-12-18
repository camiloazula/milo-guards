//! The options `zip` reads from its environment before its own.
//!
//! Info-ZIP's `zip` reads `ZIPOPT`, and `ZIP` when `ZIPOPT` holds no word.
//! A value the line surely gives either one replaces the ones before it. A
//! value it may not give (in a branch, a subshell, a function body) is one
//! more the variable may hold. When no value the line surely gave came
//! before, so is what the environment gave it. Every value a variable may
//! hold is judged.
//!
//! A prefix assignment or a wrapper's (`ZIPOPT=-m zip …`,
//! `env ZIP=-m zip …`) covers only its own command. The walk sees to that by
//! putting the noted values back after the command.

use std::rc::Rc;

use crate::arg::Arg;

/// The most words of a value split into options.
///
/// Real values hold a handful. Past it, the value is not split and the options
/// are dynamic. So each `zip` call costs no more than this.
const MAX_WORDS: usize = 64;

/// The longest value split into options, in bytes, for the same reason.
const MAX_LEN: usize = 1024;

/// The most values one variable is held to.
///
/// A line that may give it more leaves the options dynamic.
const MAX_VALUES: usize = 8;

/// How the names of variables are compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Names {
    /// In the case written.
    Exact,
    /// In any case: cmd and PowerShell read the names of variables so.
    Folded,
}

/// What `zip` reads in front of its own options, when the line sets them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ZipEnv {
    /// Each value `ZIPOPT` may hold, when the line sets it.
    zipopt: Vec<ZipVariableValue>,
    /// Each value `ZIP` may hold, when the line sets it.
    zip: Vec<ZipVariableValue>,
}

/// One variable's value.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ZipVariableValue {
    /// Its words, split as `zip` splits them, once, and the text they were
    /// split from.
    Words(Rc<[String]>, Rc<str>),
    /// Dynamic: the text as written.
    Unknown(String),
    /// Longer than the guard splits, or one of more values than it holds.
    TooLong,
    /// What the environment gave the variable, which the line does not show.
    ///
    /// It is held when a value the line did not surely give is the first.
    /// The variable may then hold what it had. Or it may hold nothing, and
    /// then `zip` reads the other.
    Environment,
}

/// What reading the options found: the words, and the dynamic values.
///
/// Each value that holds dynamic options comes with a reason and its text as
/// written.
pub(crate) struct ZipEnvRead {
    pub(crate) words: Vec<Arg>,
    pub(crate) problems: Vec<(&'static str, Option<String>)>,
}

/// Notes `value` among `slot`'s values.
///
/// Past the most a slot holds, it is noted as one dynamic value.
fn note(slot: &mut Vec<ZipVariableValue>, value: ZipVariableValue) {
    if slot.contains(&value)
        || (slot.contains(&ZipVariableValue::TooLong) && value != ZipVariableValue::TooLong)
    {
        return;
    }
    if slot.len() >= MAX_VALUES {
        slot.push(ZipVariableValue::TooLong);
    } else {
        slot.push(value);
    }
}

impl ZipEnv {
    /// Whether the line set neither variable.
    pub(crate) fn is_empty(&self) -> bool {
        self.zipopt.is_empty() && self.zip.is_empty()
    }

    /// Notes `value` as what the variable `name` holds now, when it is `ZIPOPT`
    /// or `ZIP`.
    ///
    /// The name is compared in any case when `names` is `Folded`, as cmd and
    /// PowerShell read the names of variables. Also tell whether it is one. A
    /// `sure` value takes the place of the ones before it. One the line may not
    /// give is one more.
    pub(crate) fn set(&mut self, name: &str, value: &Arg, names: Names, sure: bool) -> bool {
        let Some(slot) = self.slot(name, names) else {
            return false;
        };
        let value = match value {
            Arg::Known(text) => split(text),
            other => ZipVariableValue::Unknown(other.text().to_string()),
        };
        if sure {
            slot.clear();
        } else if slot.is_empty() {
            note(slot, ZipVariableValue::Environment);
        }
        note(slot, value);
        true
    }

    /// Adds `value` to the end of each value the line gave the variable.
    ///
    /// This is what `ZIPOPT+=value` does.
    ///
    /// The values stay as they were too when the append is not `sure` to
    /// run. When the line gave none, `value` is its whole value.
    pub(crate) fn append(&mut self, name: &str, value: &Arg, names: Names, sure: bool) -> bool {
        let Some(slot) = self.slot(name, names) else {
            return false;
        };
        let mut held = std::mem::take(slot);
        // The line gave it no value: it holds what the environment gave it.
        if held.is_empty() {
            held.push(ZipVariableValue::Environment);
        }
        let mut joined = Vec::new();
        for before in &held {
            joined.push(match (before, value) {
                (ZipVariableValue::Words(_, before), Arg::Known(text)) => {
                    if before.len() + text.len() > MAX_LEN {
                        ZipVariableValue::TooLong
                    } else {
                        split(&format!("{before}{text}"))
                    }
                }
                // The append to what the environment gave it, which is
                // read as nothing: the text alone.
                (ZipVariableValue::Environment, Arg::Known(text)) => split(text),
                (ZipVariableValue::TooLong, Arg::Known(_)) => ZipVariableValue::TooLong,
                (unknown @ ZipVariableValue::Unknown(_), Arg::Known(_)) => unknown.clone(),
                (_, other) => ZipVariableValue::Unknown(other.text().to_string()),
            });
        }
        let kept = if sure { Vec::new() } else { held };
        for value in kept.into_iter().chain(joined) {
            note(slot, value);
        }
        true
    }

    /// Adds every value `other` holds to the ones held.
    pub(crate) fn merge(&mut self, other: &Self) {
        for value in &other.zipopt {
            note(&mut self.zipopt, value.clone());
        }
        for value in &other.zip {
            note(&mut self.zip, value.clone());
        }
    }

    /// Reads `export ZIPOPT` (`declare -x`) of a value set another way.
    ///
    /// The values the line gave stay. With none, the value is dynamic (`read`,
    /// `printf -v`). It returns whether `name` is one of the variables.
    pub(crate) fn export(&mut self, name: &str, source: &str) -> bool {
        let Some(slot) = self.slot(name, Names::Exact) else {
            return false;
        };
        if slot.is_empty() {
            slot.push(ZipVariableValue::Unknown(source.to_string()));
        }
        true
    }

    fn slot(&mut self, name: &str, names: Names) -> Option<&mut Vec<ZipVariableValue>> {
        let is = |full: &str| {
            if names == Names::Folded {
                name.eq_ignore_ascii_case(full)
            } else {
                name == full
            }
        };
        if is("ZIPOPT") {
            Some(&mut self.zipopt)
        } else if is("ZIP") {
            Some(&mut self.zip)
        } else {
            None
        }
    }

    /// Returns the options `zip` reads before its own, from every value a variable may hold.
    ///
    /// `ZIP` counts unless every `ZIPOPT` the line may give is a value of words
    /// it knows. With no such value, or with a dynamic value, which may be
    /// empty, `zip` may read `ZIP` instead.
    pub(crate) fn read(&self) -> ZipEnvRead {
        let mut read = ZipEnvRead {
            words: Vec::new(),
            problems: Vec::new(),
        };
        let mut add = |value: &ZipVariableValue| match value {
            ZipVariableValue::Words(words, _) => read
                .words
                .extend(words.iter().map(|word| Arg::Known(word.clone()))),
            ZipVariableValue::Unknown(text) => read.problems.push((
                "gives zip options only known when it runs",
                Some(text.clone()),
            )),
            ZipVariableValue::TooLong => read
                .problems
                .push(("gives zip options too long to read", None)),
            ZipVariableValue::Environment => {}
        };
        let known = !self.zipopt.is_empty()
            && self.zipopt.iter().all(
                |value| matches!(value, ZipVariableValue::Words(words, _) if !words.is_empty()),
            );
        for value in &self.zipopt {
            add(value);
        }
        if !known {
            for value in &self.zip {
                add(value);
            }
        }
        read
    }
}

/// Splits `text` as `zip` splits it (`envargs`).
///
/// It is split at white space. A word that starts with `"` runs to the next `"`
/// and is read without the quotes.
fn split(text: &str) -> ZipVariableValue {
    if text.len() > MAX_LEN {
        return ZipVariableValue::TooLong;
    }
    let mut words = Vec::new();
    let mut rest = text.trim_start_matches(|c: char| c.is_ascii_whitespace());
    while !rest.is_empty() {
        if words.len() == MAX_WORDS {
            return ZipVariableValue::TooLong;
        }
        let (word, after) = match rest.strip_prefix('"') {
            Some(quoted) => quoted.split_once('"').unwrap_or((quoted, "")),
            None => rest
                .split_once(|c: char| c.is_ascii_whitespace())
                .unwrap_or((rest, "")),
        };
        words.push(word.to_string());
        rest = after.trim_start_matches(|c: char| c.is_ascii_whitespace());
    }
    ZipVariableValue::Words(words.into(), text.into())
}

#[cfg(test)]
mod tests {
    use super::{split, ZipVariableValue};

    fn words(text: &str) -> Vec<String> {
        match split(text) {
            ZipVariableValue::Words(words, _) => words.to_vec(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_value_is_split_as_zip_splits_it() {
        assert_eq!(words(" -q  -m "), ["-q", "-m"]);
        assert_eq!(words("\"-m\""), ["-m"]);
        assert_eq!(words("-q \"-x a b\" -m"), ["-q", "-x a b", "-m"]);
        assert_eq!(words("\"-m"), ["-m"]);
        assert!(words("  ").is_empty());
        assert!(matches!(
            split(&"-q ".repeat(65)),
            ZipVariableValue::TooLong
        ));
        assert!(matches!(
            split(&"q".repeat(1025)),
            ZipVariableValue::TooLong
        ));
    }
}
