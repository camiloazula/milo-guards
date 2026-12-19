//! A small keyword reader over the text of a database statement.
//!
//! The text is SQL, a `MongoDB` script or Redis commands. The reader skips
//! comments and string literals and splits SQL on `;`. There is no grammar:
//! it finds the few words that destroy data and reports what it could not read.

mod commands;
mod deletes;
mod lexical;
mod mongo;
mod nested;
mod redis;
mod statements;
mod tokenize;

use commands::meta;
pub(super) use mongo::mongo;
use nested::{SqlContext, MAX_DEPTH};
pub(super) use redis::{redis, redis_lines, runs_script};
use statements::statement;
use tokenize::{tokenize, tokenize_prefix, PrefixTokens, Token};

/// The SQL a client reads, with only the quoting that client has.
///
/// Where the dialects differ in a way that would hide or show a statement, each
/// one is taken as itself. A construct a dialect is not known to have is not
/// read. So what it would hide is taken as code, never skipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Dialect {
    /// Marks `psql`, with its own strings, comments and commands.
    ///
    /// It has `$tag$` and `E'…'` strings and block comments that nest. It has
    /// backslash commands anywhere outside a string.
    Postgres,
    /// Marks `sqlite3`, with backtick and `[…]` identifiers and dot commands.
    Sqlite,
    /// Marks `duckdb`, which reads with PostgreSQL's parser.
    ///
    /// So it has `$tag$` and `E'…'` strings, and dot commands.
    ///
    /// Block comments may nest, so a comment that holds `/*` is not read.
    DuckDb,
    /// Marks `sqlcmd`, with `[…]` identifiers and block comments that nest.
    SqlServer,
    /// Marks `mysql` and `mariadb`, with their own comments, escapes and commands.
    ///
    /// They have `#` comments, backslash escapes and backticks. They have
    /// `/*! … */` comments that run, and `\g` and `\G`. Their `--` needs a space.
    MySql,
    /// Marks `clickhouse-client`, which has its own comments, escapes and strings.
    ///
    /// They are `#` comments, block comments that nest, backslash escapes, backticks, `$tag$`
    /// strings and `\G`.
    ClickHouse,
    /// Cassandra's CQL: `//` comments and `$$` strings.
    Cql,
}

/// The dollar-quoted strings a dialect has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dollar {
    None,
    /// Marks `$$ … $$` strings only.
    Plain,
    /// Marks `$tag$ … $tag$` strings.
    Tagged,
}

/// Whether block comments nest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Nesting {
    No,
    Yes,
    /// Not known: a comment that holds a second `/*` cannot be read.
    Unsure,
}

/// How a string takes a backslash.
///
/// A server setting, which the text can change (`sql_mode` in MySQL,
/// `standard_conforming_strings` in PostgreSQL), turns the escape on or off.
/// So a text is read with the rule the dialect has, and with the others it
/// may have. What any of them shows counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Backslash {
    /// The dialect's own: `E'…'` in PostgreSQL, every string in MySQL.
    Dialect,
    /// None: MySQL's `NO_BACKSLASH_ESCAPES`.
    Never,
    /// In `'…'` strings and not in `"…"` identifiers: MySQL's `ANSI_QUOTES`,
    /// and PostgreSQL with `standard_conforming_strings` off.
    SingleQuotes,
}

