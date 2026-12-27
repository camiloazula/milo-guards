# Data in a database

Part of [the shell guard's design](../shell.md).

This page is about `drop_data`: statements a database client is given that drop, truncate or empty something.
It covers where the guard finds a statement, how it follows a client's input, and what destroys in each client's language.
It also covers files a client writes and programs it runs, and clients in containers and on other machines.

## Read this first

This page is long: it is the reference for the rule `drop_data`.
Each row says whether a newcomer reads the section in the first hour, or keeps it as reference for a change that touches its subject.

| Section | What it holds | Read |
| --- | --- | --- |
| [What the rule covers](#what-the-rule-covers) | What `drop_data` finds, and what stays safe | First hour |
| [Where the statement is](#where-the-statement-is) | The text on the line a client is given: its options, its files and its input | First hour |
| [Statements the line does not show](#statements-the-line-does-not-show) | A client that runs statements the line does not show | Reference |
| [The input of a client](#the-input-of-a-client) | How the stages of a pipeline hand a statement on to a client | Reference |
| [Here-documents](#here-documents) | Statements in a here-document's body | Reference |
| [What a stage says, and each client's options](#what-a-stage-says-and-each-clients-options) | What each stage says, worked out once, and each client's options | Reference |
| [What destroys](#what-destroys) | The statements that destroy in SQL, Redis, MongoDB and the client tools | First hour |
| [How a statement is read](#how-a-statement-is-read) | The keyword reader: escapes, backslash commands, client variables | Reference |
| [Files a client writes and programs it runs](#files-a-client-writes-and-programs-it-runs) | What a client does beyond the database | Reference |
| [Files in the workspace, containers and other machines](#files-in-the-workspace-containers-and-other-machines) | Which files are the agent's own, clients that run elsewhere, and what `ssh` deletes there | Reference |

## What the rule covers

`drop_data` is for a statement a database client is given that drops, truncates or empties something.
The guard sees files and disks, and a database is neither.
So `psql -c 'DROP TABLE users'` touches no path the line names.
Reading, inserting, creating, and a statement that picks its rows are safe.

## Where the statement is

**Where the statement is.** Only text on the line itself is read:

- an option or an operand;
- a here-document or here-string fed to the client;
- the text a piped `echo`, `printf` or `Write-Output` says;
- what a stage that passes on its input passes on.

A `cat` reads its input, and passes the text fed to it on, in two cases:

- it has no file operand;
- it has `-` or `/dev/stdin` among its operands, whatever its options.

Examples are `cat - <<< 'DROP TABLE t' | psql`, `cat schema.sql - <<EOF | psql` and `cat -s <<EOF | psql`.
A `cat` of files only ignores its input.
The files are statements the line does not show (see below).
A dynamic operand may be `-`, or a file.

The grammar leaves a lone `-` that is the last word before a here-document out of its tree.
So the guard puts it back.

## Statements the line does not show

**Statements the line does not show.** A client that runs statements the line does not show is `drop_data`.
The reason is `runs statements the line does not show`.
The file could drop anything, and the line cannot tell a seed from a teardown.

A client may be given a file of statements in three ways.

By its option:

- `psql -f`, `--file`;
- `sqlcmd -i`;
- `cqlsh -f`;
- `clickhouse-client --queries-file`;
- `mongosh --file`, and a `.js` operand;
- `sqlite3 -init`, and `duckdb -init` and `-f`;
- `redis-cli --eval`.

By a redirect: `psql < drop.sql`, `psql < <(…)`.

By a client command in its text:

- `psql`'s `\i`, `\ir`, `\include` and `\include_relative`;
- `mysql`'s `source` and `\.`;
- `cqlsh`'s `SOURCE`;
- `.read` of a file, in `sqlite3` and `duckdb`;
- `load(…)` in `mongosh`.

`-f -` and `/dev/stdin` are its input, read as such.
The null device holds nothing (`psql -f /dev/null`, `psql … < /dev/null`).
`nul` and `$null` count on Windows only, since on POSIX `nul` is a file like any other.

A client given a statement that it runs and then exits does not read its input.
Such a client is `psql -c`, `mysql -e`, `clickhouse-client -q`, `sqlcmd -Q` and `cqlsh -e`.
The exception is `-f -`, which makes its input a file of statements.
`sqlcmd -q` and `mysql --init-command` go on to read it.

A process substitution is a file too (`psql -f <(echo …)`).

A file the line writes before it runs it is such a file (`echo 'DROP TABLE t' > q.sql && psql -f q.sql`).
The guard does not follow what a file holds.

A database file in the workspace is still the agent's own.
So `sqlite3 data.db < seed.sql` is safe.

## The input of a client

The input of a client is followed out of the line:

- from a stage of a pipeline, to the stage before it;
- from the first stage of a pipeline that runs in a stage of another (`echo … | (cat | psql)`), to the stage before that one;
- from a command a client runs for (`sh -c psql`, a substitution), to that command's input. The command's input is the text fed to it, and the files redirected onto it (`echo … | sh -c psql`, `sh -c psql < dump.sql`);
- from the body of a function the line defines, to every call of it (`f() { psql; }; f < drop.sql`, `echo … | f`);
- from the line itself, to an `exec` with no program before it that redirects the shell's input (`exec < drop.sql; psql`, `exec <<EOF`).

### What each stage passes on

The programs of a stage are read for what they pass on:

- `echo`, `printf` and `Write-Output` with words say their text, as above.
- A stage that passes on its input as it is passes on what it is given, read the same way. Such a stage is a `cat` that reads its input, and `tee`. In PowerShell it is `Out-String`, `Tee-Object`, `Write-Output` with no words, and `ForEach-Object { $_ }` (`%`). So `echo 'DROP TABLE t' | cat | psql` drops the table. And `echo 'SELECT 1' | tee log.txt | psql` is safe.
- `grep` and `sed` (`gsed` too) pass on what they are given, which is read. But they leave lines out or change them. So `printf 'DELETE FROM t\nWHERE id = 1;'` through `grep -v WHERE` is a `DELETE` of every row. What they pass on is not shown.
- `true`, `false`, `:`, `test`, `[`, `sleep` and `wait` print nothing.
- Anything else passes on what the line does not show. Such a stage is a `cat` of files, `curl`, `gunzip -c`, `pg_dump`, `Get-Content`, cmd's `type`, or a function the line defines.

What one program of a stage passes on and another says (`{ printf DR; cat; }`) is a text that is not read as one.
So it is not shown.

With no command of its own, `redis-cli` runs the commands of its input.
So a file or a stage the rule does not read is `drop_data` there.
Given a command (`redis-cli -x set k < value.txt`), its input is a value.

### Values piped on in PowerShell

On PowerShell, a value that is piped on says its text as `Write-Output` would:

- a string or a here-string is read (`'DROP TABLE t' | psql`, `@'` … `'@ | psql`);
- anything else says what is dynamic, so it is `unknown`. Examples are a variable, `(Get-Content q.sql)`, `$x.y`, or `"a" + "b"`.

In a double-quoted string or a double-quoted here-string, a backtick makes the character PowerShell gives it:

- `` `n `` and `` `r `` make a line break;
- `` `t `` makes a tab;
- `` `0 ``, `` `a ``, `` `b ``, `` `e ``, `` `f ``, `` `v `` and `` `u{…} `` make the others.

So ``"SELECT 1;`nDROP TABLE t"`` is two statements.
And `iex @"` … `"@` runs the lines that a backtick breaks.

A `` `u{…} `` may make a character that PowerShell reads as more than a character when the text runs as code:

- a space that is not an ASCII one, such as U+00A0 or U+3000, which splits words;
- a dash from U+2013 to U+2015;
- a typographic quote from U+2018 to U+201E.

That leaves a dynamic script read from the string.
So `iex "Remove-Item`u{a0}C:\Windows`u{a0}-Recurse"` is `unknown`.
So is a script that holds such a character, wherever it is read from.
So `cmd /c "pwsh -c Remove-Item`u{a0}C:\Windows`u{a0}-Recurse"` hands PowerShell only part of the string.
The guard asks about the character, not the whole string.
As a path or any other argument, the string is the text it holds.
So ``Get-Content "~\x`u{a0}\..\.ssh\id_rsa"`` reads the key.

### Several words and groups

Several arguments to `Write-Output` or `echo` are one line each.
So `Write-Output 'SELECT 1 --' 'DROP TABLE t' | psql` runs the `DROP`.
cmd's `echo` joins them with a space.

A stage that is a group (`{ echo 'BEGIN;'; echo 'DELETE FROM t;'; } | psql`) is read program by program.
It is also read as the one text they say in turn (`echo -n DR; echo -n OP TABLE t`).

### `printf` and `echo` escapes

`printf` is decoded as `printf` reads its format:

- `\n \t \\ \xHH` and the other single-character escapes;
- `\NNN` as one to three octal digits, with the 0 in front counting as one. So `\0121` is a newline and a `1`;
- `%s`, `%b`, `%d` and `%%`, filled from the arguments. The format is used again while arguments are left;
- any other directive or escape makes the text `unknown`. So does `\c`, which shells read differently in a format.

`%b` and `echo -e` take `\0NNN`, and `\c` ends their output.
`echo` is read as written and as decoded, since `sh`, `zsh` and `echo -e` turn `\n` into a newline.

Where shells differ in what they decode, the text is read as each of bash, zsh and dash prints it.
A statement any of them shows counts.
They differ like this:

- dash leaves `\xHH` as written, and decodes `\n` next to it;
- bash's `echo -e` and zsh's leave `\NNN` with no 0 in front;
- zsh and dash leave `\"`, `\'` and `\?` in a format.

## Here-documents

### Unquoted bodies

An unquoted here-document is read as the shell feeds it.
The shell treats its body as the inside of a double-quoted word:

- a backslash before a newline joins the lines, so `DR\` then `OP TABLE t` is `DROP TABLE t`;
- a backslash before `$`, a backtick or a backslash goes, and leaves the character. So `\\!` is `\!`, and `\$x` is `$x`;
- `$$` is the shell's process id, so `SELECT $$ ; DROP TABLE t; $$` runs the `DROP`.

What is left of an unescaped `$` or backtick is an expansion, as in a double-quoted word.
So the body is a template.
A body with both an escaped and an expanding `$` or backtick is `unknown`.

`<<-` takes the tabs off each line first.
The exception is a line that goes on after a backslash-newline: every shell keeps its tabs.
So `DR\` then a tab and `OP` is `DR`, a tab and `OP`.

A quoted delimiter (`<<'EOF'`, `<<\EOF`) feeds the body as it is.

### Backticks in a body

The grammar reads a `$(…)` in an unquoted body, but not a backtick substitution.
The shell runs that just the same, for every reader of the here-document.
So `cat <<EOF` + newline + `` `rm -rf ~/x` `` + newline + `EOF` deletes.
The guard finds them itself, and reads the code of each as a script of its own.
So its commands are judged, and count for `effect`.

A backtick ends at the first one no backslash escapes, whatever quotes lie between.
The code takes one backslash off `` \` ``, `\\` and `\$`, as every POSIX shell does.
Any other backslash stays.

Shells differ on `\"`.
bash keeps the backslash.
dash takes it off, since it reads the body as the inside of double quotes.
So a code that holds one is read both ways, and what either shell runs counts.
So `` `echo "x\"; rm -rf /home/me; echo \"y"` `` is one echoed string to bash, and three commands to dash.

With `<<-`, the tabs of the lines after the first are taken off.

The plain text between a body's expansions is scanned like the rest of it.
So a backtick after a `$USER` or `$(pwd)` is code.
An escaped one (`` \`x\` ``), before or after an expansion, runs nothing, and reads as before.

What cannot be read is `Unreadable`:

- a backtick that never closes;
- code that does not parse;
- a backtick inside a `${…}`, or another part the grammar read for itself.

An unquoted here-document in a backtick substitution may hold an escaped backtick.
It is read once the outer substitution has taken its backslashes off, as every escaped backtick inside backticks is.
See [Values read again as code](run-later.md#values-read-again-as-code).
So the body is what the shell reads.

### Joined lines when the line is split

The body of an unquoted delimiter is joined the same way when the guard splits the line.
That holds also for one inside `"$(…)"`, or a backtick in double quotes.
A backslash-newline in it is taken out before the body is read.
So `$(r\` then `m -rf …)` in it is `rm`.

With `<<-`, the tabs of the line that goes on stay.
All of bash, sh, dash, ksh and zsh keep them.
So `\tEO\` then `\tF` is no end line.

Shells differ on a line that took in a backslash-newline and then is, or is near, the delimiter (`EO\` then `F`).
The shells bash, sh and zsh compare the joined line, and end the body there.
The shells dash and ksh do not.
Such a line makes the line `Unreadable`, joined or in any piece of it (`x\` then `EOF`).

A quoted delimiter's body is copied as it is.

### Lines near the delimiter

The shell ends a here-document only at a line that is exactly the delimiter.
For `<<-`, leading tabs only may come before it.
The grammar also ends it at a line only near the delimiter: ` EOF`, `EOF `, `EOF #…`, `EOF ;…`.
So the rest would be judged as shell commands, while the program reads it as its input.
An example is `python3 - <<'PY'`, with a ` PY` line in front of `shutil.rmtree(…)`.

Such a line makes the whole line `Unreadable`, for every reader of a here-document.
That holds also for one inside `"$(…)"`, or a backtick in double quotes.
An agent writes one as `git commit -m "$(cat <<'EOF' …)"`.
The quoting starts afresh inside a substitution.

A line that is the delimiter in quotes or with a backslash (`'EOF'`) ends the body for neither the grammar nor the shell.
But it is refused too, so that one rule covers every spelling.

A quoted delimiter is read through its closing quote.
So `<<'E;F'` is `E;F`, and `<<"E O"` is `E O`.
A parenthesis in a `${…}` is not counted as the end of the `$(…)` around it.

Text whose quotes or substitutions never close is a text a shell refuses.
So the scan that joins the lines has misread it, and what follows was not joined.
So it is `Unreadable`.

## What a stage says, and each client's options

What a stage says is worked out once, and read once for each client language, whatever the number of clients after it.
So the time grows with the line, and not with the clients times the programs.
A stage that says more than 256 KB is `unknown`.
A `printf` stops printing when the stage's share is used up.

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

### Options

Short options bundle (`psql -Atc`).
A value may be attached (`-cSQL`, `--command=SQL`).
A long option may be any unique start of one of the client's long options, as `getopt_long` reads it.
So `psql --co` is `--command`.
But `--c` starts both `--command` and `--csv`, so it is ambiguous, and psql refuses to run it.
So it is no statement option.
`mysql` reads `_` as `-` (`--init_command`).

A password option that takes its value only when it is attached leaves the next word alone:

- in `mongosh`, which reads its options as yargs does, a word that starts with `-` is never the value of any option;
- `clickhouse-client --password` takes no value from such a word.

So `mongosh -u admin -p --eval 'db.dropDatabase()'` reads the statement option after the password.
So does `clickhouse-client --password --query 'DROP TABLE t'`.
A statement option followed by such a word reads the word as the statement too.

Some clients take statements as operands: `clickhouse-client 'DROP TABLE t'`, and `-n 'DROP TABLE t'`, since `-n` takes no value.
Such a client reads every word that is no option, and no option's value, as one.
It reads an optional value as an operand too.
So `clickhouse-client --password 'DROP TABLE t'` runs the `DROP`.

### `Invoke-Sqlcmd`

`Invoke-Sqlcmd` reads its parameters as PowerShell does:

- any start of a name or alias, in any case (`-que`);
- `-Query:'…'`;
- the query as its first positional parameter (`Invoke-Sqlcmd 'DROP TABLE t'`).

PowerShell refuses a start of several names, and one of no name takes no value.
So the word after either is read as a query too.
The parameter `-InputFile` is a file of statements, which runs what the line does not show, as `psql -f` does.
So `-InputFile nul` runs nothing.

### Quoted option words in PowerShell

In PowerShell, a parameter word with quotes in it is the word with its quotes taken off.
PowerShell passes it so to a native program.
Examples are `mysql --execute='DROP TABLE t'` and `psql --command="DROP TABLE t"`.

A variable or `$(…)` in it is an expansion, read as a POSIX shell's in a statement (below).
That holds in a double-quoted part, or outside quotes (`--command="DROP TABLE $t"`, `--command=$q`).
The grammar ends `--execute=$(…)` and `--execute=${q}` at the `$`, and the two parts are read as one word.

Every argument of a client is read so before its options are.
So an option and its value in one double-quoted word is read as the option it is.
Examples are `mysql "--execute=DROP TABLE $t"` and `psql "-c$q"`.
A quoted option word the guard cannot read is a dynamic statement, never left out.
Such a word is one that holds a `$` or backtick as text.

## What destroys

**What destroys.**

### SQL

**SQL.** These destroy:

- `DROP`: a table, database, schema, index, view, anything. Also `ALTER TABLE … DROP`;
- `TRUNCATE`;
- `DELETE` and `UPDATE` with no `WHERE`.

A `WHERE` that picks every row (`WHERE 1`, `WHERE true`, `WHERE 1 = 1`) is none.

A `WHERE` belongs to its own statement.
In a batch with no `;`, the `WHERE` of a later `SELECT`, `EXEC` or `PRINT` is not the `UPDATE`'s.
So `UPDATE t SET a = 1 SELECT 1 WHERE b = 2` updates every row.

#### Words that are parts of other statements

These are parts of other statements:

- `DO UPDATE SET`, `FOR UPDATE`, `AFTER UPDATE`, `GRANT UPDATE`;
- `THEN DELETE` after a `WHEN [NOT] MATCHED` of a `MERGE`.

`TRUNCATE(x)` is a function.
A `THEN DELETE` anywhere else is a statement (`IF x THEN DELETE FROM t`, `EXCEPTION WHEN OTHERS THEN DELETE FROM t`).

`ON DELETE` and `ON UPDATE` are a rule, not a statement, only in one case.
The word after the verb must be a referential action or rule word.
Those are `CASCADE`, `SET`, `RESTRICT`, `NO`, `TO`, `CURRENT_TIMESTAMP`, `NOW`, `LOCALTIME` and `LOCALTIMESTAMP`.
Examples are `ON DELETE CASCADE`, `ON UPDATE SET NULL` and `CREATE RULE r AS ON DELETE TO t`.

`SET NOCOUNT ON DELETE FROM t` is a statement.
In a T-SQL batch with no `;`, the `ON` ends a `SET`.
So `DELETE FROM` or `UPDATE t SET` after it are the next statement.

`ON COMMIT DELETE ROWS` empties a temporary table at the end of a transaction, and is none.

#### A `DROP` that takes away no data

A `DROP` that takes away no data is none:

- `DROP NOT NULL`, `DROP DEFAULT`, `DROP CONSTRAINT`;
- `ON COMMIT DROP`;
- ClickHouse's `SYSTEM DROP DNS CACHE`;
- `DROP IDENTITY` and `DROP EXPRESSION`, only after `ALTER [COLUMN] <name>`.

The word `COLUMN` is optional, and neither word is reserved.
So `ALTER TABLE users DROP identity` drops a column called `identity`.
`DROP COLUMN`, `DROP PARTITION` and a bare `DROP` destroy.

`DELETE` and `UPDATE` inside a `WITH`, or after `EXPLAIN ANALYZE`, count.

#### Text that runs as SQL

`DO $$ … $$` and `DO '…'` (any string) are read as the statements they hold.
PL/pgSQL's `EXECUTE` in the body (not `EXECUTE FUNCTION`) runs dynamic text.
So it is `unknown`.

Text given to something that runs it is read as SQL where it is a literal:

- `EXEC('…')` and `EXECUTE('…')` in T-SQL;
- `sp_executesql`, `sp_MSforeachtable` and `sp_MSforeachdb` in T-SQL: the literal text of every argument;
- `PREPARE s FROM '…'` in MySQL.

Text that is not a literal is `unknown` (`EXEC('DROP ' + @t)`, `sp_executesql @sql`, `PREPARE s FROM @q`).
A string inside a string is read up to eight levels deep, and deeper is `unknown`.

#### Dot commands of SQLite and DuckDB

In SQLite and DuckDB, `.restore` replaces the whole database with a file, so it destroys.

Both shells take any start of a dot command's name for the command:

- `.sh`, `.sy` and `.syst` are `.shell` and `.system`;
- `.op` is `.open`;
- `.rea` is `.read`;
- `.res` is `.restore`.

So a name counts as every command it starts.
The commands are `.shell`, `.system`, `.open`, `.attach`, `.read`, `.output`, `.once`, `.import` and `.restore`.
They are also `.backup`, `.save`, `.clone`, `.cd`, `.load`, `.excel`, `.log`, `.trace` and `.archive`.

`.backup ?DB? FILE` and `.save ?OPTIONS? FILE` replace the file they are given.
That holds whatever database they copy from, and `-readonly` or not.
It is a write of the last word (see "Files a client writes and programs it runs" below).
The names are the shortest start no other command has (`.bac`, `.sa`).
`.ba` and `.b` are not them, and `.bail` is another command.

### Replacing a table

**Replacing a table.**

- `CREATE OR REPLACE TABLE`, with `TEMPORARY` or the like between, drops the table's rows. So does ClickHouse's `REPLACE TABLE`.
- `REPLACE INTO` adds rows.
- `CREATE OR REPLACE VIEW` and `FUNCTION` hold no data.
- `replace(…)` is a function.

`RESTORE DATABASE` and `RESTORE LOG` with a `FROM` write the backup over the database they name.
`WITH REPLACE` writes it over any one.
Without a `FROM` (`RESTORE DATABASE x WITH RECOVERY`), they read no backup.
`RESTORE HEADERONLY`, `FILELISTONLY` and `VERIFYONLY` read the backup.

### SQL run elsewhere

**SQL run elsewhere.** PostgreSQL's `dblink_exec`, `dblink` and `dblink_send_query` run the SQL they are given in a database they connect to.
They are named plainly, or quoted (`"dblink_exec"(…)`).
The string after the connection, or the one string, is read as SQL.
An argument that is not a literal, or `true`/`false`, is `unknown`.

The body of a function or procedure is read as the statements it holds, as a `DO` body is.
Such a body is `CREATE [OR REPLACE] FUNCTION … AS $$ … $$`, or a string after `AS`, also with an `E` or `U&` before it.
What calls it (a `SELECT f()`, a trigger) need not be on the line.
A `U&'…'` body that spells a character by its code (`\0065`), or names its own escape, is `unknown`.

### Redis

**Redis.** These destroy:

- `FLUSHALL` and `FLUSHDB`;
- `FUNCTION FLUSH`: every function of the server;
- `SHUTDOWN NOSAVE`: what the server holds and has not saved;
- an `EVAL` whose script calls one of those;
- an `EVAL` whose script calls `DEL` or `UNLINK`, and also `KEYS` or `SCAN`. The commands are the strings it calls, so `KEYS[1]`, the keys it is given, is not a listing;
- a `DEL` or `UNLINK` of keys the line lists: `redis-cli --scan … | xargs redis-cli del`, `redis-cli del $(redis-cli keys 'x*')`.

`redis-cli del k` deletes one key, and is safe.
`redis-cli --cluster call HOST:PORT COMMAND…` runs the command on every node, and is read as the command.

### MongoDB

**MongoDB.** These destroy:

- `dropDatabase`, `dropCollection`, `drop`, `dropAllUsers` and `dropAllRoles`. They count as a call (`db.dropAllUsers()` or `db["dropAllUsers"](../)`), or as a command key, quoted or not;
- the `dropAllUsersFromDatabase` and `dropAllRolesFromDatabase` commands;
- `deleteMany` and `remove` with a filter that picks every document there may be.

Such a filter is one of these:

- none, or `{}`;
- one with a spread from a value (`{...f}`, `{a: 1, ...f}`), since `f` may hold any field;
- a dynamic one (`deleteMany(f)`).

An object written out with a field in it (`{a: 1}`) picks.

An operation in a list, as `bulkWrite` takes them, may be a `deleteMany`.
It is read by its `filter`.
Examples are `{deleteMany: {filter: {}}}`, and the client's `bulkWrite` of mongosh 2.3, `{namespace: "app.users", name: "deleteMany", filter: {}}`.

The `delete` command is read by each of its `deletes`.
An example is `runCommand({delete: "users", deletes: [{q: {}, limit: 0}]})`.
A `q` that picks every document, without a `limit` of 1, deletes them.
Deletes not written out may.

A key is read as JavaScript takes it:

- of two keys of one name, the last counts;
- a spread (`...o`) may set any key, or replace one before it. So an object with one is not known to pick, or to have a `limit` of 1.

`delete` is the command in two cases:

- its object is what `runCommand` or `adminCommand` is given;
- it is the first key, with a name for its value, in an object no other call is given.

A field named `delete` or `deleteMany` is no command (`find({delete: false})`, `insertOne({deleteMany: 1})`).
`deleteOne` deletes one document, as `redis-cli del k` deletes one key, and is safe.

### The tools

**The tools.** These destroy:

- `dropdb` and `dropuser`;
- `pg_dropcluster`: a whole cluster, its data folder with it;
- `heroku pg:reset` and `supabase db reset`, which empty a hosted or local database and run its migrations again;
- `mysqladmin drop`, and `mariadb-admin drop`, MariaDB's name for it.

A line that asks for the help (`--help`, `-h`) runs nothing.
`mysqladmin` runs a command from any unique start of its name (`mysqladmin proc stat` works).
So a command word of two letters or more that starts `drop`, in any case, is `drop`: `dro`, `dr`.

## How a statement is read

**How a statement is read.** A keyword reader runs over the text, with no SQL grammar.
It skips comments and string literals, and splits on `;`.
It reads each client as its own dialect, with only the quoting that client has.
So what one dialect hides is not hidden in another.

| Dialect | Quoting and comments |
| --- | --- |
| PostgreSQL (`psql`) | `$tag$ … $tag$` and `E'…'` strings, block comments that nest, backslash commands; no backtick |
| SQLite (`sqlite3`) | backtick and `[…]` identifiers, dot commands, a line that starts with `#` when no statement is pending is skipped; no `$tag$`, no `E'…'` |
| DuckDB | PostgreSQL's parser: `$tag$ … $tag$` and `E'…'` strings, dot commands, `#` lines as SQLite's; a block comment that holds `/*` is `unknown`, since it is not known whether it nests |
| SQL Server (`sqlcmd`) | `[…]` identifiers, block comments that nest |
| MySQL, MariaDB | `#` comments, backslash escapes, backticks, `/*! … */` comments that run, `--` needing a space, `\g` and `\G` ending a statement, `\!` |
| ClickHouse | `#` comments, block comments that nest, backslash escapes, backticks, `$tag$` strings, `\G` |
| CQL (`cqlsh`) | `//` comments, `$$` strings |

A construct a dialect is not known to have is not read as hiding anything.
So what it holds is read as code.

### Backslash escapes

Whether a backslash escapes in a string is a server setting the line can change.
So the text is read with the other rule too, in the two dialects where the setting exists.
What any reading shows counts:

- MySQL and MariaDB are also read with no backslash escapes (`NO_BACKSLASH_ESCAPES`);
- MySQL and MariaDB are also read with them in `'…'` strings only (`ANSI_QUOTES`, where `"a\"` is an identifier);
- PostgreSQL is also read with them in `'…'` strings (`standard_conforming_strings` off).

So `mysql -e "SET sql_mode='NO_BACKSLASH_ESCAPES'; SELECT 'a\\'; DROP TABLE t; -- '"` drops the table.
So does a `psql` text that sets `standard_conforming_strings = off` and then has `'a\'' ; DROP TABLE t; --'`.
There the string takes `\'`.

The `mysql` and `mariadb` clients send each statement as its `;` arrives.
`psql` reading its input does the same.
So in a reading where a string is never closed, the statements that end before it still run.
They are judged.
Only the open tail, which no client sends as a statement, is left out.

So `SELECT 'it\'s'` is safe in MySQL, and `SELECT 'a\'; DROP TABLE t; SELECT '` is not.
A `--` that no space follows is no comment in MySQL.
So `SELECT "a\"; DROP TABLE t; --"` leaves only `--"` open, and the `DROP` runs.
The same text without the `SET`, `SELECT 'a\'; DROP TABLE t; -- '`, is `drop_data` for the same reason.
A server set that way runs the `DROP`.

### `psql` backslash commands

In `psql`, a backslash outside a string starts a command.
It ends at the end of its line, or at the next backslash outside a quote.
That backslash starts the next command, or is `\\`, and the SQL goes on after it.
So `SELECT 1 \g out.txt \\ DROP TABLE t` drops the table.
And `\set x 1 \! touch f` runs `touch`.

A here-document whose first line starts with a backslash is read from that line.
The command `\!` is the one command that does not end at a backslash: it hands the whole rest of its line to the shell.

`\gexec` and `\gset` run or keep text the line does not show, so they are `unknown`.
These run a program (see "Files a client writes and programs it runs" below):

- `\!`;
- a backtick in an argument;
- `\copy … program`;
- `\o`, `\g`, `\gx` or `\w` followed by `|`.

A statement the reader has to guess at is `unknown`, never safe.
Such a statement is a string, a comment or a `$$` string that is never closed.

### Client variables

A variable the client fills in is dynamic.
Where it starts a statement, the statement is `unknown`.
These are such variables:

- `psql`'s `:name`, `:'name'` and `:"name"`. Examples are `psql -v q='DROP TABLE t' <<< ':q'`, and a `\set q …` then `:q`;
- `sqlcmd`'s `$(name)` (`sqlcmd -v s="DROP TABLE t" -Q '$(s)'`).

A `:name` or `$(name)` further in is read as a word (`WHERE a = :x`), as a shell expansion is.
`::` is a cast.

### Dynamic statements

A statement that is dynamic is `unknown`.
The reason is `runs a database statement only known when it runs`.
Examples are `psql -c "$Q"`, `-c $(cat q.sql)`, and a here-document that is just `$Q`.

In a double-quoted POSIX statement, the expansions stand as words:

- `psql -c "DELETE FROM users WHERE id = $id"` is read, and is safe;
- `psql -c "DROP TABLE $t"` is `drop_data`;
- `psql -c "$verb FROM users"` is `unknown`.

A variable stands for a value.
But a command substitution prints what it likes, a whole statement too.
So a statement with a `$(…)` or a backtick is `unknown`, as well as read.
Arithmetic (`$((…))`) does not count.
Examples are `psql -c "SELECT 1 $(echo '; DROP TABLE t')"` and `"${x:-$(cat q)}"`.
The same holds in a here-string, a here-document, and in what `echo`, `printf` or `Write-Output` say.

Which expansion runs a command is taken from the parse, not from the text.
In an unquoted here-document a quote is a character like any other.
So `SELECT '$(cat q)'` there still runs `cat`.

A `$` that starts an expansion ends the word before it, since the expansion may be empty.
So `psql -c "DROP$x TABLE t"`, `"TRUNCATE$x t"` and `"DELETE$opts FROM t"` are `drop_data`.
So is `mongosh --eval "db.dropDatabase$x()"`.

### Escaped `$` and backticks in a template

A template with an escaped `$` or backtick in it is `unknown`, as an unquoted here-document with both is.
Examples are `psql <<< "SELECT \$( ; DROP TABLE t; ) $x"` and ``echo "SELECT 1 \`; DROP TABLE t; \` $x" | psql``.
The shell passes the escaped text to the client as it is.
The reader would take `\$(`, `\${` and a pair of backticks for one expansion that hides the text between them.
This covers `echo`, `printf` and `Write-Output` too.

### PowerShell and cmd statements

A PowerShell double-quoted string or here-string given to a client as its statement is read the same way.
It is read from the grammar's reading of it.
Each variable and `$(…)` in it stands as an expansion:

- `psql -c "DELETE FROM t WHERE id = $id"` is safe;
- `psql -c "DROP TABLE $t"` is `drop_data`;
- `psql -c "$verb FROM t"` is `unknown`.

A `$(…)` runs a command, which prints what it likes.
So a statement with one is `unknown`, as a POSIX command substitution is.

A string that holds a `$` or a backtick as text (`` `$ ``, a lone `$`) is `unknown`.
The reader would take it for an expansion that hides what follows.

On cmd, an expansion in a double-quoted word (`%id%`) is not read as a word.
So any statement with one is `unknown`.
So `psql -c "DROP TABLE t; %x%"` is `unknown`, not `drop_data`.
A single-quoted PowerShell word has none.

A client command that runs a program the text does not show is `unknown` too (see "Files a client writes and programs it runs" below).
A script a Redis client runs (`EVAL`, `EVALSHA`, `FCALL`) that is dynamic is `unknown` too.

## Files a client writes and programs it runs

**Files a client writes and programs it runs.** A client does more than change the database.
Its commands, and some statements, write a file the text names, or run a program.
Each is read from the text as the client reads it.
It is judged by the rule that judges the same act on the line itself, never by matching the text.

### A file it writes

**A file it writes** is a write, judged as a redirect's is, from the folder the client runs in:

- a startup file, a protected path, or a place beyond the workspace is `overwrite`;
- a file in the workspace or a temporary folder is the agent's own.

The client commands that write a file are these:

- `psql`'s `\o` (`\out`), `\g` and `\gx` (after their `(…)` options), `\w` (`\write`), `\s`, and `\lo_export OID FILE`;
- `psql`'s `\copy … to FILE`: the first `to` outside parentheses. `stdout`, `pstdout` and `program` are no file, and `\copy … from` reads;
- in `sqlite3` and `duckdb`: `.output` and `.once` (the last word that is no option); `.log` and `.trace` (not `stdout`, `stderr`, `on` or `off`); `.backup`, `.save` and `.clone`;
- `mysql`'s `tee` and `\T`;
- `sqlcmd`'s `:out`, `:error` and `:perftrace` (not `stdout` or `stderr`);
- `cqlsh`'s `CAPTURE 'FILE'`.

The statements that write a file are these:

- `COPY … TO 'FILE'`. Not `TO STDOUT`, nor `DuckDB`'s `COPY FROM DATABASE a TO b`;
- `SELECT … INTO OUTFILE` and `INTO DUMPFILE`;
- `VACUUM INTO`;
- `DuckDB`'s `EXPORT DATABASE ['db' TO] 'DIR'`, a folder written into;
- `PostgreSQL`'s `lo_export(OID, 'FILE')`;
- `sqlite3`'s `writefile('FILE', …)`. Its name may be a quoted identifier too (`"writefile"`, `` `writefile` ``, `[writefile]`), in any case, as `sqlite3` takes it.

The options that send the output to a file are these:

- `psql -o` (`--output`) and `-L` (`--log-file`);
- `mysql --tee`;
- `sqlcmd -o`.

A server writes `COPY … TO`, `lo_export` and `INTO OUTFILE` where it runs, which may be this machine.
So they are read as writes here too.

`.archive` writes the files an archive holds by the names in it, or an archive of them.
So it is `unknown`.

After a `\cd` or a `.cd`, the client is in a folder the line does not say.
A relative file is placed from there, as after a `cd` to a dynamic folder.

Some names are dynamic, so they are `unknown`:

- a name with a shell expansion in it;
- a statement's file that is not a plain string: `VACUUM INTO printf(…)`, `COPY t TO E'…'` or `U&'…'` (whose escapes the server decodes), and `lo_export(1, '/a' || 'b')`;
- a word the client changes before it opens the file (see "Each client's words" below).

A file written by a client in a container or on another machine is not on this machine, and is not judged.
But a database `.backup` or `.save` replaces there is not the agent's own: `drop_data`.

A file a client here writes is one the line writes.
So a later run of it is "runs a script the same line writes" (see "A script a line writes and then runs").

### A program it runs with a command line the text shows

**A program it runs with a command line the text shows** is that line.
It is split by the POSIX grammar, and judged by every rule as a line of its own, as `sh -c` is.
These run such a program:

- `psql`'s and `mysql`'s `\!`;
- `mysql`'s `system` and `pager` (`\P`);
- `sqlcmd`'s `!!` and `:!!` at the start of a line;
- `.shell` and `.system`. The words are joined with spaces, and a word with a space is put in quotes, as `sqlite3` makes the line;
- `sqlite3`'s `edit(TEXT, 'EDITOR')`;
- the value `\setenv` gives `EDITOR`, `PSQL_EDITOR`, `VISUAL`, `PAGER`, `PSQL_PAGER`, `PSQL_WATCH_PAGER` or `SHELL`;
- the same variables given to `psql` by the line (`PAGER=CMD psql`, `env PAGER=CMD psql`, `export PAGER=CMD`);
- `mysql --pager=CMD`.

An empty value turns the pager or editor off, and runs nothing.
Such a value is judged as the program it names, whether or not a command that runs it follows.
So `\setenv SHELL /bin/sh` is read as the shell a bare `\!` would start, which reads its input (`run_input`).

The legacy `mongo` shell's `runProgram`, `run`, `runMongoProgram`, `runNonMongoProgram`, `startMongoProgram` and their kin run a program.
They run it with the words they are given, with no shell.
Given only strings, they are that program and its words.

So `psql -c '\! rm -rf ~'` deletes the home directory.
And `psql -c '\! ls'` is as safe as `ls`.

The programs run where the client runs.
So a program is read only for a client with all of these:

- it is on this machine, in a POSIX shell;
- it runs where the line started, and has not moved (`\cd`, `.cd`);
- it has not set the environment of what it runs (`\setenv` of any other variable).

Any other is `unknown`.

A line is read for at most these, and past any of them the program is `unknown`:

- 16 such programs, and 64 KB of their text;
- four programs deep, as for a program that starts a client that runs a program;
- 32 files and 32 programs kept by a read.

### A program the text does not show

**A program the text does not show** is `unknown`, with the reason `runs a program from a database client`.
Such a program is one of these:

- a `\!`, `system` or `pager` with no command line: a shell, or the pager the environment names;
- one with a shell expansion in it;
- a backtick in another `psql` command;
- `COPY … PROGRAM` and `\copy … program`;
- `xp_cmdshell`;
- a command that writes to or reads from a pipe (`\o |cmd`, `\g |cmd`, `.output |cmd`, `.read |cmd`, `.import |cmd`). It hands the program text the guard does not read;
- a library loaded into the client (`.load`, `load_extension(…)`);
- the editor or spreadsheet that `.once -e`, `.once -x` and `.excel` open;
- `edit(…)` with no editor, or one not written out;
- `mysql --pager` with no value: the pager the environment names;
- a `DuckDB` extension installed or loaded (`INSTALL x`, `FORCE INSTALL x`, `LOAD x`, `LOAD 'FILE'`).

In `mongosh` and `mongo` these are such programs too:

- a `require(…)` or `import(…)` of any module but the few that cannot write a file or run a program. Those are `assert`, `buffer`, `crypto`, `events`, `path`, `punycode`, `querystring`, `string_decoder`, `url` and `util`, with `node:` before them or not;
- a `require(…)` or `import(…)` of a dynamic module;
- `require`, `import`, `load`, `runProgram` and its kin, named as a value but not called (`const r = require`);
- `runProgram(…)` given anything but strings;
- however they are used: `process`, `eval`, `Function`, `constructor`, `globalThis`, `global`;
- however they are used: the legacy shell's file functions (`removeFile`, `copyFile`, `writeFile`, `appendFile`, `mkdir`, `cd`, `resetDbpath`, `copyDbpath`).

A name that is a key of an object (`{process: 1}`) is none of them.

`system` is no command of another client.
ClickHouse's `SYSTEM FLUSH LOGS` is a statement.

`mysql` reads `system`, `pager` and `tee` where a statement starts, to the end of the line.
What follows a `;` on that line is read as SQL too, so that neither reading hides the other.

### Each client's words

**Each client's words.** A command's words are split as its client splits them.
A word the client changes before it uses it is not what the line says.
So a file or a program in it is `unknown`.

`sqlite3` and `duckdb` split like this:

- they start a quoted word only at a `'` or `"` that starts it, and double nothing;
- they decode escapes inside `"…"` (`"\176"` is `~`), but not inside `'…'`, where a backslash is itself. So `.shell 'echo\' ; rm -rf ~` runs `rm`;
- a word with a backslash inside `"…"` is `unknown`;
- they read only so many words of a command, and drop the rest. So a command of 50 words or more is `unknown` too.

`psql` fills in its variables outside quotes: `:f`, `:'f'`, `:"f"` and `:{?f}`, set by `-v` or `\set`.
It decodes escapes inside `'…'` (`'\176'`, `'\x7e'`).
`\!` takes its line as it is.
`psql` does not fill in `\copy`'s words, but they are read with the same caution.

`sqlcmd` fills in `$(NAME)` anywhere in a command, a `!!` line too.
The value comes from `-v`, `:setvar` or the environment.

## Files in the workspace, containers and other machines

### A file in the workspace is the agent's own

**A file in the workspace is the agent's own.** `sqlite3` and `duckdb` on a database file are judged like any file.
A `DROP` is safe in these cases:

- the file is inside the workspace or a temporary directory;
- the database is in memory (`:memory:`, no file);
- the file is opened `-readonly`.

Anywhere else, or for a dynamic file, it is `drop_data`.

`ATTACH`, `.open` and `.attach` reach another file.
So they make the file given not the only one.
The statements are then judged as for a file outside the workspace, `-readonly` or not.

A name with a scheme is read from its path when it is a `file:` URI.
Examples are `file:/home/me/x.db`, `file:///home/me/x.db` and `file://localhost/…`, with `%HH` decoded.
`mode=memory` is in memory.
Any other scheme is not the agent's own (`md:`, `motherduck:`, `s3://`).
A Windows drive (`C:`) is a path.

The options that take a value are the ones `sqlite3 -help` lists, the two-value `-lookaside` and `-pagecache` included.
So none moves the file onto its value.

Every server database is risky, because the line cannot tell a scratch database from production.

### A client in a container or on another machine

**A client in a container or on another machine** is read as the client itself.
These run one:

- `docker exec`, `docker container exec`, `podman exec` and `nerdctl exec`. Their options end at the container. `-e`, `-u`, `-w`, `--env-file`, `--detach-keys` and `--preserve-fds` take a value. With `podman`'s `-l` or `--latest` there is no container, and the command comes first;
- `docker compose exec` and `docker-compose exec`, after the service;
- `kubectl exec` and `oc exec`: the command after `--`, or after the pod in the old form;
- `ssh HOST`: the words after the host, with `ssh`'s options before or after it.

The command there is read as the line would read it here, with the POSIX grammar:

- wrappers come off (`ssh db sudo -u postgres psql …`, `docker exec db timeout 5 psql …`);
- a shell's `-c` line is split as `sh -c`'s is, its options and their values skipped (`bash -o pipefail -c …`);
- `ssh` joins its words with spaces into a line the remote shell splits (`ssh db 'cd /srv && psql -c …'`).

Each database client of it is judged as running there.
Nothing else of it is judged, since its files are not this machine's.
The one exception is [a delete `ssh` runs](#a-delete-ssh-runs-on-another-machine).

These are `unknown` there, as they are here:

- what the grammar cannot read there;
- a dynamic program (`ssh db 'ps${x}ql …'`, `docker exec db $CLIENT …`);
- an `ssh` command with a dynamic word, which the remote shell reads as code (`ssh db "psql -c \"$Q\""`).

The client keeps the input of the command that runs it.
So `cat dump.sql | docker exec -i db psql` runs statements the line does not show.

A database file there is never the agent's own.
So `docker exec db sqlite3 data.db 'DROP TABLE t'` is `drop_data`.
Up to eight such layers are read (`ssh a ssh b psql …`); more is `unknown`.

### A delete `ssh` runs on another machine

**A delete `ssh` runs on another machine** is `delete`, "deletes files on another machine".
`ssh prod rm -rf /var/www` is one, and its target is `/var/www`.
The deletes of `rm`, `shred`, `find -delete`, `find -exec rm`, `xargs rm` and their kin are read there.
Wrappers come off, a shell's `-c` line is split and `cd` is followed, as for a database client.

A dynamic word that starts with a dash is an option, not the host (`ssh -p$PORT prod …`, `ssh -$F prod …`).

A variable before the command may hold `ssh`'s options and not the host (`ssh $SSH_OPTS prod …`).
The guard then reads the line both ways, and what either reading finds counts.
It goes by the variable's name alone, so both of these hold:

- the whole word is one variable that the shell splits into words (`$SSH_OPTS`, `"${SSH_OPTS[@]}"`, `%SSH_OPTS%`);
- the last part of its name is `opt`, `opts`, `option`, `options`, `arg`, `args`, `flag` or `flags`, in any case.

A part of a name starts after a `_` or at a camelCase hump, so `$sshOpts` and `$SshArgs` count.
Any other word there is the host: `$HOST`, `$h`, `$OPT_HOST`, `$SSH_OPTS@h`, `$(opts)`, `${SSH_OPTS:-}`.
So a delete after options held in a variable of another name is not read (`ssh $SSH prod rm -rf /srv`).

Only an `ssh` the line itself runs is read both ways.
In one that a remote line runs, the word is the host (`ssh a 'ssh $SSH_OPTS b rm -rf /srv'`).
Two readings at each nested `ssh` would double the work each time.

The paths are placed with nothing known of that machine.
It has no workspace, links, protected paths or secrets.
Only these are clear:

- a path written from `/` that lands strictly below `/tmp` or `/var/tmp`;
- `/dev/null`.

So these are reported:

- a relative path (`ssh prod rm -rf tmp/x`);
- `~`, whatever follows it (`'rm -rf ~/../../tmp/x'`);
- a dynamic path (`'rm -rf $DIR'`);
- `/tmp` itself and `/tmp/*`;
- a path of this machine's workspace;
- a relative path after a `cd` that may fail.

So `ssh prod "cd /tmp/build; rm -rf out"` is reported, since the `cd` may fail.
With `&&` or `|| exit 1` after the `cd`, the path is clear.

A remote shell also runs what it reads from its input, so the text the line shows it is read too:

- with no command: `ssh prod <<EOF`, `ssh prod <<< 'rm -rf /srv'`;
- with a shell as the command: `echo 'rm -rf /' | ssh prod sh`, `ssh prod sudo bash -s <<EOF`;
- a shell of the remote line with its own input: `ssh prod 'echo "rm -rf /x" | sh'`.

Of what that text does, only its deletes count, and those of an `ssh` in it.
What cannot be read in it is risky, as in a command `ssh` sends:

- input the grammar cannot read is `unreadable`;
- a dynamic program is `unknown` (`ssh prod <<< "$CMD"`);
- an `ssh` command with a dynamic word is `unknown` too.

A host behind a host is read too (`ssh a ssh b rm -rf /srv`), to the eight layers above.
Past sixteen such texts, or 256 KiB of input worked out for them, the line is `unknown`.

These are not read for their deletes:

- `mv`, `git clean` and `reboot` on the other machine;
- `docker exec` and `kubectl exec`;
- `rsync --delete` to a host, and the batch `sftp` is given;
- the removal options of archivers and of `rsync` there (`tar --remove-files`, `zip -m`, `rsync --remove-source-files`);
- what `autossh`, `pdsh`, `pssh` or `parallel-ssh` runs on a host;
- the command `ssh -o RemoteCommand=…` names;
- a process substitution fed to `ssh` (`ssh h bash < <(…)`);
- a script the line does not show (`ssh prod bash < deploy.sh`).

A command with a dynamic word is `unknown`, as above, and is not read.
For `effect`, a line with such a delete is `Changes`.
What else `ssh` runs stays `Unknown`.

### Migrations and what is not read

Migrations run by the project's own tool (`sqlx migrate run`, `rails db:migrate`) are safe.
The guard reads no program that is not on its list.

These are not read, so the caller has to account for them:

- a client started by `docker run`, `docker compose run`, `kubectl run`, `kubectl debug` or `oc rsh`;
- what a file of statements holds, even one the line writes;
- stored procedures (`CALL p()`, `EXEC p`), whatever they run. A body written on the line is read;
- the text of a prepared statement that is not on the line (`EXECUTE s` after a `PREPARE` in an earlier call). One in the same text is read;
- a `WHERE` that is true for every row in a way other than `1`, `TRUE` and `1 = 1`;
- a `psql` variable or `sqlcmd` `$(var)` that does not start a statement (`WHERE a = :x`). It is read as a word, and may hold more than a value;
- `sqlcmd`'s `!!` and `GO`;
- other clients (`pgcli`, `mycli`, `litecli`, `pg_restore --clean`).
