//! The clients with a command line of their own: `redis-cli`, `mysqladmin` and
//! `Invoke-Sqlcmd`.

use super::clients::ClientLanguage;
use super::feed::runs_file;
use super::options::{read_text, ClientStatements};
use super::reader;
use super::reader::SqlFindings;
use super::DatabaseOwner;
use crate::detect::{Checker, OptionArity};
use crate::unit::Arg;
use crate::{Rule, Shell};

/// Redis options that take a value.
const REDIS_VALUES: &[&str] = &[
    "-h",
    "-p",
    "-s",
    "-a",
    "-u",
    "-r",
    "-i",
    "-d",
    "-D",
    "-n",
    "-t",
    "--user",
    "--pass",
    "--pattern",
    "--count",
    "--type",
    "--sni",
    "--cacert",
    "--capath",
    "--cert",
    "--key",
    "--tls-ciphers",
    "--tls-ciphersuites",
    "--rdb",
    "--functions-rdb",
    "--pipe-timeout",
    "--eval",
    "--lru-test",
    "--memkeys-samples",
    "--keystats-samples",
    "--cacertdir",
    "--show-pushes",
    "-X",
    "--quoted-pattern",
    "--intrinsic-latency",
];

/// Returns the operands of `redis-cli [options] COMMAND [ARGUMENT…]`.
///
/// `--cluster call HOST:PORT COMMAND…` runs the command on every node of a
/// cluster.
fn redis_operands(args: &[Arg]) -> Vec<&Arg> {
    let mut operands = Vec::new();
    let mut cluster = false;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.known() {
            Some(text) if operands.is_empty() && text.starts_with('-') && text.len() > 1 => {
                if REDIS_VALUES.contains(&text) {
                    iter.next();
                } else if text == "--cluster" {
                    cluster = true;
                }
            }
            _ => operands.push(arg),
        }
    }
    if cluster && operands.first().and_then(|arg| arg.known()) == Some("call") {
        operands.drain(..operands.len().min(2));
    }
    operands
}

/// Returns whether the line asks a tool for its help, and runs nothing else.
pub(super) fn asks_help(args: &[Arg]) -> bool {
    args.iter()
        .filter_map(Arg::known)
        .any(|text| matches!(text, "--help" | "-h"))
}

/// The parameters of `Invoke-Sqlcmd`, each with whether it takes a value.
///
/// `Invoke-Sqlcmd` is the `SqlServer` module's. The list also has the common
/// parameters. A switch taken as taking a value would hide the query after it.
const INVOKE_SQLCMD: &[(&str, OptionArity)] = &[
    ("query", OptionArity::Valued),
    ("inputfile", OptionArity::Valued),
    ("serverinstance", OptionArity::Valued),
    ("database", OptionArity::Valued),
    ("username", OptionArity::Valued),
    ("password", OptionArity::Valued),
    ("credential", OptionArity::Valued),
    ("accesstoken", OptionArity::Valued),
    ("connectionstring", OptionArity::Valued),
    ("connectiontimeout", OptionArity::Valued),
    ("querytimeout", OptionArity::Valued),
    ("variable", OptionArity::Valued),
    ("applicationintent", OptionArity::Valued),
    ("applicationname", OptionArity::Valued),
    ("encrypt", OptionArity::Valued),
    ("errorlevel", OptionArity::Valued),
    ("severitylevel", OptionArity::Valued),
    ("failoverpartner", OptionArity::Valued),
    ("hostnameincertificate", OptionArity::Valued),
    ("maxbinarylength", OptionArity::Valued),
    ("maxcharlength", OptionArity::Valued),
    ("newpassword", OptionArity::Valued),
    ("outputas", OptionArity::Valued),
    ("as", OptionArity::Valued),
    ("outputsqlerrors", OptionArity::Valued),
    ("statisticsvariable", OptionArity::Valued),
    ("abortonerror", OptionArity::Flag),
    ("dedicatedadministratorconnection", OptionArity::Flag),
    ("disablecommands", OptionArity::Flag),
    ("disablevariables", OptionArity::Flag),
    ("encryptconnection", OptionArity::Flag),
    ("ignoreprovidercontext", OptionArity::Flag),
    ("includesqlusererrors", OptionArity::Flag),
    ("keepnullcharsinresults", OptionArity::Flag),
    ("multisubnetfailover", OptionArity::Flag),
    ("suppressprovidercontextwarning", OptionArity::Flag),
    ("trustservercertificate", OptionArity::Flag),
    ("verbose", OptionArity::Flag),
    ("vb", OptionArity::Flag),
    ("debug", OptionArity::Flag),
    ("db", OptionArity::Flag),
    ("erroraction", OptionArity::Valued),
    ("ea", OptionArity::Valued),
    ("warningaction", OptionArity::Valued),
    ("wa", OptionArity::Valued),
    ("informationaction", OptionArity::Valued),
    ("infa", OptionArity::Valued),
    ("ia", OptionArity::Valued),
    ("progressaction", OptionArity::Valued),
    ("proga", OptionArity::Valued),
    ("errorvariable", OptionArity::Valued),
    ("ev", OptionArity::Valued),
    ("warningvariable", OptionArity::Valued),
    ("wv", OptionArity::Valued),
    ("informationvariable", OptionArity::Valued),
    ("iv", OptionArity::Valued),
    ("outvariable", OptionArity::Valued),
    ("ov", OptionArity::Valued),
    ("outbuffer", OptionArity::Valued),
    ("ob", OptionArity::Valued),
    ("pipelinevariable", OptionArity::Valued),
    ("pv", OptionArity::Valued),
];

