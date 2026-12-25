//! Reading a client's command line.
//!
//! This reads its options, the statement each gives and the programs it runs.

use super::clients::{Client, ClientLanguage, Loose, Operands};
use super::embedded::Embedded;
use super::reader;
use super::reader::{Dialect, Program, SqlFindings};
use crate::unit::{Arg, Unit};
use crate::{Purpose, Shell};

/// What `statements` has read so far and the words it has yet to read.
struct StatementReading<'a> {
    given: ClientStatements,
    iter: std::slice::Iter<'a, Arg>,
    /// Whether an option's value may be missing when the next word starts
    /// with `-`.
    loose: bool,
}

/// A word's text as far as it is known, and whether it has expansions.
#[derive(Clone, Copy)]
pub(super) struct WordText<'a> {
    /// The text: what is known of a value, or the source of a dynamic one.
    pub(super) text: &'a str,
    /// Whether the word has expansions in it, so the text is not all it says.
    pub(super) has_expansions: bool,
}

impl<'a> WordText<'a> {
    /// Returns the text of a word with no expansions in it.
    fn plain(text: &'a str) -> Self {
        Self {
            text,
            has_expansions: false,
        }
    }

    /// Returns the text of a word with expansions in it.
    fn with_expansions(text: &'a str) -> Self {
        Self {
            text,
            has_expansions: true,
        }
    }
}

/// Returns the text of a statement, and whether it has expansions in it.
///
/// The text is what is known of a value, not the source of a dynamic one. A
/// template with an escaped `$` or backtick in it is not known. The reader
/// turns `\$(…)`, `\${…}` and a pair of escaped backticks into one expansion.
/// That would hide the text between them from a client that gets it as it is.
pub(super) fn statement_text(arg: &Arg) -> Option<WordText<'_>> {
    match arg {
        Arg::Known(text) => Some(WordText::plain(text)),
        Arg::Template { source, .. } if source.contains("\\$") || source.contains("\\`") => None,
        Arg::Template { text, .. } => Some(WordText::with_expansions(text)),
        Arg::Unknown(_) | Arg::Input | Arg::Null => None,
    }
}

/// Returns whether the argument is a word that starts with `-`.
fn starts_with_dash(arg: &Arg) -> bool {
    view(arg).is_some_and(|word| word.text.starts_with('-'))
}

/// Returns an argument's text for reading its options.
pub(super) fn view(arg: &Arg) -> Option<WordText<'_>> {
    match arg {
        Arg::Known(text) => Some(WordText::plain(text)),
        Arg::Template { text, .. } | Arg::Unknown(text) => Some(WordText::with_expansions(text)),
        Arg::Input | Arg::Null => None,
    }
}

/// Returns whether `text`, the source of a dynamic word, is a quoted option.
///
/// The client reads it as one whatever it holds. Examples are `"-c…"`,
/// `"--execute=…"`, and `"/Q…"` for a client whose options may start with `/`.
fn quoted_option(text: &str, slash: bool) -> bool {
    let inner = text
        .strip_prefix("@\"")
        .or_else(|| text.strip_prefix(['"', '\'']))
        .map(|inner| inner.trim_start_matches(['\r', '\n']));
    inner.is_some_and(|inner| inner.starts_with('-') || (slash && inner.starts_with('/')))
}

/// Returns whether an expansion in `arg` runs a command, as the parse found it.
pub(super) fn runs(arg: &Arg) -> bool {
    matches!(arg, Arg::Template { runs: true, .. })
}

/// The expansions in a word, as the parse found them.
#[derive(Clone, Copy, Default)]
pub(super) struct Holes {
    /// Whether the word has expansions in it.
    pub(super) present: bool,
    /// Whether an expansion runs a command.
    pub(super) runs: bool,
}

/// Returns `text`, the value of an option attached to it, as an argument.
///
/// It is a template when it has expansions in it. They run a command when
/// `holes` says they do.
pub(super) fn attached(rest: &str, holes: Holes) -> Arg {
    if holes.present {
        Arg::Template {
            text: rest.to_string(),
            source: rest.into(),
            runs: holes.runs,
        }
    } else {
        Arg::Known(rest.to_string())
    }
}

/// Returns the value of an option written attached to it (`-cSQL`).
///
/// It comes from the argument `arg` it is part of, which may be dynamic.
fn carry(rest: &str, holes: bool, arg: &Arg) -> Arg {
    if matches!(arg, Arg::Unknown(_)) {
        Arg::Unknown(rest.to_string())
    } else {
        attached(
            rest,
            Holes {
                present: holes,
                runs: runs(arg),
            },
        )
    }
}

