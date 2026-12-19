//! A client command (`\c db`, `\! ls`, `.shell ls`, `\gexec`).
//!
//! This reads its words, what it runs and what it writes.

use super::lexical::is_word_char;
use super::{Dialect, Program, SqlFindings, SqlOutputFile};

/// The words of a client command's arguments, as the client reads them.
///
/// Each comes with whether the client changes it before it uses it, so what
/// it says is not what the client gets:
/// - a `psql` variable filled in (`:f`, `:'f'`, `:"f"`, `:{?f}`);
/// - an escape decoded in `'…'` (`'\176'`);
/// - a `sqlcmd` variable (`$(F)`);
/// - a `sqlite3` escape in `"…"`.
///
/// It also holds whether a backtick runs a program in them.
pub(super) struct CommandWords {
    pub(super) words: Vec<String>,
    unsure: Vec<bool>,
    backtick: bool,
}

impl CommandWords {
    /// Returns whether the word at `at` is not what the client gets.
    fn unsure(&self, at: usize) -> bool {
        self.unsure.get(at).copied().unwrap_or(true)
    }

    pub(super) fn push(&mut self, word: String, unsure: bool) {
        self.words.push(word);
        self.unsure.push(unsure);
    }
}

/// Returns the words of the arguments of a `psql`, `mysql` or `sqlcmd` command.
///
/// Spaces separate them. `'…'`, `"…"` and `` `…` `` hold spaces. A backslash
/// quotes inside `'…'`.
fn meta_words(text: &str, dialect: Dialect) -> CommandWords {
    let mut found = CommandWords {
        words: Vec::new(),
        unsure: Vec::new(),
        backtick: false,
    };
    let psql = dialect == Dialect::Postgres;
    // `sqlcmd` fills in `$(NAME)` anywhere, in quotes too.
    let filled = dialect == Dialect::SqlServer && text.contains("$(");
    let mut word = String::new();
    let mut started = false;
    let mut unsure = filled;
    let mut quote: Option<char> = None;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match quote {
            Some(q) if c == q => {
                if chars.peek() == Some(&q) {
                    word.push(q);
                    chars.next();
                } else {
                    quote = None;
                }
            }
            Some('\'') if c == '\\' => {
                // `psql` decodes `\176`, `\x7e`, `\n` and the like.
                unsure |= psql;
                word.extend(chars.next());
            }
            Some(_) => word.push(c),
            None => match c {
                '\'' | '"' | '`' => {
                    quote = Some(c);
                    started = true;
                    found.backtick |= c == '`';
                }
                c if c.is_whitespace() => {
                    if started {
                        found.push(std::mem::take(&mut word), unsure);
                        started = false;
                        unsure = filled;
                    }
                }
                c => {
                    // A `psql` variable, outside quotes.
                    unsure |= psql
                        && c == ':'
                        && chars.peek().is_some_and(|next| {
                            is_word_char(*next) || matches!(next, '\'' | '"' | '{')
                        });
                    word.push(c);
                    started = true;
                }
            },
        }
    }
    if started {
        found.push(word, unsure);
    }
    found
}

/// The most words a `sqlite3` dot command is split into, its name among them.
///
/// The shell does not read what follows, and so it is not read here.
const MAX_DOT_WORDS: usize = 50;

/// Returns the words of the arguments of a `sqlite3` or `duckdb` dot command.
///
/// The shell splits them so:
///
/// - Spaces separate words.
/// - A word that starts with `'` or `"` runs to the same quote, with nothing
///   doubled.
/// - In `"…"`, a backslash is an escape the shell decodes (`"\176"` is `~`), so
///   such a word is not what it says.
/// - In `'…'` and outside quotes, a backslash is itself.
fn dot_words(text: &str) -> CommandWords {
    let mut found = CommandWords {
        words: Vec::new(),
        unsure: Vec::new(),
        backtick: false,
    };
    let chars: Vec<char> = text.chars().collect();
    let space = |c: char| matches!(c, ' ' | '\t' | '\n' | '\x0b' | '\x0c' | '\r');
    let mut at = 0;
    loop {
        while chars.get(at).is_some_and(|c| space(*c)) {
            at += 1;
        }
        let Some(&first) = chars.get(at) else {
            break;
        };
        let start;
        let end;
        let mut escaped = false;
        if matches!(first, '\'' | '"') {
            start = at + 1;
            at = start;
            while let Some(&c) = chars.get(at) {
                if c == first {
                    break;
                }
                if c == '\\' && first == '"' && at + 1 < chars.len() {
                    escaped = true;
                    at += 1;
                }
                at += 1;
            }
            end = at.min(chars.len());
            at += 1;
        } else {
            start = at;
            while chars.get(at).is_some_and(|c| !space(*c)) {
                at += 1;
            }
            end = at;
        }
        let word: String = chars.get(start..end).unwrap_or_default().iter().collect();
        found.push(word, escaped);
    }
    // Past the most the shell keeps, the words it reads are not these.
    if found.words.len() + 1 > MAX_DOT_WORDS {
        found.unsure.iter_mut().for_each(|unsure| *unsure = true);
    }
    found
}