/// Returns the queries an `Invoke-Sqlcmd` line gives:
///
/// - the value of `-Query`
/// - every argument no parameter takes, since the query is its first positional
///   parameter
/// - the file of `-InputFile`
///
/// A parameter is any start of one name, in any case. PowerShell refuses one
/// that starts several names, and one that names none takes no value. So the
/// argument after either is taken as a query too.
pub(super) fn invoke_sqlcmd_queries(args: &[Arg]) -> ClientStatements {
    let mut given = ClientStatements::default();
    let found = &mut given.statements;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let name = arg
            .known()
            .and_then(|text| text.strip_prefix('-'))
            .filter(|name| name.starts_with(|c: char| c.is_ascii_alphabetic()));
        let Some(name) = name else {
            if !matches!(arg, Arg::Null) {
                found.push(arg.clone());
            }
            continue;
        };
        let colon = name.ends_with(':');
        let typed = name.trim_end_matches(':').to_ascii_lowercase();
        let exact = INVOKE_SQLCMD.iter().find(|(full, _)| *full == typed);
        let mut starts = INVOKE_SQLCMD
            .iter()
            .filter(|(full, _)| full.starts_with(&typed));
        let named = exact.or_else(|| match (starts.next(), starts.next()) {
            (Some(only), None) => Some(only),
            _ => None,
        });
        match named {
            Some(("query", _)) => found.extend(iter.next().cloned()),
            Some(("inputfile", _)) => given.files.extend(iter.next().cloned()),
            Some((_, OptionArity::Valued)) => {
                iter.next();
            }
            // `-Name:value` takes the value whatever the name is.
            _ if colon => {
                iter.next();
            }
            _ => {}
        }
    }
    given
}

