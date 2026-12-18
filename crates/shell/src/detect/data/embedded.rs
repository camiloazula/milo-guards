//! Judges `sqlite3` and `duckdb`, whose database is a file, the agent's own or not.

use super::clients::ClientLanguage;
use super::feed::{runs_file, StageReading};
use super::options::{read_text, view, WordText};
use super::reader::{Dialect, SqlFindings};
use super::DatabaseOwner;
use crate::detect::Checker;
use crate::path::Access;
use crate::unit::{Arg, Unit};

/// What the file a `SQLite`-style client opens is: the agent's own, or not.
pub(super) struct Embedded<'a> {
    pub(super) file: Option<&'a Arg>,
    pub(super) statements: Vec<Arg>,
    /// The files of statements it runs (`-init`).
    pub(super) files: Vec<Arg>,
    read_only: bool,
}

/// How a `SQLite`-style client takes its command line.
pub(super) struct SqliteOptions {
    /// The options whose value is a statement.
    pub(super) statement: &'static [&'static str],
    /// The options that take one value.
    pub(super) values: &'static [&'static str],
    /// The options that take two values.
    pairs: &'static [&'static str],
    /// The options whose value is a file of statements.
    pub(super) files: &'static [&'static str],
}

/// Every option of `sqlite3 -help` that takes a value.
///
/// A missing one would move the file onto its value.
pub(super) const SQLITE: SqliteOptions = SqliteOptions {
    statement: &["cmd"],
    values: &[
        "A",
        "alg",
        "escape",
        "heap",
        "hexkey",
        "init",
        "key",
        "maxsize",
        "mmap",
        "newline",
        "nonce",
        "nullvalue",
        "screenwidth",
        "separator",
        "sorterref",
        "textkey",
        "vfs",
    ],
    pairs: &["lookaside", "pagecache", "scratch"],
    files: &["init"],
};

pub(super) const DUCKDB: SqliteOptions = SqliteOptions {
    statement: &["c", "s", "cmd"],
    values: &[
        "f",
        "init",
        "newline",
        "nullvalue",
        "separator",
        "storage-version",
    ],
    pairs: &[],
    files: &["f", "init"],
};

/// Reads `sqlite3 [options] [FILE [STATEMENT…]]`, and `duckdb` alike.
///
/// Their options are single-dash words. The first operand is a file and the
/// rest are statements.
pub(super) fn embedded<'a>(args: &'a [Arg], options: &SqliteOptions) -> Embedded<'a> {
    let mut found = Embedded {
        file: None,
        statements: Vec::new(),
        files: Vec::new(),
        read_only: false,
    };
    let mut iter = args.iter();
    let mut options_end = false;
    while let Some(arg) = iter.next() {
        let Some(WordText { text, .. }) = view(arg) else {
            found.statements.push(arg.clone());
            continue;
        };
        let name = text
            .strip_prefix('-')
            .filter(|name| !name.is_empty() && !options_end);
        match name {
            Some("-") => options_end = true,
            Some(name) => {
                let name = name.trim_start_matches('-');
                if name.eq_ignore_ascii_case("readonly") {
                    found.read_only = true;
                } else if options.statement.contains(&name) {
                    found.statements.extend(iter.next().cloned());
                } else if options.files.contains(&name) {
                    found.files.extend(iter.next().cloned());
                } else if options.values.contains(&name) {
                    iter.next();
                } else if options.pairs.contains(&name) {
                    iter.next();
                    iter.next();
                }
            }
            None if found.file.is_none() => found.file = Some(arg),
            None => found.statements.push(arg.clone()),
        }
    }
    found
}

/// Where a database name points.
pub(super) enum Database {
    /// A database that lives only in memory.
    Memory,
    /// A file, by this path.
    Path(String),
    /// Something that is not a file of this machine, or that cannot be told.
    Elsewhere,
}