/// What a client's command line gives it to run.
#[derive(Default)]
pub(super) struct ClientStatements {
    /// The statements its options carry.
    pub(super) statements: Vec<Arg>,
    /// The files of statements it names (`psql -f`, `mongosh x.js`).
    pub(super) files: Vec<Arg>,
    /// Whether it is given a statement that it runs and then exits.
    ///
    /// It then does not read its input.
    pub(super) exits: bool,
    /// The files its options tell it to write its output to (`psql -o`).
    pub(super) outputs: Vec<Arg>,
    /// The command lines its options tell it to run (`mysql --pager=less`).
    ///
    /// An entry is `None` for one the environment names (`mysql --pager`).
    pub(super) programs: Vec<Option<Arg>>,
}

/// What a database client is given on its command line.
pub(super) enum Asked<'u> {
    /// A client of a database server, and what its statements are written
    /// in.
    Server(ClientStatements, ClientLanguage),
    /// Marks `sqlite3` or `duckdb`, which open a file.
    Embedded(Embedded<'u>, Dialect),
}

/// What a long option of a client does with what follows it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ClientLong {
    /// Its value is a statement.
    Statement,
    /// Its value is a file of statements.
    File,
    /// Its value is a file it writes.
    Output,
    /// Its value, attached with `=`, is a command line it runs.
    Program,
    /// It takes a value.
    Value,
    /// It takes a value, but not from a word that starts with `-`.
    Loose,
    /// It takes none, or is not an option of the client.
    Flag,
}