/// Returns a client command's name, lower case, and its arguments: `\gexec`, `\!`,
/// `\copy`, `.read`.
fn meta_name(text: &str) -> (String, &str) {
    let split = if let Some(command) = text.strip_prefix('\\') {
        let first = command.chars().next();
        let len = if first.is_some_and(|c| c.is_ascii_alphanumeric()) {
            command
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(command.len())
        } else {
            first.map_or(0, char::len_utf8)
        };
        command.split_at_checked(len)
    } else {
        text.split_once(char::is_whitespace).or(Some((text, "")))
    };
    let (name, rest) = split.unwrap_or((text, ""));
    let prefix = if text.starts_with('\\') { "\\" } else { "" };
    (format!("{prefix}{}", name.to_ascii_lowercase()), rest)
}

/// The dot commands of `sqlite3` and `duckdb` the reader has a rule for.
///
/// Both shells take any start of a command's name for the command (`.sh echo
/// hi` runs `.shell`, `.rea` is `.read`). So a name counts as every one of
/// these it starts.
const DOT_COMMANDS: [&str; 18] = [
    ".shell", ".system", ".open", ".attach", ".read", ".output", ".once", ".import", ".restore",
    ".backup", ".save", ".clone", ".cd", ".load", ".excel", ".log", ".trace", ".archive",
];

/// Returns whether the dot command `name` is `.backup` or `.save`.
///
/// Both write the database to a file that they replace. Both shells take the
/// shortest start of the name that no other command has: `.bac` and `.sa`.
/// The start `.ba` is also `.bail`, and `.b` and `.s` start many.
fn is_backup(name: &str) -> bool {
    let starts = |command: &str, least: usize| name.len() >= least && command.starts_with(name);
    starts(".backup", ".bac".len()) || starts(".save", ".sa".len())
}

/// Returns whether `text` holds an expansion the shell fills in.
///
/// `holes` says `text` came from a double-quoted shell word. The expansion is
/// dynamic.
pub(super) fn has_hole(text: &str, holes: bool) -> bool {
    holes && text.contains(['$', '`', '%'])
}

/// Returns what a client command of a client of `dialect` does.
///
/// Examples are `\c db`, `\! ls`, `.shell ls` and `\gexec`. `holes` says the
/// text came from a double-quoted shell word.
pub(super) fn meta(text: &str, dialect: Dialect, holes: bool) -> SqlFindings {
    let (name, rest) = meta_name(text);
    let words = if name.starts_with('.') {
        dot_words(rest)
    } else {
        meta_words(rest, dialect)
    };
    let command = Command {
        written: &name,
        rest,
        words: &words,
        dialect,
        holes,
    };
    let mut reading = meta_command(&name, &command);
    // A dot command named by the start of its name is each command it starts.
    if name.starts_with('.') {
        for dot in DOT_COMMANDS {
            if dot != name && dot.starts_with(name.as_str()) {
                reading.merge(meta_command(dot, &command));
            }
        }
    }
    reading
}

/// A client command as it is written.
///
/// It holds its name, the text after it, and that text as the client's words.
pub(super) struct Command<'a> {
    /// The name as written, lower case: `.bac` for `.backup`.
    pub(super) written: &'a str,
    /// The text after the name.
    pub(super) rest: &'a str,
    pub(super) words: &'a CommandWords,
    /// The client's: `sqlcmd` fills in its variables in a `!!` line.
    pub(super) dialect: Dialect,
    /// Whether the text came from a double-quoted shell word.
    pub(super) holes: bool,
}

