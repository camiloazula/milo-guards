//! Holds what the runners of the guards that judge on `Paths` share.
//!
//! They share the case format of `cases.rs`.
//!
//! The `cases` module is beside this one. This module shares the reading of a
//! rule's wire name, of the words of an answer, and of a `paths` line. It also
//! shares the loop over the cases of a file. Each guard's own runner says what
//! the words mean for it.
//!
//! It uses `std` and the core's own types. The code reader, which builds on no
//! guard, does not use it.

#![allow(
    dead_code,
    unreachable_pub,
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::disallowed_types,
    reason = "a test reads its case files from the crate's `tests/cases`"
)]

use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::path::PathBuf;

use milo_guards_core::{Link, Paths, Protected, RuleName, Secret};

use crate::cases::{declaration, read, repeated, NamedKind, Record, Word};

/// Returns the comma-separated items of `value`, none of them empty.
pub fn list(value: &str) -> Result<Vec<&str>, String> {
    let items: Vec<&str> = value.split(',').collect();
    if items.iter().any(|item| item.is_empty()) {
        return Err(format!("an empty item in `{value}`"));
    }
    Ok(items)
}

/// Returns the rule of a wire name, among `all` the guard's rules.
pub fn rule<R: RuleName>(all: &[R], name: &str) -> Result<R, String> {
    all.iter()
        .copied()
        .find(|rule| rule.name() == name)
        .ok_or_else(|| format!("an unknown rule `{name}`"))
}

/// Returns the rules of a comma-separated list of wire names.
pub fn rules<R: RuleName>(all: &[R], value: &str) -> Result<Vec<R>, String> {
    list(value)?
        .into_iter()
        .map(|name| rule(all, name))
        .collect()
}

/// Returns the groups of a comma-separated list of `/`-joined wire names
/// (`finds=`).
pub fn rule_groups<R: RuleName>(all: &[R], value: &str) -> Result<Vec<Vec<R>>, String> {
    list(value)?
        .iter()
        .map(|group| group.split('/').map(|name| rule(all, name)).collect())
        .collect()
}

/// Whether an answer names one rule.
///
/// It does when it has a `first`, or its `finds` is one group of one rule.
pub fn names_one_rule<R>(first: Option<R>, finds: &[Vec<R>]) -> bool {
    first.is_some() || (finds.len() == 1 && finds[0].len() == 1)
}

/// Returns the answer the words of a case give, or every refusal.
///
/// Each word is added to a default `E` by `add`, as a name and its value. A
/// name given twice is refused. The whole is held to `whole`.
pub fn answer_of<E: Default>(
    words: &[Word],
    mut add: impl FnMut(&mut E, &str, Option<&str>) -> Result<(), String>,
    whole: impl FnOnce(&E) -> Result<(), String>,
) -> Result<E, Vec<String>> {
    let mut expect = E::default();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut refused = Vec::new();
    for word in words {
        let (name, value) = match word {
            Word::Bare(name) => (name.as_str(), None),
            Word::Field(name, value) => (name.as_str(), Some(value.as_str())),
        };
        if !seen.insert(name) {
            refused.push(format!("`{name}` twice"));
            continue;
        }
        if let Err(why) = add(&mut expect, name, value) {
            refused.push(why);
        }
    }
    if refused.is_empty() {
        if let Err(why) = whole(&expect) {
            refused.push(why);
        }
    }
    if refused.is_empty() {
        Ok(expect)
    } else {
        Err(refused)
    }
}

