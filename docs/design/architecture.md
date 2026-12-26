# Architecture

This page says what the crates are, which way they point, what every guard
promises, and how to add a guard.

## The crates

There are four kinds of crate: the core, the guards, a reader that guards build
on, and the front door.

| Folder | Package | What it is |
| --- | --- | --- |
| `crates/core` | `milo-guards-core` | What every guard shares: `Paths`, the verdict types, the path model, the test kit. [Core](core.md). |
| `crates/code` | `milo-guards-code` | A reader, not a guard: Python, JavaScript, Ruby and Perl code in, the acts it is certain to do out, or that it is not understood. [Code](code.md). |
| `crates/shell` | `milo-guards-shell` | The shell guard. [Shell](shell.md). |
| `crates/file` | `milo-guards-file` | The file guard: one read or write of a path. [File](file.md). |
| `crates/url` | `milo-guards-url` | The URL guard. [URL](url.md). |
| `crates/secrets` | `milo-guards-secrets` | The secrets guard: a text in, what it holds out, masked. [Secrets](secrets.md). |
| `crates/script` | `milo-guards-script` | The script guard: Python, JavaScript, Ruby or Perl code an agent runs directly, with no shell line around it. [Script](script.md). |
| `crates/guards` | `milo-guards` | The front door. The one crate a caller depends on. |

Package names start with `milo-guards-`. Folder names drop the prefix.

Beside the crates, `tools/` holds the repository's own tools. None is
published.

| Folder | What it is | In the workspace? | Checked by |
| --- | --- | --- | --- |
| `tools/repo-check` | The checks of the repository itself: the contract, CI's jobs, the toolchain copies, release notes, documentation links, the code maps, comment length, page style, file sizes, the test lists and the summaries `just --list` shows. Its code is tests only. | Yes: `just test` and `just coverage` run its tests. | its own tests |
| `tools/testkit` | The shared reading of the case-file format and the seeded generator, a dev-dependency of the crates' tests. | Yes | `crates/core/tests/cases.rs` (the format) |
| `tools/grammar-check` | Holds the shell guard's grammars to how the real shells parse each line of its case files ([Shell](shell/grammars.md#the-grammars-beside-the-real-shells)). It starts processes, which no crate under `crates/` may. | No: a package of its own, with its own `Cargo.lock`. No gate builds it; `just grammars` runs it. | `tools/repo-check/tests/contract/` |
| `tools/fuzz` | A fuzz target for each entry point of the guards, and a runner that seeds a target from the case files, starts the nightly's `rustc` and cargo-fuzz, and keeps what it finds out of what it prints ([docs/maintainers.md](../maintainers.md#fuzzing)). It builds with a dated nightly Rust named in its own `rust-toolchain.toml`. | No: a package of its own, with its own `Cargo.lock`. `just fuzz` runs it. | `tools/repo-check/tests/contract/` |

What `tools/repo-check/tests/contract/` holds the two excluded tools to:

- Each is excluded from the workspace, has `publish = false`, and no crate
  depends on it.
- Its lints, edition and oldest Rust are the workspace's.
- Every package its lockfile holds is in the workspace's lockfile, at the
  same version and source. So it builds what the gates build, and
  `just advisories` audits it. The fuzz tool's lockfile may also hold the
  fuzzing
  harness (`libfuzzer-sys` and what it alone builds on), which `just deny`
  and `just advisories` read too.
- Only one file names `process`: `src/room.rs` in the grammar tool (and a
  program its tests start), `src/run.rs` in the fuzz tool.
- The grammar tool has no target outside `src/` and `tests/`.