/// Returns whether `name` starts with a URI scheme (`md:`, `s3://`).
///
/// A scheme is a letter, then letters, digits, `+`, `-` or `.`, then `:`. It must
/// have more than one letter, so a Windows drive (`C:`) is a path.
fn has_scheme(name: &str) -> bool {
    let Some((scheme, _)) = name.split_once(':') else {
        return false;
    };
    scheme.len() > 1
        && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// Returns the `%HH` escapes of a URI path, decoded.
///
/// It is `None` when one is not valid or the path holds a NUL.
fn percent_decoded(path: &str) -> Option<String> {
    let mut bytes = Vec::new();
    let mut chars = path.bytes();
    while let Some(byte) = chars.next() {
        if byte == b'%' {
            let high = char::from(chars.next()?).to_digit(16)?;
            let low = char::from(chars.next()?).to_digit(16)?;
            bytes.push(u8::try_from(high * 16 + low).ok()?);
        } else {
            bytes.push(byte);
        }
    }
    let text = String::from_utf8(bytes).ok()?;
    (!text.contains('\0')).then_some(text)
}

/// Returns the database a name given to `sqlite3` or `duckdb` opens.
///
/// `sqlite3` reads `file:` names as URIs, and `duckdb` opens `md:` and the
/// like remotely. A name with a scheme is read from its path, or else is not
/// the agent's own.
pub(super) fn database(name: &str) -> Database {
    if name.is_empty() || name == ":memory:" {
        return Database::Memory;
    }
    if !has_scheme(name) {
        return Database::Path(name.to_string());
    }
    let Some(uri) = name
        .get(..5)
        .filter(|scheme| scheme.eq_ignore_ascii_case("file:"))
        .and_then(|_| name.get(5..))
    else {
        return Database::Elsewhere;
    };
    let uri = uri.split('#').next().unwrap_or(uri);
    let (path, query) = uri.split_once('?').unwrap_or((uri, ""));
    if query.split('&').any(|pair| pair == "mode=memory") {
        return Database::Memory;
    }
    // `file://authority/path`: only no authority, or `localhost`, is this
    // machine.
    let path = match path.strip_prefix("//") {
        Some(rest) => match rest.split_once('/') {
            Some(("" | "localhost", path)) => format!("/{path}"),
            _ => return Database::Elsewhere,
        },
        None => path.to_string(),
    };
    match percent_decoded(&path) {
        Some(path) if path == ":memory:" => Database::Memory,
        Some(path) if !path.is_empty() => Database::Path(path),
        _ => Database::Elsewhere,
    }
}

impl Checker<'_> {
    /// Returns whether the database `name` is the agent's own.
    ///
    /// The name is as given to `sqlite3` or `duckdb`. It is the agent's own in
    /// memory, or as a file the workspace or a temporary folder holds.
    fn is_own_database(&self, unit: &Unit, name: &str) -> bool {
        // A file in a container or on another machine is not the agent's.
        if self.database_cache.behind > 0 {
            return false;
        }
        match database(name) {
            Database::Memory => true,
            Database::Path(path) => self
                .landing_of(unit.shell, unit.scope(), &Arg::Known(path), Access::Content)
                .harmless(),
            Database::Elsewhere => false,
        }
    }

    /// Returns whether the file the client opens is the agent's own.
    ///
    /// With no file, a client on this machine opens a database in memory. A
    /// client behind another command runs elsewhere.
    fn opens_own_file(&self, unit: &Unit, found: &Embedded<'_>) -> bool {
        match found.file {
            None => self.database_cache.behind == 0,
            Some(_) if self.database_cache.behind > 0 => false,
            Some(file) => match file.known() {
                Some(name) => self.is_own_database(unit, name),
                None => self
                    .landing_of(unit.shell, unit.scope(), file, Access::Content)
                    .harmless(),
            },
        }
    }

    /// Judges `sqlite3` and `duckdb`.
    ///
    /// A database in a file is the agent's own when the file is in the workspace.
    /// It is judged like any file.
    pub(super) fn judge_embedded_client(
        &mut self,
        at: usize,
        unit: &Unit,
        found: &Embedded<'_>,
        dialect: Dialect,
    ) {
        let mut statements: Vec<Arg> = found
            .statements
            .iter()
            .map(|statement| self.statement_as_read(unit, statement))
            .collect();
        let up = self.add_statements_fed_to(at, &mut statements);
        let own_file = self.opens_own_file(unit, found);
        let language = ClientLanguage::Sql(dialect);
        let readings: Vec<SqlFindings> = statements
            .iter()
            .map(|statement| read_text(language, statement))
            .collect();
        let stages: Vec<StageReading> = up
            .stages
            .iter()
            .map(|&key| {
                (
                    self.stage_output(key),
                    self.stage_output_findings(key, language),
                )
            })
            .collect();
        // `ATTACH` and `.open` reach another file than the one given, and
        // `-readonly` does not hold for it.
        let moves = readings
            .iter()
            .chain(stages.iter().flat_map(|(_, readings)| readings.iter()))
            .any(|reading| reading.moves);
        let owner = if !moves && (found.read_only || own_file) {
            DatabaseOwner::Agent
        } else {
            DatabaseOwner::Other
        };
        // Statements from a file, or from what the line does not show.
        let unseen = up.unseen
            || up
                .stages
                .iter()
                .any(|&key| self.stage_prints_unseen_text(key));
        let target = found.file.unwrap_or(&unit.program);
        for file in found
            .files
            .iter()
            .filter(|file| runs_file(file, unit.shell))
        {
            self.judge_statements(&SqlFindings::UNSEEN, Some(file), owner);
        }
        if unseen {
            self.judge_statements(&SqlFindings::UNSEEN, Some(target), owner);
        }
        // What the statements write and run (`.backup` and `.save` replace
        // the file they are given, even for a client opened `-readonly`).
        let mut acts = SqlFindings::default();
        let all = statements.iter().zip(readings.iter()).chain(
            stages
                .iter()
                .flat_map(|(printed, readings)| printed.iter().zip(readings.iter())),
        );
        for (statement, reading) in all {
            self.judge_statements(reading, found.file.or(Some(statement)), owner);
            acts.add_acts(reading.acts.clone());
        }
        self.judge_client_acts(unit, &acts);
    }
}
