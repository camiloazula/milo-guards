//! What one statement of SQL does.
//!
//! This also finds the files it writes and the programs it runs.

use super::commands::has_hole;
use super::deletes::{
    drops_no_data, in_matched_clause, is_clause, is_merge, wheres, NOT_A_VERB_AFTER,
};
use super::nested::{
    body_prefix, creates_routine, dynamic_sql, read_string, replaces_table, restores_backup,
    Nested, Prefix, SqlContext,
};
use super::tokenize::{is_word, Token};
use super::{read_sql, Dialect, Program, SqlFindings, SqlOutputFile};

/// Returns what one statement of SQL does.
pub(super) fn statement(tokens: &[Token], scope: SqlContext) -> SqlFindings {
    let mut reading = SqlFindings::default();
    let Some(first) = tokens.first() else {
        return reading;
    };
    if *first == Token::Hole {
        return SqlFindings::UNREADABLE;
    }
    let merge = is_merge(tokens);
    // Worked out once, for the first verb that needs it, and the last `WHEN`
    // seen: a statement of many verbs is read in linear time.
    let mut picked: Option<Vec<bool>> = None;
    let mut when = None;
    for (at, token) in tokens.iter().enumerate() {
        if let Some(found) = dynamic_sql(tokens, at, scope) {
            reading.merge(found);
        }
        let Token::Word(word) = token else { continue };
        if word == "WHEN" {
            when = Some(at);
        }
        match word.as_str() {
            "DROP" if !drops_no_data(tokens, at, scope.dialect) => reading.destroys = true,
            "TRUNCATE" if tokens.get(at + 1) != Some(&Token::Symbol('(')) => {
                reading.destroys = true;
            }
            "DELETE" | "UPDATE" => {
                if is_unfiltered_write(tokens, at, merge, when, &mut picked) {
                    reading.destroys = true;
                }
            }
            "REPLACE" if replaces_table(tokens, at) => reading.destroys = true,
            // SQL Server's `RESTORE DATABASE` and `RESTORE LOG` write the
            // backup they read `FROM` over the database they name (`WITH
            // REPLACE` over any one). Without a `FROM` (`WITH RECOVERY`) they
            // read no backup.
            "RESTORE" if restores_backup(tokens, at) => reading.destroys = true,
            "ATTACH" if at == 0 => reading.moves = true,
            "XP_CMDSHELL" => reading.program = true,
            "PROGRAM" if is_word(tokens.first(), "COPY") => reading.program = true,
            "SYSTEM" if at == 0 && scope.dialect == Dialect::MySql => reading.program = true,
            // The client's `source FILE` runs the statements of a file.
            "SOURCE" if at == 0 && matches!(scope.dialect, Dialect::MySql | Dialect::Cql) => {
                reading.unseen = true;
            }
            // PL/pgSQL's `EXECUTE` runs dynamic text; a trigger's `EXECUTE
            // FUNCTION` does not.
            "EXECUTE"
                if scope.in_do
                    && !matches!(tokens.get(at + 1), Some(Token::Word(w)) if matches!(w.as_str(), "FUNCTION" | "PROCEDURE")) =>
            {
                reading.unreadable = true;
            }
            _ => {}
        }
    }
    // The body of a function or procedure is run by every call of it:
    // `CREATE FUNCTION f() … AS $$ DELETE FROM t $$`, and `AS '…'`.
    if is_word(Some(first), "CREATE") && creates_routine(tokens) {
        routine_bodies(tokens, scope, &mut reading);
    }
    statement_acts(tokens, scope, &mut reading);
    // `DO $$ … $$` and `DO '…'` run the statements in the string.
    if is_word(Some(first), "DO") {
        do_bodies(tokens, scope, &mut reading);
    }
    reading
}

/// Returns whether the `DELETE` or `UPDATE` at `at` is a statement with no `WHERE`.
///
/// It must be a statement of its own, not part of a clause or of a `MERGE`.
///
/// `picked` is the `WHERE`s of the statement, worked out once, for the first
/// verb that needs it.
fn is_unfiltered_write(
    tokens: &[Token],
    at: usize,
    merge: bool,
    when: Option<usize>,
    picked: &mut Option<Vec<bool>>,
) -> bool {
    let before = at.checked_sub(1).and_then(|i| tokens.get(i));
    let part = matches!(before, Some(Token::Symbol(',')))
        || matches!(before, Some(Token::Word(w)) if NOT_A_VERB_AFTER.contains(&w.as_str()))
        || is_clause(tokens, at)
        || (merge && is_word(before, "THEN") && in_matched_clause(tokens, when));
    !part
        && !picked
            .get_or_insert_with(|| wheres(tokens))
            .get(at)
            .copied()
            .unwrap_or_default()
}