impl Client {
    /// Returns the long option `name` is: that option, or the only one it starts.
    ///
    /// `getopt_long` and the clients' own parsers read any unique
    /// abbreviation. So `psql --co` is `--command`, and `--c` is ambiguous
    /// with `--csv` and runs nothing. Where no option has the name as it is
    /// written, `_` is taken as `-`.
    fn resolve(&self, name: &str) -> Option<&'static str> {
        // `mysql --init_command` is `--init-command`.
        self.resolve_as_written(name).or_else(|| {
            name.contains('_')
                .then(|| self.resolve_as_written(&name.replace('_', "-")))
                .flatten()
        })
    }

    /// Returns the long option `name` names as written, whole or as a unique abbreviation.
    fn resolve_as_written(&self, name: &str) -> Option<&'static str> {
        let all = || self.long_values.iter().chain(self.long_flags).copied();
        if let Some(option) = all().find(|option| *option == name) {
            return Some(option);
        }
        if name.is_empty() {
            return None;
        }
        let mut starts = all().filter(|option| option.starts_with(name));
        match (starts.next(), starts.next()) {
            (Some(option), None) => Some(option),
            _ => None,
        }
    }

    /// Returns what the long option `name` (see [`Self::resolve`]) does.
    fn long_option(&self, name: &str) -> ClientLong {
        let Some(option) = self.resolve(name) else {
            return ClientLong::Flag;
        };
        if self.long_statement.contains(&option) {
            ClientLong::Statement
        } else if self.long_file.contains(&option) {
            ClientLong::File
        } else if self.long_output.contains(&option) {
            ClientLong::Output
        } else if self.long_program.contains(&option) {
            ClientLong::Program
        } else if self.long_values.contains(&option) {
            match self.loose {
                Loose::Every => ClientLong::Loose,
                Loose::Only(names) if names.contains(&option) => ClientLong::Loose,
                Loose::No | Loose::Only(_) => ClientLong::Value,
            }
        } else {
            ClientLong::Flag
        }
    }

    /// Takes the value of an option from the arguments after it.
    ///
    /// A loose option takes none when the next word starts with `-`.
    pub(super) fn value<'a>(iter: &mut std::slice::Iter<'a, Arg>, loose: bool) -> Option<&'a Arg> {
        if loose && iter.as_slice().first().is_some_and(starts_with_dash) {
            return None;
        }
        iter.next()
    }

    /// Takes the statement an option is given.
    ///
    /// Where a word that starts with `-` is no value, it is taken as the
    /// statement too. It is then taken as the option it may be, and neither
    /// reading hides it from the other.
    fn statement_value(&self, iter: &mut std::slice::Iter<'_, Arg>, found: &mut Vec<Arg>) {
        let loose = matches!(self.loose, Loose::Every);
        match Self::value(iter, loose) {
            Some(next) => found.push(next.clone()),
            None => found.extend(iter.as_slice().first().cloned()),
        }
    }

    /// Returns the statements the command line gives.
    ///
    /// They come from the options that carry one, and from the files of
    /// statements it names.
    pub(super) fn statements(&self, args: &[Arg]) -> ClientStatements {
        let mut walk = StatementReading {
            given: ClientStatements::default(),
            iter: args.iter(),
            loose: matches!(self.loose, Loose::Every),
        };
        let mut ended = false;
        while let Some(arg) = walk.iter.next() {
            let Some(WordText {
                text,
                has_expansions: holes,
            }) = view(arg)
            else {
                // What `xargs` passes on is a dynamic operand.
                if self.operands == Operands::Statements && matches!(arg, Arg::Input) {
                    walk.given.statements.push(arg.clone());
                }
                continue;
            };
            // A quoted dynamic word that is an option (a PowerShell
            // `"--execute=… `$x $t"` that is no template) may carry any
            // statement.
            if matches!(arg, Arg::Unknown(_)) && !ended && quoted_option(text, self.slash) {
                walk.given.statements.push(arg.clone());
                continue;
            }
            if ended || text == "--" {
                if ended && self.operands == Operands::Statements {
                    walk.given.statements.push(arg.clone());
                } else if ended && self.is_script(text) {
                    walk.given.files.push(arg.clone());
                }
                ended = true;
                continue;
            }
            if let Some(name) = text.strip_prefix("--") {
                self.long_option_of(&mut walk, name, holes, arg);
                continue;
            }
            let rest = match text.strip_prefix('-') {
                Some(rest) => rest,
                None if self.slash => match text.strip_prefix('/') {
                    Some(rest) if rest.len() == 1 => rest,
                    _ => {
                        if self.is_script(text) {
                            walk.given.files.push(arg.clone());
                        }
                        continue;
                    }
                },
                None if self.operands == Operands::Statements => {
                    walk.given.statements.push(arg.clone());
                    continue;
                }
                None => {
                    if self.is_script(text) {
                        walk.given.files.push(arg.clone());
                    }
                    continue;
                }
            };
            self.short_options_of(&mut walk, rest, holes, arg);
        }
        walk.given
    }

    /// Returns whether an operand is a script the client runs.
    fn is_script(&self, text: &str) -> bool {
        let lower = text.to_ascii_lowercase();
        self.operands == Operands::Scripts
            && [".js", ".mjs", ".cjs"]
                .iter()
                .any(|end| lower.ends_with(end))
    }

    /// Reads one long option and the value it takes.
    ///
    /// `name` is what follows its `--`. The value is in its own word or the next.
    fn long_option_of(&self, walk: &mut StatementReading<'_>, name: &str, holes: bool, arg: &Arg) {
        let (name, value) = match name.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (name, None),
        };
        let long = self.long_option(name);
        walk.given.exits |= long == ClientLong::Statement
            && self
                .resolve(name)
                .is_some_and(|option| self.long_exits.contains(&option));
        let loose = walk.loose;
        let given = &mut walk.given;
        if let Some(value) = value {
            match long {
                ClientLong::Statement => given.statements.push(carry(value, holes, arg)),
                ClientLong::File => given.files.push(carry(value, holes, arg)),
                ClientLong::Output => given.outputs.push(carry(value, holes, arg)),
                ClientLong::Program => given.programs.push(Some(carry(value, holes, arg))),
                ClientLong::Value | ClientLong::Loose | ClientLong::Flag => {}
            }
        } else if long == ClientLong::Program {
            given.programs.push(None);
        } else if long == ClientLong::Statement {
            self.statement_value(&mut walk.iter, &mut given.statements);
        } else if long == ClientLong::File {
            given
                .files
                .extend(Self::value(&mut walk.iter, loose).cloned());
        } else if long == ClientLong::Output {
            given
                .outputs
                .extend(Self::value(&mut walk.iter, loose).cloned());
        } else if long == ClientLong::Value
            || (long == ClientLong::Loose && self.operands != Operands::Statements)
        {
            Self::value(&mut walk.iter, long == ClientLong::Loose);
        }
        // An optional value is left where it is taken as an operand
        // too: `clickhouse-client --password 'DROP TABLE t'` may run
        // the statement.
    }

    /// Reads the letters of a bundle of short options.
    ///
    /// `rest` is what follows the `-`. The letters are read up to the first one
    /// that takes a value.
    fn short_options_of(
        &self,
        walk: &mut StatementReading<'_>,
        rest: &str,
        holes: bool,
        arg: &Arg,
    ) {
        let loose = walk.loose;
        let given = &mut walk.given;
        for (at, letter) in rest.char_indices() {
            let after = rest.get(at + letter.len_utf8()..).unwrap_or_default();
            if self.short_optional.contains(letter) {
                break;
            }
            if self.short_file.contains(letter) {
                if after.is_empty() {
                    given
                        .files
                        .extend(Self::value(&mut walk.iter, loose).cloned());
                } else {
                    given.files.push(carry(after, holes, arg));
                }
                break;
            }
            if self.short_output.contains(letter) {
                if after.is_empty() {
                    given
                        .outputs
                        .extend(Self::value(&mut walk.iter, loose).cloned());
                } else {
                    given.outputs.push(carry(after, holes, arg));
                }
                break;
            }
            if self.short_values.contains(letter) || self.short_statement.contains(letter) {
                if self.short_statement.contains(letter) {
                    given.exits |= self.short_exits.contains(letter);
                    if after.is_empty() {
                        self.statement_value(&mut walk.iter, &mut given.statements);
                    } else {
                        given.statements.push(carry(after, holes, arg));
                    }
                } else if after.is_empty() {
                    Self::value(&mut walk.iter, loose);
                }
                break;
            }
            if !self.bundles {
                break;
            }
        }
    }
}

