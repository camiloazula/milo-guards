//! SQL inside a string of SQL.
//!
//! Such SQL is the body of a function, a `dblink` call or a dynamic statement.

use super::deletes::STARTS_A_STATEMENT;
use super::tokenize::{is_word, SqlQuoted, Token};
use super::{read_sql, Backslash, Dialect, SqlFindings};

/// Where a read of SQL comes from.
///
/// It holds the client's dialect and whether the text came from a
/// double-quoted shell word. It also holds how the text came to be read.
#[derive(Debug, Clone, Copy)]
pub(super) struct SqlContext {
    pub(super) dialect: Dialect,
    pub(super) holes: bool,
    /// The body of a `DO`: PL/pgSQL, where `EXECUTE` runs text built at run
    /// time.
    pub(super) in_do: bool,
    /// How many strings deep it is: SQL in the text of SQL.
    pub(super) depth: usize,
    /// How a string takes a backslash.
    pub(super) backslash: Backslash,
}

/// The most strings of SQL inside strings of SQL that are read.
pub(super) const MAX_DEPTH: usize = 8;

/// What a string of SQL inside SQL is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Nested {
    /// The body of a `DO`, a function or a procedure.
    ///
    /// It is PL/pgSQL, whose `EXECUTE` runs text built at run time.
    Body,
    /// Text a statement runs, as `EXEC('…')` does.
    Text,
}

/// Which string literals of a call are SQL that it runs.
#[derive(Clone, Copy, PartialEq, Eq)]
enum RunStrings {
    /// The first only; the others are its parameters (`sp_executesql`).
    First,
    /// Every one (`sp_MSforeachtable`).
    Every,
}

impl SqlContext {
    /// Returns the scope of SQL found in a string of this one, which is `nested`.
    pub(super) fn within(self, nested: Nested) -> Self {
        Self {
            in_do: nested == Nested::Body,
            depth: self.depth + 1,
            ..self
        }
    }
}

/// Returns what the text of a string, read as SQL, does.
///
/// A string whose backslashes escape is not read as its text says, so it is
/// unknown.
pub(super) fn read_string(quote: &SqlQuoted, scope: SqlContext) -> SqlFindings {
    if quote.escapes && quote.body.contains('\\') {
        return SqlFindings::UNREADABLE;
    }
    read_sql(&quote.body, scope)
}

/// Returns the string literals that are a call's arguments from `from` on.
///
/// The index after them comes with them.
///
/// Each is `[@name =] [N]'text'`, and commas separate them. The choice `run`
/// takes the first one only, or every one. It is `None` when an argument is
/// anything but a literal (`@sql`, `'a' + @b`).
fn literal_args(
    tokens: &[Token],
    from: usize,
    run: RunStrings,
) -> Option<(Vec<&SqlQuoted>, usize)> {
    let mut found = Vec::new();
    let mut i = from;
    loop {
        if tokens.get(i) == Some(&Token::Symbol('@'))
            && matches!(tokens.get(i + 1), Some(Token::Word(_)))
            && tokens.get(i + 2) == Some(&Token::Symbol('='))
        {
            i += 3;
        }
        if is_word(tokens.get(i), "N")
            && matches!(tokens.get(i + 1), Some(Token::Quoted(q)) if q.string)
        {
            i += 1;
        }
        let Some(Token::Quoted(quote)) = tokens.get(i) else {
            return None;
        };
        if !quote.string {
            return None;
        }
        found.push(quote);
        i += 1;
        match tokens.get(i) {
            Some(Token::Symbol(',')) if run == RunStrings::Every => i += 1,
            Some(Token::Symbol(',')) | None => break,
            Some(Token::Symbol(')')) => break,
            Some(Token::Word(word)) if STARTS_A_STATEMENT.contains(&word.as_str()) => break,
            Some(_) => return None,
        }
    }
    Some((found, i))
}

/// The words that may stand between `REPLACE` and `TABLE`.
///
/// They are in a statement that replaces a table:
/// `CREATE OR REPLACE TEMPORARY TABLE`.
const TABLE_KINDS: [&str; 7] = [
    "TEMPORARY",
    "TEMP",
    "TRANSIENT",
    "GLOBAL",
    "LOCAL",
    "UNLOGGED",
    "VOLATILE",
];

/// Returns whether the `REPLACE` at `at` replaces a table.
///
/// It then replaces the rows the table held too. The forms are
/// `CREATE OR REPLACE TABLE` (`MariaDB`, `DuckDB`, `ClickHouse`) and
/// `ClickHouse`'s `REPLACE TABLE`. A `REPLACE INTO` adds rows, and
/// `replace(…)` is a function.
pub(super) fn replaces_table(tokens: &[Token], at: usize) -> bool {
    tokens
        .get(at + 1..)
        .unwrap_or_default()
        .iter()
        .find(|token| !matches!(token, Token::Word(w) if TABLE_KINDS.contains(&w.as_str())))
        .is_some_and(|token| is_word(Some(token), "TABLE"))
}

/// Returns whether the `RESTORE` at `at` writes a backup over a database.
///
/// It does with `RESTORE DATABASE` or `RESTORE LOG` and a `FROM` after it.
pub(super) fn restores_backup(tokens: &[Token], at: usize) -> bool {
    matches!(tokens.get(at + 1), Some(Token::Word(w)) if matches!(w.as_str(), "DATABASE" | "LOG"))
        && tokens
            .get(at + 2..)
            .unwrap_or_default()
            .iter()
            .any(|token| is_word(Some(token), "FROM"))
}