The fuzz targets hold the promises of [the contract](#the-contract) that are
true of any input. Those promises are written once, in
`crates/guards/tests/common/promises.rs`. The gate's `tests/promises.rs`
runs them on the case lines changed at random, and the fuzz targets include
the file by its path.

The front door has no logic of its own. It re-exports the types every guard
shares:
- `Paths`, with its `Protected`, `ProtectedKind`, `Secret`, `Links` and `Link`;
- `Assessment` and `Finding`;
- the trait `RuleName`.

It does not re-export `Place`: a caller reads a finding's rule and reason,
never where a path landed.

It re-exports each guard, and the code reader, as a module behind a cargo
feature of the same name:

| Feature | Module | On by default |
| --- | --- | --- |
| `shell` | `milo_guards::shell` | yes |
| `file` | `milo_guards::file` | yes |
| `url` | `milo_guards::url` | yes |
| `code` | `milo_guards::code` | yes |
| `script` | `milo_guards::script` | yes |
| `secrets` | `milo_guards::secrets` | no |

`secrets` is off because most callers want the others, and not a table of
patterns in their binary. A caller who wants one guard switches the rest
off.

The shell guard reads inline Python, JavaScript, Ruby and Perl with the code
reader, whether or not the front door shows it as `code`. The shell crate's
own `inline` feature (on by default) is what links it. With it off, every
inline line is `unknown`. The script guard reads the code it judges with the
same reader, as a dependency of its own.

Core's trait is called `RuleName`, not `Rule`. Each guard names its own enum
of rules `Rule` (`shell::Rule`). So the front door's root and a guard's
module would otherwise show two different things under one name. The trait
is for code that handles any guard's rules alike. A caller that holds a
guard's `Rule` reads its wire name with the enum's own `name` method, and
imports nothing.

## Which way they point

```text
milo-guards        ──►  milo-guards-shell  ──►  milo-guards-core
        │                      │                        ▲
        │                      └──►  milo-guards-code   │   (the shell's `inline` feature)
        ├──►  milo-guards-code                          │
        ├──►  milo-guards-script  ──────────────────────┤
        │                      └──►  milo-guards-code   │
        ├──►  milo-guards-file  ────────────────────────┤
        ├──►  milo-guards-url  ─────────────────────────┤
        ├──►  milo-guards-secrets  ─────────────────────┤
        └───────────────────────────────────────────────┘
```

- A guard depends on `milo-guards-core` and on its own parsers. Nothing else,
  but a reader.
- A guard never depends on another guard. If two guards need the same thing,
  that thing moves into core.
- The one exception is a reader. `milo-guards-code` reads code of another
  language, and judges nothing. Any guard may build on it as on a parser.
  The shell guard does, behind its `inline` feature, on by default. The
  script guard does for all it judges.
- A reader depends on its own parsers only, never on a guard or on another
  reader. The code reader needs nothing of the core and does not depend on
  it.
- Core depends on nothing but `std`.
- A crate may be a dev-dependency of itself (`path = "."`). That turns on a
  feature only its own tests read. It is the same crate, not another.
  - The shell guard's `__testing` shows its tests the count of bytes its
    grammars' lexers are handed. It also shows the repository's
    `tools/grammar-check`, never published, how its grammar read a line
    itself.
  - The script guard's shows its tests the count of acts judged and places
    built.

  The feature is not for callers and not part of the API. Its module is
  hidden from the docs, and may change without notice.

  Cargo has no private feature: any feature a crate declares, a caller can
  name. So each is named `__testing`, in core, the code reader, the shell
  guard and the script guard. The name says it is internal: the leading
  `__` is the usual sign, and semver does not cover it. None changes an
  answer or a limit. It only reads counts the crates keep anyway, and adds
  helpers. So a caller who turns it on gets the same answers.

  Moving the test-only API behind `cfg(test)` and a dev-only crate was not
  taken. The counts read state private to each crate. The workspace's
  integration tests and `tools/` read them across crates, which
  `cfg(test)` cannot reach.

  A test that needs a guard to behave otherwise does not get a switch for
  it, process-wide or not. A lifted limit is one example. The code reader's
  length limit may not fall below the length its budget was measured to, a
  check made as the crate builds. Where a limit must be tried at another value, it is passed
  to a `pub(crate)` function a `#[cfg(test)]` test in the crate calls.
- The front door depends on core, on every guard and on the readers, behind
  features.
- Nothing depends on the front door.

A guard that needs another guard's answer is not a guard. The caller asks both
and combines the answers, because deciding what to do with them is the
caller's job. Neither guard knows of the other.

Where two guards must give one answer, the front door tests it, comparing
the whole answers:
- `crates/guards/tests/agree/` runs every path of the file guard's case
  files through the shell guard.
- `crates/guards/tests/agree_code/` runs code through the script guard and
  the shell guard (`python3 -c`, `node -e`). The code run is every piece of code of
  the code reader's and the shell guard's inline case files, and code it
  makes.

The script guard's `run_program` is how a caller combines the two. It gives
the command line of a program the code starts, for the machine's shell. The
caller asks the shell guard about it and adds what it finds
(`crates/guards/tests/script_targets.rs`). The code stays `unknown`.

`tools/repo-check/tests/contract/` reads every `Cargo.toml`. It fails when a
guard depends on another guard, or when core depends on anything.
- It reads `package = "..."` and `path = "..."` values too, and the root
  manifest's `[workspace.dependencies]`.
- So a renamed dependency, a path dependency, or a renamed workspace
  dependency on another guard is caught as well.
- A reader is not a guard for it. The readers are the folders listed in
  `READERS`, today `code`. A guard may depend on one. A reader may depend on
  no guard and no other reader.

## The contract

Every guard keeps these five promises.

1. **No I/O, no environment.** A guard never reads a file, a variable, the
   clock or the network. It never starts a process or a thread and never
   writes to the terminal. It takes text and the `Paths` it is given, and it
   returns an answer. Paths are judged by how they are spelled, never by
   what is on disk. So a Windows line is judged the same on every host. Two
   things are the caller's to pass in `Paths`: how the machine spells
   another system's drives (WSL's `/mnt/c`), and the links on the disk.
