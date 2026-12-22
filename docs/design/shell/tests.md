# Tests

Part of [the shell guard's design](../shell.md).

This page is about the tests of the shell guard.
It covers the case files and the agreement checks, the test files, and which file holds a rule's cases.
It ends with what the tests hold the guard to: no panics, safe verdicts it must earn, time and work, and the limits.

## The case files

A case is one line and the answer it must get: safe, or the rules it must
find. Cases live in case files, one file for each thing they check, named by
it. The rule is in [Guidelines](../../../GUIDELINES.md#tests), and the
format in [CONTRIBUTING.md](../../../CONTRIBUTING.md#case-files).

- Each `tests/cases/<name>.cases` is checked by the test file of its name,
  `tests/<name>.rs`.
- That Rust file also holds what a case file cannot: cases made in a loop,
  long or nested lines, and checks of a structure. It builds on core's test
  kit.
- A new rule comes with safe and risky cases. A fix adds cases to the file
  of what it checks. [Which file holds a rule's cases](#which-file-holds-a-rules-cases)
  says where that is.

Every case of every case file, and every row of every Rust table, also goes
through the agreement checks:

- `effect` agrees with `judge`. A line `judge` finds risky for anything but
  an elevation or a read of a key must not be `ReadsOnly`.
- `explain` gives `judge`'s findings and assessment, and its tree shows
  every finding.
- `locate` gives `judge`'s findings (`common::misplaced`). Every range is in
  the line, on its characters and not empty. A range that covers its target
  reads as the target, and `explain` reads it again on its own as one word of
  each shell.
- `effect` agrees on whether the line has a list of paths
  (`common::path_disagreement`).

The runner of the case files does these checks for each case, and the shared
`check` of `tests/common` for each row of a table. The tests that name a
finding's target judge their lines with the shared helpers of
`tests/common`, which run them too.

## The test files

Paths are under `crates/shell/`. "suite" means the run is
`cargo test -p milo-guards-shell --all-features --test suite <name>::`, the
module of the file in the crate's one folded binary.

| File | What it holds | How to run it |
| --- | --- | --- |
| `tests/posix.rs`, `tests/cases/posix.cases` | POSIX lines that fit no narrower file | suite, `posix::` |
| `tests/windows.rs`, `tests/cases/windows.cases` | PowerShell and cmd lines that fit no narrower file | suite, `windows::` |
| `tests/<part>.rs`, `tests/cases/<part>.cases` | one part of the guard each: `cd`, `posix_wildcards`, `stop_processes`, `drop_data`, `here_documents` and the rest | suite, `<part>::` |
| `tests/read_secret.rs` and its case file | `read_secret`: everyday lines that stay safe, a line for every program the rule knows, a redirect, a listing piped into a reader, every spelling of a key (POSIX, Mac, PowerShell, cmd), and what the kernel serves | suite, `read_secret::` |
| `tests/send_secret.rs` and its case file | `send_secret` | suite, `send_secret::` |
| `tests/named_secrets.rs` and its case file | the secrets a caller names: a read, a send, a pattern, a folder, both canonical spellings, PowerShell and cmd, a write, a path both protected and secret, and the same lines with none named | suite, `named_secrets::` |
| `tests/inline.rs`, `tests/cases/inline.cases` | inline Python, JavaScript, Ruby and Perl: safe lines, what each rule finds, what stays `unknown`; in Rust, the path a finding names and code nested past the limit | suite, `inline::` |
| `tests/inline_*.rs` and their case files | how code reaches an interpreter, the names and modules the reader follows, what is read whole, file calls, started programs, reads of a key, and the code's working folder; `inline_names.rs` also makes chains of names and lines of many strings | suite, `inline_<what>::` |
| `tests/inline_off.rs`, `tests/cases/inline_off.cases` | every inline line is `unknown` with the `inline` feature off; compiled only in that build | `just no-inline` |
| `tests/locate.rs`, `tests/cases/locate.cases` | the range of a finding (`range=`, `at=`, `covering=`): a word as written, a word that reads like the target in another role, a target the rule made, a redirect, a pipeline, nested code, inline code, the line as passed; and every range of every case moving by exactly what is put in front of its line | suite, `locate::` |
| `tests/effect.rs`, `tests/cases/effect.cases` | `effect`: a section of lines for each answer, and lines made long or nested deep | suite, `effect::` |
| `tests/explain.rs` | what `explain` shows | suite, `explain::` |
| `tests/reach.rs`, `tests/cases/reach.cases` | `Reach` for POSIX lines, in several workspaces (nothing protected, other working folders, a protected `.agent`, the home folder, one holding a folder of logins) | suite, `reach::` |
| `tests/reach_windows.rs` and its case file | the same for PowerShell and cmd | suite, `reach_windows::` |
| `tests/paths/`, `tests/cases/paths.cases` | the rows of `effect_paths` in POSIX, PowerShell and cmd, and every way of reading against a table of links playing the disk; the case file holds the effect of the lines only `effect_paths` checks | `--test paths` |
| `tests/paths_links.rs` and its case file | the `..` the list keeps (a link before a `..`, a `cd` listed folded and kept, an absolute operand after a `cd`); the case file holds the lines `effect` still judges by spelling | suite, `paths_links::` |
| `tests/names.rs` | each rule's wire name, each rule listed once in `ALL`, and the trait's name equal to the method's | suite, `names::` |
| `tests/robust/`, `tests/cases/robust.cases` | seeded noise that never panics; lines too long, too nested or read too often are unreadable; everyday lines with many `<<` or `&` are read; `locate`'s work held to a count | `--test robust` |
| `tests/limits/`, `tests/cases/limits.cases` | each limit measured and held on both sides | `--test limits` |
| `tests/timing/` | every test that reads the clock | `just timing` |
| `tests/memory.rs` | the peak memory of the costliest shapes at the length limit (Linux only) | `just timing` |
| `tests/stack/` | the deepest readings on a small stack | `--test stack`, and again in `just timing` |
| `tests/lexer_budget.rs` | the bytes a grammar's lexer is handed, held to the budget | suite, `lexer_budget::` |
| `tests/cases.rs` | every case file has a test file of its name, and no case repeats one in another file of the same build | `--test cases` |
| `tests/common/` | the case-file runner (`cases.rs`), the agreement checks, the timing helpers and the long lines (`lines.rs`, `lines/`) | used by the others |
| `tests/noise/` | the seeded random noise | used by `robust` and `timing` |

Some cases of this guard live elsewhere:

- The everyday lines that must stay safe go through the front door:
  `crates/guards/tests/everyday.rs` reads `crates/guards/tests/cases/everyday.cases` with this
  guard's runner.
- A few thousand more come from the templates in
  `crates/guards/tests/cases/everyday_answers.templates`. Each is held to
  the answer it gets today, in the record `everyday_answers.cases`. The
  share this guard finds anything in is its false-alarm share. `just everyday` prints it for each shell and rule, with every answer that moved
  ([CONTRIBUTING.md](../../../CONTRIBUTING.md#the-everyday-answers)).
- The front door's `crates/guards/tests/agree/` holds this guard and the
  file guard to one answer, on the file guard's machines that name a secret
  too ([Reading a key](secrets.md#reading-a-key)).
- The code reader's own tables (the acts code gives, what is understood)
  are in `crates/code/tests` ([Code](../code.md#tests)).
- Core's `reaches_secret`, `absolute` and `opened` have their own case
  files in `crates/core/tests/cases/`.

Notes on a few files:

- `tests/inline_off.rs` starts with `#![cfg(...)]`. The file `tests/cases.rs`
  does not count a line of it as a repeat of the same line with the same answer
  in a case file of the other build.
- `tests/names.rs` writes the expected names as a `match` with no fallback
  arm. A new rule does not compile until it is named there.
- Each line `tests/robust/` judges also runs `explain` and draws its tree,
  which do more work than `judge`. A line past a limit is unreadable there
  as well. `tests/timing/` times the same lines.
- The plain readers of the plain workspace are in
  `tests/cases/effect.cases`, not in the reach files.

## Which file holds a rule's cases

A case goes in the file of the part of the guard it checks: a wrapper, a
family of programs, a shell feature. A plain case of a rule with no such
part goes in the file under "Start here". Where that is `posix.cases` or
`windows.cases`, pick by the case's shell. The last column lists the other
files with many of the rule's cases, most first, counted at the time of
writing.

| Rule | Start here | Other files with many of its cases |
| --- | --- | --- |
| `delete` | `posix.cases`, `windows.cases` | `package_runners`, `archives`, `posix_wildcards`, `windows_wildcards`, `protected`, `inline_interpreters` |
| `wipe_disk` | `devices.cases` | `git_bash_programs`, `windows`, `posix` |
| `overwrite` | `writers.cases` | `startup`, `archives`, `protected`, `fish`, `powershell_items`, `compressors`, `wrapper_output` |
| `git_discard` | `posix.cases` | `brace_arguments`, `protected`, `windows` |
| `git_remote` | `posix.cases` | `powershell_arguments`, `windows` |
| `git_history` | `posix.cases` | none |
| `permissions` | `posix.cases` | `inline`, `powershell_items`, `inline_files`, `protected` |
| `system_settings` | `system_settings.cases` | `powershell_items`, `windows`, `git_bash_programs`, `powershell_locations` |
| `read_secret` | `read_secret.cases` | `inline_secrets`, `variable_values`, `named_secrets`, `redirect_on_group` |
| `elevated` | `launchers.cases` | `posix`, `precommand_modifiers` |
| `run_downloaded` | `posix.cases`, `windows.cases` | `inline_interpreters`, `package_runners`, `fish` |
| `run_input` | `posix.cases` | `unseen_runs_reads`, `named_commands` |
| `stop_system` | `stop_processes.cases`, `stop_processes_windows.cases` | `system_settings`, `windows` |
| `stop_unknown` | `stop_processes_windows.cases`, `stop_processes.cases` | none |
| `send_secret` | `send_secret.cases` | `named_secrets`, `read_secret`, `drives` |
| `drop_data` | `drop_data.cases`, `drop_data_input.cases` | `powershell_arguments` |
| `destroy_resources` | `destroy_resources.cases`, `destroy_resources_options.cases` | `posix` |
| `unknown` | `posix.cases`, `windows.cases` | `inline_interpreters`, `inline_read_whole`, `write_then_run`, `inline_secrets`, `script_blocks`, `shell_variables`, `unseen_runs_reads` |
| `unreadable` | `limits.cases` | `container_mounts`, `here_documents`, `posix`, `precommand_modifiers`, `unseen_runs_reads` |

The files that hold one shell's lines, or nearly only:

| Shell | Its files |
| --- | --- |
| POSIX | `posix`, `posix_wildcards`, `fish`, `here_documents`, `precommand_modifiers`, `redirect_on_group`, `variable_values`, `reach`, and every `inline*` file but `inline_interpreters` and `inline_off` |
| PowerShell | `powershell_arguments`, `powershell_items`, `powershell_locations`, `powershell_redirects`, `script_blocks` |
| PowerShell and cmd | `windows`, `windows_wildcards`, `stop_processes_windows`, `reach_windows` |
| cmd | `cmd_comments` |
| POSIX on a Windows machine | `windows_spellings_in_posix`, `git_bash_programs` |

`posix.cases` and a few of the others hold a handful of lines of another
shell, beside the one they are about. Every other file mixes the three
shells. A file named here without `.cases` is `tests/cases/<name>.cases`.

## What the tests hold to

Each promise below names the file that holds it.

### Never panics, and `judge`, `effect` and `explain` agree

**Never panics, and `judge`, `effect` and `explain` agree.**
The wide run is `wide_random_lines_never_panic_and_stay_quick` in `tests/timing/`.
`tests/robust/` keeps the narrower `random_lines_never_panic`.

They use thousands of seeded random lines.
The generator is a small linear congruential one, so a failure names its seed.
The lines are joined from a wide set of pieces:

- quotes, substitutions and brackets left open;
- here-documents with no end, and here-strings;
- NUL;
- a line cut through a character, or with bytes no text holds, read back lossily;
- PowerShell and cmd metacharacters.

The same noise goes through `effect` and `explain`, which must agree with `judge`.

### A line left open is risky, and a delete is never safe

**A line left open is risky, and a delete is never safe.** (In `tests/limits/`.)
Safe is a verdict the guard has to earn.
So the tests say what a safe line may be, apart from the guard.

A line of plain words, separators and one delete, written for the shell, is never safe.
Nothing in it can make the delete inert.

A line of plain words with one of these endings is never safe either:

- a quote, substitution, bracket or here-document left open;
- an operator with nothing after it.

The exception is an ending its shell reads as a plain word.
The test keeps a list of those per shell, and a table pins both sides.
cmd has no single quotes or backticks.
PowerShell's grammar reads `<<` as a word.
But PowerShell refuses a `<`, so the guard calls the line unreadable, and it is not on the list.

That a line is read at all is not the claim: a program the guard does not know is safe.

### A line too long or too nested comes back unreadable

**A line too long or too nested comes back unreadable**, and `Unknown` for `effect`.
The test of that is in `tests/robust/`.
`tests/limits/` measures where the edges are.

### The time

**The time.** This is held in `tests/timing/`, and only there: no other test file reads the clock.

How the timing tests run:

- `tests/timing/` runs its tests one at a time, in a binary of its own.
- `just timing` runs that binary alone, so no heavy test shares the machine with a clock.
- In CI it is a job of its own, `timing`, apart from the deterministic `verify`.
- A test that checked both an answer and a time is two. The answer is beside the rules it checks, in every build. The time is here, with the line made once in `tests/common/lines.rs`.
- Every test that reads the clock runs in the optimized build of `just timing` only.
- It is ignored in the instrumented build of `just coverage` and the debug build of `just test`, which are several times slower.

#### Kinds of bound

A fixed bound leaves room for a machine several times slower and busy with another gate.
Such a bound is about ten times what an optimized build takes here.

A shape that must be read in time that grows with its length is checked by comparing two lengths (`assert_linear`).
It is not checked as one length against a fixed bound.
So a slow or busy machine, which slows both, does not fail it.

Some shapes are read only to a count, such as `pwsh -wd:x …` or a stage that feeds many clients.
They come back early past the count, so their longer line may be the quicker.
`assert_linear` fails on that.
So the shape is held instead at each of several lengths, below and past the count.
The line four times as long must take at most ten times as long (`steady_by`).
A machine's speed cancels out of that too.
A stage that feeds many clients is held to a fixed bound at each length (`assert_within`).

A fixed bound keeps at least four times room over what an optimized build takes here, with another gate running beside it.
A row may come past half of its bound on GitHub's runner, or fail there.
Then it is held to how its time grows, or to a count of work instead.
It is never given a wider bound.

Each timed row prints its share of its bound, and `just timing` shows it.
So the timing job's log holds every row's margin on the runner.

#### What is timed

The worst of the random lines classifies within 500 ms.

There are twenty shapes in each shell, each at the length limit.
They include a chain, a pipeline and a conjunction, with each shell's own separator.
In cmd, `;` is no separator, and `&` is.
They also include the shapes that have stalled a grammar or a rule.
Each is held to the time of the same shape a quarter as long.
For the first, that is `judge` and `effect` together.

PowerShell or a grammar's log reads some shapes only to a count.
Those are brackets left open, and the noise it recovers from at every token.
They are held to how their time grows at each of five lengths from 1 KB.
Each is held against the line four times as long (`Stops`).

At the length limit, the slowest is `Set-Content @p` after a table it binds.
It takes most of a second in an optimized build on a busy machine.
Most are far quicker.

The lines `tests/robust/` judges are timed with `explain` and the drawing of its tree too.
Each is held to its bound:

- for a shape that grows to fill the line, a line of 64 KB against one of 16 KB;
- for a line whose time its length does not set (traps nested 26 deep, redirects over many units), a fixed bound with at least four times room;
- for wrappers read only to a count, `steady_by`.

Some lines could make `find -exec` build gigabytes, such as a place of 25,000 bytes and an argument of 17,000 `{}`.
They, and ones of several levels, are held to 2 s at the length limit.
An optimized build here takes a tenth of that, or less.
The same bound holds these:

- `parallel` lines that would build megabytes of jobs;
- the other wrappers that read their words as a command: `wsl`, `env -S`, `nix run`, `nix shell`, `nix-shell`, `limactl shell`, `sem`, and the secret runners.

These are held to linear time:

- Lines of assignments of `$RANDOM`: `D=/x/$RANDOM; ` and `ZIPOPT=-q$RANDOM; ` repeated.
- Lines of values of a variable a program reads, with a command after each. So every command asks which library the line made it load. Examples are a `GIT_SSH_COMMAND` appended where it may not run, and `PAGER=a0; ls; PAGER=a1; ls;`.
- PowerShell lines that use a name the line sets as an alias, in every command after it. The alias may be to a hundred commands, or to one.
- A folder of half the line after a `cd`, and commands in the other half. The `cd` may be literal, through a variable, in a double-quoted string, or after `|| true`. It may come with `touch`, `cat`, a script, and a function called after it. `tests/memory.rs` also holds these to 64 MB.
- Loops with a `cd`, and function bodies a `cd` comes after. The loops are one after another, a hundred deep around a long body, and a function called after `cd`s to many folders. It is also a `TRAPEXIT` function after many `cd`s that may fail.
- cmd lines with the `'VBS` marker, read once as a comment and once more as the command. The markers come after spaces, after tabs, after quoted words, and with a caret already.

### The work a grammar is let do

**The work a grammar is let do.** This is held in `tests/lexer_budget.rs`, in every build.

Some lines cmd's grammar reads in quadratic time, below the budget the guard stops it at.
Each is held to the count the budget is, not to the clock.

#### The rows

The rows are these, each repeated to fill the line:

- cmd's statements after a `;` or a `&` (`cd x; echo y > NUL; `, `echo y > NUL; ` and `echo y & `). The grammar reads on to the end of the line at the start of each statement, only to return the command word. The `'VBS` branch of its `comment` token can start at any command word, and only a line break ends it;
- `echo ` then `$((1<<2)); echo `, and `for %%i in (a) do `, which grow the same way;
- `@`, `()` and `(echo) `, which reach the budget by 2 to 4 KB.

Each costs the rest of the line at each statement or token, until `MAX_LEXED` stops it, at 4 to 16 KB.
The guard cannot read less of such a line without changing its tree, and so its answers.

#### Why a count and not the clock

The time of these lines measures the machine, not the guard.
GitHub's runner takes about twenty times as long as this machine on `cd x; echo y > NUL; `.
On lines read in linear time it takes two to four times as long.
So it failed a 250 ms bound that left ten times room here.
The other rows hand the lexer as much, and were never timed there.
The table names every failing row, not only the first.

The count is the bytes the grammar's lexer is handed for the line.
The guard keeps that count to enforce the budget, so it is the same number on every machine.

#### What the count is held to

At each of seven lengths, from 1 KB to the limit, the bytes handed stay within two bounds:

- `MAX_LEXED` times the text parsed, plus `MAX_LEXED_BASE`, and the one piece a parse reads past it before it stops;
- a written ceiling: 6,292,000 bytes, the bytes the budget hands at the length limit.

So a raise of either constant fails it.
The line is stopped ("takes too long to read") only past the budget, and the answer is pinned.

The POSIX grammar's shapes that reach the same budget stay timed, until the runner shows them out of line with the machine.
They include `>`, `<`, `()`, `f() ` and `(echo) `.

#### PowerShell's `${` left open

PowerShell's `${` left open and nested was timed too.
It failed the 250 ms bound on the runner alone: about 263 ms at 312 deep, against 9 ms here.

It does not reach the budget.
Its lexer is handed the nest hundreds of times over: 379,199 bytes for a line of 800 at 400 deep.
What bounds that is two things together:

- the recoveries counted (`MAX_RECOVERIES`, from 256 deep);
- the depth past which a nest is refused unread.

The row is held to the exact bytes handed at nine depths, with the answer pinned at each.
It is read whole with an error up to 255 deep, stopped from 256, and refused past 400.
So are the costliest neighbours found at 400 deep: `${` followed by a space, a name, a `;` or a `|`.
The last is handed 1,182,355 bytes for 1,200.
A change to either limit, or a grammar that hands more, fails there.

The time of such a line is not held anywhere.
By the row's ratio, the last would take the runner most of a second, which is an estimate.

#### How the count is read

The count is read through `milo_guards_shell::testing`, behind the crate's `__testing` feature.
Only its own tests turn that on, by a dev-dependency on itself.
It reads the counts the guard keeps anyway, and changes nothing the guard answers.
It is not for callers: it is hidden from the docs, and it may change without notice.

### The limits

**The limits.** These are held in `tests/limits/`, another binary of its own, for the same reason: each search reads many long lines.

The table above is found by measuring, and held on both sides.
It holds these:

- the longest line;
- the deepest bracket nesting, for each opener in each shell;
- the most shells in shells;
- the most wrappers in front of a program;
- the most finds in finds;
- the most here-documents started on a line;
- the `find -exec` work, in places, at a fixed weight;
- the jobs, sources and bytes `parallel` builds;
- the brackets still open, and cmd's `&` and `|`, that still read.

The last two are inside a string, where the grammar sees no nesting, so the count alone is measured.

One past each is unreadable.
So a later change to a limit, or to how deep a grammar nests, fails loudly.
Nests of `find`s eight places wide and sixteen deep, and five thousand deep, are unreadable and return at once.
