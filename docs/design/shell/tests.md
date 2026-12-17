# Tests

Part of [the shell guard's design](../shell.md).

## The case files

The tests are cases, one file for each thing they check, named by it (the
rule is in [Guidelines](../../../GUIDELINES.md#tests)): `tests/cases/posix.cases`
for POSIX lines and `tests/cases/windows.cases` for PowerShell and cmd, checked
by `tests/posix.rs` and `tests/windows.rs`, and beside them a file for each
part of the guard (`cd`, `posix_wildcards`, `stop_processes`, `drop_data`,
`here_documents` and the rest), its plain cases in a case file of its name
(the format is in [CONTRIBUTING.md](../../../CONTRIBUTING.md#case-files)), and
what is made in a loop or checks a structure in the Rust file beside it,
built on core's test kit. Each case is a line and
the answer it must get: safe, or the rules it must find. A new rule comes with
cases of both kinds, and a fix adds cases to the file of what it checks. The everyday lines that must stay safe go through
the front door: `crates/guards/tests/everyday.rs` reads them from its
`tests/cases/everyday.cases` with this guard's runner, which holds each of
them to the same agreement checks. A few thousand more, which templates in
`crates/guards/tests/cases/everyday_answers.templates` make, are held to the
answer each gets today, safe or not, in the record beside them
(`everyday_answers.cases`, read by the same runner): the share of them this
guard finds anything in is its false-alarm share, and `just everyday`
prints it for each shell and each rule, with every answer that moved
([CONTRIBUTING.md](../../../CONTRIBUTING.md#the-everyday-answers)).

`tests/cases/inline.cases` is the same for inline Python, JavaScript, Ruby and Perl, with
the lines that are safe, what each rule finds and what stays `unknown`; the
`inline_*.cases` files beside it hold how code reaches an interpreter, the
names and modules the reader follows, what is read whole, file calls, started
programs, reads of a key and the working directory of the code, each checked
by the test file of its name. `tests/inline.rs` keeps the path a finding names,
code nested past the limit and the timed test, and `tests/inline_names.rs`
the chains of names and the lines of many strings it makes. They judge lines
through the reader; the reader's own tables (the acts a piece of code gives,
what is understood) are in `crates/code/tests`, see [Code](../code.md#tests).
`tests/cases/inline_off.cases` holds every inline line to `unknown` with the
feature off; its test file, `tests/inline_off.rs`, is only compiled there
(`just no-inline`), and `tests/cases.rs` does not count a line of it that has
the same answer in a case file of the other build as a repeat.

`tests/cases/locate.cases` is the same for `locate`: the range of a finding,
where it starts and what it covers (`range=`, `at=`, `covering=`), for a word
as written, a word that reads the same as the target with another role, a
target the rule made, a redirect, a pipeline, each kind of nested code,
inline code, and the line as the caller passed it, checked by
`tests/locate.rs`. That file also holds every range of every case of every
case file to move by exactly what is put in front of its line: white space,
a command of multi-byte characters, and a command that prints, quoted, each
word a finding covers (`echo '~' ; `, `echo '~' && `, `echo '~' | `), which
reads the same as the target, so a range found by searching for such a word
would move to it. Every case of every case file, every row of every table
and the random lines also go through `locate` (`common::misplaced`): its
findings are `judge`'s, every range is in the line, on its characters
and not empty, and one that covers its target reads as the target, which is
read again on its own by `explain` as one word of each shell, and nothing
else. `tests/robust.rs` holds what `locate` does beside `judge` to a
count of the text the line's grammars parse, and reads the longest chains
with it on a small stack.

`tests/cases/effect.cases` is the same for `effect`: a section of lines for each
answer, checked by `tests/effect.rs`, which keeps the lines made long or nested
deep. Every
case also goes through `effect`: the runner of the case files does it for
each case, the shared `check` for each row of a table, and the tests that
name a finding's target judge their lines with the shared `judge` of
`tests/common`, which does it too. A line `judge` finds risky for anything but an elevation or a
read of a key must not be `ReadsOnly`. The same check runs `explain` over each
row: its findings and assessment must be `judge`'s, and its tree must show
every finding. `tests/explain.rs` holds what `explain` shows.

`tests/cases/read_secret.cases` holds the cases of `read_secret`: the everyday
lines that stay safe, a line for every program the rule knows, a redirect, a
listing piped into a reader, every spelling of a key in a POSIX shell, on a
Mac, in PowerShell and in cmd, and what the kernel serves; its cases go
through the same `effect` check. `tests/cases/send_secret.cases` holds the
cases of `send_secret`, and `tests/cases/named_secrets.cases` those of the
secrets a caller names: a read, a send, a pattern, a folder, both canonical
spellings, PowerShell and cmd, a write, a path both protected and secret, and
the same lines with none named. The front door's
`crates/guards/tests/agree/` holds the shell and the file guard to one
answer (see [Reading a key](secrets.md#reading-a-key)), on the file guard's machines
that name a secret too.

`tests/cases/reach.cases` has the cases of `Reach` for a POSIX line, read in a
workspace with nothing protected, from other working directories, in one with
a protected `.agent`, one that is the home folder and one that holds a folder
of logins, and `tests/cases/reach_windows.cases` the same for PowerShell and
cmd; the plain readers of the plain workspace are in `tests/cases/effect.cases`,
and core's `reaches_secret` has its own in
`crates/core/tests/cases/reaches_secret.cases`.
`tests/paths/` has the rows of `effect_paths`, in POSIX, PowerShell and cmd, and
one that checks every way of reading against a table of links playing the disk,
the way the docs tell a caller to;
`tests/paths_links.rs` has the rows of the `..` the list keeps (a link before a
`..`, every way of reading, a `cd` listed folded and kept, an absolute operand
after a `cd`, PowerShell and cmd), and `tests/cases/paths_links.cases` the
lines `effect` still judges by spelling; and
every case of every case file and every row of every table is also held to
agree with `effect` on whether it has a list (`common::path_disagreement`). Core's `absolute` has its own in
`crates/core/tests/cases/absolute.cases`, and `opened` in
`crates/core/tests/cases/opened.cases`.
`tests/names.rs` walks `Rule::ALL` and checks the wire names, that each rule is
listed once, and that the trait gives the same name as the method. Its list of
expected names is a `match` with no fallback arm, so a new rule does not compile
until it is named there. Three files feed the guard random and extreme lines and
check what no line may do to it, for each of the three shells. `tests/robust.rs`
holds seeded noise that never panics, a line too long or too nested being
unreadable, a line whose nested scripts are read too often being unreadable,
too many here-documents, a too-long cmd chain and too-deep nesting not being
read while everyday lines with many `<<` or `&` are, and what the guard
answers for the nasty lines whose time `tests/timing.rs` takes. Each of them
runs `explain` and draws its tree too, which do more work than `judge`: a
line past a limit is unreadable there as well;
`tests/timing.rs` and `tests/limits.rs` hold the rest, as each bullet says:

## What the tests hold to

- **Never panics, and `judge`, `effect` and `explain` agree.** (The wide run
  is `wide_random_lines_never_panic_and_stay_quick` in `tests/timing.rs`;
  `tests/robust.rs` keeps the narrower `random_lines_never_panic`.) Thousands of
  seeded random lines (a small linear congruential generator, so a failure
  names its seed) joined from a wide set of pieces: quotes, substitutions and
  brackets left open, here-documents with no end, here-strings, NUL, a line cut
  through a character or with bytes no text holds read back lossily, and
  PowerShell and cmd metacharacters. The same noise goes through `effect` and
  `explain`, which must agree with `judge`.
- **A line left open is risky, and a delete is never safe.** (In
  `tests/limits.rs`.) Safe is a verdict the guard has to earn, so the tests say
  what a safe line may be, apart from the guard. A line of plain words,
  separators and one delete (written for the shell) is never safe: nothing in it
  can make the delete inert. A line of plain words that ends in a quote,
  substitution, bracket or here-document left open, or an operator with nothing
  after it, is never safe either, unless its shell reads that ending as a plain
  word: the test keeps a list of those per shell (cmd has no single quotes or
  backticks; PowerShell's grammar reads `<<` as a word, but PowerShell refuses a
  `<`, so the guard calls the line unreadable and it is not on the list), and a
  table pins both sides. That a line is read at all is not the claim: a program
  the guard does not know is safe.
- **A line too long or too nested comes back unreadable** (and `Unknown` for
  `effect`). (In `tests/robust.rs`; `tests/limits.rs` measures where the edges
  are.)
- **The time.** (In `tests/timing.rs`, and only there: no other test file
  reads the clock. It runs its tests one at a time, in a binary of its own,
  and `just timing` runs that binary alone, so no heavy test shares the
  machine with a clock; in CI it is a job of its own, `timing`, apart from the
  deterministic `verify`. A test that checked both an answer and a time is two:
  the answer beside the rules it checks, in every build, and the time here,
  with the line made once in `tests/common/lines.rs`.) Every test that reads
  the clock runs in the optimized build of `just timing` only, and is ignored
  in the instrumented build of `just coverage` and the debug build of `just
  test`, which are several times slower. A fixed bound leaves room for a
  machine several times slower and busy with another gate: about ten times
  what an optimized build takes here. A shape that must be read in time that
  grows with its length is checked by comparing two lengths
  (`assert_linear`), not one length against a fixed bound, so a slow or busy
  machine, which slows both, does not fail it. A shape read only to a count,
  such as `pwsh -wd:x …` or a stage that feeds many clients, comes back early
  past the count, so its longer line may be the quicker; `assert_linear`
  fails on that, and the shape is held instead at each of several lengths,
  below and past the count, to the line four times as long taking at most
  ten times as long (`steady_by`), which a machine's speed cancels out of
  too; a stage that feeds many clients is held to a fixed bound at each
  length (`assert_within`). A fixed bound keeps
  at least four times room over what an optimized build takes here with
  another gate running beside it; a row that comes past half of its bound on
  GitHub's runner, or ever failed there, is held to how its time grows or to
  a count of work instead, never given a wider bound. Each timed row prints
  its share of its bound, and `just timing` shows it, so the timing job's log
  holds every row's margin on the runner. The worst of the
  random lines classifies within 500 ms. A line at the length limit in each
  of twenty shapes in each shell (a chain, a pipeline and a conjunction with
  each shell's own separator: `;` is no separator in cmd, `&` is), and the
  shapes that once stalled a grammar or a rule, are each held to the time of
  the same shape a quarter as long (with `judge` and `effect` together
  for the first); the ones PowerShell or a grammar's log reads only to a
  count (brackets left open, the noise it recovers from at every token) are
  held to how their time grows at each of five lengths from 1 KB, each
  against the line four times as long (`Stops`). At the
  length limit the slowest, `Set-Content @p` after a table it binds, takes
  most of a second in an optimized build on a busy machine, and most are far
  quicker. The lines `tests/robust.rs` judges are timed with `explain` and the
  drawing of its tree too, each held to the bound: for a shape that grows to
  fill the line, a line of 64 KB against one of 16 KB; for a line whose time
  its length does not set (traps nested 26 deep, redirects over many units),
  a fixed bound with at least four times room; for wrappers read only to a
  count, `steady_by`. Lines that made `find -exec` build
  gigabytes (a place of 25,000 bytes and an argument of 17,000 `{}`), and
  ones of several levels, are held to 2 s at the length limit, which an
  optimized build here takes a tenth of or less, as are `parallel` lines that
  would build megabytes of jobs and the other wrappers that read their words
  as a command (`wsl`, `env -S`, `nix run`, `nix shell`, `nix-shell`,
  `limactl shell`, `sem`, the secret runners).
  Lines of assignments of `$RANDOM` (`D=/x/$RANDOM; ` and `ZIPOPT=-q$RANDOM; `
  repeated), and of values of a variable a program reads with a command after
  each, so that every command asks which library the line made it load (a
  `GIT_SSH_COMMAND` appended where it may not run, `PAGER=a0; ls; PAGER=a1; ls;`),
  are held to linear time.
  PowerShell lines that use a name the line sets as an alias, to a hundred
  commands or to one, in every command after it, are held to linear time.
  A folder of half the line after a `cd` (literal, through a variable, in a
  double-quoted string, after `|| true`, with `touch`, `cat`, a script and a
  function called after it) and commands in the other half are held to
  linear time and, in `tests/memory.rs`, to 64 MB. Loops with a `cd`, and function bodies a `cd` comes after, are
  held to linear time: one after another, a hundred deep around a long body,
  a function called after `cd`s to many folders, and a `TRAPEXIT` function
  after many `cd`s that may fail. cmd lines with the `'VBS` marker, read once
  as a comment and once more as the command (markers after spaces, after
  tabs, after quoted words, and with a caret already), are held to linear
  time.
- **The work a grammar is let do.** (In `tests/lexer_budget.rs`, in every
  build.) A line cmd's grammar reads in quadratic time below the budget the
  guard stops it at is held to the count the budget is, not to the clock.
  The rows, each repeated to fill the line: cmd's statements after a `;` or
  a `&` (`cd x; echo y > NUL; `, `echo y > NUL; ` and `echo y & `), whose
  grammar reads on to the end of the line at the start of each statement,
  only to return the command word (the `'VBS` branch of its `comment` token
  can start at any command word, and only a line break ends it); `echo `
  then `$((1<<2)); echo `, and `for %%i in (a) do `, which grow the same way;
  and `@`, `()` and `(echo) `, which reach the budget by 2 to 4 KB. Each
  costs the rest of the line at each statement or token until `MAX_LEXED`
  stops it, at 4 to 16 KB; the guard cannot read less of such a line without
  changing its tree, and so its answers. Their time measured the machine,
  not the guard: GitHub's runner took about twenty times as long as this
  machine on `cd x; echo y > NUL; `, against two to four times on lines read
  in linear time, and failed a 250 ms bound that left ten times room here;
  the other rows hand the lexer as much, and were never timed there, since
  the timed table stopped at its first failing row (it now names every
  one). The count is the bytes the grammar's lexer is handed for the line,
  which the guard keeps to enforce the budget, so it is the same number on
  every machine. At each of seven lengths from 1 KB to the limit the bytes
  handed stay within `MAX_LEXED` times the text parsed plus `MAX_LEXED_BASE`
  (and the one piece a parse reads past it before it stops) and within a
  written ceiling (6,292,000 bytes, the budget of today at the length
  limit), so a raise of either constant fails it; the line is stopped
  ("takes too long to read") only past the budget, and the answer is pinned.
  The POSIX grammar's shapes that reach the same budget (`>`, `<`, `()`,
  `f() ` and `(echo) ` among them) stay timed until the runner shows them out
  of line with the machine. PowerShell's `${` left open and nested was
  timed too, and failed the 250 ms bound on the runner alone: about 263 ms
  at 312 deep, against 9 ms here. It does not reach the budget: its lexer
  is handed the nest hundreds of times over (379,199 bytes for a line of
  800 at 400 deep), and what bounds that is the recoveries counted
  (`MAX_RECOVERIES`, from 256 deep) and the depth past which a nest is
  refused unread, together. The row is held to the exact bytes handed at
  nine depths, with the answer pinned at each (read whole with an error up
  to 255 deep, stopped from 256, refused past 400), and so are the
  costliest neighbours found at 400 deep, `${` followed by a space, a
  name, a `;` or a `|`, the last handed 1,182,355 bytes for 1,200: a
  change to either limit, or a grammar that hands more, fails there. The
  time of such a line is not held anywhere: by the row's ratio the last
  would take the runner most of a second, which is an estimate. The count is read through
  `milo_guards_shell::testing`, behind the crate's `__testing` feature, which
  only its own tests turn on (a dev-dependency on itself): it reads the
  counts the guard keeps anyway, changes nothing the guard answers, and is
  not for callers (hidden from the docs, and it may change without notice).
- **The limits.** (In `tests/limits.rs`, another binary of its own, for the
  same reason: each search reads many long lines.) The table above, found by measuring and held on both sides:
  the longest line, the deepest bracket nesting for each opener in each shell,
  the most shells in shells, wrappers in front of a program, finds in finds,
  here-documents started on a line, the `find -exec` work (in places, at a
  fixed weight), the jobs, sources and bytes `parallel` builds, brackets still open and cmd's `&` and `|` that still read:
  the last two inside a string, where the grammar sees no nesting, so the count
  alone is measured. One past each is unreadable, so a later
  change to a limit, or to how deep a grammar nests, fails loudly. `find`s
  eight places wide and sixteen deep, and five thousand deep, are unreadable
  and return at once.