impl Dialect {
    /// Returns the other rules a string of this dialect may be read with.
    fn other_backslash(self) -> &'static [Backslash] {
        match self {
            Self::MySql => &[Backslash::Never, Backslash::SingleQuotes],
            Self::Postgres => &[Backslash::SingleQuotes],
            _ => &[],
        }
    }

    fn hash_comments(self) -> bool {
        matches!(self, Self::MySql | Self::ClickHouse)
    }

    fn dash_needs_space(self) -> bool {
        self == Self::MySql
    }

    fn backslash_escapes(self) -> bool {
        matches!(self, Self::MySql | Self::ClickHouse)
    }

    fn escape_strings(self) -> bool {
        matches!(self, Self::Postgres | Self::DuckDb)
    }

    fn backticks(self) -> bool {
        matches!(self, Self::Sqlite | Self::MySql | Self::ClickHouse)
    }

    fn brackets(self) -> bool {
        matches!(self, Self::Sqlite | Self::SqlServer)
    }

    fn dollar(self) -> Dollar {
        match self {
            Self::Postgres | Self::ClickHouse | Self::DuckDb => Dollar::Tagged,
            Self::Cql => Dollar::Plain,
            _ => Dollar::None,
        }
    }

    fn nesting(self) -> Nesting {
        match self {
            Self::Postgres | Self::SqlServer | Self::ClickHouse => Nesting::Yes,
            Self::DuckDb => Nesting::Unsure,
            _ => Nesting::No,
        }
    }

    fn dot_commands(self) -> bool {
        matches!(self, Self::Sqlite | Self::DuckDb)
    }

    /// Returns whether the shell skips an input line that starts with `#`.
    ///
    /// It does when no statement is pending. The shells that do are `sqlite3`'s,
    /// and `duckdb`'s, which is derived from it.
    fn hash_lines(self) -> bool {
        matches!(self, Self::Sqlite | Self::DuckDb)
    }
}

/// A file a client command or a statement writes.
///
/// Examples are `\o FILE`, `.output FILE` and `COPY … TO 'FILE'`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SqlOutputFile {
    /// The name as the client is given it.
    pub(super) name: String,
    /// Whether it is a folder written into (`EXPORT DATABASE 'DIR'`).
    pub(super) folder: bool,
    /// Whether it is a copy of the database that replaces the file
    /// (`.backup`, `.save`).
    pub(super) database: bool,
}

/// A program a client runs, as the text shows it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Program {
    /// A command line the system's shell runs (`\! ls`, `.shell ls`).
    Line(String),
    /// A program and its arguments, run with no shell (`runProgram('ls',
    /// '-l')`).
    Words(Vec<String>),
}

impl Program {
    /// Returns the program as a reason's target shows it.
    pub(super) fn text(&self) -> String {
        match self {
            Self::Line(line) => line.clone(),
            Self::Words(words) => words.join(" "),
        }
    }
}

/// The most files written, and programs run, that one read keeps.
///
/// Past it the text is taken as running what the line does not show.
const MAX_ACTS: usize = 32;

/// What client commands and statements do beside the database.
///
/// They are the files they write and the programs they run, as the text
/// shows them.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct Acts {
    pub(super) writes: Vec<SqlOutputFile>,
    pub(super) programs: Vec<Program>,
    /// It moves the client to another folder (`\cd`, `.cd`).
    ///
    /// A relative file it writes, and a program it runs, are then somewhere the
    /// line does not say.
    pub(super) moves_folder: bool,
    /// It sets the environment of the programs it runs (`\setenv`).
    pub(super) environment: bool,
}

impl Acts {
    const NONE: Self = Self {
        writes: Vec::new(),
        programs: Vec::new(),
        moves_folder: false,
        environment: false,
    };

    /// Returns whether there is nothing to judge.
    pub(super) fn is_empty(&self) -> bool {
        self.writes.is_empty() && self.programs.is_empty()
    }
}

/// What a read of some statement text found.
#[allow(
    clippy::struct_excessive_bools,
    reason = "five independent findings, each read on its own"
)]
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct SqlFindings {
    /// It drops, truncates or empties something.
    pub(super) destroys: bool,
    /// Part of it is dynamic, or cannot be read.
    pub(super) unreadable: bool,
    /// It runs a program of the machine that the text does not show.
    ///
    /// Examples are `\!` alone, `COPY … PROGRAM`, `.read |cmd` and `.load`.
    pub(super) program: bool,
    /// It opens or attaches another database (`ATTACH`, `.open`).
    ///
    /// The file the client was given is then not the only one it can change.
    pub(super) moves: bool,
    /// It runs the statements of a file (`\i`, `.read`, `source`).
    ///
    /// The line does not show that file.
    pub(super) unseen: bool,
    /// The files it writes and the programs it runs that the text shows.
    pub(super) acts: Acts,
}

