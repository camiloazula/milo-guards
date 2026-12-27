//! The deletes a line runs on another machine over `ssh`.
//!
//! The command `ssh` sends is read as a line. So is the text the line shows
//! that a shell of that machine reads and runs. Only their deletes count:
//! their paths are placed by a resolver that knows nothing of this machine.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use super::feed::Input;
use super::options::words_split;
use super::{BEHIND, MAX_BEHIND};
use crate::arg::OPAQUE;
use crate::detect::runs_its_input::reads_windows_language;
use crate::detect::{hedged, Checker, DELETES_ELSEWHERE, UNREAD_OPTION};
use crate::path::ShellResolver;
use crate::unit::{self, Arg, Dir, InputReader, Split, Unit};
use crate::{Finding, Purpose, Rule, Shell};

/// The most input of remote shells worked out for one line, in bytes.
///
/// Many shells may be given one long text, and each takes a copy of it.
const MAX_GIVEN: usize = 4 * unit::MAX_LEN;

/// The reason for more remote shells reading their input than are read.
const UNREAD_THERE: &str = "runs more commands on another machine than the guard reads";

/// Lists the options of `ssh` that take a value.
const SSH_VALUES: &str = "BbcDEeFIiJLlmOoPpQRSWw";

/// What is kept for the line about the other machines it runs commands on.
#[derive(Default)]
pub(super) struct Away {
    /// What places the paths of those machines, made once.
    resolver: OnceCell<ShellResolver>,
    /// The texts their shells read that are judged already, each with its folder.
    read: RefCell<HashSet<(Dir, String)>>,
    /// How many bytes of input their shells have been worked out to be given.
    given: Cell<usize>,
}

/// Whether the walk for deletes follows the `ssh` commands it meets.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Nested {
    /// It does, in a text a remote shell reads, which no other walk reads.
    Followed,
    /// It does not: the walk of the database clients reaches them.
    Left,
}

