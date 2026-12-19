//! The database clients this rule reads.
//!
//! For each, it records how it takes its statements on the command line.

use super::reader::Dialect;

/// How a client takes its statements on the command line.
pub(super) struct Client {
    /// Short options that take a value (`-h host`, `-uroot`).
    pub(super) short_values: &'static str,
    /// Short options whose value is a statement.
    pub(super) short_statement: &'static str,
    /// Short options that take a value only when it is attached (`-p`).
    pub(super) short_optional: &'static str,
    /// Long options that take a value.
    pub(super) long_values: &'static [&'static str],
    /// Long options that take none.
    ///
    /// With `long_values` they are every long option the client has: a name
    /// that is the start of only one of them is that option.
    pub(super) long_flags: &'static [&'static str],
    /// Long options whose value is a statement.
    pub(super) long_statement: &'static [&'static str],
    /// Short options that give a statement the client runs before it exits.
    ///
    /// With them it does not read its input (`psql -c`).
    pub(super) short_exits: &'static str,
    /// Long options whose statement the client runs and then exits.
    pub(super) long_exits: &'static [&'static str],
    /// Short options whose value is a file of statements (`psql -f`).
    pub(super) short_file: &'static str,
    /// Long options whose value is a file of statements (`--file`).
    pub(super) long_file: &'static [&'static str],
    /// Short options whose value is a file the client writes its output to
    /// (`psql -o`).
    pub(super) short_output: &'static str,
    /// Long options whose value is a file the client writes (`--output`).
    pub(super) long_output: &'static [&'static str],
    /// Long options whose value, attached with `=`, is a command line the client runs.
    ///
    /// An example is `mysql --pager=less`. With no value, it runs the one the
    /// environment names.
    pub(super) long_program: &'static [&'static str],
    /// What a word that is no option and no option's value is.
    pub(super) operands: Operands,
    /// The options whose value is never a word that starts with `-`.
    ///
    /// Without a value they stand alone, as `mongosh -p` does (it prompts for
    /// the password). The word is then an option of its own.
    pub(super) loose: Loose,
    /// Whether short options bundle (`-Atc`), or each is a word (`-Q`).
    pub(super) bundles: bool,
    /// Whether a short option may also start with `/` (Windows `sqlcmd`).
    pub(super) slash: bool,
    /// What the statement is written in.
    pub(super) language: ClientLanguage,
}

/// What a client makes of a word that is no option and no option's value.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Operands {
    /// Nothing it runs: a database, a user.
    Other,
    /// One that ends in `.js` is a script it runs (`mongosh db drop.js`).
    Scripts,
    /// Each is a statement (`clickhouse-client 'SELECT 1'`, and after `-n`,
    /// which takes no value).
    Statements,
}

/// Which options of a client take no value from a word that starts with `-`.
#[derive(Clone, Copy)]
pub(super) enum Loose {
    /// None: the next word is the value, whatever it starts with.
    No,
    /// Every option that takes a value.
    ///
    /// `mongosh` parses with yargs, which never reads a word that starts with `-`
    /// as a value.
    Every,
    /// These long options: `clickhouse-client --password`, whose value is
    /// optional.
    Only(&'static [&'static str]),
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum ClientLanguage {
    Sql(Dialect),
    Mongo,
    /// Marks the commands of `redis-cli`, one on each line.
    Redis,
}

pub(super) const PSQL: Client = Client {
    short_values: "cdfFhLopPRTUv",
    short_statement: "c",
    short_optional: "",
    long_values: &[
        "command",
        "dbname",
        "file",
        "field-separator",
        "host",
        "log-file",
        "output",
        "port",
        "pset",
        "record-separator",
        "table-attr",
        "username",
        "set",
        "variable",
    ],
    long_flags: &[
        "echo-all",
        "no-align",
        "echo-queries",
        "echo-errors",
        "echo-hidden",
        "html",
        "list",
        "no-readline",
        "single-transaction",
        "quiet",
        "single-step",
        "single-line",
        "tuples-only",
        "version",
        "no-password",
        "password",
        "expanded",
        "no-psqlrc",
        "help",
        "csv",
        "field-separator-zero",
        "record-separator-zero",
    ],
    long_statement: &["command"],
    short_exits: "c",
    long_exits: &["command"],
    short_file: "f",
    long_file: &["file"],
    short_output: "oL",
    long_output: &["output", "log-file"],
    long_program: &[],
    loose: Loose::No,
    bundles: true,
    slash: false,
    operands: Operands::Other,
    language: ClientLanguage::Sql(Dialect::Postgres),
};