2. **Deterministic.** The same input gives the same answer, on every run and
   on every machine.
3. **No policy.** A guard says what it found. It never decides to ask, to
   refuse or to allow, and it has no modes. What to do with a risky answer is
   the caller's choice, and the caller can choose a different one for each
   rule.
4. **What cannot be read is risky.** All of these come back risky, with a
   reason:
   - a program that is dynamic;
   - a script the line itself writes and then runs;
   - a line the grammar cannot parse;
   - input that is too deep or too long.

   A guard never answers safe because it gave up.
5. **Never panics.** Whatever the input, a guard returns. A guard runs on
   every action an agent takes. A panic there would fail the agent's turn.
   Clippy warns about `unwrap`, `expect` and `panic!` in the code, and
   allows them in tests.

What enforces each promise, and where:

| Promise | Enforced by |
| --- | --- |
| No I/O, no environment | `tools/repo-check/tests/contract/` and the `disallowed-*` lists in `clippy.toml` |
| Dependency direction | `tools/repo-check/tests/contract/` |
| Never panics | random input through every guard, fuzzing, and clippy (see the list below) |
| What cannot be read is risky | each guard's `tests/robust.rs` (the shell guard's `tests/robust/`) for a line that is too long or too deeply nested; for the shell guard also `tests/limits/` for a line left open and for the limits; the guard's own tables of risky lines for the rest |
| Deterministic | it follows from the first promise; `tests/promises.rs` and the fuzz targets also hold every entry point to the same answer twice |
| No policy | no test of its own: a guard's API only reports findings |