impl Checker<'_> {
    /// Judges the deletes of `split`, a line the unit at `at` runs on another machine.
    ///
    /// A shell of that line that reads its input reads what `ssh` is given, or
    /// what the remote line itself shows it.
    pub(super) fn judge_remote_deletes(&mut self, at: usize, split: &Split, nested: Nested) {
        let away = Rc::clone(&self.database_cache.away);
        let resolver = away.resolver.get_or_init(ShellResolver::elsewhere);
        let mut inner = Checker::new(split, resolver);
        inner.database_cache.behind = self.database_cache.behind + 1;
        inner.database_cache.nest = self.database_cache.nest.clone();
        inner.database_cache.away = Rc::clone(&away);
        // What `ssh` is given, worked out once if a shell there reads it.
        let mut given = None;
        for (index, unit) in split.units().iter().enumerate() {
            let Some(key) = unit.key() else {
                continue;
            };
            inner.judge_deletes_there(unit, &key);
            if nested == Nested::Followed && key == "ssh" {
                inner.judge_nested_ssh(index, &unit.args);
            }
            if unit.reads == InputReader::Shell && !reads_windows_language(&key) {
                if given.is_none() {
                    given = self.input_given(at).map(Rc::new);
                }
                if let Some(given) = &given {
                    inner.database_cache.inherited = Some(Rc::clone(given));
                    inner.judge_remote_input(index, unit.dir.clone());
                }
            }
        }
        let mut said = HashSet::new();
        self.found.extend(
            inner
                .found
                .into_iter()
                .filter(|found| said.insert(found.clone())),
        );
    }

    /// Returns what the unit at `at` is given, within what is worked out for a line.
    ///
    /// Past that, it is `None`, and the line is `unknown`.
    fn input_given(&mut self, at: usize) -> Option<Input> {
        let away = Rc::clone(&self.database_cache.away);
        if away.given.get() > MAX_GIVEN {
            self.add_finding(Rule::Unknown, UNREAD_THERE, None);
            return None;
        }
        let input = self.input_passed_through(at);
        let size: usize = input.texts.iter().map(|text| text.text().len()).sum();
        away.given.set(away.given.get().saturating_add(size));
        Some(input)
    }

    /// Judges what the line shows a shell of another machine reads and runs.
    ///
    /// The shell is the unit at `at`, run in `folder`, or the one `ssh` starts
    /// for that unit. Each text is judged once from a folder, on a budget like
    /// that of the commands the line shows, and of its own.
    pub(super) fn judge_remote_input(&mut self, at: usize, folder: Dir) {
        let Some(input) = self.input_given(at) else {
            return;
        };
        for text in input.texts {
            let (Arg::Known(text) | Arg::Template { text, .. }) = text else {
                continue;
            };
            let away = Rc::clone(&self.database_cache.away);
            if !away
                .read
                .borrow_mut()
                .insert((folder.clone(), text.clone()))
            {
                continue;
            }
            if self.database_cache.behind >= MAX_BEHIND {
                self.add_finding(Rule::Unknown, BEHIND, None);
                return;
            }
            if !self.database_cache.nest.for_remote().take(text.len()) {
                self.add_finding(Rule::Unknown, UNREAD_THERE, None);
                return;
            }
            let split = match &folder {
                Some(folder) => {
                    let mut words = vec![Arg::Known("-C".to_string()), (**folder).clone()];
                    words.extend(["sh", "-c"].map(|word| Arg::Known(word.to_string())));
                    words.push(Arg::Known(text));
                    words_split(Arg::Known("env".to_string()), words)
                }
                None => unit::split(&text, Shell::Posix, Purpose::Judge),
            };
            // What the grammar cannot read is risky there as it is here.
            self.found.extend(
                split
                    .findings()
                    .iter()
                    .filter(|finding| finding.rule == Rule::Unreadable)
                    .cloned(),
            );
            self.judge_remote_deletes(at, &split, Nested::Followed);
        }
    }

    /// Judges the deletes of an `ssh` in a text a remote shell reads.
    fn judge_nested_ssh(&mut self, at: usize, args: &[Arg]) {
        let Some(words) = remote_words(args) else {
            return;
        };
        if words.is_empty() {
            self.judge_remote_input(at, None);
            return;
        }
        let known: Option<Vec<&str>> = words.iter().map(Arg::known).collect();
        let Some(known) = known else {
            return;
        };
        if self.database_cache.behind >= MAX_BEHIND {
            self.add_finding(Rule::Unknown, BEHIND, words.first());
            return;
        }
        let split = unit::split(&known.join(" "), Shell::Posix, Purpose::Judge);
        self.judge_remote_deletes(at, &split, Nested::Followed);
    }

    /// Judges `unit` of a line run on another machine, if it is a program that deletes.
    ///
    /// It is judged from each folder that machine's line may be in.
    fn judge_deletes_there(&mut self, unit: &Unit, key: &str) {
        let start = self.found.len();
        if !self.judge_if_deletes(unit, key) {
            return;
        }
        for dir in unit.others() {
            self.judge_if_deletes(&unit.in_folder(dir), key);
        }
        let found = self.found.split_off(start);
        self.found.extend(
            found
                .into_iter()
                .filter(|finding| finding.rule == Rule::Delete)
                .map(deleted_elsewhere),
        );
    }
}

/// Returns `finding`, a delete another machine makes, in the words of one.
fn deleted_elsewhere(finding: Finding) -> Finding {
    // A delete only a hidden option makes stays one that may be made.
    let reason = if finding.reason.ends_with(UNREAD_OPTION) {
        hedged(DELETES_ELSEWHERE)
    } else {
        DELETES_ELSEWHERE.to_string()
    };
    Finding {
        rule: Rule::Delete,
        reason,
        // The stand-in for an expansion is no word of the line to show.
        target: finding.target.filter(|target| !target.contains(OPAQUE)),
        instead: None,
    }
}

/// Returns the words of the command `ssh` with `args` sends to its host.
///
/// They are empty when it sends none, and `None` when it names no host.
pub(super) fn remote_words(args: &[Arg]) -> Option<&[Arg]> {
    let mut host = false;
    let mut at_command = None;
    let mut index = 0;
    while let Some(arg) = args.get(index) {
        index += 1;
        let Some(text) = arg.known() else {
            if host {
                at_command = Some(index - 1);
                break;
            }
            host = true;
            continue;
        };
        if text == "--" {
            if host {
                at_command = Some(index);
                break;
            }
            continue;
        }
        match text.strip_prefix('-').filter(|rest| !rest.is_empty()) {
            Some(letters) => {
                // The first letter that takes a value takes the rest of the
                // word, or the next word.
                if let Some(at) = letters.find(|c: char| SSH_VALUES.contains(c)) {
                    if at + 1 == letters.len() {
                        index += 1;
                    }
                }
            }
            None if host => {
                at_command = Some(index - 1);
                break;
            }
            None => host = true,
        }
    }
    host.then(|| {
        at_command
            .and_then(|start| args.get(start..))
            .unwrap_or_default()
    })
}
