# For maintainers

What the owner and the maintainers do: cut a release, and keep the checks
that the ruleset on `main` requires. This page also says how CI runs the
gates, and the rules behind the timing tests, semver and mutation testing.
How to build, test and submit a change is in
[CONTRIBUTING.md](../CONTRIBUTING.md).

## Contents

- [Releasing](#releasing)
- [The required checks](#the-required-checks)
- [The gates in CI](#the-gates-in-ci)
- [Timing tests](#timing-tests)
- [Advisories, semver and mutation testing](#advisories-semver-and-mutation-testing)
- [Clippy and the oldest Rust](#clippy-and-the-oldest-rust)
- [The grammar-check tool](#the-grammar-check-tool)
- [Fuzzing](#fuzzing)

## Releasing

The crates are published to crates.io together, at the one version in
`[workspace.package]`, each internal dependency naming that version beside
its path. A release is:

1. Bump `version` in `Cargo.toml` and the `version` of every
   `milo-guards-*` entry under `[workspace.dependencies]`, to the same
   number, and bring `tools/grammar-check/Cargo.lock` and
   `tools/fuzz/Cargo.lock` in step with `Cargo.lock`
   ([the command](#the-grammar-check-tool); `just verify` fails
   until they are): a new rule, a raise of `rust-version`
   or any other change to what a caller compiles against is a minor bump at
   `0.x`; a change to what a guard answers with the same API is a patch
   ([Versions](../README.md#versions)). Before choosing, check:
   - `next_bump` in the `justfile`: `minor` says a change since the last
     release breaks a caller's build, so this release is a minor bump.
   - The changelog's Unreleased section, for what `just semver` does not
     see: an addition, a raise of `rust-version` or another change to what
     a caller compiles against is a minor bump too.
   - The `--exclude` list of `just semver` in the `justfile`, if it has
     one: it names only crates not yet on crates.io. Remove a crate an
     earlier release published, so it is checked against its release.
2. Move the changelog's `Unreleased` section under the new version, with the
   date, in `CHANGELOG.md`, and empty `next_bump` in the `justfile`: the
   version now says the bump. The section keeps one line per change, in
   the groups the top of `CHANGELOG.md` names; any longer text below them
   moves to the release's page (below). What the changelog says about the answers
   that changed comes from [the everyday answers](../CONTRIBUTING.md#the-everyday-answers),
   not from memory: `git diff vPREVIOUS -- crates/guards/tests/cases/everyday_answers.cases`
   is every everyday line whose answer moved since the last release (the
   false alarms fixed, the new ones, the reasons reworded), beside the
   lines that templates added or removed since then, which are changes to
   the set and not to an answer, and `just
   everyday` gives the false-alarm share the release leaves, overall and for
   each shell.

   Write the release notes in `docs/releases/X.Y.Z.md`, beside the
   changelog: what a caller needs to upgrade, in a page, and not every
   detail. They say what to change in a caller's requirement and Rust, the
   answers that became more serious, the security fixes as what the guards
   now do (never a line or code that a guard got wrong), the limits the
   release keeps on purpose, what is new, and what is left for a later
   release; and they link the changelog's section. Below that, under
   `## Every change`, each change in full, in the same groups as the
   changelog's lines.
3. `just verify` and `just oldest-rust`, then `just package`: every crate
   packaged and built from its package, as crates.io will build it, with
   the case files left out (`exclude` in each crate's manifest). The
   release workflow builds with the pinned Rust only, and the `oldest-rust`
   job is not yet a required check, so `just oldest-rust` here is what
   keeps a release from declaring a `rust-version` it does not build with.
   Then `just semver`, which must pass: each crate against its last
   release, with the bump read from the versions, so a patch that breaks a
   caller's build fails it ([Advisories, semver and mutation testing](#advisories-semver-and-mutation-testing)). It does not see what
   breaks no build, which step 1 reads in the changelog. Run `just mutants`
   on each guard whose rules changed since the last release too, and turn
   each missed mutant into a case line, a written reason or a private
   report ([Advisories, semver and mutation testing](#advisories-semver-and-mutation-testing)).
4. Merge, tag the merge commit `vX.Y.Z` and push the tag. Only the owner
   can create a release tag. The tag is annotated, with the release's
   name as its message, and it is the only tag pushed:
   `git tag -a vX.Y.Z -m "milo-guards X.Y.Z" <merge commit>`, then
   `git push origin vX.Y.Z`. Once the crates are on crates.io, the workflow
   publishes the notes as the tag's release on GitHub (step 5); the owner
   then adds the links to the release's security advisories below them,
   once those are published, by editing that release.
5. The tag starts `.github/workflows/release.yml`, which does the rest. It
   refuses a tag that is not `v` and the version in `Cargo.toml`, a commit
   that is not one `main` took from a pull request (a commit inside the
   merged branch is refused), and a commit whose `verify` job did not pass
   on `main`; a tag pushed right after the merge waits for that job. Then
   it runs `just package`, and `just publish --no-verify`:
   `cargo publish --workspace`, which uploads the crates in dependency
   order (`core`, `code`, `shell`, `file`, `url`, `secrets`, `script`,
   `milo-guards`). It refuses a tag with no
   `docs/releases/X.Y.Z.md` before anything is published, and once every
   crate is on crates.io its `notes` job creates the tag's release on
   GitHub from that page, titled `milo-guards X.Y.Z`; a run again leaves a
   release that is already there alone. Only that job may write to the
   repository, and it holds no crates.io token. `release_notes.rs` in
   `tools/repo-check/tests` checks that every version in the changelog from
   0.2.0 on has its page.

Those checks are shell inside the workflow's steps, the one exception to
"Rust only" in [GUIDELINES.md](../GUIDELINES.md): a Rust tool would be compiled
in the job that holds the publishing token. `just verify` does not run
them, so a change to them is tried by hand against real commits and
crates.io's index, and the pull request says how.

The workflow holds no crates.io token. Each crate names this repository,
`release.yml` and the `release` environment as its trusted publisher at
crates.io, and crates.io hands the publish job a token that lasts thirty
minutes. crates.io does not look at which branch or tag ran the workflow:
the `release` environment does, and it admits `v*` tags only.

A version on crates.io cannot be replaced, and one version comes from one
commit: a release tag is pushed once and never moved. If the workflow stops
after some crates were uploaded and what stopped it is outside the
repository (a setting at crates.io or on GitHub), mend it and run the failed
`publish` job again from the run's page: it leaves out every crate that is
already on crates.io at that version and publishes the rest. If the mend
needs a commit, it is the next version, with a tag of its own; the workflow
refuses a new run for a version that is already on crates.io. When crates.io
answers that the token "is not valid for crate" one of them, that crate's
trusted publisher is missing or names another repository, workflow or
environment.

crates.io refuses a new crate from that token, and sets a trusted publisher
only on a crate that exists. So the release that adds a crate to the
workspace stops at it: publish the new crate by hand from the tagged commit
(`cargo login`, then `cargo publish -p <crate> --locked`), give it the same
trusted publisher, and run the `publish` job again for the rest. Until it
is on crates.io, `just semver` has no release to compare it with and leaves
it out (`--exclude` in the `justfile`); the first pull request after that
release removes the `--exclude`, so the crate is checked from then on.

## The required checks

For the owner: the ruleset on `main` requires two checks, `verify` and
`timing`. `timing` is added beside `verify` in its required status checks
(Settings, Rules, the `main` ruleset, "Require status checks to pass", add
the check `timing` from GitHub Actions) once the job has passed on 10 runs
on `main` in a row.

## The gates in CI

What each recipe of `just verify` runs, beyond the table in
[The gates](../CONTRIBUTING.md#the-gates):

- `just features`: `cargo hack check --workspace --feature-powerset
  --no-dev-deps`, without the internal `__testing`, so neither the default
  build nor any other combination breaks.
- `just coverage`: every test with `--all-features --locked`, and
  `--fail-under-lines` at the floor in the `justfile`. Raise the floor as
  coverage lands; never lower it to pass.
- `just doc-test`: `cargo test --doc --workspace --all-features --locked`.
  Coverage does not run doctests.
- `just doc`: rustdoc with `--all-features --no-deps --locked`.
- `just no-inline`: `--all-features` never builds the shell guard without
  `inline`, so this recipe does. Its test, `tests/inline_off.rs`, holds
  every inline line to `unknown`.
- `just deny`: `cargo deny check bans licenses sources`, for the
  workspace's lockfile and the fuzz tool's ([Fuzzing](#fuzzing)).

The code is compiled by clippy's check pass, by the one instrumented build
every unit and integration test but the timing tests runs from, and by one
optimized build of the timing tests alone; the doctests and rustdoc build what
they need on top, and the shell guard is built once more without its `inline`
feature (`just no-inline`).

CI runs the gate in two jobs. The `verify` job runs every recipe of `just
verify` but `just timing`, in the same order: it reads no clock, so it gives the same
answer on any machine. The ruleset on `main` requires it: a pull request
whose `verify` job is red, or has not finished, cannot merge. The `timing`
job runs `just timing` alone, and it is required too: a guard that hangs on
a crafted line is a vulnerability ([SECURITY.md](../SECURITY.md)), so a red
`timing` run is a change that cannot merge, as a red `verify` run is. Each
timed row prints how near it came to its bound (`timing: 41.0% <the row>`),
and `just timing` shows it for a test that passes too, so the job's log
holds every row's margin on the runner: a row past half of its bound there
is held to how its time grows or to a count of work, not given a wider
bound (below). Locally, `just verify` still runs both. Those two jobs run
on Linux (x86_64).

The `test` job runs `just test` on Windows and on macOS, with the pinned
Rust and without coverage: `windows-latest` (x86_64, MSVC) and
`macos-latest` (arm64), one job for each, and one failing does not stop
the other. The crates have no platform code of their own, but the grammars
are C, built by each system's compiler, and a caller on Windows or a Mac
builds them there; this job builds and tests them there first. `just test`
reads no clock (a debug build ignores the timing tests), so a slow runner
cannot fail it. It is advisory for now: the ruleset on `main` does not
require it, and a red run is a time to look, not a change that cannot
merge. Once it has passed on `main` steadily and its time on these runners
is known, its two checks, `test (windows-latest)` and `test (macos-latest)`,
are added to the ruleset's required checks beside `verify`. Then the
systems are pinned to the runner labels of that day's images (such as
`windows-2025` and `macos-26`), and the checks' names with them: a
`-latest` label moves to a new system without a commit here, and a
required check should not.
The `oldest-rust` job runs `just oldest-rust` on Linux, with the oldest Rust
the crates support (in [Toolchain details](../CONTRIBUTING.md#toolchain-details)) where every other job uses the pinned one. It is
advisory for now: the ruleset on `main` does not require it, and a red run
is a time to look, not a change that cannot merge. It is to become a
required check: once it has passed on `main` steadily, its check,
`oldest-rust`, is added to the ruleset's required checks beside `verify`.
Until then nothing keeps a red run from merging or from being released
(the release workflow builds with the pinned Rust only), so a release runs
`just oldest-rust` by hand ([Releasing](#releasing)).
`tools/repo-check/tests/ci_jobs/` holds each job to its recipes: `verify` to
every recipe of `just verify` but `timing`, `timing` to `just timing`,
`test` to `just test` alone, on those two systems, `oldest-rust` to
`just oldest-rust` alone, on Linux, `grammars` to `just grammars
--require bash --entries` alone, and `advisories`, `semver` and `typos` each to
the recipe of its name alone, on Linux; `just verify` runs none of those
(below).

`just typos` looks for misspelt words in the prose and the code. It is not
part of `just verify` and not a required check: CI runs it in its own job,
`typos`, and a word it flags that the project means goes in `typos.toml`.

## Timing tests

`just timing` runs `cargo test --release --locked --all-features -p <crate>
--test timing -- --show-output` for each crate with a `timing` test: the
shell guard's `tests/timing/`, and the secrets guard's and the code reader's
`tests/timing.rs`. Every test that reads the clock is in one of those, and
no other test does. They compare against limits that describe an optimized
build, so they are ignored in the instrumented and debug builds
(`cfg(any(coverage, debug_assertions))`) and run there.

The recipe also runs two kinds of test that read no clock:

- The memory tests of the code reader and the shell guard (`tests/memory.rs`).
  They are ignored in the other builds too, and read the peak memory of
  their process from `/proc` on Linux. Elsewhere they pass, saying so; a
  counting allocator would need `unsafe`.
- The stack tests of the code reader, the script guard and the shell guard
  (`tests/stack.rs`, the shell guard's `tests/stack/`). They run in every
  build, and again here, where each reading runs on a thread of 1 MiB.

A timing test lives in its crate's `timing` test (`tests/timing.rs`, or the
shell guard's `tests/timing/`), and only there. It
reads the clock in an optimized build only, with
`#[cfg_attr(any(coverage, debug_assertions), ignore = "timing: ...")]`, so a
slow build or a busy machine does not fail it. A test that checks both what
the guard answers for a line and how long it takes is two tests: the answer
beside the rules it checks, run in every build, and the time in the `timing` test,
with the line made once in the crate's `tests/common` (the shell guard's
random noise in its `tests/noise`) so both read the same one. Where it
checks that a shape is read in time that grows with its length, it compares
a line of 16 KB with one of 64 KB (`assert_linear` in the shell guard's
`tests/timing/main.rs`, over `assert_linear_by` in its `tests/common`), not one
line with a fixed limit. A shape the guard reads only to a count, and stops
past it, can make the longer line the quicker one, so two lengths do not
show how it grows: `assert_linear` fails when the longer takes less than
half the time of the shorter, and such a shape is held at each of several
lengths, below and past the count, to the line four times as long taking
at most ten times as long instead (`steady_by` in the shell guard's
`tests/common`, the rows of `Stops` in its `tests/timing/`), which a
machine's speed cancels out of as well. Where it holds a line to a fixed
limit, the limit leaves room for a machine several times slower and busy
with another gate: about ten times what an optimized build takes here, and
never less than four times what it takes with another gate running beside
it. A row that comes nearer its bound, past half of it on GitHub's runner,
or that ever failed there, is not given a wider one: it is held to how its
time grows instead, or to a count of work, or made quicker. Each timed row
prints its share of its bound (`report` and `under` in the shell guard's
`tests/common`, `under` in the secrets guard's `tests/timing.rs`), and
`just timing` passes `--show-output`, so the timing job's log shows every
row's share, the ones that pass too: `grep 'timing: '` in it, sorted,
gives the rows nearest their bounds.

A shape cmd's grammar reads in quadratic time below the budget of what its
lexer is handed (`MAX_LEXED` in the shell guard's `src/unit/limits.rs`), which stops
it, is held to that count, not to the clock: its time grows with the square
of its length up to the budget, so neither two lengths nor a fixed limit
holds it honestly, and how much slower a machine reads this grammar is not
how much slower it is on the rest (cmd's statements after a `;` took about
twenty times as long on GitHub's runner as here, where rows read in linear
time took two to four times). A count of work is the same on every machine,
so such a test is no timing test: it runs in every build, in a file named by
what it checks. The shell guard's `tests/lexer_budget.rs` holds every such
shape, each with its answer pinned: `cd x; echo y > NUL; `,
`echo y > NUL; `, `echo y & `, `echo ` then `$((1<<2)); echo `,
`for %%i in (a) do `, `@`, `()` and `(echo) ` repeated. It holds the bytes
handed within `MAX_LEXED` and within a written ceiling, so a raise of the
budget fails there, and reads them through the crate's `__testing` feature,
which only its own tests turn on and which is not for callers. PowerShell's
`${` left open and nested is held there too, to the exact bytes handed at
each depth: the recoveries counted and the depth a nest is read to bound
it, far below the budget, and the runner took about thirty times as long
on it as here. The POSIX
grammar's shapes that reach the same budget stay timed until the runner
shows them out of line with the machine. The code reader holds its grammars
to a budget of the same kind (Limits in `docs/design/code.md`), and its
`tests/parse_budget.rs` holds the shapes it stops to that count, each with
its answer pinned, through the reader's own `__testing` feature. A timed table names every row that
is over its bound before it fails, so one run on the runner shows them all.

## Advisories, semver and mutation testing

`just advisories` is not part of `just verify`. It checks the RustSec database
(`cargo deny check advisories`, for the workspace's lockfile and the fuzz
tool's), which needs the network and changes without a
commit, so CI runs it as its own job and a failure there is not a code
failure. Run it when you add or update a dependency.

`just semver` is not part of `just verify` either: it needs the network.
cargo-semver-checks builds the rustdoc JSON of each crate here and of its
last release on crates.io, and fails on a change that breaks a caller's
build (an item removed or renamed, a signature changed, a variant added to
an exhaustive enum, which a new rule is) when the next release is not a
minor bump. It takes about two minutes from a cold build. Between releases
`Cargo.toml` still holds the last release's version, so the versions cannot
say whether a minor bump is due; `next_bump` in the `justfile` says whether
a change since the last release breaks a caller's build. Empty, none does,
and the check allows a compatible release only (0.1.4 to 0.1.5); `minor`,
one does, and it allows any change (0.1 to 0.2, which cargo-semver-checks
calls major at `0.x`, as Cargo does). It is not the bump the next release
makes: an addition makes that a minor one too, and leaves `next_bump`
empty, so the Unreleased section can already call the next release a minor
while it is. The pull request whose change breaks a caller's build sets it
to `minor`, and says so in the Unreleased section of `CHANGELOG.md`. It
stays `minor` until the release, whose commit empties it, since the version
it bumps to then says the bump ([Releasing](#releasing)).
`tools/repo-check/tests/ci_jobs/` fails when it is `minor` and the Unreleased section is empty, as it is in
that commit. That check is one-sided: `minor` set beside entries that break
nothing passes it, and keeps the job green for the rest of the cycle. That
is accepted: the release's own run of the recipe, read from the versions,
still checks the bump it makes.

CI's `semver` job runs `just semver` on every pull request and push to
`main`. It is advisory: the ruleset on `main` does not require it, and a
release runs the recipe by hand, where it must pass (`release.yml` does
not run it). Read a red run on a pull request as: this change breaks a
caller's build, and no change before it since the last release did. If the
change is meant, set `next_bump` and write it in the changelog in the same
pull request, and the job passes; if not, change it so it breaks nothing.
Once `next_bump` is `minor`, no change needs a bigger bump at `0.x`, so the
job passes on every pull request until the release, which checks the bump
it makes. The job is read against `next_bump` rather than the versions
alone because between releases the versions are the same, and every pull
request after the first change that breaks a build would be red for a
change that is not its own.

What breaks no build passes it, and is judged by hand, in the changelog
([Versions](../README.md#versions)): an addition (a new type, function,
feature or crate, a field of a `#[non_exhaustive]` struct such as `Paths`),
which is a minor bump; a raise of `rust-version`, a minor bump too; a
change of a rule's wire name, which never happens once a caller uses it
([GUIDELINES.md](../GUIDELINES.md)); and a change of what a guard answers,
which is a patch. A crate that is not on crates.io yet has no release to
compare with, so the recipe leaves it out (`--exclude`) until the release
that publishes it; today every crate is on crates.io and none is left out.

CI's `semver` job installs the same cargo-semver-checks, and
`tools/repo-check/tests/ci_jobs/` fails when the two differ. It reads the rustdoc JSON of the pinned Rust,
whose format changes with Rust's releases: when a bump of the pinned Rust
makes it fail to read that JSON (it says which format it reads), bump it
here and in the job together.

`just mutants <crate>` is not part of `just verify`, nor of CI. The
coverage floor counts a line that runs, but a line that runs is not a line
a test checks. cargo-mutants changes one place in the crate's code at a
time (a `==` made `!=`, a `&&` made `||`, a match arm deleted, a function
made to return a default), builds it, and runs the crate's tests: a change
no test fails on is a missed mutant, a branch no case would catch going
wrong. Run it by hand, one crate at a time, before a release and when a
guard's rules change; a run of a crate's files that changed
(`just mutants milo-guards-shell --file crates/shell/src/shell_startup.rs`) or
of a diff (`--in-diff`) is quicker. `crate` is a package's name, and the
recipe refuses any other (cargo-mutants alone would test nothing and
pass). It runs four jobs at once (`just jobs=2 mutants <crate>`, or
`--jobs 2` among the flags, for fewer) and puts its report in
`mutants.out` (`--output DIR` for another folder), whose `missed.txt` lists
what it found. The URL guard's 183 mutants take about two minutes here at
four jobs, and three to four minutes at two or three on a machine busy with
other builds; the file guard has 57, the script guard 341, the secrets
guard about 900, core 1,100, the code reader 1,900 and the shell guard
18,000, each of which runs its whole test suite: many hours, so the shell
guard is run by the files that changed.

A missed mutant becomes one of three things. A case line, in the case file
of what it checks: the input on which the changed code answers wrong, with
the answer it must get (long input, as a name at a length limit, in the
Rust test beside the others of its kind). A written reason, when no input a
caller gives can tell it from the code as written: an entry in
`exclude_re` in `.cargo/mutants.toml` that says which inputs would, so the
next run does not report it again. Or a private report, when it shows a
line the guard judges safe and should not: that is a vulnerability, so
report it as [SECURITY.md](../SECURITY.md) says, and write no case or reason
for it in the open before the fix.

## Clippy and the oldest Rust

Clippy reads `rust-version`, and in `just lint` its `incompatible_msrv`
lint fails on a standard library API newer than it, in the library and, with
`check-incompatible-msrv-in-tests` in `clippy.toml`, in the tests too. It
does not see a language feature newer than it (an `if let` guard on a
`match` arm, stable since 1.95, passed it with `rust-version` at 1.90), nor
a dependency whose own `rust-version` is higher: a build with that Rust
does, which is why `just oldest-rust` needs a second compiler and is not
part of the gate.

This is a library and ships no binary, so there is no notices file here. The
third-party notices travel with the binaries of the programs that use it.

## The grammar-check tool

What `just grammars` compares, and what to do with a difference, is in
[CONTRIBUTING.md](../CONTRIBUTING.md#the-grammars-beside-the-real-shells).
This section is how the tool keeps bash from running anything, and how it
is built.

It never runs a line. bash parses each with `-n`, its startup files and the
environment it is started from kept out, in a room of empty folders, its
input closed, with a time limit and a cap on what it prints, and the run
stops at once if a folder of the room stops being empty, a program it left
holds its output open, or bash prints anything. The recipe runs the tool's
tests first, which show each of those on canary lines and plain programs
(`tools/grammar-check/tests/`), and runs it only when they pass. On macOS the
recipe runs the tests and the tool under `sandbox-exec` too, through cargo's
runner, with the profile the tool writes to
`target/grammar-check/sandbox.sb` (`--sandbox-profile`): no network, no read
under `/Users` but of the checkout, wherever it is, and no write but to the
temporary folder, where the rooms are, and `/dev`. Run any other way on
macOS (`cargo run --manifest-path tools/grammar-check/Cargo.toml`), the tool
starts no shell while it can read `/Users`, unless it is given
`--unsandboxed`, which the recipe never gives. On Linux there is no such
sandbox: the layers of the room and `-n` are all there is, which is why CI
runs it on a runner that is thrown away after the job.

The tool is a package of its own, in `tools/grammar-check`, which the
workspace excludes: it starts processes, which no crate under `crates/` may,
and it is never published, so no gate of the workspace builds it and
`just package`, `just publish` and the release workflow never see it. The
recipe formats, lints, tests and runs it. `just oldest-rust` does not build
it: it is not published, so no caller compiles it with an older Rust. Its
`rust-version` and `edition` are the workspace's (`tools/repo-check/tests/contract/` holds them),
so clippy's `incompatible_msrv` holds its code, tests included, to the
oldest Rust as it holds the crates'. Its `Cargo.lock` is its own, and
`tools/repo-check/tests/contract/` holds every package in it to `Cargo.lock`,
at the same version and from the same source, and the recipe builds it
`--locked`, so it builds what the gates build and `just advisories` audits; after a change to `Cargo.lock` (a new
dependency, an update, a release's version bump), bring it in step with

```sh
cp Cargo.lock tools/grammar-check/Cargo.lock
cargo metadata --manifest-path tools/grammar-check/Cargo.toml --format-version 1 > /dev/null
```

which keeps every version and leaves out what the tool does not use. The
same two commands, with `tools/fuzz`, bring the fuzz tool's in step; cargo
puts its fuzzing harness back, which `Cargo.lock` does not hold.

## Fuzzing

Each entry point of the guards has a fuzz target in `tools/fuzz`: the shell
guard's `judge`, `effect`, `explain` and `effect_paths` for each shell
(`shell_posix`, `shell_powershell`, `shell_cmd`), the file guard (`file`),
the URL guard's `judge` and `judge_address` (`url`, `url_address`), the
secrets guard (`secrets`), the code reader's `read`, `understand` and
`Budget` (`code`) and the script guard (`script`). Each holds the promises
true of any input, written once in `crates/guards/tests/common/promises.rs`
(its module documentation lists them): it returns, inside the limits; the
same input gives the same answer twice; a line `judge` calls unreadable
is never safe and never reads-only; `judge`, `effect`, `explain` and
`effect_paths` agree; a secrets finding never holds the value and its
spans are inside the text; and each guard's own, as its `robust` test
holds them. An input's first byte picks the machine it is judged on (and
the access or the language), and the rest is the text. A target starts
from the text of every case of its guard, each on the test machine nearest
the one its case names: the case files are its seeds.

The gate holds the same promises: `crates/guards/tests/promises.rs` runs
the same functions, with no fuzzer and no nightly, on the case lines changed
at random by a seeded generator, 300 inputs for each target (a few seconds
in all). The fuzz targets go further, after coverage into the rarer
branches, which a seeded generator never does, so they run outside the
gate:

```sh
just fuzz shell_posix 300         # a target, for 300 seconds (the default)
just fuzz code 600 --keep-going   # the whole time, past what it finds
```

`just fuzz` needs a nightly Rust, the one `tools/fuzz/rust-toolchain.toml`
names by its date, and cargo-fuzz; install them once:

```sh
rustup toolchain install nightly-2026-11-10 --profile minimal
cargo install --locked cargo-fuzz
```

The recipe formats, lints and tests the tool with the pinned Rust, then its
runner writes the seeds of the target to `target/fuzz/seeds/<target>`,
builds the target with cargo-fuzz and that nightly (it names it to the
cargo-fuzz it starts: the workspace never builds with it), and runs it under
libFuzzer, each input held to five seconds and 2 GB (`-timeout=5`,
`-rss_limit_mb=2048`), with what it learns in `target/fuzz/corpus/<target>`.
It never runs an input in a shell or an interpreter: a target only calls the
guards' functions. `--out DIR` puts those folders elsewhere.

What a run finds, an input that breaks a promise, a hang, a crash or a run
out of memory, is a security report: it goes through
[SECURITY.md](../SECURITY.md), never into an issue, a pull request, a case file
or a commit message, until the fix is public. libFuzzer prints the input it
found, and the panic names it, so the runner prints none of what libFuzzer
prints: it keeps it in a log, `target/fuzz/found/<target>/log.txt`, beside
the input, and says only that it found something and where it kept it, and
fails. `--private` prints the log too, on a machine of your own. Once the
fix is public, the input that broke the promise becomes a case line, with
the answer it must get, in the case file of what it checks
([Case files](../CONTRIBUTING.md#case-files)).

CI runs every target for five minutes, once a week and when started by hand,
in `.github/workflows/fuzz.yml`: one job for each target (`fuzz (<target>)`),
none a required check, and never on a push or a pull request. A job that
finds something fails, and its last step keeps that target's `found` folder,
the inputs and the log, as an artifact of the run, `found-<target>`, for
three days; nothing of it is in the job's log. Anyone who can read the
repository can download an artifact: a maintainer downloads it, reports what
it holds as [SECURITY.md](../SECURITY.md) says, and deletes it from the run.
`tools/repo-check/tests/ci_jobs/` holds the job to `just fuzz` alone, for
every target `tools/fuzz/Cargo.toml` names, with its one `if:` on that last
step, and `tools/repo-check/tests/toolchain/` holds the nightly it installs to the one
`tools/fuzz/rust-toolchain.toml` names, by its date.

The tool is a package of its own, which the workspace excludes, as
`tools/grammar-check` is: never published, built by no gate, with the
workspace's lints, edition and `rust-version`, and a lockfile of its own
that `tools/repo-check/tests/contract/` holds to `Cargo.lock`, but for the fuzzing harness
(`libfuzzer-sys`, under the NCSA licence of LLVM's libFuzzer, which
`deny.toml` allows for it alone, and what it alone builds on). Its one file
that starts a process is `src/run.rs`, which starts cargo-fuzz. Move its
nightly to a newer date by hand, in `rust-toolchain.toml` and the fuzz
workflow together.