/// Reads the body of the function or procedure a `CREATE` makes.
///
/// Every call of it runs that body.
fn routine_bodies(tokens: &[Token], scope: SqlContext, reading: &mut SqlFindings) {
    for (at, token) in tokens.iter().enumerate() {
        match token {
            Token::Dollar(body) => reading.merge(read_sql(
                body,
                SqlContext {
                    dialect: Dialect::Postgres,
                    holes: false,
                    ..scope.within(Nested::Body)
                },
            )),
            Token::Quoted(quote) if quote.string => match body_prefix(tokens, at) {
                Some(Prefix::Plain) => {
                    reading.merge(read_string(quote, scope.within(Nested::Body)));
                }
                // A `U&'…'` string spells a character as `\0065`, or
                // with the escape its `UESCAPE` names.
                Some(Prefix::Unicode)
                    if quote.body.contains('\\') || is_word(tokens.get(at + 1), "UESCAPE") =>
                {
                    reading.unreadable = true;
                }
                Some(Prefix::Unicode) => {
                    reading.merge(read_string(quote, scope.within(Nested::Body)));
                }
                None => {}
            },
            _ => {}
        }
    }
}

/// Reads the statements in the string a `DO` runs.
fn do_bodies(tokens: &[Token], scope: SqlContext, reading: &mut SqlFindings) {
    for token in tokens {
        match token {
            Token::Dollar(body) => {
                reading.merge(read_sql(
                    body,
                    SqlContext {
                        dialect: Dialect::Postgres,
                        holes: false,
                        ..scope.within(Nested::Body)
                    },
                ));
            }
            Token::Quoted(quote) if quote.string && scope.dialect == Dialect::Postgres => {
                reading.merge(read_string(quote, scope.within(Nested::Body)));
            }
            _ => {}
        }
    }
}

/// Returns the token after the first `word` outside parentheses, and its index.
///
/// The search runs over `tokens` from `from` on.
fn after_word<'a>(tokens: &'a [Token], from: usize, word: &str) -> Option<(usize, &'a Token)> {
    let mut depth = 0usize;
    for (at, token) in tokens.iter().enumerate().skip(from) {
        match token {
            Token::Symbol('(') => depth += 1,
            Token::Symbol(')') => depth = depth.saturating_sub(1),
            Token::Word(w) if depth == 0 && w == word => {
                return tokens.get(at + 1).map(|next| (at + 1, next));
            }
            _ => {}
        }
    }
    None
}

/// Notes the files a statement writes and the programs it runs, as it shows them.
///
/// - `COPY … TO 'FILE'`, `INTO OUTFILE` and `INTO DUMPFILE`, `VACUUM INTO`,
///   `EXPORT DATABASE`;
/// - the functions of the `sqlite3` shell that write a file (`writefile`),
///   load a library (`load_extension`) or run an editor (`edit`);
/// - `PostgreSQL`'s `lo_export(OID, 'FILE')`;
/// - such a function named by a quoted identifier too (`"writefile"(…)`,
///   `[load_extension](…)`);
/// - a `DuckDB` `INSTALL` or `LOAD` of an extension, native code the client
///   loads;
/// - `cqlsh`'s `CAPTURE 'FILE'`.
///
/// A file or a program the statement does not spell out (`E'…'`, `U&'…'`, an
/// expression) is dynamic.
fn statement_acts(tokens: &[Token], scope: SqlContext, reading: &mut SqlFindings) {
    verb_acts(tokens, scope, reading);
    call_acts(tokens, scope, reading);
}

/// Notes what the first words of a statement do.
///
/// The words are `COPY`, `INSTALL`, `CAPTURE`, `VACUUM` and `EXPORT`.
fn verb_acts(tokens: &[Token], scope: SqlContext, reading: &mut SqlFindings) {
    let first = tokens.first();
    // `COPY t TO 'FILE'`. Here `TO STDOUT` is the client's output, and `TO
    // PROGRAM` runs a program (see [`statement`]). The `DuckDB` form `COPY FROM
    // DATABASE a TO b` copies into a database it has attached.
    let between_databases = is_word(tokens.get(1), "FROM") && is_word(tokens.get(2), "DATABASE");
    if is_word(first, "COPY") && !between_databases {
        if let Some((_, target)) = after_word(tokens, 1, "TO") {
            if !matches!(target, Token::Word(w) if w == "STDOUT" || w == "PROGRAM") {
                write_name(scope, reading, Some(target), Written::File);
            }
        }
    }
    // `DuckDB` loads an extension's native code into the client: `INSTALL
    // x`, `FORCE INSTALL x`, `LOAD x`, `LOAD 'FILE'`.
    if scope.dialect == Dialect::DuckDb
        && (is_word(first, "INSTALL")
            || is_word(first, "LOAD")
            || (is_word(first, "FORCE") && is_word(tokens.get(1), "INSTALL")))
    {
        reading.program = true;
    }
    // `cqlsh`'s `CAPTURE 'FILE'` sends what follows to the file; `CAPTURE
    // OFF` and a bare `CAPTURE` write none.
    if scope.dialect == Dialect::Cql && is_word(first, "CAPTURE") {
        match tokens.get(1) {
            None | Some(Token::Symbol(';')) => {}
            Some(Token::Word(w)) if w == "OFF" => {}
            target => write_name(scope, reading, target, Written::File),
        }
    }
    // `VACUUM INTO 'FILE'` writes a copy of the database.
    if is_word(first, "VACUUM") {
        if let Some((_, target)) = after_word(tokens, 1, "INTO") {
            write_name(scope, reading, Some(target), Written::File);
        }
    }
    // `DuckDB`'s `EXPORT DATABASE ['db' TO] 'DIR'` writes a folder.
    if is_word(first, "EXPORT") && is_word(tokens.get(1), "DATABASE") {
        let target = match after_word(tokens, 2, "TO") {
            Some((_, target)) => Some(target),
            None => tokens.get(2),
        };
        write_name(scope, reading, target, Written::Folder);
    }
}