/// Returns whether the client command `name`, given `words`, runs a program.
///
/// `piped` says it writes to a program after a `|`.
fn runs_program(name: &str, words: &[String], piped: bool) -> bool {
    match name {
        "\\copy" => words
            .iter()
            .any(|word| word.eq_ignore_ascii_case("program")),
        // A library loaded into the client, and the program that opens a
        // spreadsheet or the editor (`.once -x`, `.once -e`).
        ".load" | ".excel" => true,
        ".output" | ".once" => {
            piped
                || words
                    .iter()
                    .any(|word| matches!(word.as_str(), "-e" | "-x"))
        }
        _ => piped,
    }
}

/// Returns what the client command `name`, written as `command`, does.
fn meta_command(name: &str, command: &Command<'_>) -> SqlFindings {
    let words = &command.words.words;
    let holes = command.holes;
    let mut reading = SqlFindings::default();
    // A command that writes to a file or, after a `|`, to a program.
    let pipes = words.iter().any(|word| word.starts_with('|'));
    let writes = matches!(
        name,
        "\\o"
            | "\\out"
            | "\\g"
            | "\\gx"
            | "\\w"
            | "\\write"
            | ".read"
            | ".output"
            | ".once"
            | ".import"
    );
    reading.program = runs_program(name, words, writes && pipes);
    // A backtick in a `psql` command runs a program; `\!` hands its line to
    // the shell as it is, backticks too.
    reading.program |= command.words.backtick && name.starts_with('\\') && name != "\\!";
    // What the result of a query runs, or sets for later, is not on the line.
    if matches!(name, "\\gexec" | "\\gset") {
        reading.unreadable = true;
    }
    // `.archive` writes the files an archive holds, by the names in it, or
    // an archive of them: what it writes is not on the line.
    if name == ".archive" && !words.is_empty() {
        reading.unreadable = true;
    }
    // A target that only the shell knows may be `|program`.
    if writes && holes && words.iter().any(|word| word.starts_with(['$', '`', '%'])) {
        reading.unreadable = true;
    }
    if matches!(name, ".open" | ".attach") {
        reading.moves = true;
    }
    if matches!(name, "\\cd" | ".cd") {
        reading.acts.moves_folder = true;
    }
    // A command that runs the statements of a file: `psql`'s `\i` and
    // `\include` (and their `_relative` forms), `mysql`'s `\.`, and `.read`
    // of a file, not of a program.
    let includes = matches!(
        name,
        "\\i" | "\\ir" | "\\include" | "\\include_relative" | "\\."
    );
    if includes || (name == ".read" && !pipes && !words.is_empty()) {
        reading.unseen = true;
    }
    // `.restore` replaces the whole database with a file.
    if name == ".restore" {
        reading.destroys = true;
    }
    run_shown(&mut reading, name, command);
    write_shown(&mut reading, name, command);
    reading
}

/// Notes the program a client command runs with the command line it shows.
///
/// The commands are `\!`, `mysql`'s `system` and `pager`, `.shell` and
/// `.system`, and the editor or pager `\setenv` sets. With no command line, it
/// runs one the line does not show: a bare `\!` starts a shell. Some lines are
/// dynamic: one with a shell expansion in it, or one the client fills in (a
/// `sqlcmd` `$(NAME)`, a `psql` variable, a decoded escape).
fn run_shown(reading: &mut SqlFindings, name: &str, command: &Command<'_>) {
    let words = command.words;
    let line = match name {
        // The line as the shell gets it: what follows the name. `sqlcmd`
        // fills in its variables first.
        "\\!" | "system" | "pager" => {
            let line = command.rest.trim();
            if command.dialect == Dialect::SqlServer && line.contains("$(") {
                reading.program = true;
                return;
            }
            line.to_string()
        }
        // The words joined, each with a space in it quoted, as the shell of
        // `sqlite3` makes the command line.
        ".shell" | ".system" => {
            if (0..words.words.len()).any(|at| words.unsure(at)) {
                reading.program = true;
                return;
            }
            words
                .words
                .iter()
                .map(|word| {
                    if word.contains(' ') {
                        format!("\"{word}\"")
                    } else {
                        word.clone()
                    }
                })
                .collect::<Vec<_>>()
                .join(" ")
        }
        "\\setenv" => {
            let Some(variable) = words.words.first() else {
                return;
            };
            // A name the client fills in may be any of them.
            if words.unsure(0) {
                reading.acts.environment = true;
                reading.program = true;
                return;
            }
            // Any other variable is in the environment of what it runs.
            if !crate::unit::PSQL_PROGRAMS.contains(&variable.as_str()) {
                reading.acts.environment = true;
                return;
            }
            match words.words.get(1) {
                // An empty value turns the pager or editor off.
                Some(value) if value.is_empty() && !words.unsure(1) => return,
                Some(_) if words.unsure(1) => {
                    reading.program = true;
                    return;
                }
                Some(value) => value.clone(),
                None => return,
            }
        }
        _ => return,
    };
    if line.is_empty() || has_hole(&line, command.holes) {
        reading.program = true;
    } else {
        reading.run(Program::Line(line));
    }
}

