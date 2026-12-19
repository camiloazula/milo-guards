//! Writes a program the code starts as a command line for the machine's shell.
//!
//! The caller hands that line to the shell guard.

use super::directories::windows_joined;
use super::{
    Arg, Cwd, Dir, Judge, Moved, Rule, POSIX_RESERVED, UNKNOWN_POSIX, UNKNOWN_WORD, UNPLACED_RUN,
    UNSEEN_PROGRAM, UNSEEN_SCRIPT, UNWRITTEN,
};

impl Judge {
    /// Returns the `cd` a command line starts with when the code has moved.
    ///
    /// The code runs the line from another directory than where it started, in
    /// the machine's shell.
    ///
    /// It is `cd -- DIR && `, or `cd /d DIR && ` in cmd. A dynamic directory is
    /// written as a dynamic word.
    pub(super) fn moved_line(&self) -> Moved {
        let dir = match &self.here.dir {
            Dir::Start => return Moved::Here,
            Dir::At(dir) => Some(dir.as_str()),
            Dir::Unknown => None,
        };
        if self.windows() {
            match dir {
                // A directory that starts as a switch does is read as one.
                Some(dir) if dir.starts_with(['/', '-']) => Moved::Unwritten,
                // cmd has no word the shell guard reads as a dynamic folder. A
                // POSIX shell has `"$UNKNOWN"`.
                None => Moved::Unwritten,
                Some(dir) => cmd_word(dir, WordAt::Argument).map_or(Moved::Unwritten, |dir| {
                    Moved::By(format!("cd /d {dir} && "))
                }),
            }
        } else {
            Moved::By(match dir {
                Some(dir) => format!("cd -- {} && ", posix_word(dir, WordAt::Argument)),
                None => format!("cd -- {UNKNOWN_POSIX} && "),
            })
        }
    }

    /// Adds a finding that the code starts a program, with its command line.
    ///
    /// Without a line, a second `unknown` finding says why.
    pub(super) fn run(&mut self, reason: &str, line: Option<String>, shown: String) {
        let unwritten = line.is_none();
        self.add(Rule::RunProgram, reason, line);
        if unwritten {
            self.add(Rule::Unknown, UNWRITTEN, Some(shown));
        }
    }

    /// Judges a command line run by the machine's shell.
    ///
    /// The machine's shell is `sh` on a POSIX machine and `cmd` on Windows.
    pub(super) fn script(&mut self, script: &Arg, cwd: Cwd) {
        if cwd == Cwd::Dynamic {
            self.add_about(Rule::Unknown, UNPLACED_RUN, script);
        }
        let Arg::Known(text) = script else {
            self.add_about(Rule::Unknown, UNSEEN_SCRIPT, script);
            return;
        };
        // On Windows, a list of words handed to a shell is joined into the
        // line, which the act does not give. A line that starts with a quote
        // has its quotes taken off by `cmd /c`, as cmd's own rules say.
        let unwritten = self.windows() && (self.listed_shell || text.trim_start().starts_with('"'));
        let line = match self.moved_line() {
            _ if unwritten => None,
            Moved::Here => Some(text.clone()),
            Moved::Unwritten => None,
            Moved::By(cd) if self.windows() => {
                (!text.contains(['"', '\n', '\r'])).then(|| format!("{cd}cmd /c \"{text}\""))
            }
            Moved::By(cd) => Some(format!("{cd}sh -c {}", posix_word(text, WordAt::Argument))),
        };
        self.run("runs a command in a shell", line, text.clone());
    }

