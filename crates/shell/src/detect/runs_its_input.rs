//! The rules about a command the line hands on as text.
//!
//! A shell or an interpreter may run what it reads from its input, and a
//! download piped into it counts. The line may show the text a shell reads, as
//! in `echo 'rm -rf ~' | sh`. It may also print the name of a program, as in
//! `$(echo rm) -rf ~`. Text the line shows is judged as a line of its own.

use std::collections::HashSet;

use milo_guards_core::reasons::UNREAD;

use super::data::printed_text;
use super::Checker;
use crate::finding_message::Message;
use crate::launch::ShellFamily;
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

    /// Judges what the unit at `at`, the program `key`, reads and runs from its input.
    ///
    /// A shell's input that the line shows is judged as lines of its own. When
    /// that is all the shell reads, nothing more is said. Otherwise the unit is
    /// judged as [`Self::judge_runs_its_input`] says, too.
    pub(super) fn judge_own_input(&mut self, at: usize, unit: &Unit, key: &str) {
        let downloaded = unit
            .stage
            .is_some_and(|stage| self.pipeline_index.follows_download(stage));
        if unit.reads == InputReader::Shell
            && !downloaded
            && self.judge_if_input_shown(at, unit, key)
        {
            return;
        }
        self.judge_runs_its_input(unit, unit.reads);
    }

    /// Judges the text the line shows a shell reads, and returns whether that is all.
    ///
    /// It is all when each of these holds:
    /// - the line shows every text the shell reads, and each is known;
    /// - each text was judged (see [`Self::judge_if_line_shown`]);
    /// - the shell is a POSIX one, the sole reader of that input;
    /// - the line sets no variable that may change what the text runs.
    fn judge_if_input_shown(&mut self, at: usize, unit: &Unit, key: &str) -> bool {
        if reads_windows_language(key) || !self.is_run_here(unit) {
            return false;
        }
        let Some(input) = self.shown_input(at) else {
            return false;
        };
        let mut whole = !input.unseen && !input.texts.is_empty();
        // The readings of one text often find the same.
        let mut said = HashSet::new();
        // The last text is all a group prints, so it is judged first, while the
        // budget lasts.
        for text in input.texts.iter().rev() {
            let copy = self.findings_mark();
            whole &= match text {
                Arg::Known(text) => self.judge_if_line_shown(unit, text),
                // The dynamic parts stay dynamic in the line that is judged.
                Arg::Template { text, .. } => {
                    self.judge_if_line_shown(unit, text);
                    false
                }
                Arg::Unknown(_) | Arg::Input | Arg::Null => false,
            };
            let found = self.take_findings_since(copy);
            self.found
                .extend(found.into_iter().filter(|found| said.insert(found.clone())));
        }
        // A line judged alone does not see them (`export PATH=…`,
        // `GIT_CONFIG_GLOBAL=…`).
        whole && !self.may_change_programs && self.is_sole_reader(at, unit, key)
    }

    /// Returns whether a POSIX shell is surely the one reader of its input.
    ///
    /// Another command of a group may take part of the input first
    /// (`{ read a; sh; }`). The builtin `source` reads into the line's own
    /// shell. The shells fish and csh read another language.
    fn is_sole_reader(&self, at: usize, unit: &Unit, key: &str) -> bool {
        let posix = ShellFamily::of(key).is_some_and(|family| {
            !matches!(
                family,
                ShellFamily::Fish | ShellFamily::Csh | ShellFamily::Tcsh
            )
        });
        posix
            && !self.split.copies_input()
            && match &unit.stdin {
                Some(Arg::Known(_)) => !self.split.shares_text_fed(at),
                Some(_) => false,
                None => unit.stage.is_some_and(|stage| {
                    stage.index > 0
                        && self.pipeline_index.units_at((stage.pipeline, stage.index)) == [at]
                }),
            }
    }

    /// Notes the files the text a shell reads writes, for the unit at `at`.
    ///
    /// A later run of one runs a script the same line writes. A line with more
    /// shells reading their input than are read may write any file.
    pub(super) fn note_input_writes(&mut self, at: usize, unit: &Unit) {
        let other_language = unit.key().is_none_or(|key| reads_windows_language(&key));
        if unit.reads != InputReader::Shell || other_language || !self.is_run_here(unit) {
            return;
        }
        let Some(input) = self.shown_input(at) else {
            self.line_writes.note_any_file();
            return;
        };
        for text in &input.texts {
            if let Arg::Known(text) | Arg::Template { text, .. } = text {
                self.note_line_writes(unit, text);
            }
        }
    }

    /// Judges what runs when `echo` in a substitution prints the program's name.
    ///
    /// It returns whether it was judged. The program word is one substitution,
    /// and its one command is an `echo` or `printf` of known words. The words it
    /// prints and the unit's arguments are then judged as a program and its
    /// words (`$(echo rm) -rf ~`).
    pub(super) fn judge_if_program_printed(&mut self, unit: &Unit) -> bool {
        let Some(body) = substitution_body(&unit.program) else {
            return false;
        };
        let split = crate::unit::split(body, Shell::Posix, Purpose::Judge);
        let [echo] = split.units() else {
            return false;
        };
        if !split.findings().is_empty()
            || !split.writes().is_empty()
            || !split.redirects().is_empty()
        {
            return false;
        }
        let Some(printed) = printed_text(echo) else {
            return false;
        };
        let words = printed
            .split_ascii_whitespace()
            .map(|word| Arg::Known(word.to_string()))
            .chain(unit.args.iter().cloned())
            .collect();
        self.judge_if_words_shown(unit, words)
    }
}

/// Returns whether the program `key` reads cmd's or PowerShell's language.
fn reads_windows_language(key: &str) -> bool {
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
