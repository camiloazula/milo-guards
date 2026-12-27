//! The rules about a command the line hands on as text.
//!
//! A shell or an interpreter may run what it reads from its input, and a
//! download piped into it counts. The line may show the text a shell reads, as
//! in `echo 'rm -rf ~' | sh`. It may also print the name of a program, as in
//! `$(echo rm) -rf ~`. Text the line shows is judged as a line of its own.

use std::collections::HashSet;
use std::rc::Rc;

use milo_guards_core::reasons::UNREAD;

use super::data::printed_text;
use super::Checker;
use crate::finding_message::Message;
use crate::unit::{Arg, InputReader, Unit};
use crate::{Purpose, Rule, Shell};

impl Checker<'_> {
    /// Judges a shell or an interpreter reading what to run from its input.
    ///
    /// A download piped into it is a downloaded script.
    pub(super) fn judge_runs_its_input(&mut self, unit: &Unit, reads: InputReader) {
        let downloaded = unit
            .stage
            .is_some_and(|stage| self.pipeline_index.follows_download(stage));
        match (reads, downloaded) {
            (InputReader::Shell | InputReader::Interpreter, true) => {
                self.add_finding(Rule::RunDownloaded, Message::run_downloaded(), None);
            }
            (InputReader::Shell, false) => {
                self.add_finding(Rule::RunInput, "runs commands read from its input", None);
            }
            (InputReader::Interpreter, false) => {
                self.add_finding(Rule::Unknown, UNREAD, None);
            }
            (InputReader::Nothing, _) => {}
        }
    }

    /// Judges the text the line shows that the unit at `at` reads and runs.
    ///
    /// Each text a shell is shown is judged as lines of its own, from the unit's
    /// folder. This only adds findings: what [`Self::judge_runs_its_input`] says
    /// of the unit, the program `key`, stays.
    pub(super) fn judge_input_shown(&mut self, at: usize, unit: &Unit, key: &str) {
        if unit.reads != InputReader::Shell || reads_windows_language(key) {
            return;
        }
        let Some(texts) = self.texts_shown(at, unit) else {
            return;
        };
        let mark = self.findings_mark();
        // The last text is all a group prints, so it is judged first, while the
        // budget lasts.
        for text in texts.iter().rev() {
            // The dynamic parts of a template stay dynamic in the line.
            if let Arg::Known(text) | Arg::Template { text, .. } = text {
                self.judge_shown_line(unit, unit.dir.clone(), text);
            }
        }
        // The readings of one text often find the same.
        let mut said = HashSet::new();
        let found = self.take_findings_since(mark);
        self.found
            .extend(found.into_iter().filter(|found| said.insert(found.clone())));
    }

    /// Returns the texts the line shows the unit at `at` is given.
    ///
    /// What a pipe brings is not shown when the line's `echo` or `printf` is not
    /// the shell's or the system's. It is then a function, an alias or a program
    /// such as `./echo`. See [`Self::shown_input`].
    fn texts_shown(&mut self, at: usize, unit: &Unit) -> Option<Rc<Vec<Arg>>> {
        // Past the count of units read, the line is not scanned again.
        let texts = self.shown_input(at)?;
        if unit.stdin.is_none() && !self.prints_as_written() {
            return Some(Rc::default());
        }
        Some(texts)
    }

    /// Returns whether no `echo` or `printf` of the line is one of its own.
    fn prints_as_written(&self) -> bool {
        let names = ["echo", "printf"];
        let redefined = names
            .iter()
            .any(|name| self.split.defines_function(name) || self.split.is_alias(name));
        !redefined
            && self.split.units().iter().all(|unit| {
                !unit.key().is_some_and(|key| names.contains(&key.as_str()))
                    || unit.program.known().is_some_and(|program| {
                        !program.contains('/')
                            || program.starts_with("/bin/")
                            || program.starts_with("/usr/bin/")
                    })
            })
    }

    /// Notes the files the text a shell reads writes, for the unit at `at`.
    ///
    /// A later run of one runs a script the same line writes. A line with more
    /// shells reading their input than are read may write any file.
    pub(super) fn note_input_writes(&mut self, at: usize, unit: &Unit) {
        let other_language = unit.key().is_none_or(|key| reads_windows_language(&key));
        if unit.reads != InputReader::Shell || other_language {
            return;
        }
        let Some(texts) = self.texts_shown(at, unit) else {
            self.line_writes.note_any_file();
            return;
        };
        for text in texts.iter() {
            if let Arg::Known(text) | Arg::Template { text, .. } = text {
                self.note_line_writes(unit, text);
            }
        }
    }

    /// Judges what runs when `echo` in a substitution prints the program's name.
    ///
    /// The program word is one substitution, quoted or not, and its one command
    /// is an `echo` or `printf` of known words. The words it prints and the
    /// unit's arguments are then judged as a program and its words
    /// (`$(echo rm) -rf ~`).
    pub(super) fn judge_if_program_printed(&mut self, unit: &Unit) {
        let Some(body) = substitution_body(&unit.program) else {
            return;
        };
        let split = crate::unit::split(body, Shell::Posix, Purpose::Judge);
        let [echo] = split.units() else {
            return;
        };
        if !split.findings().is_empty()
            || !split.writes().is_empty()
            || !split.redirects().is_empty()
        {
            return;
        }
        let Some(printed) = printed_text(echo) else {
            return;
        };
        let words = printed
            .split_ascii_whitespace()
            .map(|word| Arg::Known(word.to_string()))
            .chain(unit.args.iter().cloned())
            .collect();
        self.judge_shown(unit, unit.dir.clone(), words);
    }
}

/// Returns whether the program `key` reads cmd's or PowerShell's language.
pub(super) fn reads_windows_language(key: &str) -> bool {
    matches!(key, "cmd" | "powershell" | "pwsh" | "invoke-expression")
}

/// Returns what is inside `program`, when it is one `$(…)` or backtick substitution.
///
/// A backtick substitution with a backslash or another backtick is not taken:
/// the shell reads those first.
fn substitution_body(program: &Arg) -> Option<&str> {
    if !program.is_unknown() {
        return None;
    }
    let word = program.text();
    let word = word
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or(word);
    let dollar = word
        .strip_prefix("$(")
        .and_then(|rest| rest.strip_suffix(')'))
        // `$((…))` is arithmetic.
        .filter(|body| !body.starts_with('('));
    dollar.or_else(|| {
        word.strip_prefix('`')
            .and_then(|rest| rest.strip_suffix('`'))
            .filter(|body| !body.contains(['`', '\\']))
    })
}
