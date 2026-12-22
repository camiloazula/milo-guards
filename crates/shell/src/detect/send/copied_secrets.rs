//! The copies a line makes, and the files they put a secret into.
//!
//! A copy is a copy, a link, a pack or a redirect. A file copied from a
//! secret holds it too, and so does a copy of that file.

use super::copies::{candidates, copied_by, network_device, Copied};
use super::secrets::Lookup;
use super::tables::NAMES_ONLY;
use super::{Copy, Hit};
use crate::detect::Checker;
use crate::unit::{Arg, Unit};
use std::borrow::Cow;
use std::collections::HashMap;

/// Every copy the line makes from one file into another.
pub(super) struct LineCopies {
    /// The copies, each with its paths placed.
    pub(super) copies: Vec<Copy>,
    /// Whether some command copies into more paths than are followed.
    ///
    /// See [`copied_by`].
    pub(super) unlisted: bool,
}

impl Checker<'_> {
    /// Returns every copy the line makes from one file into another.
    ///
    /// A copy here is a copy, a link, a pack or a redirect: what one file
    /// holds, the other then holds.
    pub(super) fn all_copies(&self) -> LineCopies {
        let units = self.split.units();
        let mut found = Vec::new();
        let mut unlisted = false;
        for (at, unit) in units.iter().enumerate() {
            let Some(key) = unit.key() else { continue };
            let Some(copies) = copied_by(unit, &key, self.resolver) else {
                unlisted = true;
                continue;
            };
            found.extend(
                copies
                    .into_iter()
                    .filter_map(|copied| self.placed_copy(at, copied)),
            );
        }
        // `cat a > b`, `sort < a > b`: what a command reads, its output holds.
        for redirect in self
            .split
            .redirects()
            .iter()
            .filter(|redirect| !redirect.text && !redirect.input)
        {
            let Some(to) = redirect.target.known().filter(|file| !network_device(file)) else {
                continue;
            };
            let inputs = self
                .split
                .redirects()
                .iter()
                .filter(|other| other.input && !other.text && other.units == redirect.units)
                .map(|other| (redirect.units.start, other.target.clone()));
            let read = redirect.units.clone().flat_map(|at| {
                let unit = units.get(at);
                let key = unit.and_then(Unit::key);
                let prints = key.as_deref().is_some_and(|key| NAMES_ONLY.contains(&key));
                unit.filter(|_| !prints)
                    .zip(key)
                    .map(|(unit, key)| candidates(unit, &key))
                    .unwrap_or_default()
                    .into_iter()
                    .map(move |from| (at, from.into_owned()))
            });
            let all: Vec<(usize, Arg)> = read.chain(inputs).collect();
            for (at, from) in all {
                let copied = Copied {
                    from,
                    to: to.to_string(),
                    whole: false,
                    workspace: false,
                };
                found.extend(self.placed_copy(at, copied));
            }
        }
        LineCopies {
            copies: found,
            unlisted,
        }
    }

    /// Returns the copy that the unit at `at` makes, with its paths placed.
    ///
    /// `None` when there is no such unit, or the file it writes has no place.
    fn placed_copy(&self, at: usize, copied: Copied) -> Option<Copy> {
        let Copied {
            from,
            to,
            whole,
            workspace,
        } = copied;
        let unit = self.split.unit(at)?;
        let file = |text: &str| {
            self.resolver.file_key(
                unit.dir.as_deref(),
                &Arg::Known(text.to_string()),
                unit.shell,
            )
        };
        let to_key = file(&to)?;
        let from_key = self
            .resolver
            .file_key(unit.dir.as_deref(), &from, unit.shell);
        Some(Copy {
            at,
            from,
            from_key,
            to: to_key,
            target: to,
            whole,
            workspace,
        })
    }

    /// Returns `written` with every file the copies put a secret into.
    ///
    /// A copy puts a secret into its file when its source is one of these:
    /// - a secret by its name;
    /// - the workspace or the home folder, for a copy of a whole folder;
    /// - a file already known to hold one.
    ///
    /// A copy of that counts too, to any depth, each file once.
    pub(super) fn writes_with_copied_secrets(
        &self,
        copies: &[Copy],
        mut written: HashMap<String, Hit>,
    ) -> HashMap<String, Hit> {
        let mut from: HashMap<&str, Vec<&Copy>> = HashMap::new();
        let mut work: Vec<String> = written.keys().cloned().collect();
        for copy in copies {
            if let Some(key) = &copy.from_key {
                from.entry(key.as_str()).or_default().push(copy);
            }
            if let Some(hit) = self.copied_secret(copy) {
                copy_holds(&mut written, &mut work, copy, hit.words);
            }
        }
        while let Some(key) = work.pop() {
            let Some(words) = written.get(&key).map(|hit| hit.words.clone()) else {
                continue;
            };
            for copy in from.get(key.as_str()).into_iter().flatten() {
                copy_holds(&mut written, &mut work, copy, words.clone());
            }
        }
        written
    }

    /// Returns the secret `copy` copies from, by its source alone.
    ///
    /// It is a secret by its name, or the workspace or home folder copied
    /// whole.
    fn copied_secret(&self, copy: &Copy) -> Option<Hit> {
        let unit = self.split.unit(copy.at)?;
        let lookup = Lookup {
            home: copy.whole,
            glob: true,
        };
        self.secret_named_by_given_writes(unit, &copy.from, lookup, &HashMap::new())
            .or_else(|| {
                copy.workspace
                    .then(|| self.hit_if_holds_workspace(unit, &copy.from))
                    .flatten()
            })
    }
}

/// Records that the file `copy` writes holds the secret `words` name.
///
/// It is queued so a copy of it counts too. A file already recorded keeps its
/// first secret.
fn copy_holds(
    written: &mut HashMap<String, Hit>,
    work: &mut Vec<String>,
    copy: &Copy,
    words: Cow<'static, str>,
) {
    if written.contains_key(&copy.to) {
        return;
    }
    written.insert(
        copy.to.clone(),
        Hit {
            words,
            target: copy.target.clone(),
            from: None,
        },
    );
    work.push(copy.to.clone());
}