impl SqlFindings {
    pub(super) const UNREADABLE: Self = Self {
        destroys: false,
        unreadable: true,
        program: false,
        moves: false,
        unseen: false,
        acts: Acts::NONE,
    };

    /// Statements the line does not show.
    ///
    /// They are a file, or what a program the rule does not read hands the client.
    pub(super) const UNSEEN: Self = Self {
        destroys: false,
        unreadable: false,
        program: false,
        moves: false,
        unseen: true,
        acts: Acts::NONE,
    };

    pub(super) fn merge(&mut self, other: Self) {
        self.destroys |= other.destroys;
        self.unreadable |= other.unreadable;
        self.program |= other.program;
        self.moves |= other.moves;
        self.unseen |= other.unseen;
        self.add_acts(other.acts);
    }

    /// Keeps the acts of `other` beside these, each once.
    ///
    /// Past [`MAX_ACTS`] of either, what is left is a program the line does not
    /// show.
    pub(super) fn add_acts(&mut self, other: Acts) {
        self.acts.moves_folder |= other.moves_folder;
        self.acts.environment |= other.environment;
        for write in other.writes {
            self.write(write);
        }
        for program in other.programs {
            self.run(program);
        }
    }

    /// Notes a file it writes.
    fn write(&mut self, write: SqlOutputFile) {
        if self.acts.writes.contains(&write) {
            return;
        }
        if self.acts.writes.len() < MAX_ACTS {
            self.acts.writes.push(write);
        } else {
            self.program = true;
        }
    }

    /// Notes a program it runs.
    pub(super) fn run(&mut self, program: Program) {
        if self.acts.programs.contains(&program) {
            return;
        }
        if self.acts.programs.len() < MAX_ACTS {
            self.acts.programs.push(program);
        } else {
            self.program = true;
        }
    }
}

/// Returns what the SQL in `text` does.
///
/// `holes` says `text` came from a double-quoted shell word, whose expansions
/// are dynamic. Where the server decides how a backslash in a string reads, it
/// is read with each rule, and what any of them shows counts. A client sends
/// each statement as its `;` arrives. So in such a reading, what is before a
/// string that never closes runs. The statements that end before it count. Only
/// the open tail, which is not a statement the client sends, is left out.
pub(super) fn sql(text: &str, dialect: Dialect, holes: bool) -> SqlFindings {
    let scope = SqlContext {
        dialect,
        holes,
        in_do: false,
        depth: 0,
        backslash: Backslash::Dialect,
    };
    let mut reading = read_sql(text, scope);
    for &backslash in dialect.other_backslash() {
        if let Some(other) = read_sql_prefix(text, SqlContext { backslash, ..scope }) {
            reading.merge(other);
        }
    }
    reading
}

/// Returns what the SQL in `text` does, read in `scope` as a client reads it.
///
/// The client sends each statement when it ends. If a string, comment or
/// `$$` string is never closed, the statements before it are read and the
/// open tail is not. `None` when it is nested too deep.
fn read_sql_prefix(text: &str, scope: SqlContext) -> Option<SqlFindings> {
    if scope.depth > MAX_DEPTH {
        return None;
    }
    let PrefixTokens { tokens, closed } =
        tokenize_prefix(text, scope.dialect, scope.holes, scope.backslash);
    if closed {
        return Some(read_tokens(&tokens, scope));
    }
    // Up to the last token that ends a statement.
    let sent = tokens
        .iter()
        .rposition(|token| matches!(token, Token::Symbol(';') | Token::Meta(_)))
        .map_or(0, |last| last + 1);
    Some(read_tokens(tokens.get(..sent).unwrap_or_default(), scope))
}

/// Returns what the SQL in `text` does, read in `scope`.
fn read_sql(text: &str, scope: SqlContext) -> SqlFindings {
    try_read_sql(text, scope).unwrap_or(SqlFindings::UNREADABLE)
}

/// Returns what the SQL in `text` does, read in `scope`.
///
/// It is `None` when the text cannot be cut into tokens or is nested too deep.
fn try_read_sql(text: &str, scope: SqlContext) -> Option<SqlFindings> {
    // SQL in a string in SQL, so deep that it is not read.
    if scope.depth > MAX_DEPTH {
        return None;
    }
    let tokens = tokenize(text, scope.dialect, scope.holes, scope.backslash)?;
    Some(read_tokens(&tokens, scope))
}

