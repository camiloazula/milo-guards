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
use crate::arg::{may_split, starts_as_option, OPAQUE};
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

/// The most expansions before the host of `ssh` that are read as options too.
const MAX_OPTION_WORDS: usize = 3;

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
pub(super) enum NestedSsh {
    /// It does, in a text a remote shell reads, which no other walk reads.
    Followed,
    /// It does not: the walk of the database clients reaches them.
    Left,
}

impl Checker<'_> {
    /// Judges the deletes of `split`, run on another machine by unit `at`.
    ///
    /// A shell of that line that reads its input reads what `ssh` is given, or
    /// what the remote line itself shows it.
    pub(super) fn judge_remote_deletes(&mut self, at: usize, split: &Split, nested: NestedSsh) {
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
            if nested == NestedSsh::Followed && key == "ssh" {
                inner.judge_ssh(index, &unit.args, nested);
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
                .map(without_stand_in)
                .filter(|found| said.insert(found.clone())),
        );
    }

    /// Returns what the unit at `at` is given, within the line's bound.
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
            self.add_unread_there(&split);
            self.judge_remote_deletes(at, &split, NestedSsh::Followed);
        }
    }

    /// Judges `unit`, on another machine, if it is a deleting program.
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
        target: finding.target,
        instead: None,
    }
}

/// Returns `finding` with no target that is the stand-in for an expansion.
///
/// The stand-in is no word of the line to show.
pub(super) fn without_stand_in(finding: Finding) -> Finding {
    Finding {
        target: finding.target.filter(|target| !target.contains(OPAQUE)),
        ..finding
    }
}

/// Returns the words `ssh` with `args` sends to its host, for each reading.
///
/// A bare expansion where the host stands may instead be options (`ssh
/// $SSH_OPTS prod …`). The host is then a later word, so the line is read both
/// ways. There is no reading when `args` name no host.
pub(super) fn remote_readings(args: &[Arg], shell: Shell) -> Vec<&[Arg]> {
    let mut readings = Vec::new();
    let mut rest = args;
    while let Some((host, words)) = remote_words(rest) {
        // A later word is no host when it holds a space, as a command does.
        let spaced = host
            .known()
            .is_some_and(|text| text.contains(char::is_whitespace));
        if spaced && !readings.is_empty() {
            break;
        }
        readings.push(words);
        if readings.len() > MAX_OPTION_WORDS || !may_be_options(host, shell) {
            break;
        }
        let after = rest.iter().position(|arg| std::ptr::eq(arg, host));
        rest = after.and_then(|at| rest.get(at + 1..)).unwrap_or_default();
    }
    readings
}

/// Whether `arg`, where the host stands, may be `ssh`'s options instead.
///
/// It is an expansion the shell splits into words (`$SSH_OPTS`,
/// `"${OPTS[@]}"`). One that names a user and a host (`$USER@$HOST`) is a host.
fn may_be_options(arg: &Arg, shell: Shell) -> bool {
    let text = arg.text().trim_start_matches('"');
    let names_user = text
        .get(1..)
        .unwrap_or_default()
        .split('@')
        .skip(1)
        .any(|after| after.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '$'));
    may_split(arg, shell) && text.starts_with(['$', '`', '%', '!', '@']) && !names_user
}

/// Returns the host `ssh` with `args` names, and the words it sends it.
///
/// The words are empty when it sends none. It is `None` when it names no host.
fn remote_words(args: &[Arg]) -> Option<(&Arg, &[Arg])> {
    let mut host = None;
    let mut at_command = None;
    let mut index = 0;
    while let Some(arg) = args.get(index) {
        index += 1;
        let Some(text) = arg.known() else {
            if host.is_some() {
                at_command = Some(index - 1);
                break;
            }
            // A dynamic option holds its value (`-p$PORT`).
            if !starts_as_option(arg) {
                host = Some(arg);
            }
            continue;
        };
        if text == "--" {
            if host.is_some() {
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
            None if host.is_some() => {
                at_command = Some(index - 1);
                break;
            }
            None => host = Some(arg),
        }
    }
    let words = at_command.and_then(|start| args.get(start..));
    Some((host?, words.unwrap_or_default()))
}
