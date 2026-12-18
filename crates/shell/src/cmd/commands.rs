//! Building the units of one cmd command.
//!
//! The units are its name, its arguments and the splits of what it runs.

use std::ops::Range;

use tree_sitter::Node;

use super::{
    blank_after_join, expand_variables, is_built_in, parts, raw_arguments, span, uncaret,
    CmdProgram, CmdWalker, Recorded, DELIMITERS,
};
use crate::cmd::node_kinds;
use crate::powershell::native;
use crate::unit::{Arg, Stage, Unit, WordSpan};
use crate::words::source_text;
use crate::{launch, unit, Rule, Shell};

impl CmdWalker<'_> {
    /// Adds a command as the program its first word names.
    ///
    /// A `call`, `if` or `for` read here is one [`Self::statement`] did not
    /// read as the statement it is. It is spelled in a way that function does
    /// not know (`call^,rd`), so what it runs cannot be read. A `call` of a
    /// label (`call:sub`) runs no program.
    #[inline(never)]
    pub(super) fn command(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let Some((word, after)) = parts(node, self.source) else {
            return;
        };
        self.note_joined_blank(&word);
        let (args, spans) = self.args(&after);
        let mut readings = self.word(&word);
        self.skip_rem(node, &word, &readings, level);
        let recorded = if self.split.is_locating() {
            self.spots(&word, &readings, &args, &spans)
        } else {
            None
        };
        self.read_before_dot(&mut readings, &args);
        if runs_unread_statement(&readings) {
            self.split.problem(
                Rule::Unreadable,
                "runs a call, if or for that cannot be read",
                None,
            );
        }
        let mut units = Vec::new();
        for reading in readings {
            let raw = raw_arguments(&reading, &after).and_then(|range| self.source.get(range));
            // The words of the reading they were kept for.
            let words = recorded.as_ref().filter(|recorded| {
                recorded.program == reading.program && recorded.first == reading.first.len()
            });
            let mut unit = self.unit(reading, args.clone(), spans.clone(), &after, stage);
            if let Some(words) = words {
                unit.words = self.unit_words(&unit, words, &args, &after);
            }
            if let Some(raw) = raw {
                // Only a unit with words kept for its ranges (see
                // `crate::located`) is compared.
                let before = unit.words.0.is_some().then(|| unit.args.clone());
                self.own_split(&mut unit, raw);
                // The program split its words again: they are not the
                // grammar's.
                if before.is_some_and(|before| unit.args != before) {
                    unit.words = crate::located::Worded::default();
                }
            }
            units.push(unit);
        }
        launch::add_readings(self.split, units, self.depth);
    }

    /// Skips a `rem` read as a command's word (`rem.`, `rem/`, `rem,`, `r^em`).
    ///
    /// What follows it is skipped, as a comment's text is. That includes the
    /// line a caret and a line break join to it (see [`Self::joined_line`]).
    fn skip_rem(
        &mut self,
        node: Node<'_>,
        word: &[Node<'_>],
        readings: &[CmdProgram],
        level: usize,
    ) {
        if readings.iter().any(|reading| {
            reading
                .program
                .known()
                .is_some_and(|program| program.eq_ignore_ascii_case("rem"))
        }) {
            if let Some(range) = span(word) {
                let skipped = source_text::slice(self.source, range.end..node.end_byte());
                self.joined_after(node, skipped, level);
            }
        }
    }

    /// Notes the built-in cmd may read before the dot, as in `call.bat` and
    /// `for.exe`.
    ///
    /// Such a `call` is read as what it runs (see [`Self::called`]). Such a
    /// `for` that cmd rejects runs nothing, so it is dropped (see
    /// [`Self::bad_for`]).
    fn read_before_dot(&mut self, readings: &mut Vec<CmdProgram>, args: &[Arg]) {
        let mut called = Vec::new();
        readings.retain(|reading| {
            if !reading.before_dot {
                return true;
            }
            match reading
                .program
                .known()
                .map(str::to_ascii_lowercase)
                .as_deref()
            {
                Some("call") => match self.called(reading) {
                    Some(more) => {
                        called.extend(more);
                        false
                    }
                    None => true,
                },
                Some("for") => !self.bad_for(reading, args),
                _ => true,
            }
        });
        readings.extend(called);
    }

    /// Notes a caret and a line break before white space after the first word.
    ///
    /// cmd escapes the white space, and how it then reads the word is not
    /// known. So `r^<LF> d` may be `rd`, `r` or `r d`.
    fn note_joined_blank(&mut self, word: &[Node<'_>]) {
        if word
            .last()
            .is_some_and(|last| blank_after_join(self.source, last.end_byte()))
        {
            self.split.problem(
                Rule::Unknown,
                "has a word a caret and a line break join to a blank, which cmd may read as one word",
                None,
            );
        }
    }

    /// Keeps the word at `range`, read as `arg`, for the ranges of findings.
    ///
    /// The ranges are where the line's findings are (see [`crate::located`]).
    pub(super) fn spot(&mut self, range: Range<usize>, arg: &Arg, span: WordSpan) -> Option<usize> {
        let whole = span == WordSpan::Whole;
        self.split.keep_word_spot(self.source, range, arg, whole)
    }

    /// Keeps the words of a command.
    ///
    /// They are:
    /// - its first word, `word`, as the program of its first reading. The
    ///   word is the program alone when the reading leaves nothing of it as
    ///   an argument.
    /// - what that reading leaves of the word;
    /// - its arguments, `args` at `spans`.
    pub(super) fn spots(
        &mut self,
        word: &[Node<'_>],
        readings: &[CmdProgram],
        args: &[Arg],
        spans: &[Range<usize>],
    ) -> Option<Recorded> {
        let (range, reading) = (span(word)?, readings.first()?);
        let program = self.spot(
            range,
            &reading.program,
            WordSpan::whole_if(reading.first.is_empty()),
        );
        let mut words: Vec<Option<usize>> = reading
            .first
            .clone()
            .into_iter()
            .map(|(arg, range)| self.spot(range, &arg, WordSpan::Whole))
            .collect();
        if args.len() != spans.len() {
            return None;
        }
        for (arg, range) in args.iter().zip(spans) {
            words.push(self.spot(range.clone(), arg, WordSpan::Whole));
        }
        Some(Recorded {
            program: reading.program.clone(),
            first: reading.first.len(),
            word: program,
            words,
        })
    }

    /// Returns the words of `unit`, from the reading `recorded` was kept for and `args`.
    ///
    /// `args` are the arguments after its word, made of `pieces`. The words
    /// are in step with its arguments when [`Self::unit`] only put the rest
    /// of the word in front of them, or took a `start` title off.
    pub(super) fn unit_words(
        &self,
        unit: &Unit,
        recorded: &Recorded,
        args: &[Arg],
        pieces: &[Node<'_>],
    ) -> crate::located::Worded {
        let mut words = recorded.words.clone();
        let title = recorded.first == 0
            && pieces
                .first()
                .is_some_and(|first| first.kind() == node_kinds::STRING)
            && unit.args.len() + 1 == words.len()
            && unit.args.get(..) == args.get(1..);
        if title {
            words.remove(0);
        }
        if words.len() == unit.args.len() {
            crate::located::Worded::new(recorded.word, words)
        } else {
            crate::located::Worded::default()
        }
    }

    /// Returns what a `call` may read before a `.`, `\` or `:` of its word.
    ///
    /// These are the readings cmd may run for the word.
    ///
    /// An example is `call.bat x`. It runs the program the rest of the word
    /// names. The rest is read with the character that ends the built-in's
    /// name: `.bat`, or `\..\Windows\System32\shutdown.exe`, a path. It is also
    /// read without it, as `echo.` drops it. Then it is `bat`, or a built-in,
    /// so `call.rd /s /q C:\x` runs `rd`. The answer is `None` when the rest is
    /// not known, or is that character alone.
    pub(super) fn called(&self, reading: &CmdProgram) -> Option<Vec<CmdProgram>> {
        let (first, span) = reading.first.first()?;
        first.known()?;
        let word = self.source.get(span.clone())?;
        let mut chars = word.char_indices();
        chars.next();
        let (at, _) = chars.next()?;
        let mut readings = self.path(word, span.start);
        readings.extend(self.name(&word[at..], span.start + at));
        Some(readings)
    }

    /// Whether cmd refuses a `for` read before a `.`, `\` or `:` of its word.
    ///
    /// An example is `for.exe`. The word after the name is read with the
    /// character that ends the name, or without it. When it starts neither a
    /// loop variable (`%`) nor an option (`/`), cmd reports a syntax error
    /// and runs nothing for it.
    ///
    /// The rest of the word must be one piece the line shows whole. A word may
    /// have a dynamic part, or be quoted or expanded apart (`for.;%i in (1) do
    /// …`). Such a word may start a loop variable after the delimiters, and so
    /// keeps the built-in reading.
    pub(super) fn bad_for(&self, reading: &CmdProgram, args: &[Arg]) -> bool {
        let [(first, _)] = reading.first.as_slice() else {
            return false;
        };
        let Some(first) = first.known() else {
            return false;
        };
        let dropped = first.get(1..).unwrap_or_default();
        let next = if dropped.trim_start_matches(DELIMITERS).is_empty() {
            match args.first() {
                Some(arg) => arg.known(),
                None => Some(""),
            }
        } else {
            Some(dropped.trim_start_matches(DELIMITERS))
        };
        let starts_loop = |text: &str| text.starts_with(['%', '/', '^', '!']);
        next.is_some_and(|next| !starts_loop(next)) && !starts_loop(first)
    }

    /// Splits the arguments of a program that splits its own command line, as it does.
    ///
    /// cmd hands every program it starts the text after its name as written.
    /// This holds for all but its own built-in commands. The carets outside
    /// quotes and the variables are put apart (`raw`). The program splits the
    /// text.
    ///
    /// A program splits it by the C runtime's rules, where `\"` is a quote
    /// and a quote does not end a word. So `bash -c "echo \"hi\"; rm -rf ~"`
    /// hands bash `echo "hi"; rm -rf ~`. So does a runner or a wrapper that
    /// starts another: `uv run bash -c …`, `wsl …`, `git submodule foreach …`.
    ///
    /// `start` hands the program it starts the same text, after a title in
    /// quotes. And `cmd` runs the text after `/c` as it is, quotes and all
    /// (`cmd /c bash -c "rm -rf ~"`), by its own rule for the quotes around it.
    /// A word with a dynamic variable is unknown.
    pub(super) fn own_split(&self, unit: &mut Unit, raw: &str) {
        let Some(key) = unit.key() else {
            return;
        };
        let Some(program) = unit.program.known() else {
            return;
        };
        let start = program.eq_ignore_ascii_case("start");
        if is_built_in(program) && !start {
            return;
        }
        let text = uncaret(raw);
        // Each word, and the text it was written as: a dynamic word keeps its
        // quotes (`docker rm -f "%IDS%"` is one name).
        let words = if key == "cmd" {
            native::words("cmd", &[], &text)
                .into_iter()
                .map(|word| (word.clone(), word))
                .collect()
        } else {
            let mut words = native::argv_written(&text);
            // `start "title" program …`: the title is no argument (see
            // `Self::unit`).
            if start && text.trim_start().starts_with('"') && words.len() >= 2 {
                words.remove(0);
            }
            words
        };
        unit.args = words
            .into_iter()
            .map(|(word, written)| {
                expand_variables(&word, self.split).map_or(Arg::Unknown(written), Arg::Known)
            })
            .collect();
    }

    /// Returns the unit of `reading`, with `args` after it.
    ///
    /// The unit holds the program and what is left of its word. Then come
    /// `args`, the arguments after the word, made of the grammar's `pieces`.
    /// The `spans` are where each argument is in the source.
    pub(super) fn unit(
        &self,
        reading: CmdProgram,
        mut args: Vec<Arg>,
        mut spans: Vec<Range<usize>>,
        pieces: &[Node<'_>],
        stage: Option<Stage>,
    ) -> Unit {
        let CmdProgram { program, first, .. } = reading;
        // `start "title" program …`: cmd takes a first quoted argument as
        // the window's title, which the values here no longer show.
        let title = first.is_empty()
            && pieces
                .first()
                .is_some_and(|first| first.kind() == node_kinds::STRING);
        for (at, (first, span)) in first.into_iter().enumerate() {
            args.insert(at, first);
            spans.insert(at, span);
        }
        let key = program
            .known()
            .map(|program| unit::key(program, Shell::Cmd));
        if matches!(key.as_deref(), Some("cd" | "chdir" | "pushd")) {
            self.one_folder(&mut args, &spans);
        }
        if program
            .known()
            .is_some_and(|program| program.eq_ignore_ascii_case("start"))
            && args.len() >= 2
            && title
        {
            args.remove(0);
        }
        let mut unit = Unit::new(Shell::Cmd, program, args, stage);
        if self.input {
            unit.stdin = Some(Arg::Unknown("<input>".to_string()));
        }
        unit
    }
}

/// Whether a reading runs a `call`, `if` or `for` not read as a statement.
///
/// Such a command was not read as the statement it is. A `call` of a label
/// (`call:sub`) runs no program.
fn runs_unread_statement(readings: &[CmdProgram]) -> bool {
    readings.iter().any(|reading| {
        let name = reading.program.known().map(str::to_ascii_lowercase);
        match name.as_deref() {
            Some("if" | "for") => true,
            Some("call") => !reading
                .first
                .first()
                .and_then(|(first, _)| first.known())
                .is_some_and(|first| first.starts_with(':')),
            _ => false,
        }
    })
}