    /// Judges a program and its arguments, run without a shell.
    pub(super) fn program(&mut self, words: &[Arg], cwd: Cwd) {
        let Some(program) = words.first() else {
            return;
        };
        let shown = words.iter().map(Arg::text).collect::<Vec<_>>().join(" ");
        if cwd == Cwd::Dynamic {
            self.add(Rule::Unknown, UNPLACED_RUN, Some(shown.clone()));
        }
        if program.known().is_none() {
            self.add_about(Rule::Unknown, UNSEEN_PROGRAM, program);
            return;
        }
        if let Some(unknown) = words.iter().skip(1).find(|word| word.known().is_none()) {
            self.add_about(Rule::Unknown, UNKNOWN_WORD, unknown);
        }
        let windows = self.windows();
        if windows {
            // On Windows the words are joined into one line as Windows joins
            // them. A program may hand that line on to cmd: cmd itself, a
            // batch file, a launcher. So a target is only words that cmd and
            // the C runtime both read as themselves, bare or in plain double
            // quotes for a space. There is none where the code may hand a
            // shell a list.
            let joined: Option<Vec<String>> = words
                .iter()
                .enumerate()
                .map(|(at, arg)| {
                    let text = arg.known()?;
                    if at == 0 && cmd_reads_as_its_own(text) {
                        return None;
                    }
                    windows_joined(text)
                })
                .collect();
            let line = match (self.moved_line(), joined) {
                _ if self.listed_shell => None,
                (Moved::Here, Some(joined)) => Some(joined.join(" ")),
                (Moved::By(cd), Some(joined)) => Some(format!("{cd}{}", joined.join(" "))),
                _ => None,
            };
            self.run("runs a program", line, shown);
            return;
        }
        let spelled: Vec<String> = words
            .iter()
            .enumerate()
            .map(|(at, arg)| match arg {
                Arg::Known(text) => posix_word(text, WordAt::of(at)),
                Arg::Below { folder, .. } => {
                    format!("{}{UNKNOWN_POSIX}", posix_word(folder, WordAt::Argument))
                }
                Arg::Unknown(_) => UNKNOWN_POSIX.to_string(),
            })
            .collect();
        let line = match self.moved_line() {
            Moved::Here => Some(spelled.join(" ")),
            Moved::By(cd) => Some(format!("{cd}{}", spelled.join(" "))),
            Moved::Unwritten => None,
        };
        self.run("runs a program", line, shown);
    }
}

/// Where a word stands in a command line: as the program, or after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum WordAt {
    /// The first word, which names the program.
    Program,
    /// A word after the program.
    Argument,
}

impl WordAt {
    /// Returns where the word at position `at` of a command line stands.
    fn of(at: usize) -> Self {
        if at == 0 {
            Self::Program
        } else {
            Self::Argument
        }
    }
}

/// Whether cmd reads a program's name as its own, in a command's place.
///
/// It does for a keyword (`if`, `for`, `rem`) and a leading `@`. It also does
/// for a leading `/` or `-`, which it reads as a switch.
pub(super) fn cmd_reads_as_its_own(name: &str) -> bool {
    name.starts_with(['@', '/', '-'])
        || ["if", "for", "rem"]
            .iter()
            .any(|word| name.eq_ignore_ascii_case(word))
}

/// Returns the word `text` as one word of a POSIX shell line.
///
/// It is as it is when every character is one a shell reads as itself or as
/// a pattern. So the shell guard reads a `~`, a wildcard and a brace list in
/// it as it reads them in the code. It is single-quoted otherwise. It is
/// single-quoted too when it is a word the shell reads as its own (`{`,
/// `if`). As the program (`at` is [`WordAt::Program`]), it is
/// single-quoted when it holds a `=`, which makes it an assignment.
pub(super) fn posix_word(text: &str, at: WordAt) -> String {
    let first = at == WordAt::Program;
    let plain = !text.is_empty()
        && !text.starts_with('#')
        && !POSIX_RESERVED.contains(&text)
        && (!first || !text.contains('='))
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-~*?[]{},=:@%+^".contains(c));
    if plain {
        text.to_string()
    } else {
        quoted(text)
    }
}

/// Returns `text` single-quoted for a POSIX shell.
pub(super) fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// Returns the word `text` as one word of a cmd line.
///
/// cmd hands the program the word as it is.
///
/// It is bare when every character is one cmd reads as itself, and
/// double-quoted otherwise. It is quoted too when it is a word cmd reads as
/// its own in a command's place (`if`, `for`, `rem`, a leading `@`). It is
/// `None` when cmd cannot carry it:
///
/// - a `"`;
/// - a `%`, which cmd expands even in quotes;
/// - a control character;
/// - a backslash at the end of a quoted word, which the program reads as
///   escaping the quote.
pub(super) fn cmd_word(text: &str, at: WordAt) -> Option<String> {
    let first = at == WordAt::Program;
    if text.is_empty() {
        return Some("\"\"".to_string());
    }
    // A program named as a switch is (`/bin/rm`) is read as one by cmd.
    if text.contains(['"', '%'])
        || text.chars().any(char::is_control)
        || (first && text.starts_with(['/', '-']))
    {
        return None;
    }
    let reserved = first
        && (text.starts_with('@')
            || ["if", "for", "rem"]
                .iter()
                .any(|word| text.eq_ignore_ascii_case(word)));
    let plain = !reserved
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "\\/._-:~*?@+[]{}#$'".contains(c));
    if plain {
        Some(text.to_string())
    } else if text.ends_with('\\') {
        None
    } else {
        Some(format!("\"{text}\""))
    }
}