Never panics is held by:
- each guard's `tests/robust.rs`, which sends seeded random noise through
  every grammar (the shell guard's is `tests/robust/`);
- the shell guard's `tests/timing/`, with wider noise and the time a line
  may take;
- the front door's `tests/promises.rs`, which changes the case lines at
  random and sends them through every entry point;
- the fuzz targets of `tools/fuzz`, which follow coverage, outside the gate
  (`just fuzz`);
- clippy, which warns on `unwrap`, `expect` and `panic!` outside tests.

The code reader ([Code](code.md)) is not a guard, but keeps the promises the
same way:
- no I/O and no environment, by the same contract test and clippy lists;
- deterministic;
- no policy: it says what code does, and never whether that is risky;
- never panics, by its `tests/robust.rs`;
- for the fourth, what it cannot read is not understood. It is never
  understood by default.

The contract test reads the source of every crate under `crates/`, and each
crate's `build.rs` if it has one. It fails on any use of these:
- `std::fs`, `std::env`, `std::process`, `std::net`, `std::thread`,
  `std::os`;
- `std::time::SystemTime`, `std::time::Instant`;
- `std::io::stdin`, `std::io::stdout`, `std::io::stderr`;
- a print macro.

It reads the code, not the comments or strings. It also catches grouped
imports such as `use std::{env, fs};`. It catches `self` in a group
(`use std::io::{self}`), which imports a module that holds a forbidden item
as a whole.

It is a text scan, the backstop; clippy is the first line. `clippy.toml`
lists the disallowed methods, types and macros by what they resolve to. So
a renamed import does not get past it. The lists hold:
- the file-system, environment, process, network, thread, clock, terminal
  and Unix `std::os` calls;
- the `println!`, `dbg!`, `env!`, `option_env!` and `include*!` macros.

A test that must read a file allows the lint at the top of its own file,
with a reason.

Each guard's tests run random lines through every grammar and check that it
returns without a panic. A line that is too long or too deeply nested must
come back risky and unreadable.

The secrets guard reads any text, so it has no unreadable answer. Instead:
- its `robust.rs` checks the answer a hostile text of a megabyte gets;
- its `timing.rs` checks that the text is read inside a bound, and in time
  linear in its length. The clock is in the test, and none is in the crate.

The workspace also forbids `unsafe`, and the dependency check allows only
permissive licences.

## Where a test goes

A test file is named by what it checks (`cd.rs`, `drop_data.rs`,
`found_whole.rs`), never by the ticket, the issue or the review that asked
for it.

A fix adds a case line to the case file of what it checks, not Rust. That
file is `tests/cases/<what-it-checks>.cases`; the format is in
[CONTRIBUTING.md](../../CONTRIBUTING.md#case-files). A second file for one
thing is only for a large one (`stop_processes.rs` and
`stop_processes_windows.rs`).

A case is kept once, and the runner refuses a repeat:
- the same input, under the same shell and paths, with the same answer, is
  a duplicate;
- the same input under another shell, other paths, or for another answer,
  is not.

There are four kinds of test, and each has its place:

- A test of a source file's own helpers is in that file's
  `#[cfg(test)] mod tests`.
- A test of what a crate does, and of its edge cases, is in
  `crates/<crate>/tests/<what-it-checks>.rs`, one thing to a file, with the
  helpers the files share in `tests/common`. A crate links its test files as
  one binary, `suite`. A new file is added to the crate's `tests/suite.rs`,
  which lists them. The exception is a file that must stay a binary of its
  own: a `[[test]]` of the crate's `Cargo.toml`. Those are the ones the
  justfile names, such as `timing`, and the ones that read process-wide
  state.
- A test of the front door from end to end is in `crates/guards/tests`.
  See the first table below.
- A test of the repository itself is in `tools/repo-check/tests`, an
  unpublished workspace member, not in a guard's crate. See the second
  table below.

| Front door test | What it checks |
| --- | --- |
| `crates/guards/tests/agree/` | the shell and the file guard give one answer, for every case file in the file guard's `tests/cases` |
| `crates/guards/tests/agree_code/` | the script and the shell guard give one answer for the same code, for every case file in the code reader's `tests/cases` and each `inline*` one in the shell guard's |
| `crates/guards/tests/script_targets.rs` | the shell guard reads the script guard's targets as the machine's shell runs them |
| `crates/guards/tests/everyday.rs` | the everyday commands stay safe; its lines are in `tests/cases/everyday.cases` |
| `crates/guards/tests/everyday_answers.rs` | the answers of a few thousand everyday commands, made by `tests/cases/everyday_answers.templates`, are the ones their record, `tests/cases/everyday_answers.cases`, holds ([CONTRIBUTING.md](../../CONTRIBUTING.md#the-everyday-answers)) |
| `crates/guards/tests/promises.rs` | the promises true of any input, on the case lines changed at random |
| `crates/guards/tests/never_less_serious.rs` | naming links, drive mounts or a Windows home never takes a finding away |

| Repository test | What it checks |
| --- | --- |
| `tools/repo-check/tests/contract/` | the contract and the direction of the dependencies |
| `tools/repo-check/tests/ci_jobs/` | CI's jobs run the recipes of `just verify`, `just test` on Windows and macOS, `just oldest-rust` on Linux, and `just grammars` outside the gate; `just advisories` and `just semver`, which need the network, each run in a job of its own; the semver job keeps no credentials and installs the cargo-semver-checks CONTRIBUTING.md names; the justfile's `next_bump` agrees with the changelog |
| `tools/repo-check/tests/toolchain/` | the places that name each Rust version agree: the pinned one the gate builds with, `rust-version` (the oldest the crates support, which only the `oldest-rust` job installs), and the fuzz tool's nightly |
| `tools/repo-check/tests/code_map.rs` | the code maps of the shell guard, the code reader and core (`docs/design/*/code-map.md`) have a row for each module of their crate; the code reader's and core's name only source paths that exist; the launch readers never name the walk's state, and the split stage never names the rules |
| `tools/repo-check/tests/comment_style/` | no crate holds more comment sentences over 30 words (the guideline) or over 40 words than its ceiling for each, nor more doc comments whose summary is long, runs on, has no verb or is an imperative |
| `tools/repo-check/tests/doc_links.rs` | every relative link and fragment in a Markdown file resolves, and every repository path in backticks exists |
| `tools/repo-check/tests/recipe_summaries.rs` | every recipe `just --list` shows has a one-line summary that starts with a capital and ends with a full stop |
| `tools/repo-check/tests/doc_style.rs` | no page of `docs/design/`, and no top-level page (`README.md`, `CONTRIBUTING.md`, `GUIDELINES.md`, `SECURITY.md`, `docs/maintainers.md`), holds more sentences over 30 words than its ceiling |
| `tools/repo-check/tests/file_size.rs` | no Rust file is over a thousand lines |
| `tools/repo-check/tests/type_names.rs` | no type name is defined twice within one crate's `src`, but the few it lists, each with its reason |
| `tools/repo-check/tests/release_notes.rs` | every release from 0.2.0 on has its page in `docs/releases/` |
| `tools/repo-check/tests/suite_lists.rs` | every test file of a crate runs exactly once: in its `suite` binary or as a `[[test]]` of its own |

Some names are read by other files:

- `just no-inline` runs `crates/shell/tests/inline_off.rs` by name.
- `just everyday` and `just everyday-record` run tests of
  `crates/guards/tests/everyday_answers.rs` by name.
- `crates/guards/tests/agree/` reads every case file in the file guard's
  `tests/cases`.
- `crates/guards/tests/agree_code/` reads every case file in the code
  reader's `tests/cases`, and each `inline*` one in the shell guard's.
- Each guard's, core's and the code reader's `tests/cases.rs` holds each
  case file in its `tests/cases` to the test file of its name, which checks
  it ([CONTRIBUTING.md](../../CONTRIBUTING.md#case-files)).

## Why tree-sitter is held at 0.26

The shell guard and the code reader parse with tree-sitter. Cargo lets a
lockfile hold one version of a crate that has a `links` key, and tree-sitter's
runtime has one. So the version the guard uses is the version of every caller
that also parses with tree-sitter. A caller that holds it at 0.26 cannot take a
guard that needs 0.27.

For that reason the workspace holds tree-sitter at 0.26 and moves it only when
the callers move. The grammars depend only on `tree-sitter-language`, so any
grammar release built for the 0.26 runtime fits. The pins live in the root
`Cargo.toml`, with the reason beside them.

## Adding a guard

A new guard is a new crate. Follow these steps.

1. **Write the crate.** Make `crates/<name>` with package `milo-guards-<name>`.
   Depend on `milo-guards-core` and on the parsers it needs, using
   `workspace = true`. Add it to `members` and to `[workspace.dependencies]`
   in the root `Cargo.toml`.
2. **Name the rules.** Write one enum of rules, named `Rule`, and implement
   core's `RuleName` for it. Give it an inherent `pub const fn name(self)` (the
   trait delegates to it) and a `pub const ALL` listing every rule. Give each
   rule a wire name in `snake_case`. The name never changes once a caller uses
   it. Keep the enum exhaustive: do not mark it `#[non_exhaustive]`.
3. **Judge.** Write one public function that takes what the agent wants to do,
   plus `&Paths` when paths matter, and returns `Assessment<YourRule>`. Export
   type aliases `Assessment` and `Finding` for your rule, as the shell guard
   does, so a caller does not write the type parameter.
4. **Keep the contract.** What cannot be read is risky. Read structure, not raw
   text. Reasons are a few plain words a permission prompt can show.
5. **Test it.** Write its inputs in case files
   ([CONTRIBUTING.md](../../CONTRIBUTING.md#case-files)): its safe inputs,
   and its risky inputs each with the rule it must break.
   - A runner in its `tests/common` reads them, on the shared reading of the
     format in `tools/testkit`.
   - Core's `__testing` module (a dev-dependency with the `__testing`
     feature) checks what is made in Rust.
   - Add a test that walks `Rule::ALL`, and checks the wire names are what
     you documented.
   - Add a `robust.rs` that feeds it noise, and checks that it never panics.
6. **Add it to the front door.** In `crates/guards/Cargo.toml`:
   - add an optional dependency and a feature
     (`<name> = ["dep:milo-guards-<name>"]`);
   - add it to `default` if it should be on by default;
   - re-export it in `src/lib.rs` behind the feature:
     `pub use milo_guards_<name> as <name>;`.

   Do not name a module `core`.
7. **Write its page.** Add `docs/design/<name>.md`, and list the guard in the
   README.

The contract test finds the new crate by itself. Nothing there needs editing.
The README's example is compiled as a doctest in `crates/guards`; if it shows
the new guard, it is checked there too.