/// Returns what the text `arg`, written in `language`, does.
pub(super) fn read_text(language: ClientLanguage, arg: &Arg) -> SqlFindings {
    let Some(WordText {
        text,
        has_expansions: holes,
    }) = statement_text(arg)
    else {
        return SqlFindings::UNREADABLE;
    };
    let mut reading = match language {
        ClientLanguage::Sql(dialect) => reader::sql(text, dialect, holes),
        ClientLanguage::Mongo => reader::mongo(text, holes),
        ClientLanguage::Redis => reader::redis_lines(text, holes),
    };
    // A command substitution prints what it likes, a whole statement too,
    // where a variable stands for a value.
    if runs(arg) {
        reading.merge(SqlFindings::UNREADABLE);
    }
    reading
}

/// Notes the command line `value` a client runs.
///
/// When it is written out, that is the line. When it is not, or is `None` (the
/// one the environment names), it is a program the line does not show.
fn run_value(acts: &mut SqlFindings, value: Option<&Arg>) {
    match value.and_then(Arg::known) {
        Some(line) if !line.trim().is_empty() => acts.run(Program::Line(line.to_string())),
        _ => acts.program = true,
    }
}

/// Notes in `acts` the command lines the client of `unit` is told to run.
///
/// Its options (`programs`) and its environment tell it. Examples are
/// `mysql --pager=CMD`, and `PAGER=CMD psql` as `\setenv PAGER CMD`.
pub(super) fn given_programs(
    acts: &mut SqlFindings,
    unit: &Unit,
    programs: &[Option<Arg>],
    language: ClientLanguage,
) {
    for program in programs {
        run_value(acts, program.as_ref());
    }
    if language == ClientLanguage::Sql(Dialect::Postgres) {
        for (name, value) in unit.argument_variables.iter() {
            if crate::unit::PSQL_PROGRAMS.contains(&name.as_str()) {
                // An empty value turns the pager or editor off.
                if value.known() != Some("") {
                    run_value(acts, Some(value));
                }
            }
        }
    }
}

/// Returns a program a client runs, split as a line of its own.
///
/// The program is taken as its text shows it. It is a command line split by
/// the POSIX grammar, or a program and its words.
pub(super) fn program_split(program: &Program) -> crate::unit::Split {
    match program {
        Program::Line(line) => crate::unit::split(line, Shell::Posix, Purpose::Judge),
        Program::Words(words) => match words.split_first() {
            Some((first, rest)) => {
                let args = rest.iter().cloned().map(Arg::Known).collect();
                words_split(Arg::Known(first.clone()), args)
            }
            None => crate::unit::Split::default(),
        },
    }
}

/// Returns `program` and its `args`, split as a POSIX line of its own.
pub(super) fn words_split(program: Arg, args: Vec<Arg>) -> crate::unit::Split {
    let mut split = crate::unit::Split::default();
    let unit = Unit::new(Shell::Posix, program, args, None);
    crate::launch::add(&mut split, unit, 0);
    split.settle();
    split
}
