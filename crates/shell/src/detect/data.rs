//! The rule about data in a database.
//!
//! It finds a statement a database client is given that drops, truncates or
//! empties something.
//!
//! The statement is where the client takes it:
//! - an option (`psql -c`, `mysql -e`);
//! - an operand (`sqlite3 file 'stmt'`, `redis-cli FLUSHALL`);
//! - text on the line that is fed to it: a here-document, a here-string, an
//!   `echo` piped in, through a `cat` or a `tee`.
//!
//! Statements the line does not show may drop anything, and are risky: a
//! file, `psql -f`, `< seed.sql`, a stage the rule does not read. A client
//! in a container or on another machine (`docker exec`, `kubectl exec`,
//! `ssh`) is taken as the client.
//!
//! A client also writes the files its commands name (`\o FILE`, `.output
//! FILE`, `COPY … TO 'FILE'`), judged as any write. It also runs programs
//! (`\! ls`, `.shell ls`). A command line the text shows is taken as a line
//! of its own and judged by every rule. One it does not show is `unknown`.

use super::{resources, Checker};
use crate::arg::OPAQUE;
use crate::unit::{Arg, Split, Unit};
use crate::{Rule, Shell};

mod reader;

use reader::{Acts, Dialect, Program, SqlFindings};

/// Whose database a client's statements reach.
#[derive(Clone, Copy, PartialEq, Eq)]
enum DatabaseOwner {
    /// The agent's own: a file it may lose, or one opened read-only.
    Agent,
    /// Anyone's, whose data a delete may lose.
    Other,
}

mod behind;
mod clients;
mod echoed_text;
mod embedded;
mod feed;
mod options;
mod tools;

use clients::{Client, ClientLanguage, CLICKHOUSE, CLIENTS, CQLSH, MONGO, MYSQL, PSQL, SQLCMD};
use embedded::{embedded, DUCKDB, SQLITE};
pub(crate) use feed::Nest;
pub(super) use feed::{feeding, printed_text, Cache};
use feed::{is_stdin, runs_file, StageKey, Upstream};
use options::{given_programs, program_split, read_text, words_split, Asked, ClientStatements};
use tools::{asks_help, invoke_sqlcmd_queries};

/// The reason for a client that runs statements the line does not show.
const UNSEEN: &str = "runs statements the line does not show";

/// The reason for a client that runs a program the guard does not read.
const PROGRAM: &str = "runs a program from a database client";

/// The reason for a command run behind more containers and hosts than are read.
const BEHIND: &str = "runs a command behind more containers and hosts than the guard reads";

/// The reason for a dynamic command run on another machine.
///
/// The remote shell reads it as code.
const REMOTE_UNKNOWN: &str = "runs a command on another machine only known when it runs";

/// The most stages and commands the walk from a client to its input follows.
///
/// Anything further is not read.
const MAX_UPSTREAM: usize = 64;

/// The most steps the walk from a client to its input takes in all.
///
/// The count runs through every call of the functions it runs in. More is not
/// read.
const MAX_WALK: usize = 256;

/// The most containers and remote shells a client is read behind.
const MAX_BEHIND: usize = 8;

/// A file a database client writes on this machine.
pub(super) struct ClientWrite {
    /// The file, as the client names it.
    pub(super) file: Arg,
    /// Whether the client first moved to a folder the line does not say (`\cd`).
    pub(super) after_unseen_cd: bool,
}