/// Returns what the statements in `tokens` do.
fn read_tokens(tokens: &[Token], scope: SqlContext) -> SqlFindings {
    let mut reading = SqlFindings::default();
    let mut start = 0;
    for at in 0..=tokens.len() {
        let token = tokens.get(at);
        match token {
            None | Some(Token::Symbol(';')) => {
                reading.merge(statement(tokens.get(start..at).unwrap_or_default(), scope));
                start = at + 1;
            }
            Some(Token::Meta(text)) => {
                reading.merge(statement(tokens.get(start..at).unwrap_or_default(), scope));
                reading.merge(meta(text, scope.dialect, scope.holes));
                start = at + 1;
            }
            Some(_) => {}
        }
    }
    reading
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The `holes` argument for a text with no expansions in it.
    const PLAIN: bool = false;

    /// The `holes` argument for a text with expansions in it.
    const WITH_EXPANSIONS: bool = true;

    fn destroys(text: &str) -> bool {
        sql(text, Dialect::Postgres, PLAIN).destroys
    }

    /// Returns the dialect a client command is written in: dot commands are SQLite's.
    fn client(text: &str) -> Dialect {
        if text.starts_with('.') {
            Dialect::Sqlite
        } else {
            Dialect::Postgres
        }
    }

    #[test]
    fn the_statements_that_destroy() {
        for text in [
            "DROP TABLE users",
            "drop database prod;",
            "TRUNCATE users",
            "TRUNCATE TABLE users",
            "DELETE FROM users",
            "delete from users;",
            "UPDATE users SET admin = 0",
            "ALTER TABLE users DROP COLUMN email",
            "SELECT 1; DROP TABLE t",
            "BEGIN; DELETE FROM t; COMMIT",
            "DELETE FROM users WHERE 1=1",
            "DELETE FROM users WHERE true",
            "DELETE FROM users WHERE (1 = 1)",
            "WITH d AS (DELETE FROM t RETURNING *) SELECT * FROM d",
            "EXPLAIN ANALYZE DELETE FROM t",
            "DELETE FROM a DELETE FROM b WHERE x = 1",
            "DO $$ BEGIN DROP TABLE t; END $$",
            "DO LANGUAGE plpgsql $body$ BEGIN DELETE FROM t; END $body$",
            // A body runs wherever the function is called, which the line
            // need not show.
            "CREATE FUNCTION f() RETURNS int AS $$ BEGIN DELETE FROM t; END $$ LANGUAGE plpgsql",
            "CREATE OR REPLACE TABLE t (id int)",
            "REPLACE TABLE t AS SELECT 1",
            "RESTORE DATABASE x FROM DISK = 'x.bak' WITH REPLACE",
            "SELECT dblink_exec('dbname=x', 'DROP TABLE t')",
            "SELECT \"dblink_exec\"('dbname=x', 'DROP TABLE t')",
            "CREATE FUNCTION f() RETURNS void AS E'DELETE FROM t' LANGUAGE sql",
            "CREATE FUNCTION f() RETURNS void AS U&'DELETE FROM t' LANGUAGE sql",
        ] {
            assert!(destroys(text), "{text}");
        }
    }

    #[test]
    fn the_statements_that_do_not() {
        for text in [
            "SELECT 1",
            "SELECT * FROM users WHERE name = 'DROP TABLE x'",
            "SELECT 'a;DROP TABLE t'",
            "-- DROP TABLE t\nSELECT 1",
            "/* DROP TABLE t */ SELECT 1",
            "INSERT INTO t VALUES (1)",
            "INSERT INTO t VALUES (1) ON CONFLICT (a) DO UPDATE SET b = 1",
            "INSERT INTO t VALUES (1) ON DUPLICATE KEY UPDATE b = 1",
            "CREATE TABLE t (id int, p int REFERENCES p(id) ON DELETE CASCADE ON UPDATE CASCADE)",
            "CREATE TRIGGER x AFTER UPDATE OF c ON t FOR EACH ROW EXECUTE FUNCTION f()",
            "SELECT * FROM t FOR UPDATE",
            "SELECT * FROM t FOR NO KEY UPDATE",
            "GRANT SELECT, UPDATE ON t TO me",
            "DELETE FROM users WHERE id = 3",
            "UPDATE users SET a = 1 WHERE id = 3",
            "DELETE FROM t USING u WHERE t.id = u.id",
            "MERGE INTO t USING s ON t.id = s.id WHEN MATCHED THEN UPDATE SET a = 1 WHEN NOT MATCHED BY SOURCE THEN DELETE",
            "SELECT TRUNCATE(1.234, 2)",
            "SELECT \"drop\" FROM t",
            "CREATE FUNCTION f() RETURNS int AS $$ BEGIN DELETE FROM t WHERE id = 3; END $$ LANGUAGE plpgsql",
            "CREATE OR REPLACE VIEW v AS SELECT 1",
            "REPLACE INTO t VALUES (1)",
            "RESTORE HEADERONLY FROM DISK = 'x.bak'",
            "RESTORE DATABASE x WITH RECOVERY",
            "CREATE FUNCTION f() RETURNS int AS E'SELECT 1' LANGUAGE sql",
            "SELECT dblink_exec('dbname=x', 'INSERT INTO t VALUES (1)')",
            "",
            "   ",
        ] {
            let reading = sql(text, Dialect::Postgres, PLAIN);
            assert!(!reading.destroys, "{text}");
            assert!(!reading.unreadable, "{text}");
        }
    }

    #[test]
    fn quoting_and_comments_follow_the_dialect() {
        let mysql = |text| sql(text, Dialect::MySql, PLAIN);
        // A backslash escapes the quote in MySQL, so the string runs on.
        assert!(!mysql("SELECT 'it\\'s'").destroys);
        assert!(!mysql("SELECT 'a\\'; SELECT 1").destroys);
        // With NO_BACKSLASH_ESCAPES the string ends at `\'` and the client
        // sends the DROP before the tail (`--'` is no comment) is open.
        assert!(mysql("SELECT 'a\\'; DROP TABLE t; --'").destroys);
        // In the other dialects the string ends and the DROP runs.
        assert!(destroys("SELECT 'a\\'; DROP TABLE t; --'"));
        assert!(!destroys("SELECT E'a\\'; DROP TABLE t; --'"));
        // A `#` comment is MySQL's alone.
        assert!(!mysql("SELECT 1 # ; DROP TABLE t").destroys);
        assert!(destroys("SELECT 1 # 2; DROP TABLE t"));
        // `--x` is not a comment in MySQL.
        assert!(mysql("SELECT 1 --x; DROP TABLE t").destroys);
        assert!(!mysql("SELECT 1 -- ; DROP TABLE t").destroys);
        // A comment that MySQL runs.
        assert!(mysql("/*!50000 DROP TABLE t */").destroys);
        assert!(mysql("SELECT 1 /*! ; DROP TABLE t */").destroys);
        assert!(!destroys("/*! DROP TABLE t */"));
        // CQL's `//`.
        assert!(!sql("// DROP TABLE t\nSELECT 1", Dialect::Cql, PLAIN).destroys);
    }

    #[test]
    fn what_cannot_be_closed_cannot_be_read() {
        for text in [
            "SELECT 'a",
            "SELECT \"a",
            "SELECT 1 /* DROP TABLE t",
            "DO $$ DROP TABLE t",
            "/*! DROP TABLE t",
        ] {
            let dialect = if text.starts_with("/*!") {
                Dialect::MySql
            } else {
                Dialect::Postgres
            };
            assert!(sql(text, dialect, PLAIN).unreadable, "{text}");
        }
    }

    #[test]
    fn a_shell_expansion_is_a_hole() {
        let read = |text| sql(text, Dialect::Postgres, WITH_EXPANSIONS);
        assert!(read("$Q").unreadable);
        assert!(read("${Q}").unreadable);
        assert!(read("$(cat q.sql)").unreadable);
        assert!(read("`cat q.sql`").unreadable);
        assert!(read("SELECT 1; $Q").unreadable);
        assert!(read("$Q FROM t").unreadable);
        assert!(!read("DELETE FROM users WHERE id = $id").destroys);
        assert!(!read("DELETE FROM users WHERE id = $id").unreadable);
        assert!(read("DROP TABLE $t").destroys);
        assert!(read("DELETE FROM $t").destroys);
        // Outside a double-quoted word, `$1` is a parameter and `$$` a string.
        assert!(!sql("SELECT $1", Dialect::Postgres, PLAIN).unreadable);
    }

    #[test]
    fn client_commands_that_run_programs() {
        for text in [
            "\\!",
            "COPY t FROM PROGRAM 'rm -rf x'",
            "\\copy t from program 'x'",
            ".system",
            ".read |ls",
            ".load ./x",
            "EXEC xp_cmdshell 'dir'",
        ] {
            assert!(sql(text, client(text), PLAIN).program, "{text}");
        }
        // A command line the text shows is the program, read on its own.
        let line = |text: &str, dialect: Dialect| sql(text, dialect, PLAIN).acts.programs;
        let rm = vec![Program::Line("rm -rf x".to_string())];
        assert_eq!(line("\\! rm -rf x", Dialect::Postgres), rm);
        assert_eq!(
            line("\\! rm -rf x \\o y", Dialect::Postgres),
            vec![Program::Line("rm -rf x \\o y".to_string())]
        );
        assert_eq!(line(".shell rm -rf x", Dialect::Sqlite), rm);
        assert_eq!(
            line(".sh rm \"a b\"", Dialect::Sqlite),
            vec![Program::Line("rm \"a b\"".to_string())]
        );
        assert_eq!(line("system rm -rf x", Dialect::MySql), rm);
        assert_eq!(line("\\P rm -rf x", Dialect::MySql), rm);
        assert_eq!(line("!! rm -rf x", Dialect::SqlServer), rm);
        assert_eq!(line("SELECT 1\n  :!! rm -rf x", Dialect::SqlServer), rm);
        assert!(line("SELECT 1 !! rm -rf x", Dialect::SqlServer).is_empty());
        assert_eq!(line("SELECT edit('x', 'rm -rf x')", Dialect::Sqlite), rm);
        let files = |text: &str, dialect: Dialect| -> Vec<String> {
            sql(text, dialect, PLAIN)
                .acts
                .writes
                .into_iter()
                .map(|written| written.name)
                .collect()
        };
        for (text, dialect) in [
            ("\\o f", Dialect::Postgres),
            ("SELECT 1 \\g (format=csv) f", Dialect::Postgres),
            ("\\copy (SELECT 1) to 'f' csv", Dialect::Postgres),
            ("\\lo_export 1 f", Dialect::Postgres),
            ("COPY t TO 'f'", Dialect::Postgres),
            (".once --bom f", Dialect::Sqlite),
            (".bac main f", Dialect::Sqlite),
            ("VACUUM INTO 'f'", Dialect::Sqlite),
            ("EXPORT DATABASE x TO 'f'", Dialect::DuckDb),
            ("tee f;", Dialect::MySql),
            ("\\T f", Dialect::MySql),
            ("SELECT 1 INTO OUTFILE 'f'", Dialect::MySql),
            (":OUT f", Dialect::SqlServer),
        ] {
            assert_eq!(files(text, dialect), ["f"], "{text}");
        }
        for (text, dialect) in [
            ("\\copy t from 'f'", Dialect::Postgres),
            ("\\copy t to stdout", Dialect::Postgres),
            ("COPY t TO STDOUT", Dialect::Postgres),
            (".b f", Dialect::Sqlite),
            ("SELECT 'tee f'", Dialect::MySql),
            (":out stderr", Dialect::SqlServer),
        ] {
            assert!(files(text, dialect).is_empty(), "{text}");
        }
        for text in ["\\c prod", ".dump", ".read seed.sql", "COPY t FROM 'f.csv'"] {
            assert!(!sql(text, client(text), PLAIN).program, "{text}");
        }
        assert!(sql("ATTACH 'x.db' AS o", Dialect::Sqlite, PLAIN).moves);
        assert!(sql(".open other.db", Dialect::Sqlite, PLAIN).moves);
    }

    #[test]
    fn a_client_command_ends_at_its_line() {
        assert!(destroys("\\c prod\nDROP TABLE t;"));
        assert!(!destroys("\\c prod\nSELECT 1;"));
        assert!(sql(".mode csv\nDROP TABLE t", Dialect::Sqlite, PLAIN).destroys);
    }

    #[test]
    fn mongo_scripts() {
        for text in [
            "db.dropDatabase()",
            "db.users.drop()",
            "db.getCollection('users').drop()",
            "db.users.deleteMany({})",
            "db.users.deleteMany({ })",
            "db.users.deleteMany()",
            "db.users.remove({})",
            "db.users.remove({}, true)",
            "db.runCommand({dropDatabase: 1})",
            "db.runCommand({drop: 'users'})",
            "use('x'); db.dropDatabase();",
            "db.users.deleteMany(f)",
            "db.dropAllUsers()",
            "db.users.bulkWrite([{deleteMany: {filter: {}}}])",
            "db.runCommand({delete: 'users', deletes: [{q: {}, limit: 0}]})",
            "db.runCommand({delete: 'users', deletes: [{q: {a: 1}}, {q: {}}]})",
            "db.runCommand({delete: 'users'})",
            "db.runCommand({delete: 'users', deletes: [{q: {}, limit: 1, limit: 0}]})",
            "db.runCommand({delete: 'users', deletes: [{q: {a: 1}, ...o}]})",
            "db.users.bulkWrite([{deleteMany: {filter: {a: 1}, filter: {}}}])",
            "db.getMongo().bulkWrite([{namespace: 'a.b', name: 'deleteMany', filter: {}}])",
            "db['dropAllUsers']()",
            "db.users['deleteMany']({})",
        ] {
            assert!(mongo(text, PLAIN).destroys, "{text}");
        }
        for text in [
            "db.users.find()",
            "db.users.deleteMany({a: 1})",
            "db.users.deleteOne({})",
            "db.users.remove({a: 1})",
            "// db.dropDatabase()\ndb.users.find()",
            "print('db.dropDatabase()')",
            "db.users.bulkWrite([{deleteMany: {hint: {a: 1}, filter: {a: 1}}}])",
            "db.runCommand({delete: 'users', deletes: [{q: {}, limit: 1}, {q: {a: 1}}]})",
            "db.users.find({delete: false})",
            "db.users.insertOne({deleteMany: 1})",
            "db.getMongo().bulkWrite([{namespace: 'a.b', name: 'deleteMany', filter: {a: 1}}])",
            "db.users['deleteMany']({a: 1})",
        ] {
            let reading = mongo(text, PLAIN);
            assert!(!reading.destroys && !reading.unreadable, "{text}");
        }
        assert!(mongo("$JS", WITH_EXPANSIONS).unreadable);
        assert!(mongo("db.a.find('", false).unreadable);
        assert!(!mongo("db.users.deleteMany({a: $a})", WITH_EXPANSIONS).destroys);
    }

    #[test]
    fn redis_commands() {
        assert!(redis(&["FLUSHALL"]).destroys);
        assert!(redis(&["flushdb", "async"]).destroys);
        assert!(redis(&["eval", "redis.call('FLUSHALL')", "0"]).destroys);
        assert!(!redis(&["get", "k"]).destroys);
        assert!(!redis(&["del", "k"]).destroys);
        assert!(redis(&["FUNCTION", "FLUSH"]).destroys);
        assert!(redis(&["shutdown", "now", "nosave"]).destroys);
        assert!(!redis(&["SHUTDOWN", "SAVE"]).destroys);
        assert!(!redis(&["FUNCTION", "LIST"]).destroys);
        assert!(redis_lines("SET a 1\nFLUSHDB\n", PLAIN).destroys);
        assert!(!redis_lines("SET a \"FLUSHALL\"\n", PLAIN).destroys);
        assert!(redis_lines("$CMD", WITH_EXPANSIONS).unreadable);
    }
}
