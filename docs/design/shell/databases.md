# Data in a database

Part of [the shell guard's design](../shell.md).

Contents:

- [Where the statement is](#where-the-statement-is)
- [Statements the line does not show](#statements-the-line-does-not-show)
- [The input of a client](#the-input-of-a-client)
- [Here-documents](#here-documents)
- [What a stage says, and each client's options](#what-a-stage-says-and-each-clients-options)
- [What destroys](#what-destroys)
- [How a statement is read](#how-a-statement-is-read)
- [Files a client writes and programs it runs](#files-a-client-writes-and-programs-it-runs)
- [Files in the workspace, containers and other machines](#files-in-the-workspace-containers-and-other-machines)

`drop_data` is for a statement a database client is given that drops,
truncates or empties something. The guard sees files and disks, and a database
is neither: `psql -c 'DROP TABLE users'` touches no path the line names.
Reading, inserting, creating and a statement that picks its rows are safe.

## Where the statement is

**Where the statement is.** Only text on the line itself is read: an option, an
operand, a here-document or here-string fed to the client, or the text a
piped `echo`, `printf` or `Write-Output` says, and what a stage that hands on
its input passes on. A `cat` reads its input, and passes the text fed to it
on, when it has no file operand, or has `-` or `/dev/stdin` among its
operands, whatever its options (`cat - <<< 'DROP TABLE t' | psql`, `cat
schema.sql - <<EOF | psql`, `cat -s <<EOF | psql`); a `cat` of files only
ignores its input, and the files are statements the line does not show (see
below). An operand only known when it runs may be `-`, or a file. The grammar
leaves a lone `-` that is the last word before a here-document out of its
tree, so the guard puts it back.

## Statements the line does not show

**Statements the line does not show.** A client that runs statements the line
does not show is `drop_data`, with the reason `runs statements the line does
not show`: the file could drop anything, and the line cannot tell a seed from
a teardown. That is a client given a file of statements, by its option (`psql
-f`, `--file`; `sqlcmd -i`; `cqlsh -f`; `clickhouse-client --queries-file`;
`mongosh --file` and a `.js` operand; `sqlite3 -init`, `duckdb -init` and
`-f`; `redis-cli --eval`), by a redirect (`psql < drop.sql`, `psql < <(…)`),
or by a client command in its text (`psql`'s `\i`, `\ir`, `\include` and
`\include_relative`, `mysql`'s `source` and `\.`, `cqlsh`'s `SOURCE`, `.read`
of a file in `sqlite3` and `duckdb`, `load(…)` in `mongosh`). `-f -` and
`/dev/stdin` are its input, read as such, and the null device holds nothing
(`psql -f /dev/null`, `psql … < /dev/null`; `nul` and `$null` on Windows
only, since on POSIX `nul` is a file like any other). A client given a
statement that it runs and then exits does not read its input: `psql -c`,
`mysql -e`, `clickhouse-client -q`, `sqlcmd -Q` and `cqlsh -e`, unless `-f -`
makes its input a file of statements (`sqlcmd -q` and `mysql --init-command`
go on to read it). A process substitution is a file too (`psql -f <(echo …)`). A
file the line writes before it runs it (`echo 'DROP TABLE t' > q.sql && psql
-f q.sql`) is such a file: the guard does not follow what a file holds. A
database file in the workspace is still the agent's own, so `sqlite3 data.db
< seed.sql` is safe.

## The input of a client

The input of a client is followed out of the line: from a stage of a pipeline
to the stage before it; from the first stage of a pipeline that runs in a
stage of another (`echo … | (cat | psql)`) to the stage before that one; and
from a command a client runs for (`sh -c psql`, a substitution) to that
command's input, with the text fed to it and the files redirected onto it
(`echo … | sh -c psql`, `sh -c psql < dump.sql`); from the body of a function
the line defines to every call of it (`f() { psql; }; f < drop.sql`, `echo …
| f`); and from the line itself to an `exec` with no program before it that
redirects the shell's input (`exec < drop.sql; psql`, `exec <<EOF`). The
programs of a stage are read for what they hand on:

- `echo`, `printf` and `Write-Output` with words say their text, as above.
- A stage that hands on its input as it is passes on what it is given, read
  the same way: a `cat` that reads its input, `tee`, and in PowerShell
  `Out-String`, `Tee-Object`, `Write-Output` with no words and `ForEach-Object
  { $_ }` (`%`). `echo 'DROP TABLE t' | cat | psql` drops the table and
  `echo 'SELECT 1' | tee log.txt | psql` is safe.
- `grep` and `sed` (`gsed` too) hand on what they are given, which is read,
  but leave lines out or change them: `printf 'DELETE FROM t\nWHERE id = 1;'` through `grep
  -v WHERE` is a `DELETE` of every row. What they hand on is not shown.
- `true`, `false`, `:`, `test`, `[`, `sleep` and `wait` print nothing.
- Anything else (a `cat` of files, `curl`, `gunzip -c`, `pg_dump`,
  `Get-Content`, cmd's `type`, a function the line defines) hands on what
  the line does not show.

What one program of a stage hands on and another says (`{ printf DR; cat; }`)
is a text that is not read as one, so it is not shown. With no command of its
own, `redis-cli` runs the commands of its input, so a file or a stage the rule
does not read is `drop_data` there; given a command (`redis-cli -x set k <
value.txt`) its input is a value.
On PowerShell a value that is piped
on says its text as `Write-Output` would: a string or a here-string
(`'DROP TABLE t' | psql`, `@'` … `'@ | psql`) is read, and anything else (a
variable, `(Get-Content q.sql)`, `$x.y`, `"a" + "b"`) says what is only known
when it runs, so it is `unknown`. In a double-quoted string or a
double-quoted here-string a backtick makes the character PowerShell gives it
(`` `n `` and `` `r `` a line break, `` `t `` a tab, `` `0 ``, `` `a ``, `` `b ``,
`` `e ``, `` `f ``, `` `v `` and `` `u{…} `` the others), so `"SELECT 1;`nDROP
TABLE t"` is two statements and `iex @"` … `"@` runs the lines that a
backtick breaks. A `` `u{…} `` that makes a character PowerShell reads as more
than a character when the text runs as code (a space that is not an ASCII one,
such as U+00A0 or U+3000, which splits words; a dash from U+2013 to U+2015; a
typographic quote from U+2018 to U+201E) leaves a script read from the string
known only when it runs, so `iex "Remove-Item`u{a0}C:\Windows`u{a0}-Recurse"`
is `unknown`. So is a script that holds such a character wherever it is read
from: `cmd /c "pwsh -c Remove-Item`u{a0}C:\Windows`u{a0}-Recurse"` hands
PowerShell only part of the string, and the guard asks about the character, not
the whole string. As a path or any other argument the string is the text it holds:
`Get-Content "~\x`u{a0}\..\.ssh\id_rsa"` reads the key.
Several arguments to `Write-Output` or `echo` are one line
each, so `Write-Output 'SELECT 1 --' 'DROP TABLE t' | psql` runs the `DROP`;
`cmd`'s `echo` joins them with a space. A stage that is a group (`{ echo 'BEGIN;';
echo 'DELETE FROM t;'; } |
psql`) is read program by program, and as the one text they say in turn
(`echo -n DR; echo -n OP TABLE t`). `printf` is decoded as `printf` reads its
format: `\n \t \\ \xHH` and the other single-character escapes, `\NNN` as one
to three octal digits with the 0 in front counting as one (`\0121` is a newline
and a `1`), and `%s`, `%b`, `%d` and `%%` filled from the arguments, the format
used again while arguments are left; any other directive or escape (and `\c`,
which shells read differently in a format) makes the text `unknown`. `%b` and
`echo -e` take `\0NNN`, and `\c` ends their output. `echo` is read as written
and as decoded, since `sh`, `zsh` and `echo -e` turn `\n` into a newline.
Where shells differ in what they decode, the text is read as each of bash, zsh
and dash prints it, and a statement any of them shows counts: dash leaves
`\xHH` as written (and decodes `\n` next to it), bash's `echo -e` and zsh's
leave `\NNN` with no 0 in front, and zsh and dash leave `\"`, `\'` and `\?` in a
format.

## Here-documents

An unquoted here-document is read as the shell feeds it: the shell treats its
body as the inside of a double-quoted word, so a backslash before a newline
joins the lines (`DR\` then `OP TABLE t` is `DROP TABLE t`), a backslash
before `$`, a backtick or a backslash goes and leaves the character (`\\!`
is `\!`, `\$x` is `$x`), and `$$` is the shell's process id (so `SELECT $$ ;
DROP TABLE t; $$` runs the `DROP`). What is left of an unescaped `$` or
backtick is an expansion, as in a double-quoted word, so the body is a
template; a body with both an escaped and an expanding `$` or backtick is
`unknown`. `<<-` takes the tabs off each line first, except a line that goes on after a
backslash-newline: every shell keeps its tabs (`DR\` then a tab and `OP`
is `DR`, a tab and `OP`). A quoted delimiter
(`<<'EOF'`, `<<\EOF`) feeds the body as it is.

The grammar reads a `$(…)` in an unquoted body but not a backtick
substitution, which the shell runs just the same, for every reader of the
here-document (`cat <<EOF` + newline + `` `rm -rf ~/x` `` + newline + `EOF`
deletes). The guard finds them itself and reads the code of each as a script
of its own, so its commands are judged and count for `effect`. A backtick ends
at the first one no backslash escapes, whatever quotes lie between, and the
code takes one backslash off `` \` ``, `\\` and `\$` (any other backslash
stays), as every POSIX shell does. Shells differ on `\"`: bash keeps the
backslash, dash takes it off (it reads the body as the inside of double
quotes), so a code that holds one is read both ways and what either shell runs
counts (`` `echo "x\"; rm -rf /home/me; echo \"y"` `` is one echoed string
to bash and three commands to dash). With `<<-` the tabs of the lines after the
first are taken off. The plain text between a body's expansions is scanned
like the rest of it, so a backtick after a `$USER` or `$(pwd)` is code and an
escaped one (`` \`x\` ``), before or after an expansion, runs nothing and reads
as before. What cannot be read is `Unreadable`: a backtick
that never closes, code that does not parse, and a backtick inside a `${…}`
(or another part the grammar read for itself). An unquoted here-document in a
backtick substitution that holds an escaped backtick is read once the outer
substitution has taken its backslashes off, as every escaped backtick inside
backticks is (see [Values read again as code](run-later.md#values-read-again-as-code)),
so the body is what the shell reads.

The body of an unquoted delimiter is joined the same way when the guard splits
the line, also one inside `"$(…)"` or a backtick in double quotes: a
backslash-newline in it is taken out before the body is read, so `$(r\` then
`m -rf …)` in it is `rm`. With `<<-` the tabs of the line that goes on stay (all
of bash, sh, dash, ksh and zsh keep them), so `\tEO\` then `\tF` is no end
line. Where shells differ is a line that took in a backslash-newline and then
is, or is near, the delimiter (`EO\` then `F`): bash, sh and zsh compare the
joined line and end the body there, dash and ksh do not. Such a line, joined or
in any piece of it (`x\` then `EOF`), makes the line `Unreadable`. A quoted
delimiter's body is copied as it is.

The shell ends a here-document only at a line that is exactly the delimiter
(for `<<-`, after leading tabs only). The grammar also ends it at a line only
near the delimiter (` EOF`, `EOF `, `EOF #…`, `EOF ;…`), so the rest would be
judged as shell commands while the program reads it as its input
(`python3 - <<'PY'` with a ` PY` line in front of `shutil.rmtree(…)`). Such a
line makes the whole line `Unreadable`, for every reader of a here-document,
also one inside `"$(…)"` or a backtick in double quotes (`git commit -m
"$(cat <<'EOF' …)"` is how an agent writes one): the quoting starts afresh
inside a substitution. A line that is the delimiter in quotes or with a
backslash (`'EOF'`) ends the body for neither the grammar nor the shell, but
is refused too, so that one rule covers every spelling. A quoted delimiter is
read through its closing quote (`<<'E;F'` is `E;F`, `<<"E O"` is `E O`), and a
parenthesis in a `${…}` is not counted as the end of the `$(…)` around it. Text
whose quotes or substitutions never close is a text a shell refuses, so the
scan that joins the lines has misread it and what follows was not joined: it is
`Unreadable`.

## What a stage says, and each client's options

What a stage says is worked out once and read once for each client language,
whatever the number of clients after it, so the time grows with the line and
not with the clients times the programs. A stage that says more than 256 KB
is `unknown`, and a `printf` stops printing when the stage's share is used
up.

| Client | Statement |
| --- | --- |
| `psql` | `-c`, `--command` |
| `mysql`, `mariadb` | `-e`, `--execute`, `--init-command` |
| `sqlite3` | the operands after the file, `-cmd` |
| `duckdb` | the operands after the file, `-c`, `-s`, `-cmd` |
| `mongosh`, `mongo` | `--eval` |
| `redis-cli`, `valkey-cli`, `keydb-cli` | the command and its arguments |
| `clickhouse-client`, `clickhouse client` | `-q`, `--query`, and every operand (also after `-n`, `--multiquery`) |
| `sqlcmd` | `-Q`, `-q` (`/Q` too on Windows) |
| `Invoke-Sqlcmd` (PowerShell) | `-Query`, and every argument no parameter takes |
| `cqlsh` | `-e`, `--execute` |

Short options bundle (`psql -Atc`), a value may be attached (`-cSQL`,
`--command=SQL`), and a long option may be any unique start of one of the
client's long options, as `getopt_long` reads it: `psql --co` is `--command`,
while `--c` starts both `--command` and `--csv`, is ambiguous, and psql
refuses to run it, so it is no statement option. `mysql` reads `_` as `-`
(`--init_command`). A password option that takes its value only when it is
attached leaves the next word alone: in `mongosh` (which reads its options as
yargs does) a word that starts with `-` is never the value of any option, and
`clickhouse-client --password` takes none from one, so `mongosh -u admin -p
--eval 'db.dropDatabase()'` and `clickhouse-client --password --query 'DROP
TABLE t'` read the statement option after the password. A statement option
followed by such a word reads the word as the statement too.
A client that takes statements as operands (`clickhouse-client 'DROP TABLE
t'`, and `-n 'DROP TABLE t'`, since `-n` takes no value) reads every word that
is no option and no option's value as one, and an optional value as an operand
too: `clickhouse-client --password 'DROP TABLE t'` runs the `DROP`.

`Invoke-Sqlcmd` reads its parameters as PowerShell does: any start of a name
or alias in any case (`-que`), `-Query:'…'`, and the query as its first
positional parameter (`Invoke-Sqlcmd 'DROP TABLE t'`). A start of several
names is refused by PowerShell and one of no name takes no value, so the word
after either is read as a query too; `-InputFile` is a file of statements,
which runs what the line does not show, as `psql -f` does (`-InputFile nul`
runs nothing). In PowerShell a parameter word with quotes in
it (`mysql --execute='DROP TABLE t'`, `psql --command="DROP TABLE t"`) is the
word with its quotes taken off, as PowerShell hands it to a native program. A
variable or `$(…)` in it, in a double-quoted part or outside quotes
(`--command="DROP TABLE $t"`, `--command=$q`), is an expansion, read as a
POSIX shell's in a statement (below); the grammar ends `--execute=$(…)` and
`--execute=${q}` at the `$`, and the two parts are read as one word. Every
argument of a client is read so before its options are, so an option and its
value in one double-quoted word (`mysql "--execute=DROP TABLE $t"`, `psql
"-c$q"`) is read as the option it is. A quoted option word the guard cannot
read (one that holds a `$` or backtick as text) is a statement only known
when it runs, never left out.

## What destroys

**What destroys.**

- **SQL.** `DROP` (a table, database, schema, index, view, anything; also
  `ALTER TABLE … DROP`), `TRUNCATE`, `DELETE` and `UPDATE` with no `WHERE`. A
  `WHERE` that picks every row (`WHERE 1`, `WHERE true`, `WHERE 1 = 1`) is
  none. A `WHERE` belongs to its own statement: in a batch with no `;`, the
  `WHERE` of a later `SELECT`, `EXEC` or `PRINT` is not the `UPDATE`'s
  (`UPDATE t SET a = 1 SELECT 1 WHERE b = 2` updates every row).
  `DO UPDATE SET`, `FOR UPDATE`, `AFTER UPDATE`, `GRANT UPDATE` and `THEN
  DELETE` after a `WHEN [NOT] MATCHED` of a `MERGE` are parts of other
  statements, and `TRUNCATE(x)` is a function; a `THEN DELETE` anywhere else
  (`IF x THEN DELETE FROM t`, `EXCEPTION WHEN OTHERS THEN DELETE FROM t`) is
  a statement. `ON DELETE` and `ON UPDATE` are a rule, not a statement, only
  when the word after the verb is a referential action or rule word
  (`CASCADE`, `SET`, `RESTRICT`, `NO`, `TO`, `CURRENT_TIMESTAMP`, `NOW`,
  `LOCALTIME`, `LOCALTIMESTAMP`): `ON DELETE CASCADE`, `ON UPDATE SET NULL`,
  `CREATE RULE r AS ON DELETE TO t`. `SET NOCOUNT ON DELETE FROM t` is a
  statement: in a T-SQL batch with no `;` the `ON` ends a `SET`, and `DELETE
  FROM` or `UPDATE t SET` after it are the next statement. `ON COMMIT DELETE
  ROWS` empties a temporary table at the end of a transaction, and is none.
  A `DROP` that takes away no data is none: `DROP NOT NULL`, `DROP DEFAULT`,
  `DROP CONSTRAINT`, `ON COMMIT DROP`, ClickHouse's `SYSTEM DROP DNS CACHE`,
  and `DROP IDENTITY` and `DROP EXPRESSION` only after `ALTER [COLUMN]
  <name>` (the word `COLUMN` is optional and neither word is reserved, so
  `ALTER TABLE users DROP identity` drops a column called `identity`);
  `DROP COLUMN`, `DROP PARTITION` and a bare `DROP` are. `DELETE` and
  `UPDATE` inside a `WITH` or after
  `EXPLAIN ANALYZE` count. `DO $$ … $$` and `DO '…'` (any string) are read as
  the statements they hold, and PL/pgSQL's `EXECUTE` in the body (not
  `EXECUTE FUNCTION`) runs text only known when it runs, so it is `unknown`.
  Text given to something that runs it is read as SQL where it is a literal:
  `EXEC('…')` and `EXECUTE('…')`, `sp_executesql`, `sp_MSforeachtable` and
  `sp_MSforeachdb` (the literal text of every argument) in T-SQL, and
  `PREPARE s FROM '…'` in MySQL; text that is not a literal (`EXEC('DROP ' +
  @t)`, `sp_executesql @sql`, `PREPARE s FROM @q`) is `unknown`. A string
  inside a string is read up to eight levels deep, and deeper is `unknown`.
  In SQLite and DuckDB, `.restore` replaces the whole database with a file,
  so it destroys. Both shells take any start of a dot command's name for the
  command (`.sh`, `.sy` and `.syst` are `.shell` and `.system`, `.op` is
  `.open`, `.rea` is `.read`, `.res` is `.restore`), so a name counts as every
  command it starts: `.shell`, `.system`, `.open`, `.attach`, `.read`,
  `.output`, `.once`, `.import`, `.restore`, `.backup`, `.save`, `.clone`,
  `.cd`, `.load`, `.excel`, `.log`, `.trace` and `.archive`. `.backup ?DB?
  FILE` and `.save ?OPTIONS? FILE` replace the file they are given, whatever
  database they copy from and `-readonly` or not: a write of the last word
  (see "Files a client writes and programs it runs" below). The names are
  the shortest start no other command has (`.bac`, `.sa`; `.ba` and `.b` are
  not them, and `.bail` is another command).
- **Replacing a table.** `CREATE OR REPLACE TABLE` (with `TEMPORARY` or the
  like between) and ClickHouse's `REPLACE TABLE` drop the table's rows;
  `REPLACE INTO` adds rows, `CREATE OR REPLACE VIEW` and `FUNCTION` hold no
  data, and `replace(…)` is a function. `RESTORE DATABASE` and `RESTORE LOG`
  with a `FROM` write the backup over the database they name (`WITH REPLACE`
  over any one); without one (`RESTORE DATABASE x WITH RECOVERY`) they read no
  backup, and `RESTORE HEADERONLY`, `FILELISTONLY` and `VERIFYONLY` read the
  backup.
- **SQL run elsewhere.** PostgreSQL's `dblink_exec`, `dblink` and
  `dblink_send_query` run the SQL they are given in a database they connect
  to, named plainly or quoted (`"dblink_exec"(…)`): the string after the
  connection (or the one string) is read as SQL, and an argument that is not a
  literal or `true`/`false` is `unknown`. The body of a function or procedure
  (`CREATE [OR REPLACE] FUNCTION … AS $$ … $$`, or a string after `AS`, also
  with an `E` or `U&` before it) is read as the statements it holds, as a `DO`
  body is: what calls it (a `SELECT f()`, a trigger) need not be on the line.
  A `U&'…'` body that spells a character by its code (`\0065`), or names its
  own escape, is `unknown`.
- **Redis.** `FLUSHALL`, `FLUSHDB`, `FUNCTION FLUSH` (every function of the
  server), `SHUTDOWN NOSAVE` (what the server holds and has not saved), an
  `EVAL` whose script calls one or calls
  `DEL` or `UNLINK` and also `KEYS` or `SCAN` (the commands are the strings it
  calls, so `KEYS[1]`, the keys it is given, is not a listing), and a
  `DEL` or `UNLINK` of keys the line lists: `redis-cli --scan … | xargs
  redis-cli del`, `redis-cli del $(redis-cli keys 'x*')`. `redis-cli del k`
  deletes one key and is safe. `redis-cli --cluster call HOST:PORT COMMAND…`
  runs the command on every node, and is read as the command.
- **MongoDB.** `dropDatabase`, `dropCollection`, `drop`, `dropAllUsers` and
  `dropAllRoles` (as a call, `db.dropAllUsers()` or `db["dropAllUsers"](../)`, or
  a command key, quoted or not), and the `dropAllUsersFromDatabase` and
  `dropAllRolesFromDatabase` commands; `deleteMany` and `remove` with a filter
  that picks every document there may be: none, `{}`, one with a spread from a
  value (`{...f}`, `{a: 1, ...f}`, since `f` may hold any field) or one only
  known when it runs (`deleteMany(f)`), while an object written out with a
  field in it (`{a: 1}`) picks. An operation in a list, as `bulkWrite` takes
  them, that is a `deleteMany` (`{deleteMany: {filter: {}}}`, and the
  client's `bulkWrite` of mongosh 2.3, `{namespace: "app.users", name:
  "deleteMany", filter: {}}`) is read by its `filter`. The `delete` command
  (`runCommand({delete: "users", deletes: [{q: {}, limit: 0}]})`) is read by
  each of its `deletes`: a `q` that picks every document, without a `limit` of
  1, deletes them, and deletes not written out may. A key is read as
  JavaScript takes it: of two keys of one name the last counts, and a spread
  (`...o`) may set any key or replace one before it, so an object with one is
  not known to pick or to have a `limit` of 1. `delete` is the command when
  its object is what `runCommand` or `adminCommand` is given, or is its first
  key with a name for its value in an object no other call is given; a field
  named `delete` or `deleteMany` (`find({delete: false})`, `insertOne({deleteMany:
  1})`) is no command. `deleteOne` deletes one document, as `redis-cli del k`
  deletes one key, and is safe.
- **The tools.** `dropdb`, `dropuser`, `pg_dropcluster` (a whole cluster, its
  data folder with it), `heroku pg:reset` and `supabase db reset` (which
  empty a hosted or local database and run its migrations again),
  `mysqladmin drop` and `mariadb-admin drop`, MariaDB's name for it. A line
  that asks for the help (`--help`, `-h`) runs nothing. `mysqladmin` runs a
  command from any unique start of its name (`mysqladmin proc stat` works),
  so a command word of two letters or more that starts `drop`, in any case,
  is `drop`: `dro`, `dr`.

## How a statement is read

**How a statement is read.** A keyword reader over the text, with no SQL
grammar. It skips comments and string literals, splits on `;`, and reads each
client as its own dialect, with only the quoting that client has, so that what
one dialect hides is not hidden in another:

| Dialect | Quoting and comments |
| --- | --- |
| PostgreSQL (`psql`) | `$tag$ … $tag$` and `E'…'` strings, block comments that nest, backslash commands; no backtick |
| SQLite (`sqlite3`) | backtick and `[…]` identifiers, dot commands, a line that starts with `#` when no statement is pending is skipped; no `$tag$`, no `E'…'` |
| DuckDB | PostgreSQL's parser: `$tag$ … $tag$` and `E'…'` strings, dot commands, `#` lines as SQLite's; a block comment that holds `/*` is `unknown`, since it is not known whether it nests |
| SQL Server (`sqlcmd`) | `[…]` identifiers, block comments that nest |
| MySQL, MariaDB | `#` comments, backslash escapes, backticks, `/*! … */` comments that run, `--` needing a space, `\g` and `\G` ending a statement, `\!` |
| ClickHouse | `#` comments, block comments that nest, backslash escapes, backticks, `$tag$` strings, `\G` |
| CQL (`cqlsh`) | `//` comments, `$$` strings |

A construct a dialect is not known to have is not read as hiding anything, so
what it holds is read as code. Whether a backslash escapes in a string is a
server setting the line can change, so the text is read with the other rule
too, in the two dialects where the setting exists, and what any reading shows
counts: MySQL and MariaDB also with no backslash escapes
(`NO_BACKSLASH_ESCAPES`) and with them in `'…'` strings only (`ANSI_QUOTES`,
where `"a\"` is an identifier), PostgreSQL also with them in `'…'` strings
(`standard_conforming_strings` off). `mysql -e "SET
sql_mode='NO_BACKSLASH_ESCAPES'; SELECT 'a\\'; DROP TABLE t; -- '"` drops the
table, as does a `psql` text that sets `standard_conforming_strings = off`
and then has `'a\'' ; DROP TABLE t; --'`, where the string takes `\'`. The
`mysql` and `mariadb` clients send each statement as its `;` arrives, and
`psql` reading its input does the same, so in a reading where a string is never
closed the statements that end before it still run: they are judged, and only
the open tail, which no client sends as a statement, is left out. `SELECT
'it\'s'` is safe in MySQL, and `SELECT 'a\'; DROP TABLE t; SELECT '` is not. A
`--` that no space follows is no comment in MySQL, so `SELECT "a\"; DROP TABLE
t; --"` leaves only `--"` open, and the `DROP` runs.
The same text without the `SET`, `SELECT 'a\'; DROP TABLE t; -- '`, is
`drop_data` for the same reason: a server set that way runs the `DROP`.

In `psql` a backslash outside a string starts a
command that ends at the end of its line or at the next backslash outside a
quote, which starts the next command (or is `\\`, and the SQL goes on after
it): `SELECT 1 \g out.txt \\ DROP TABLE t` drops the table, and `\set x 1 \!
touch f` runs `touch`. A here-document whose first line starts with a
backslash is read from that line. `\!` is the one command that does not end
at a backslash: it hands the whole rest of its line to the shell. `\gexec` and
`\gset` run or keep text the line does not show, so they are `unknown`; `\!`,
a backtick in an argument, `\copy … program`, and `\o`, `\g`, `\gx` or `\w`
followed by `|` run a program (see "Files a client
writes and programs it runs" below). A statement the reader has to guess at is
`unknown`, never safe: a string, a comment or a `$$` string that is never
closed.

A variable the client fills in is only known when it runs, and where it starts
a statement the statement is `unknown`: `psql`'s `:name`, `:'name'` and
`:"name"` (`psql -v q='DROP TABLE t' <<< ':q'`, a `\set q …` and then `:q`) and
`sqlcmd`'s `$(name)` (`sqlcmd -v s="DROP TABLE t" -Q '$(s)'`). A `:name` or
`$(name)` further in is read as a word (`WHERE a = :x`), as a shell expansion
is, and `::` is a cast.

A statement that is only known when it runs (`psql -c "$Q"`, `-c $(cat
q.sql)`, a here-document that is just `$Q`) is `unknown`, with the reason `runs
a database statement only known when it runs`. In a double-quoted
POSIX statement the expansions stand as words, so `psql -c "DELETE FROM users
WHERE id = $id"` is read and is safe, `psql -c "DROP TABLE $t"` is
`drop_data`, and `psql -c "$verb FROM users"` is `unknown`. A variable stands
for a value, but a command substitution prints what it likes, a whole
statement too: a statement with a `$(…)` (not arithmetic, `$((…))`) or a
backtick is `unknown` as well as read (`psql -c "SELECT 1 $(echo '; DROP
TABLE t')"`, `"${x:-$(cat q)}"`, the same in a here-string, a here-document
and in what `echo`, `printf` or `Write-Output` say). Which expansion runs a
command is taken from the parse, not from the text: in an unquoted
here-document a quote is a character like any other, so `SELECT '$(cat q)'`
there still runs `cat`. A `$` that starts
an expansion ends the word before it, since the expansion may be empty:
`psql -c "DROP$x TABLE t"`, `"TRUNCATE$x t"` and `"DELETE$opts FROM t"` are
`drop_data`, and so is `mongosh --eval "db.dropDatabase$x()"`. A template
with an escaped `$` or backtick in it (`psql <<< "SELECT \$( ; DROP TABLE t;
) $x"`, `echo "SELECT 1 \`; DROP TABLE t; \` $x" | psql`) is `unknown`, as an
unquoted here-document with both is: the shell passes the escaped text to the
client as it is, and the reader would take `\$(`, `\${` and a pair of
backticks for one expansion that hides the text between them; this covers
`echo`, `printf` and `Write-Output` too. A PowerShell double-quoted string or
here-string given to a client as its statement is read the same way, from the
grammar's reading of it: each variable and `$(…)` in it stands as an expansion,
so `psql -c "DELETE FROM t WHERE id = $id"` is safe, `psql -c "DROP TABLE
$t"` is `drop_data` and `psql -c "$verb FROM t"` is `unknown`; a `$(…)` runs
a command, which prints what it likes, so a statement with one is `unknown`,
as a POSIX command substitution is. A string that
holds a `$` or a backtick as text (`` `$ ``, a lone `$`) is `unknown`, since
the reader would take it for an expansion that hides what follows. On cmd an
expansion in a double-quoted word (`%id%`) is not read as a word, so any
statement with one is `unknown` (`psql -c "DROP TABLE t; %x%"` is `unknown`,
not `drop_data`); a single-quoted PowerShell word has none. A client command that runs a
program the text does not show is `unknown` too (see "Files a client writes
and programs it runs" below).
A script a Redis client runs (`EVAL`, `EVALSHA`, `FCALL`) that is only known
when it runs is `unknown` too.

## Files a client writes and programs it runs

**Files a client writes and programs it runs.** A client does more than
change the database: its commands and some statements write a file the
text names, or run a program. Each is read from the text as the client reads
it, and judged by the rule that judges the same act on the line itself, never
by matching the text:

- **A file it writes** is a write, judged as a redirect's is, from the folder
  the client runs in: a startup file, a protected path or a place beyond the
  workspace is `overwrite`, a file in the workspace or a temporary folder is
  the agent's own. That is `psql`'s `\o` (`\out`), `\g` and `\gx` (after their
  `(…)` options), `\w` (`\write`), `\s`, `\lo_export OID FILE` and `\copy … to
  FILE` (the first `to` outside parentheses; `stdout`, `pstdout` and `program`
  are no file, and `\copy … from` reads); `.output` and `.once` (the last word
  that is no option), `.log` and `.trace` (not `stdout`, `stderr`, `on` or
  `off`), `.backup`, `.save` and `.clone` in `sqlite3` and `duckdb`; `mysql`'s
  `tee` and `\T`; `sqlcmd`'s `:out`, `:error` and `:perftrace` (not `stdout`
  or `stderr`); `cqlsh`'s `CAPTURE 'FILE'`; the statements `COPY … TO 'FILE'`
  (not `TO STDOUT`, nor `DuckDB`'s `COPY FROM DATABASE a TO b`), `SELECT …
  INTO OUTFILE` and `INTO DUMPFILE`, `VACUUM INTO`, `DuckDB`'s `EXPORT
  DATABASE ['db' TO] 'DIR'` (a folder written into), `PostgreSQL`'s
  `lo_export(OID, 'FILE')` and `sqlite3`'s `writefile('FILE', …)`, its name a
  quoted identifier too (`"writefile"`, `` `writefile` ``, `[writefile]`, in
  any case, as `sqlite3` takes it); and the options that send the output to a
  file, `psql -o` (`--output`) and `-L` (`--log-file`), `mysql --tee` and
  `sqlcmd -o`. A server writes `COPY … TO`, `lo_export` and `INTO OUTFILE`
  where it runs, which may be this machine, so they are read as writes here
  too. `.archive` writes the files an archive holds by the names in it, or an
  archive of them, so it is `unknown`. After a `\cd` or a `.cd` the client is
  in a folder the line does not say, and a relative file is placed from there,
  as after a `cd` to a folder only known when it runs. A name with a shell
  expansion in it, or a statement's file that is not a plain string (`VACUUM
  INTO printf(…)`, `COPY t TO E'…'` or `U&'…'`, whose escapes the server
  decodes, `lo_export(1, '/a' || 'b')`), is only known when it runs:
  `unknown`. So is a word the client changes before it opens the file (see
  "Each client's words" below). A file written by a client in a container or
  on another machine is not on this machine and is not judged, but a database
  `.backup` or `.save` replaces there is not the agent's own: `drop_data`.
  A file a client here writes is one the line writes: a later run of it is
  "runs a script the same line writes" (see "A script a line writes and then
  runs").
- **A program it runs with a command line the text shows** is that line, split
  by the POSIX grammar and judged by every rule as a line of its own, as `sh
  -c` is: `psql`'s and `mysql`'s `\!`, `mysql`'s `system` and `pager` (`\P`),
  `sqlcmd`'s `!!` and `:!!` at the start of a line, `.shell` and `.system`
  (the words joined with spaces, a word with a space in quotes, as `sqlite3`
  makes the line), `sqlite3`'s `edit(TEXT, 'EDITOR')`, the value `\setenv`
  gives `EDITOR`, `PSQL_EDITOR`, `VISUAL`, `PAGER`, `PSQL_PAGER`,
  `PSQL_WATCH_PAGER` or `SHELL`, the same variables given to `psql` by the
  line (`PAGER=CMD psql`, `env PAGER=CMD psql`, `export PAGER=CMD`), and
  `mysql --pager=CMD`. An empty value turns the pager or editor off and runs
  nothing. Such a value is judged as the program it names, whether or not a
  command that runs it follows: `\setenv SHELL /bin/sh` is read as the shell a
  bare `\!` would start, which reads its input (`run_input`). The legacy
  `mongo` shell's `runProgram`, `run`, `runMongoProgram`,
  `runNonMongoProgram`, `startMongoProgram` and their kin run a program with
  the words they are given, with no shell: given only strings, they are that
  program and its words. So `psql -c '\! rm -rf ~'` deletes the home
  directory, and `psql -c '\! ls'` is as safe as `ls`. The programs run where
  the client runs, so a program is read only for a client on this machine, in
  a POSIX shell, that runs where the line started and has not moved (`\cd`,
  `.cd`) or set the environment of what it runs (`\setenv` of any other
  variable); any other is `unknown`. A line is read for at most 16 such
  programs and 64 KB of their text, at most four programs deep (a program that
  starts a client that runs a program), and a read keeps at most 32 files and
  32 programs: past any of them the program is `unknown`.
- **A program the text does not show** is `unknown`, with the reason `runs a
  program from a database client`: a `\!`, `system` or `pager` with no command
  line (a shell, or the pager the environment names), one with a shell
  expansion in it, a backtick in another `psql` command, `COPY … PROGRAM`,
  `\copy … program`, `xp_cmdshell`, a command that writes to or reads from a
  pipe (`\o |cmd`, `\g |cmd`, `.output |cmd`, `.read |cmd`, `.import |cmd`),
  which hands the program text the guard does not read, a library loaded into
  the client (`.load`, `load_extension(…)`), the editor or spreadsheet `.once
  -e`, `.once -x` and `.excel` open, `edit(…)` with no editor or one not
  written out, `mysql --pager` with no value (the pager the environment
  names), a `DuckDB` extension installed or loaded (`INSTALL x`, `FORCE
  INSTALL x`, `LOAD x`, `LOAD 'FILE'`), and in `mongosh` and `mongo`: a
  `require(…)` or `import(…)` of any module but the few that cannot write a
  file or run a program (`assert`, `buffer`, `crypto`, `events`, `path`,
  `punycode`, `querystring`, `string_decoder`, `url` and `util`, `node:`
  before them or not), or of one only known when it runs; `require`, `import`,
  `load`, `runProgram` and its kin named as a value but not called (`const r =
  require`); `runProgram(…)` given anything but strings; and, however they are
  used, `process`, `eval`, `Function`, `constructor`, `globalThis`, `global`
  and the legacy shell's file functions (`removeFile`, `copyFile`,
  `writeFile`, `appendFile`, `mkdir`, `cd`, `resetDbpath`, `copyDbpath`). A
  name that is a key of an object (`{process: 1}`) is none of them. `system`
  is no command of another client: ClickHouse's `SYSTEM FLUSH LOGS` is a
  statement. `mysql` reads `system`, `pager` and `tee` where a statement
  starts, to the end of the line, and what follows a `;` on it is read as SQL
  too, so that neither reading hides the other.
- **Each client's words.** A command's words are split as its client splits
  them, and a word the client changes before it uses it is not what the line
  says, so a file or a program in it is `unknown`. `sqlite3` and `duckdb`
  start a quoted word only at a `'` or `"` that starts it, double nothing, and
  decode escapes inside `"…"` (`"\176"` is `~`) but not inside `'…'`, where a
  backslash is itself: `.shell 'echo\' ; rm -rf ~` runs `rm`, and a word with
  a backslash inside `"…"` is `unknown`. They read only so many words of a
  command and drop the rest, so a command of 50 words or more is `unknown`
  too. `psql` fills in its variables outside quotes (`:f`, `:'f'`, `:"f"`,
  `:{?f}`, set by `-v` or `\set`) and decodes escapes inside `'…'` (`'\176'`,
  `'\x7e'`); `\!` takes its line as it is, and `\copy`'s words, which `psql`
  does not fill in, are read with the same caution. `sqlcmd` fills in
  `$(NAME)` (from `-v`, `:setvar` or the environment) anywhere in a command, a
  `!!` line too.

## Files in the workspace, containers and other machines

**A file in the workspace is the agent's own.** `sqlite3` and `duckdb` on a
database file are judged like any file: inside the workspace or a temporary
directory, in memory (`:memory:`, no file) or opened `-readonly`, a `DROP`
is safe; anywhere else, or a file only known when it runs, it is `drop_data`.
`ATTACH`, `.open` and `.attach` reach another file, so they make the file
given not the only one, and the statements are judged as a file outside the
workspace, `-readonly` or not. A name with a scheme is read from its path when
it is a `file:` URI (`file:/home/me/x.db`, `file:///home/me/x.db`,
`file://localhost/…`, `%HH` decoded; `mode=memory` is in memory) and is not
the agent's own otherwise (`md:`, `motherduck:`, `s3://`); a Windows drive
(`C:`) is a path. The options that take a value are the ones `sqlite3 -help`
lists, the two-value `-lookaside` and `-pagecache` included, so none moves the
file onto its value. Every server database is risky, because the line cannot
tell a scratch database from production.

**A client in a container or on another machine** is read as the client
itself: `docker exec`, `docker container exec`, `podman exec` and `nerdctl
exec` (their options end at the container, and `-e`, `-u`, `-w`,
`--env-file`, `--detach-keys` and `--preserve-fds` take a value; with
`podman`'s `-l` or `--latest` there is no container, and the command comes
first), `docker compose exec` and `docker-compose exec` (the service),
`kubectl exec` and `oc exec` (the command after `--`, or after the pod in the
old form), and `ssh HOST` (the words after the host, with `ssh`'s options
before or after it). The command there is read as the line would read it
here, with the POSIX grammar: wrappers come off (`ssh db sudo -u postgres
psql …`, `docker exec db timeout 5 psql …`), a shell's `-c` line is split as
`sh -c`'s is, its options and their values skipped (`bash -o pipefail -c
…`), and `ssh` joins its words with spaces into a line the remote shell
splits (`ssh db 'cd /srv && psql -c …'`). Each database client of it is
judged as running there; nothing else of it is judged, since its files are
not this machine's. What the grammar cannot read there, or a program only
known when it runs (`ssh db 'ps${x}ql …'`, `docker exec db $CLIENT …`), is
`unknown` there as it is here, and so is an `ssh` command with a word only
known when it runs, which the remote shell reads as code (`ssh db "psql -c
\"$Q\""`). The client keeps the input of the command that runs it, so `cat
dump.sql | docker exec -i db psql` runs statements the line does not show. A
database file there is never the agent's own: `docker exec db sqlite3 data.db
'DROP TABLE t'` is `drop_data`. Up to eight such layers are read (`ssh a ssh
b psql …`); more is `unknown`.

Migrations run by the project's own tool (`sqlx migrate run`, `rails
db:migrate`) are safe: the guard reads no program that is not on its list.

Not read, so the caller has to account for them: a client started by `docker
run`, `docker compose run`, `kubectl run`, `kubectl debug` or `oc rsh`; what a file of statements holds, even
one the line writes; stored procedures (`CALL p()`, `EXEC p`),
whatever they run (a body written on the line is read); the
text of a prepared statement that is not on the line (`EXECUTE s` after a
`PREPARE` in an earlier call; one in the same text is read); a `WHERE`
that is true for every row in a way other than `1`, `TRUE` and `1 = 1`;
a `psql` variable or `sqlcmd` `$(var)` that does not start a statement
(`WHERE a = :x`: it is read as a word, and may hold more than a value);
`sqlcmd`'s `!!` and `GO`; other clients (`pgcli`, `mycli`, `litecli`,
`pg_restore --clean`).

