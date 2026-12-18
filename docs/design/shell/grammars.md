# The grammars beside the real shells

Part of [the shell guard's design](../shell.md).

The guard judges the tree its grammar gives it, never the text.
So it is as right as the grammar.
A line the grammar splits otherwise than the shell that runs it is judged as another line.
This page is about the tool that sets the grammars beside the real shells, to find such lines.

The URL guard is held to a second reading of each URL; this is the shell guard's.
The tool is `tools/grammar-check`, run by `just grammars` ([CONTRIBUTING.md](../../../CONTRIBUTING.md#the-grammars-beside-the-real-shells)).
It reads these POSIX lines as the guard does:

- every POSIX line of the case files: this guard's, and the front door's `everyday.cases`;
- a set generated from their words.

It asks bash how it parses each.
It never runs one.

## What the guard read

What the guard read is two things.

The first is whether its grammar read the line itself whole.
The read meant is the first parse of the line at depth 0, in its first read.
It comes after the guard's own preparation of the text: continuations joined, and PowerShell's spellings made ASCII.
It is never a script nested in the line, which the shell does not parse until it runs.

The shell crate's `__testing` feature shows it (`testing::grammar`).
The answer is one of three: whole, with an error, or never handed to the grammar.
The tool is the one thing, besides the crate's own tests, that turns that feature on.

The second is the programs it read at the line's own depth, with their words, from `explain`.

## What each shell can say

What each shell can say without running anything decides what is compared.

### bash

**bash** is started as `bash --noprofile --norc -r -n`, with the line on its standard input.
`-n` reads every command and runs none, and expands no word.
On the bash the tests run against, it does these:

- it opens no file a line names (`$(< FILE)`, backticks, a here-string, a redirect);
- it looks up no program or builtin;
- its status is its parse. So `! cmd` is 0, and a list left unfinished at the end of the text is refused.

So all it gives is accept or reject, and its first error.

A syntax error is a refusal, whatever bash ends with.
bash 3.2 reports one in an array assignment and ends with 0; bash 5 ends with 1.

A POSIX line is compared by that alone.
bash gives no tree.
So a line both accept, and the guard splits otherwise, is not found here.

### zsh

**zsh is not a second reading.**
Its no-exec mode (`zsh -n`) still expands words:

- it opens the file of a `$(< FILE)`;
- it takes `~` from the password database, whatever `HOME` it is given;
- it looks programs up.

And its status is not a parse verdict.
`! cmd` ends with 1, and a list left unfinished at the end of the text is accepted.
It is neither parse-only nor an answer of accept or reject, so it is never started.

### PowerShell

**PowerShell is not compared yet.**
Its parser, `[System.Management.Automation.Language.Parser]::ParseInput`, gives a tree and its errors, and runs nothing.

The tool has the half that asks it.
The half is a few lines of PowerShell, embedded in the tool's Rust.
It is the one script of the repository, beside the release workflow's steps.
It reads the lines as data, each in base64 on a line of a file.
It hands them to `ParseInput` and to nothing else.
A line both accept would also be compared by the commands of its own script, and their words.

That half has not run anywhere:

- it is off unless `--with pwsh` is given;
- CI does not give it;
- it is to be run and read on a maintainer's machine first, since a split it finds can never go on the known list.

The parser acts on a few statements while it reads:

- `using module` and `using assembly` load what they name;
- a `configuration` loads DSC resources;
- an assembly-qualified type literal may load its assembly.

So a line that may hold one is never handed to it, and the report counts them.

### cmd

**cmd is not compared**: `cmd.exe` has no way to parse a line without running it.

### Lines left out

A line that holds a NUL is left out, and counted: there is nothing to compare.

## The kinds of difference

A difference is one of three kinds.

**The shell accepts the line, and the grammar does not read it whole** (`grammar_rejects`).
The guard answers `unreadable`, which is cautious.
That premise is held too.
The tool fails on any line the grammar does not read whole that the guard answers safe.

**The grammar reads it whole, and the shell refuses it** (`shell_rejects`).
That says the text as one whole is not a script bash accepts, and no more.
It is no proof that the line does not run, for two reasons:

- bash runs a text of several lines one command at a time. So the lines before the error still run. The guard read them, since its grammar read the text whole.
- `-n` runs nothing. So a text whose earlier line changes how a later one parses is refused by `-n`, though bash would run it. Examples are `shopt -s extglob` then `ls !(x)`, and an alias that opens an `if`.

**Both accept it, and the guard splits it otherwise** (`split`, PowerShell only).
The guard judges another line than the one that runs.

## Reporting privately

Two findings are reported privately, as [SECURITY.md](../../../SECURITY.md) says:

- a split;
- a line the guard answers safe without reading it whole.

Without `--private`, the run says only that it found something to report privately, and fails.
No kind, no count and no line reaches its report.
With `--private`, on a machine of a maintainer's, it shows them.

## The known differences

The known differences are `tools/grammar-check/known.cases`, one to a line, in the case-file format.
Each holds these:

- the shell;
- the kind: `grammar_rejects` or `shell_rejects`, never a split;
- the versions of that shell it was seen on;
- its reason;
- the line.

The two versions read some lines apart:

| bash 3.2 (the bash of macOS) | bash 5.3 (CI's) |
| --- | --- |
| has no `coproc` and no `[[ -v` | accepts them |
| takes a parenthesis in a parameter expansion inside `$( )` as part of the substitution | accepts it |
| leaves the inside of a `$( )` for when it runs | parses it while it reads the line, so it refuses a zsh glob qualifier there |
| reads a `coproc` with no command, with a `!` after it, or with its group left open, as words | refuses it |

So an entry names the versions it was seen on, by major and minor.
So `versions=3.2,5.3` is every 3.2 and every 5.3, and nothing between.
An entry is never widened to a version it was not seen on.
The option `--entries` prints each new difference as an entry, its version filled in and its reason left to write.
So the entries of the bash of CI's Linux runner come from that job's report.

The tool fails in two cases, so the list stays what is true:

- a difference on a line of the case files that is not on the list;
- an entry that no difference matches, for a shell and a version that ran.

## The generated set

The generated set is a thousand lines of each grammar.
They are made from the words of the case files and the operators that join commands.
They come from a fixed seed and no clock, so they are the same lines on every run.

A line takes the words that rank first for it, by a hash of the line's number and the word.
So a word added to the case files changes the few lines it ranks first for, not the whole set.

Its differences are printed apart, and never kept on the known list.
A new word in a case file may change them, and they do not fail the run.
But a split, and a line not read whole and answered safe, fail it wherever they are found.

## The room each shell runs in

Every shell is started like this:

- with its no-exec flags, and nothing from a line;
- with an environment of its own: `HOME`, `PATH` and `TMPDIR` each an empty folder, the locale, and nothing else;
- in an empty folder;
- with its input closed after the text;
- for a bounded time;
- with what it prints past a cap read and dropped.

After each, any of these stops the run at once:

- its working and `PATH` folders are not still empty;
- for bash, its home and temporary folder are not still empty too. PowerShell keeps caches in those two;
- something holds its output open, as a program left running would;
- bash printed something on its standard output.

Programs are started one at a time across the tool's threads.
So one started at the same moment cannot inherit another room's pipe.

On macOS, `just grammars` runs the tool and its tests under `sandbox-exec` as well:

- no network;
- no read under `/Users`, but of the checkout;
- no write, but to the temporary folder.

Run any other way there, the tool starts no shell while it can read `/Users`, unless it is given `--unsandboxed`.
The recipe never gives that.
On Linux there is no such sandbox; the layers above and `-n` are what there is.

## The tool's tests

The tool's tests show each layer.
They use canary lines, written so that they leave a file behind if bash runs them.
None appears, with bash's restricted mode and again without it.
So `-n` alone holds.

Each layer of the room is held on its own, with plain programs and no line:

- the environment is exactly the room's;
- the program starts in its working folder;
- its input is closed;
- it is killed past its time;
- what it prints past the cap is dropped;
- a program left holding its output, a file left in the room, or a word on bash's standard output stops the run.

A bash given no text at all reads nothing of the environment of the process that started it.
The environment it skips is `BASH_ENV`, `ENV`, `SHELLOPTS`, `BASHOPTS`, `PS4`, `PROMPT_COMMAND`, and an exported function.

`--noprofile` and `--norc` matter only to a login and an interactive shell, which the tool never starts.
So they are held by the arguments the room is given.

Dropping any one of those layers fails a test.
The exception is `-r`, which acts only were `-n` to fail.