pub(super) const MYSQL: Client = Client {
    short_values: "ehPuDSO",
    short_statement: "e",
    short_optional: "p",
    long_values: &[
        "execute",
        "init-command",
        "host",
        "user",
        "port",
        "database",
        "socket",
        "protocol",
        "defaults-file",
        "defaults-extra-file",
        "defaults-group-suffix",
        "default-character-set",
        "character-sets-dir",
        "prompt",
        "delimiter",
        "ssl-ca",
        "ssl-cert",
        "ssl-key",
        "plugin-dir",
        "login-path",
        "tee",
    ],
    long_flags: &[
        "auto-rehash",
        "no-auto-rehash",
        "auto-vertical-output",
        "batch",
        "binary-as-hex",
        "binary-mode",
        "column-names",
        "skip-column-names",
        "column-type-info",
        "comments",
        "skip-comments",
        "compress",
        "connect-expired-password",
        "debug-check",
        "debug-info",
        "enable-cleartext-plugin",
        "force",
        "help",
        "html",
        "ignore-spaces",
        "line-numbers",
        "skip-line-numbers",
        "named-commands",
        "no-beep",
        "no-defaults",
        "one-database",
        "pipe",
        "print-defaults",
        "quick",
        "raw",
        "reconnect",
        "safe-updates",
        "i-am-a-dummy",
        "show-warnings",
        "sigint-ignore",
        "silent",
        "ssl",
        "unbuffered",
        "pager",
        "verbose",
        "version",
        "vertical",
        "wait",
        "xml",
    ],
    long_statement: &["execute", "init-command"],
    short_exits: "e",
    long_exits: &["execute"],
    short_file: "",
    long_file: &[],
    short_output: "",
    long_output: &["tee"],
    long_program: &["pager"],
    loose: Loose::No,
    bundles: true,
    slash: false,
    operands: Operands::Other,
    language: ClientLanguage::Sql(Dialect::MySql),
};

pub(super) const CLICKHOUSE: Client = Client {
    short_values: "hudqfC",
    short_statement: "q",
    short_optional: "",
    long_values: &[
        "query",
        "host",
        "port",
        "user",
        "password",
        "database",
        "format",
        "queries-file",
        "config-file",
        "query_id",
        "secure-port",
    ],
    long_flags: &[
        "help",
        "version",
        "verbose",
        "multiline",
        "multiquery",
        "time",
        "stacktrace",
        "progress",
        "echo",
        "secure",
        "vertical",
        "ask-password",
        "no-warnings",
        "disable_suggestion",
        "highlight",
    ],
    long_statement: &["query"],
    short_exits: "q",
    long_exits: &["query"],
    short_file: "",
    long_file: &["queries-file"],
    short_output: "",
    long_output: &[],
    long_program: &[],
    loose: Loose::Only(&["password"]),
    bundles: true,
    slash: false,
    operands: Operands::Statements,
    language: ClientLanguage::Sql(Dialect::ClickHouse),
};

pub(super) const SQLCMD: Client = Client {
    short_values: "SUPdiohHwvstlazZVmyYfc",
    short_statement: "Qq",
    short_optional: "",
    long_values: &[
        "query",
        "initial-query",
        "server",
        "user-name",
        "password",
        "input-file",
    ],
    long_flags: &["help", "version", "trust-server-certificate"],
    long_statement: &["query", "initial-query"],
    short_exits: "Q",
    long_exits: &["query"],
    short_file: "i",
    long_file: &["input-file"],
    short_output: "o",
    long_output: &[],
    long_program: &[],
    loose: Loose::No,
    bundles: false,
    slash: true,
    operands: Operands::Other,
    language: ClientLanguage::Sql(Dialect::SqlServer),
};

pub(super) const CQLSH: Client = Client {
    short_values: "uepkfb",
    short_statement: "e",
    short_optional: "",
    long_values: &[
        "execute",
        "file",
        "username",
        "password",
        "keyspace",
        "cqlversion",
        "encoding",
        "connect-timeout",
        "request-timeout",
        "cqlshrc",
        "protocol-version",
        "browser",
    ],
    long_flags: &[
        "help",
        "version",
        "color",
        "no-color",
        "debug",
        "ssl",
        "no-file-io",
        "tty",
        "secure-connect-bundle",
    ],
    long_statement: &["execute"],
    short_exits: "e",
    long_exits: &["execute"],
    short_file: "f",
    long_file: &["file"],
    short_output: "",
    long_output: &[],
    long_program: &[],
    loose: Loose::No,
    bundles: true,
    slash: false,
    operands: Operands::Other,
    language: ClientLanguage::Sql(Dialect::Cql),
};

pub(super) const MONGO: Client = Client {
    short_values: "upfh",
    short_statement: "",
    short_optional: "",
    long_values: &[
        "eval",
        "host",
        "port",
        "username",
        "password",
        "authenticationDatabase",
        "authenticationMechanism",
        "file",
        "apiVersion",
        "tlsCAFile",
        "tlsCertificateKeyFile",
        "tlsCertificateKeyFilePassword",
        "gssapiServiceName",
        "gssapiHostName",
        "sslCAFile",
        "sslPEMKeyFile",
        "sslPEMKeyPassword",
        "setName",
    ],
    long_flags: &[
        "shell",
        "nodb",
        "norc",
        "ipv6",
        "quiet",
        "json",
        "verbose",
        "help",
        "version",
        "tls",
        "tlsAllowInvalidCertificates",
        "tlsAllowInvalidHostnames",
        "tlsUseSystemCA",
        "ssl",
        "apiStrict",
        "apiDeprecationErrors",
        "retryWrites",
        "redactInfo",
    ],
    long_statement: &["eval"],
    short_exits: "",
    long_exits: &[],
    short_file: "f",
    long_file: &["file"],
    short_output: "",
    long_output: &[],
    long_program: &[],
    loose: Loose::Every,
    bundles: true,
    slash: false,
    operands: Operands::Scripts,
    language: ClientLanguage::Mongo,
};

/// The database clients this rule reads.
pub(super) const CLIENTS: &[&str] = &[
    "psql",
    "mysql",
    "mariadb",
    "clickhouse-client",
    "clickhouse",
    "sqlcmd",
    "cqlsh",
    "mongosh",
    "mongo",
    "sqlite3",
    "duckdb",
    "redis-cli",
];