impl Checker<'_> {
    /// Judges `redis-cli`'s `FLUSHALL`, `FLUSHDB`, `DEL` and `UNLINK`.
    ///
    /// A `DEL` or `UNLINK` counts when it deletes what a `KEYS` or `SCAN` on the
    /// same line finds.
    pub(super) fn judge_redis(&mut self, at: usize, shell: Shell, args: &[Arg]) {
        let operands = redis_operands(args);
        let mut reading = SqlFindings::default();
        let target = operands.first().copied();
        if let Some(command) = operands.first() {
            match command.known() {
                Some(name) => {
                    let words: Vec<&str> = operands.iter().filter_map(|arg| arg.known()).collect();
                    reading.merge(reader::redis(&words));
                    // A dynamic script or function.
                    if reader::runs_script(name)
                        && operands
                            .get(1)
                            .is_some_and(|script| script.known().is_none())
                    {
                        reading.merge(SqlFindings::UNREADABLE);
                    }
                    let deletes = matches!(name.to_ascii_lowercase().as_str(), "del" | "unlink");
                    let found = operands
                        .iter()
                        .skip(1)
                        .any(|arg| matches!(arg, Arg::Input) || arg.is_unknown());
                    if deletes && found && self.line_scans_keys() {
                        reading.destroys = true;
                    }
                }
                None => reading.merge(SqlFindings::UNREADABLE),
            }
        }
        for text in self.split.text_fed_to(at) {
            reading.merge(read_text(ClientLanguage::Redis, text));
        }
        let up = self.input_source(at);
        for text in &up.texts {
            reading.merge(read_text(ClientLanguage::Redis, text));
        }
        // With no command on the line it runs the commands of its input.
        let mut unseen = operands.is_empty() && up.unseen;
        for key in up.stages {
            for findings in self
                .stage_output_findings(key, ClientLanguage::Redis)
                .iter()
            {
                reading.merge(findings.clone());
            }
            unseen |= operands.is_empty() && self.stage_prints_unseen_text(key);
        }
        // `--eval FILE` runs the script of a file.
        let mut iter = args.iter();
        while let Some(arg) = iter.next() {
            if arg.known() == Some("--eval")
                && iter.next().is_some_and(|file| runs_file(file, shell))
            {
                unseen = true;
            }
        }
        reading.unseen |= unseen;
        self.judge_statements(&reading, target, DatabaseOwner::Other);
    }

    /// Returns whether the line lists keys in Redis, worked out once for the line.
    fn line_scans_keys(&mut self) -> bool {
        if let Some(scans) = self.lists_redis_keys {
            return scans;
        }
        let scans = self.scans_keys();
        self.lists_redis_keys = Some(scans);
        scans
    }

    /// Returns whether the line lists keys in Redis: `redis-cli --scan`, `keys` or `scan`.
    fn scans_keys(&self) -> bool {
        self.split.units().iter().any(|unit| {
            matches!(
                unit.key().as_deref(),
                Some("redis-cli" | "valkey-cli" | "keydb-cli")
            ) && {
                let operands = redis_operands(&unit.args);
                unit.args.iter().any(|arg| arg.known() == Some("--scan"))
                    || operands
                        .first()
                        .and_then(|arg| arg.known())
                        .is_some_and(|name| {
                            matches!(name.to_ascii_lowercase().as_str(), "keys" | "scan")
                        })
            }
        })
    }

    /// Judges `mysqladmin drop DATABASE`.
    pub(super) fn judge_mysqladmin(&mut self, args: &[Arg]) {
        let mut iter = args.iter();
        let mut commands = Vec::new();
        while let Some(arg) = iter.next() {
            match arg.known() {
                Some(text) if text.starts_with('-') && text.len() > 1 => {
                    if matches!(
                        text,
                        "-h" | "-P"
                            | "-u"
                            | "-S"
                            | "-c"
                            | "-i"
                            | "--host"
                            | "--user"
                            | "--port"
                            | "--socket"
                            | "--count"
                            | "--sleep"
                            | "--protocol"
                    ) {
                        iter.next();
                    }
                }
                _ => commands.push(arg),
            }
        }
        // `mysqladmin` runs the command that any unique start of its name
        // (two letters or more) says: `dro` and `dr` are `drop`.
        if let Some(drop) = commands.iter().find(|arg| {
            arg.known().is_some_and(|text| {
                text.len() > 1
                    && text.len() <= "drop".len()
                    && "drop".starts_with(&text.to_ascii_lowercase())
            })
        }) {
            let name = commands
                .iter()
                .skip_while(|arg| *arg != drop)
                .nth(1)
                .copied();
            self.add_finding(
                Rule::DropData,
                "deletes data in a database",
                name.or(Some(drop)),
            );
        }
    }
}