/// Returns the `Paths` a `paths` line declares, with the name it gives them.
///
/// They are built from `words` and the `machines` declared so far.
pub fn declared_paths(
    words: &[Word],
    machines: &HashMap<String, Paths>,
) -> Result<(String, Paths), String> {
    let declared = declaration(words)?;
    if machines.contains_key(&declared.name) {
        return Err(format!("the paths `{}` are already named", declared.name));
    }
    let mut paths = match (&declared.base, declared.cwd, declared.home) {
        (Some(base), ..) => machines
            .get(base)
            .cloned()
            .ok_or_else(|| format!("no paths named `{base}`"))?,
        (None, Some(cwd), Some(home)) => Paths::new(cwd, home, Vec::<PathBuf>::new()),
        _ => return Err("a `paths` declaration takes `base`, or `cwd` and `home`".to_string()),
    };
    paths.workspaces.extend(declared.workspaces);
    for named in declared.named {
        paths = match named.kind {
            NamedKind::ProtectedFolder => {
                paths.with_protected([Protected::folder(named.path, named.words)])
            }
            NamedKind::ProtectedFile => {
                paths.with_protected([Protected::file(named.path, named.words)])
            }
            NamedKind::SecretFolder => {
                paths.with_secrets([Secret::folder(named.path, named.words)])
            }
            NamedKind::SecretFile => paths.with_secrets([Secret::file(named.path, named.words)]),
        };
    }
    paths = paths.with_drive_mounts(declared.drive_mounts).with_links(
        declared
            .links
            .into_iter()
            .map(|(path, to)| Link::new(path, to)),
    );
    if let Some(home) = declared.windows_home {
        paths = paths.with_windows_home(home);
    }
    Ok((declared.name, paths))
}

/// Returns the cases of `records`, each case line read by a guard's runner with
/// `case`.
///
/// The runner is given the record, its text, and the machines declared so far.
/// A `paths` line declares a machine, added to `machines`. These are refused:
/// - a case with no text, naming the text `text_name` (`PATH`);
/// - a case that repeats another by its `key`: the case's place and what it is
///   judged on.
///
/// Every refusal comes back with where it is.
pub fn cases_of<C, K: Eq + Hash>(
    records: &[Record],
    text_name: &str,
    mut machines: HashMap<String, Paths>,
    mut case: impl FnMut(&Record, &str, &HashMap<String, Paths>) -> Result<C, Vec<String>>,
    key: impl Fn(&C) -> (String, K),
) -> Result<Vec<C>, Vec<String>> {
    let mut cases = Vec::new();
    let mut refused = Vec::new();
    for record in records {
        let result = match (&record.text, record.words.first()) {
            (None, Some(Word::Bare(word))) if word == "paths" => {
                declared_paths(&record.words[1..], &machines)
                    .map(|(name, paths)| {
                        machines.insert(name, paths);
                    })
                    .map_err(|why| vec![why])
            }
            (None, _) => Err(vec![format!("a case with no `| {text_name}`")]),
            (Some(text), _) => case(record, text, &machines).map(|one| cases.push(one)),
        };
        if let Err(whys) = result {
            refused.extend(
                whys.into_iter()
                    .map(|why| format!("{}: {why}", record.origin)),
            );
        }
    }
    refused.extend(repeated(cases.iter().map(&key)));
    if refused.is_empty() {
        Ok(cases)
    } else {
        Err(refused)
    }
}

/// Returns the cases of the file named `name`, read by `cases`.
///
/// Every refusal fails the test.
pub fn load_cases<C>(
    name: &str,
    cases: impl FnOnce(&[Record]) -> Result<Vec<C>, Vec<String>>,
) -> Vec<C> {
    let read = read(name).and_then(|records| cases(&records));
    let refused = read.as_ref().err().cloned().unwrap_or_default();
    assert!(
        refused.is_empty(),
        "{} lines refused:\n{}",
        refused.len(),
        refused.join("\n")
    );
    read.unwrap_or_default()
}

/// Checks every case of the file named `name`: each must have no `wrong`.
pub fn check_cases<C>(
    name: &str,
    cases: impl FnOnce(&[Record]) -> Result<Vec<C>, Vec<String>>,
    wrong: impl Fn(&C) -> Vec<String>,
) {
    let cases = load_cases(name, cases);
    let wrong: Vec<String> = cases.iter().flat_map(wrong).collect();
    assert!(
        wrong.is_empty(),
        "{} of {} cases wrong:\n{}",
        wrong.len(),
        cases.len(),
        wrong.join("\n")
    );
}