/// Notes what the functions and clauses anywhere in a statement do.
fn call_acts(tokens: &[Token], scope: SqlContext, reading: &mut SqlFindings) {
    let shell_functions = matches!(scope.dialect, Dialect::Sqlite | Dialect::DuckDb);
    // Where each `(` closes, worked out once for the first call that needs
    // it: a statement of many calls is read in linear time.
    let mut closes: Option<Vec<Option<usize>>> = None;
    for (at, token) in tokens.iter().enumerate() {
        let called = tokens.get(at + 1) == Some(&Token::Symbol('('));
        // A function may be named by a quoted identifier, in any case:
        // `"writefile"(…)`, `[load_extension](…)`, `` `edit`(…) ``.
        let upper;
        let word = match token {
            Token::Word(word) => word.as_str(),
            Token::Quoted(quote) if called => {
                upper = quote.body.to_uppercase();
                upper.as_str()
            }
            _ => continue,
        };
        match word {
            // `SELECT … INTO OUTFILE 'FILE'`, and `INTO DUMPFILE`.
            "INTO" if matches!(tokens.get(at + 1), Some(Token::Word(w)) if matches!(w.as_str(), "OUTFILE" | "DUMPFILE")) =>
            {
                write_name(scope, reading, tokens.get(at + 2), Written::File);
            }
            "WRITEFILE" if shell_functions && called => {
                write_name(scope, reading, tokens.get(at + 2), Written::File);
            }
            // The server's `lo_export(OID, 'FILE')` writes the file where the
            // server runs, as `COPY … TO 'FILE'` does: its last argument.
            "LO_EXPORT" if scope.dialect == Dialect::Postgres && called => {
                let closes = closes.get_or_insert_with(|| closing_parens(tokens));
                let file = closes
                    .get(at + 1)
                    .copied()
                    .flatten()
                    .filter(|close| {
                        close
                            .checked_sub(2)
                            .is_some_and(|comma| tokens.get(comma) == Some(&Token::Symbol(',')))
                    })
                    .and_then(|close| tokens.get(close - 1));
                write_name(scope, reading, file, Written::File);
            }
            "LOAD_EXTENSION" if shell_functions && called => reading.program = true,
            // `edit(TEXT, EDITOR)` runs the editor as a command line; with no
            // editor it runs the one the environment names.
            "EDIT" if shell_functions && called => {
                match (tokens.get(at + 3), tokens.get(at + 4), tokens.get(at + 5)) {
                    (
                        Some(Token::Symbol(',')),
                        Some(Token::Quoted(editor)),
                        Some(Token::Symbol(')')),
                    ) if editor.string
                        && !editor.body.trim().is_empty()
                        && !has_hole(&editor.body, scope.holes) =>
                    {
                        reading.run(Program::Line(editor.body.clone()));
                    }
                    _ => reading.program = true,
                }
            }
            _ => {}
        }
    }
}

/// What the name a statement writes to names.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Written {
    /// A file.
    File,
    /// A folder, as `EXPORT DATABASE` writes.
    Folder,
}

/// Notes the file or folder `token` names as written.
///
/// When the name is not readable, it notes that.
fn write_name(
    scope: SqlContext,
    reading: &mut SqlFindings,
    token: Option<&Token>,
    written: Written,
) {
    match token {
        // A backslash in a string that escapes is not the name it spells.
        Some(Token::Quoted(quote))
            if !has_hole(&quote.body, scope.holes)
                && (!quote.escapes || !quote.body.contains('\\')) =>
        {
            reading.write(SqlOutputFile {
                name: quote.body.clone(),
                folder: written == Written::Folder,
                database: false,
            });
        }
        _ => reading.unreadable = true,
    }
}

/// Returns for each `(` in `tokens`, the index of the `)` that closes it.
///
/// It is found in one pass. It is `None` for any other token, and for a `(`
/// never closed.
fn closing_parens(tokens: &[Token]) -> Vec<Option<usize>> {
    let mut closes = vec![None; tokens.len()];
    let mut open: Vec<usize> = Vec::new();
    for (at, token) in tokens.iter().enumerate() {
        match token {
            Token::Symbol('(') => open.push(at),
            Token::Symbol(')') => {
                if let Some(slot) = open.pop().and_then(|start| closes.get_mut(start)) {
                    *slot = Some(at);
                }
            }
            _ => {}
        }
    }
    closes
}