/// How a string that is the body of a function or procedure is written.
pub(super) enum Prefix {
    /// Marks `AS '…'`, and `AS E'…'`, whose backslashes escape.
    Plain,
    /// Marks `AS U&'…'`, whose backslashes spell characters by their code.
    Unicode,
}

/// Returns whether the string at `at` comes right after `AS`, as a function's body does.
///
/// The prefix of a string (`E`, `U&`) may stand between them.
pub(super) fn body_prefix(tokens: &[Token], at: usize) -> Option<Prefix> {
    let back = |n: usize| at.checked_sub(n).and_then(|i| tokens.get(i));
    if is_word(back(1), "AS") || (is_word(back(1), "E") && is_word(back(2), "AS")) {
        Some(Prefix::Plain)
    } else if back(1) == Some(&Token::Symbol('&'))
        && is_word(back(2), "U")
        && is_word(back(3), "AS")
    {
        Some(Prefix::Unicode)
    } else {
        None
    }
}

/// Returns whether a `CREATE` statement makes a function or a procedure.
///
/// Their body runs when they are called. The statement holds `FUNCTION` or
/// `PROCEDURE` before its first `(`.
pub(super) fn creates_routine(tokens: &[Token]) -> bool {
    tokens
        .iter()
        .take_while(|token| **token != Token::Symbol('('))
        .any(|token| is_word(Some(token), "FUNCTION") || is_word(Some(token), "PROCEDURE"))
}

/// Returns the arguments of a `dblink` call from `from`, after its `(`.
///
/// They are the strings it is given, which are its connection and its SQL.
/// The index after them comes with them. A `TRUE` or `FALSE` (whether an
/// error fails the call) is skipped. It is `None` when an argument is
/// anything else, which is dynamic SQL.
fn dblink_args(tokens: &[Token], from: usize) -> Option<(Vec<&SqlQuoted>, usize)> {
    let mut found = Vec::new();
    let mut i = from;
    loop {
        match tokens.get(i)? {
            Token::Quoted(quote) if quote.string => found.push(quote),
            Token::Word(word) if matches!(word.as_str(), "TRUE" | "FALSE") => {}
            _ => return None,
        }
        i += 1;
        match tokens.get(i)? {
            Token::Symbol(',') => i += 1,
            Token::Symbol(')') => break,
            _ => return None,
        }
    }
    // Two strings are a connection and the SQL; the connection is not SQL.
    if found.len() > 1 {
        found.remove(0);
    }
    Some((found, i))
}

/// Returns whether `name`, in upper case, is a `dblink` function that runs SQL.
///
/// Those functions run the SQL they are given.
fn is_dblink(name: &str) -> bool {
    matches!(name, "DBLINK" | "DBLINK_EXEC" | "DBLINK_SEND_QUERY")
}

/// Returns the name of the T-SQL procedures that run the text they are given.
fn runs_text(name: &str) -> Option<RunStrings> {
    match name {
        "SP_EXECUTESQL" => Some(RunStrings::First),
        "SP_MSFOREACHTABLE" | "SP_MSFOREACHDB" => Some(RunStrings::Every),
        _ => None,
    }
}

/// Returns what text run as SQL by the token at `at` does.
///
/// Examples are `EXEC('…')`, `sp_executesql`, `sp_MSforeachtable` and MySQL's
/// `PREPARE s FROM '…'`. It is `None` when the token runs nothing. Text that
/// is not a literal is unknown.
pub(super) fn dynamic_sql(tokens: &[Token], at: usize, scope: SqlContext) -> Option<SqlFindings> {
    let found = match tokens.get(at)? {
        Token::Word(word) if matches!(word.as_str(), "EXEC" | "EXECUTE") => {
            if tokens.get(at + 1) != Some(&Token::Symbol('(')) {
                return None;
            }
            literal_args(tokens, at + 2, RunStrings::First)
                .filter(|(_, end)| tokens.get(*end) == Some(&Token::Symbol(')')))
        }
        Token::Word(word) if word == "PREPARE" && is_word(tokens.get(at + 2), "FROM") => {
            literal_args(tokens, at + 3, RunStrings::First)
        }
        // PostgreSQL's `dblink`, which runs the SQL it is given in a
        // database it connects to: `dblink_exec('dbname=x', 'DROP TABLE t')`,
        // and as a quoted name, `"dblink_exec"(…)`.
        Token::Word(word) if is_dblink(word) => {
            if tokens.get(at + 1) != Some(&Token::Symbol('(')) {
                return None;
            }
            dblink_args(tokens, at + 2)
        }
        Token::Word(word) => literal_args(tokens, at + 1, runs_text(word)?),
        Token::Quoted(quote) if !quote.string => {
            let name = quote.body.to_uppercase();
            if is_dblink(&name) {
                if tokens.get(at + 1) != Some(&Token::Symbol('(')) {
                    return None;
                }
                dblink_args(tokens, at + 2)
            } else {
                literal_args(tokens, at + 1, runs_text(&name)?)
            }
        }
        _ => return None,
    };
    let Some((strings, _)) = found else {
        return Some(SqlFindings::UNREADABLE);
    };
    let mut reading = SqlFindings::default();
    for quote in strings {
        reading.merge(read_string(quote, scope.within(Nested::Text)));
    }
    Some(reading)
}