impl Checker<'_> {
    /// Judges database clients and the tools that drop a database.
    #[allow(clippy::too_many_lines, reason = "a table of programs, one arm each")]
    pub(super) fn judge_databases(&mut self, at: usize, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        // `Start-Process` joins its arguments into one command line, which the
        // client splits: a dynamic part may be any options, a statement among
        // them.
        if CLIENTS.contains(&key)
            && unit
                .wrappers
                .iter()
                .any(|wrapper| wrapper == "start-process")
            && args.iter().any(|arg| !matches!(arg, Arg::Known(_)))
        {
            self.add_finding(
                Rule::Unknown,
                "starts a database client with arguments only known when it runs",
                Some(&unit.program),
            );
        }
        match self.database_client_of(unit, key) {
            Some(Asked::Server(given, language)) => {
                self.judge_client_given(at, unit, given, language);
                return;
            }
            Some(Asked::Embedded(found, dialect)) => {
                self.judge_embedded_client(at, unit, &found, dialect);
                return;
            }
            None => {}
        }
        match key {
            "redis-cli" | "valkey-cli" | "keydb-cli" => self.judge_redis(at, unit.shell, args),
            "pg_dropcluster" if !asks_help(args) => {
                let cluster = resources::words(args, &[]).get(1).copied();
                self.add_finding(Rule::DropData, "deletes a database cluster", cluster);
            }
            "heroku" if !asks_help(args) => {
                let words = resources::words(args, resources::HEROKU_VALUES);
                if let Some(reset) = words
                    .first()
                    .filter(|word| word.known() == Some("pg:reset"))
                {
                    let database = words.get(1).copied().or(Some(*reset));
                    self.add_finding(Rule::DropData, "deletes data in a database", database);
                }
            }
            "supabase" if !asks_help(args) => {
                let words = resources::words(args, resources::SUPABASE_VALUES);
                let command: Vec<Option<&str>> =
                    words.iter().take(2).map(|word| word.known()).collect();
                if command == [Some("db"), Some("reset")] {
                    self.add_finding(
                        Rule::DropData,
                        "deletes data in a database",
                        words.get(1).copied(),
                    );
                }
            }
            "dropdb" | "dropuser" => {
                let help = args
                    .iter()
                    .filter_map(Arg::known)
                    .any(|text| matches!(text, "--help" | "-?" | "--version" | "-V"));
                if !help {
                    let name = crate::unit::operands(
                        args,
                        &[
                            "-U",
                            "-h",
                            "-p",
                            "--username",
                            "--host",
                            "--port",
                            "--maintenance-db",
                        ],
                    )
                    .first()
                    .copied();
                    self.add_finding(Rule::DropData, "deletes data in a database", name);
                }
            }
            "mysqladmin" | "mariadb-admin" => self.judge_mysqladmin(args),
            // A client run in a container or on another machine.
            "docker" | "podman" | "nerdctl" => self.judge_engine_exec(at, unit, args),
            "docker-compose" | "podman-compose" => self.judge_compose_exec(at, args),
            "kubectl" | "oc" => self.judge_kube_exec(at, args),
            "ssh" => self.judge_ssh(at, args),
            _ => {}
        }
    }

    /// Returns a statement as a reader of its text takes it.
    ///
    /// A PowerShell double-quoted string whose expansions are dynamic is read
    /// as a template. A POSIX one is read the same way (`psql -c "… WHERE id =
    /// $id"`).
    fn statement_as_read(&self, unit: &Unit, statement: &Arg) -> Arg {
        match statement {
            Arg::Unknown(source) if unit.shell == Shell::PowerShell => self
                .split
                .powershell_template(source)
                .unwrap_or_else(|| statement.clone()),
            _ => statement.clone(),
        }
    }

    /// Returns the arguments of a client as [`Checker::statement_as_read`] reads each.
    ///
    /// A PowerShell double-quoted word is a template, so an option and its
    /// value in one word is taken as a POSIX shell's is (`"--execute=DROP TABLE
    /// $t"`, `"-c$q"`).
    fn client_args_as_read(&self, unit: &Unit, args: &[Arg]) -> Vec<Arg> {
        args.iter()
            .map(|arg| self.statement_as_read(unit, arg))
            .collect()
    }

    /// Says what a client's statements do to a database of `owner`.
    fn judge_statements(
        &mut self,
        reading: &SqlFindings,
        target: Option<&Arg>,
        owner: DatabaseOwner,
    ) {
        let own = owner == DatabaseOwner::Agent;
        if reading.unreadable {
            self.add_finding(
                Rule::Unknown,
                "runs a database statement only known when it runs",
                target,
            );
        }
        if reading.program {
            self.add_finding(Rule::Unknown, PROGRAM, target);
        }
        if reading.destroys && !own {
            self.add_finding(Rule::DropData, "deletes data in a database", target);
        }
        if reading.unseen && !own {
            self.add_finding(Rule::DropData, UNSEEN, target);
        }
    }

    /// Returns what the database client `key`, the program of `unit`, gets on its command line.
    ///
    /// It is `None` for a program that is no such client.
    ///
    /// A client of a database server is judged by [`Self::judge_client_given`]. Every
    /// database on a server is risky, since the line cannot tell a scratch one
    /// from production. The programs `sqlite3` and `duckdb` open a file, which
    /// may be the agent's own ([`Self::judge_embedded_client`]).
    fn database_client_of<'u>(&self, unit: &'u Unit, key: &str) -> Option<Asked<'u>> {
        let args = unit.args.as_slice();
        let server = |checker: &Self, client: &Client, args: &[Arg]| {
            let args = checker.client_args_as_read(unit, args);
            Asked::Server(client.statements(&args), client.language)
        };
        let asked = match key {
            "psql" => server(self, &PSQL, args),
            "mysql" | "mariadb" => server(self, &MYSQL, args),
            "clickhouse-client" => server(self, &CLICKHOUSE, args),
            "clickhouse" if args.first().and_then(Arg::known) == Some("client") => {
                server(self, &CLICKHOUSE, args.get(1..).unwrap_or_default())
            }
            "sqlcmd" => server(self, &SQLCMD, args),
            "cqlsh" => server(self, &CQLSH, args),
            "mongosh" | "mongo" => server(self, &MONGO, args),
            // `Invoke-Sqlcmd`: SQL Server's cmdlet, which runs its `-Query`
            // and its `-InputFile`.
            "invoke-sqlcmd" if unit.shell == Shell::PowerShell => Asked::Server(
                invoke_sqlcmd_queries(&self.client_args_as_read(unit, args)),
                ClientLanguage::Sql(Dialect::SqlServer),
            ),
            "sqlite3" => Asked::Embedded(embedded(args, &SQLITE), Dialect::Sqlite),
            "duckdb" => Asked::Embedded(embedded(args, &DUCKDB), Dialect::DuckDb),
            _ => return None,
        };
        Some(asked)
    }

    /// Returns the files the database client of the unit at `at` writes on this machine.
    ///
    /// They are written beside its database, and are kept for a script the line
    /// then runs. They are those its options name (`psql -o`, `mysql --tee`),
    /// and those its statements do (`\o`, `.output`, `.backup`). The statements
    /// are the same ones [`Self::judge_databases`] judges. A client may first
    /// move to a folder the line does not say (`\cd`). That puts every file its
    /// statements write in a dynamic folder. What the programs it runs write
    /// is noted as the line's own ([`Self::note_client_program_writes`]). A
    /// client in a container or on another machine writes nothing here.
    pub(super) fn files_client_writes(&mut self, at: usize, unit: &Unit) -> Vec<ClientWrite> {
        if self.database_cache.behind > 0 {
            return Vec::new();
        }
        let Some(key) = unit.key() else {
            return Vec::new();
        };
        let mut acts = SqlFindings::default();
        let (own, mut files, exits, language) = match self.database_client_of(unit, &key) {
            Some(Asked::Server(given, language)) => {
                given_programs(&mut acts, unit, &given.programs, language);
                let exits = given.exits && !given.files.iter().any(is_stdin);
                let outputs = given.outputs.into_iter().map(|file| ClientWrite {
                    file,
                    after_unseen_cd: false,
                });
                (given.statements, outputs.collect(), exits, language)
            }
            Some(Asked::Embedded(found, dialect)) => (
                found.statements,
                Vec::new(),
                false,
                ClientLanguage::Sql(dialect),
            ),
            None => return Vec::new(),
        };
        let mut statements: Vec<Arg> = own
            .iter()
            .map(|statement| self.statement_as_read(unit, statement))
            .collect();
        let stages = if exits {
            Vec::new()
        } else {
            self.add_statements_fed_to(at, &mut statements).stages
        };
        for statement in &statements {
            acts.add_acts(read_text(language, statement).acts);
        }
        for key in stages {
            for reading in self.stage_output_findings(key, language).iter() {
                acts.add_acts(reading.acts.clone());
            }
        }
        for program in &acts.acts.programs {
            self.note_client_program_writes(unit, program, &acts.acts);
        }
        let moved = acts.acts.moves_folder;
        // A folder written into (`EXPORT DATABASE 'DIR'`) gets files by names
        // the line does not show: any file in it.
        files.extend(acts.acts.writes.into_iter().map(|written| {
            let name = if written.folder {
                format!("{}/*", written.name.trim_end_matches('/'))
            } else {
                written.name
            };
            ClientWrite {
                file: Arg::Known(name),
                after_unseen_cd: moved,
            }
        }));
        files
    }

    /// Adds to `statements` what the line feeds the unit at `at` (a
    /// here-document, a here-string).
    ///
    /// Also add what the commands it runs for are fed. Say where else its input
    /// comes from.
    fn add_statements_fed_to(&mut self, at: usize, statements: &mut Vec<Arg>) -> Upstream {
        statements.extend(self.split.text_fed_to(at).cloned());
        let mut up = self.input_source(at);
        statements.append(&mut up.texts);
        up
    }

    /// Judges what a client of a database server is given.
    ///
    /// Its statements are written in `language`. What it reads from its input
    /// counts as given too.
    fn judge_client_given(
        &mut self,
        at: usize,
        unit: &Unit,
        given: ClientStatements,
        language: ClientLanguage,
    ) {
        let mut statements: Vec<Arg> = given
            .statements
            .iter()
            .map(|statement| self.statement_as_read(unit, statement))
            .collect();
        for file in given
            .files
            .iter()
            .filter(|file| runs_file(file, unit.shell))
        {
            self.judge_statements(&SqlFindings::UNSEEN, Some(file), DatabaseOwner::Other);
        }
        // The files its options tell it to write its output to.
        if self.database_cache.behind == 0 {
            for output in &given.outputs {
                self.judge_content_write(unit.shell, unit.scope(), output, "writes to");
            }
        }
        // What every statement writes and runs, gathered so that a `\cd` or
        // a `\setenv` in one counts for the others.
        let mut acts = SqlFindings::default();
        given_programs(&mut acts, unit, &given.programs, language);
        // A client given a statement that it runs and then exits (`psql -c`,
        // `mysql -e`) does not read its input. The exception is a file of
        // statements it is given that is its input (`-f -`).
        if given.exits && !given.files.iter().any(is_stdin) {
            for statement in &statements {
                let reading = read_text(language, statement);
                self.judge_statements(&reading, Some(statement), DatabaseOwner::Other);
                acts.add_acts(reading.acts);
            }
            self.judge_client_acts(unit, &acts);
            return;
        }
        let up = self.add_statements_fed_to(at, &mut statements);
        for statement in &statements {
            let reading = read_text(language, statement);
            self.judge_statements(&reading, Some(statement), DatabaseOwner::Other);
            acts.add_acts(reading.acts);
        }
        if up.unseen {
            self.judge_statements(
                &SqlFindings::UNSEEN,
                Some(&unit.program),
                DatabaseOwner::Other,
            );
        }
        self.judge_client_input_stages(unit, &up.stages, language, &mut acts);
        self.judge_client_acts(unit, &acts);
    }

    /// Judges what the stages before a client, at `stages`, feed it.
    ///
    /// They feed it statements in `language`. What they write and run is added to
    /// `acts`.
    ///
    /// What the stage before it prints is judged once: every client of the same
    /// language finds the same. What it writes and runs is judged where each
    /// client runs.
    fn judge_client_input_stages(
        &mut self,
        unit: &Unit,
        stages: &[StageKey],
        language: ClientLanguage,
        acts: &mut SqlFindings,
    ) {
        for &key in stages {
            let readings = self.stage_output_findings(key, language);
            for reading in readings.iter() {
                acts.add_acts(reading.acts.clone());
            }
            if !self.database_cache.judged.insert((key, language)) {
                continue;
            }
            let printed = self.stage_output(key);
            for (statement, reading) in printed.iter().zip(readings.iter()) {
                self.judge_statements(reading, Some(statement), DatabaseOwner::Other);
            }
            if self.stage_prints_unseen_text(key) {
                self.judge_statements(
                    &SqlFindings::UNSEEN,
                    Some(&unit.program),
                    DatabaseOwner::Other,
                );
            }
        }
    }

    /// Judges what a client's statements write and run beside the database.
    ///
    /// They are gathered in `acts`. Each file is a write, judged as any write
    /// from where the client runs: after a `\cd`, from a dynamic folder. Each
    /// program is taken as a line of its own (see [`Self::judge_client_program`]). A file
    /// a client in a container or on another machine writes is not on this
    /// machine. But a database it replaces there is not the agent's own.
    fn judge_client_acts(&mut self, unit: &Unit, acts: &SqlFindings) {
        if acts.program {
            self.add_finding(Rule::Unknown, PROGRAM, Some(&unit.program));
        }
        let acts = &acts.acts;
        if acts.is_empty() {
            return;
        }
        let moved = Arg::Unknown("the folder a database client moves to".to_string());
        let scope = if acts.moves_folder {
            crate::unit::Scope {
                dir: Some(&moved),
                dotglob: unit.standing.dotglob,
            }
        } else {
            unit.scope()
        };
        for written in &acts.writes {
            let target = Arg::Known(written.name.clone());
            if self.database_cache.behind > 0 {
                if written.database {
                    self.add_finding(
                        Rule::DropData,
                        "replaces a file outside the workspace",
                        Some(&target),
                    );
                }
            } else if written.folder {
                self.judge_folder_write(unit.shell, scope, &target, "writes to");
            } else {
                self.judge_content_write(unit.shell, scope, &target, "writes to");
            }
        }
        for program in &acts.programs {
            self.judge_client_program(unit, program, acts);
        }
    }

    /// Judges a program a client runs, as its text shows it, by every rule.
    ///
    /// It is taken as a line of its own: a command line split by the POSIX
    /// grammar, or a program and its words. It is judged as `sh -c` is. It
    /// runs where the client runs. So its program is read only when the
    /// client:
    /// - is on this machine, in a POSIX shell;
    /// - runs where the line started;
    /// - has not moved (`\cd`);
    /// - has not set the environment (`\setenv`).
    ///
    /// Any other, and one past the line's budget, is `unknown`.
    fn judge_client_program(&mut self, unit: &Unit, program: &Program, acts: &Acts) {
        if !(self.reads_client_program(unit, acts) && self.judge_if_within_budget(program)) {
            let text = Arg::Known(program.text());
            self.add_finding(Rule::Unknown, PROGRAM, Some(&text));
        }
    }

    /// Judges a command line that `unit` runs and the line shows, by every rule.
    ///
    /// It returns whether the line was judged. It is taken as a line of its own,
    /// as a program a database client runs is. It runs where `unit` runs, so it
    /// is judged only when [`Self::is_run_here`] and within the line's budget.
    /// An example is the text of `echo 'rm -rf ~' | sh`.
    pub(super) fn judge_if_line_shown(&mut self, unit: &Unit, text: &str) -> bool {
        self.is_run_here(unit) && self.judge_if_within_budget(&Program::Line(text.to_string()))
    }

    /// Judges a program and its `words`, which `unit` runs, by every rule.
    ///
    /// It returns whether they were judged, on the terms of
    /// [`Self::judge_if_line_shown`].
    pub(super) fn judge_if_words_shown(&mut self, unit: &Unit, words: Vec<Arg>) -> bool {
        let length = words.iter().map(|word| word.text().len() + 1).sum();
        let mut words = words.into_iter();
        let Some(program) = words.next() else {
            return false;
        };
        if !self.is_run_here(unit) || !self.database_cache.nest.take(length) {
            return false;
        }
        self.judge_nested_line(&words_split(program, words.collect()));
        true
    }

    /// Judges `program` once, and returns whether the budget let it be read.
    fn judge_if_within_budget(&mut self, program: &Program) -> bool {
        if self.database_cache.ran.contains(program) {
            return true;
        }
        if !self.database_cache.nest.take(program.text().len()) {
            return false;
        }
        self.database_cache.ran.insert(program.clone());
        self.judge_nested_line(&program_split(program));
        true
    }

    /// Adds what the rules find in `split`, a line this one runs.
    fn judge_nested_line(&mut self, split: &Split) {
        let mut found = super::nested(split, self, self.database_cache.nest.deeper());
        for finding in &mut found {
            // The stand-in for an expansion is no word of the line to show.
            if finding
                .target
                .as_ref()
                .is_some_and(|target| target.contains(OPAQUE))
            {
                finding.target = None;
            }
        }
        self.found.extend(found);
    }

    /// Returns whether what `unit` runs starts where the line started, here.
    ///
    /// The unit is on this machine, in a POSIX shell, and no `cd` has moved or
    /// may have moved it.
    pub(super) fn is_run_here(&self, unit: &Unit) -> bool {
        self.database_cache.behind == 0
            && unit.shell == Shell::Posix
            && unit.dir.is_none()
            && unit.elsewhere.is_empty()
    }

    /// Returns whether a program a client runs is taken as a line of its own.
    ///
    /// The client is that of `unit`, and the program runs after what its
    /// statements do (`acts`). See [`Self::judge_client_program`].
    fn reads_client_program(&self, unit: &Unit, acts: &Acts) -> bool {
        self.is_run_here(unit) && !acts.moves_folder && !acts.environment
    }

    /// Notes the files a program the client of `unit` runs writes.
    ///
    /// They are noted as files the line writes.
    ///
    /// A later run of one, by the line or by another program of the client,
    /// runs a script the same line writes. The program is taken as
    /// [`Self::judge_client_program`] reads it, with what it writes and what the
    /// programs of its own clients write. It has a budget of its own as large
    /// as theirs, and one past it may write any file. A program that is not
    /// read is `unknown` already.
    fn note_client_program_writes(&mut self, unit: &Unit, program: &Program, acts: &Acts) {
        if self.reads_client_program(unit, acts) {
            self.note_program_writes(program);
        }
    }

    /// Notes the files a command line that `unit` runs and the line shows writes.
    ///
    /// The line is read as [`Self::judge_if_line_shown`] judges it.
    pub(super) fn note_line_writes(&mut self, unit: &Unit, text: &str) {
        if self.is_run_here(unit) {
            self.note_program_writes(&Program::Line(text.to_string()));
        }
    }

    /// Notes the files `program` writes, once, within the budget for noting.
    fn note_program_writes(&mut self, program: &Program) {
        if !self.database_cache.gathered.insert(program.clone()) {
            return;
        }
        if !self.database_cache.nest.take_gathered(program.text().len()) {
            self.line_writes.note_any_file();
            return;
        }
        let split = program_split(program);
        let mut checker = Checker::new(&split, self.resolver);
        checker.database_cache.nest = self.database_cache.nest.deeper();
        checker.note_writes();
        self.take_writes_from(checker);
    }
}

/// Returns whether `arg` is a word that starts with `-`.
fn is_option(arg: &Arg) -> bool {
    arg.known()
        .is_some_and(|text| text.starts_with('-') && text.len() > 1)
}