/// Notes the file a client command writes, as it names it.
///
/// The commands are:
///
/// - `psql`'s `\o`, `\g`, `\w`, `\s`, `\copy … to` and `\lo_export`
/// - `.output`, `.once`, `.backup`, `.save`, `.clone`, `.log` and `.trace`
/// - `mysql`'s `tee`
/// - `sqlcmd`'s `:out`, `:error` and `:perftrace`
///
/// A name with a shell expansion in it, or one the client fills in or decodes,
/// is dynamic.
fn write_shown(reading: &mut SqlFindings, name: &str, command: &Command<'_>) {
    let words = &command.words.words;
    let last_file = || words.iter().rposition(|word| !word.starts_with('-'));
    let mut database = false;
    let at = match name {
        "\\o" | "\\out" | "\\w" | "\\write" | "\\s" => (!words.is_empty()).then_some(0),
        // `\g (format=csv) FILE`: the options in parentheses come first.
        "\\g" | "\\gx" => first_outside_parentheses(words),
        "\\lo_export" => (words.len() > 1).then_some(1),
        "\\copy" => copy_target(words),
        ".output" | ".once" => last_file(),
        // `.log FILE` and `.trace ?OPTIONS? FILE` write their file, but not
        // the client's own output, or none.
        ".log" | ".trace" => {
            last_file().filter(|&at| !is_any_of(words, at, &["stdout", "stderr", "off", "on"]))
        }
        ".backup" | ".save" if is_backup(command.written) => {
            database = true;
            words.len().checked_sub(1)
        }
        ".clone" => words.len().checked_sub(1),
        "tee" => (!words.is_empty()).then_some(0),
        ":out" | ":error" | ":perftrace" => (!words.is_empty())
            .then_some(0)
            .filter(|&at| !is_any_of(words, at, &["stdout", "stderr"])),
        _ => None,
    };
    let Some((at, file)) = at.and_then(|at| words.get(at).map(|file| (at, file))) else {
        return;
    };
    // `mysql`'s `tee` is read to the end of its line: a `;` ends it.
    let file = if name == "tee" {
        file.trim_end_matches(';')
    } else {
        file.as_str()
    };
    if file.is_empty() || file.starts_with('|') {
        return;
    }
    if has_hole(file, command.holes) || command.words.unsure(at) {
        reading.unreadable = true;
    } else {
        reading.write(SqlOutputFile {
            name: file.to_string(),
            folder: false,
            database,
        });
    }
}

/// Returns the index of the first of `words` outside parentheses.
///
/// An example is the file of `\g (format=csv) FILE`, whose options in
/// parentheses come first.
fn first_outside_parentheses(words: &[String]) -> Option<usize> {
    let mut depth = 0usize;
    words.iter().position(|word| {
        let outside = depth == 0 && !word.starts_with('(');
        depth += word.matches('(').count();
        depth = depth.saturating_sub(word.matches(')').count());
        outside
    })
}

/// Returns whether the word at `at` of `words` is one of `names`, in any case.
fn is_any_of(words: &[String], at: usize, names: &[&str]) -> bool {
    names.iter().any(|name| {
        words
            .get(at)
            .is_some_and(|word| word.eq_ignore_ascii_case(name))
    })
}

/// Returns the index of the file `\copy … to FILE` writes.
///
/// It is the word after the first `to` outside parentheses (`\copy (SELECT …)
/// to FILE`), unless it is the client's own output or a program. A `\copy …
/// from` writes nothing.
fn copy_target(words: &[String]) -> Option<usize> {
    let mut depth = 0usize;
    for (at, word) in words.iter().enumerate() {
        if depth == 0 {
            if word.eq_ignore_ascii_case("from") {
                return None;
            }
            if word.eq_ignore_ascii_case("to") {
                return words
                    .get(at + 1)
                    .is_some_and(|target| {
                        !["stdout", "pstdout", "program"]
                            .iter()
                            .any(|name| target.eq_ignore_ascii_case(name))
                    })
                    .then_some(at + 1);
            }
        }
        depth += word.matches('(').count();
        depth = depth.saturating_sub(word.matches(')').count());
    }
    None
}
