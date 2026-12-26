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
`[workspace.package]`. Each internal dependency names that version beside
its path. A release is five steps.

1. Bump the version.
   - Bump `version` in `Cargo.toml`, and the `version` of every
     `milo-guards-*` entry under `[workspace.dependencies]`, to the same
     number.
   - Bring `tools/grammar-check/Cargo.lock` and `tools/fuzz/Cargo.lock` in
     step with `Cargo.lock` ([the command](#the-grammar-check-tool)).
     `just verify` fails until they are.

   Pick the bump by what changed ([Versions](../README.md#versions)):
   - A new rule, a raise of `rust-version`, or any other change to what a
     caller compiles against is a minor bump at `0.x`.
   - A change to what a guard answers, with the same API, is a patch.

   Before choosing, check:
   - `next_bump` in the `justfile`: `minor` says a change since the last
     release breaks a caller's build, so this release is a minor bump.
   - The changelog's Unreleased section, for what `just semver` does not
     see. An addition, a raise of `rust-version` or another change to what
     a caller compiles against is a minor bump too.
   - The `--exclude` list of `just semver` in the `justfile`, if it has
     one: it names only crates not yet on crates.io. Remove a crate an
     earlier release published, so it is checked against its release.
2. Write the changelog and the release notes.
   - Move the changelog's `Unreleased` section under the new version, with
     the date, in `CHANGELOG.md`.
   - Empty `next_bump` in the `justfile`: the version now says the bump.
   - The section keeps one line per change, in the groups the top of
     `CHANGELOG.md` names. Any longer text below them moves to the
     release's page (below).

   What the changelog says about changed answers comes from
   [the everyday answers](../CONTRIBUTING.md#the-everyday-answers), not
   from memory:
   - `git diff vPREVIOUS -- crates/guards/tests/cases/everyday_answers.cases`
     shows every everyday line whose answer moved since the last release.
     The diff shows the false alarms fixed, the new ones, and the reasons reworded.
   - The same diff shows lines that templates added or removed since then.
     Those are changes to the set, not to an answer.
   - `just everyday` gives the false-alarm share the release leaves,
     overall and for each shell.

   Write the release notes in `docs/releases/X.Y.Z.md`, beside the
   changelog. They are what a caller needs to upgrade, in a page, and not
   every detail. They say:
   - what to change in a caller's requirement and Rust;
   - the answers that became more serious;
   - the security fixes, as what the guards now do (never a line or code
     that a guard got wrong);
   - the limits the release keeps on purpose;
   - what is new, and what is left for a later release.

   They link the changelog's section. Below that, under `## Every change`,
   comes each change in full, in the same groups as the changelog's lines.
3. Run the checks.
   - Run `just verify` and `just oldest-rust`.
   - Then run `just package`. It packages every crate and builds it from
     its package, as crates.io will build it. The case files are left out
     (`exclude` in each crate's manifest).
   - The release workflow builds with the pinned Rust only. The
     `oldest-rust` job is not yet a required check. So `just oldest-rust`
     here keeps a release from declaring a `rust-version` it does not build
     with.
   - Then run `just semver`, which must pass. It checks each crate against
     its last release, with the bump read from the versions. So a patch
     that breaks a caller's build fails it
     ([Advisories, semver and mutation testing](#advisories-semver-and-mutation-testing)).
     It does not see what breaks no build, which step 1 reads in the
     changelog.
   - Run `just mutants` on each guard whose rules changed since the last
     release. Turn each missed mutant into a case line, a written reason or
     a private report
     ([Advisories, semver and mutation testing](#advisories-semver-and-mutation-testing)).
4. Merge, tag the merge commit `vX.Y.Z` and push the tag.
   - Only the owner can create a release tag.
   - The tag is annotated, with the release's name as its message. It is
     the only tag pushed: `git tag -a vX.Y.Z -m "milo-guards X.Y.Z" <merge commit>`,
     then `git push origin vX.Y.Z`.
   - Once the crates are on crates.io, the workflow publishes the notes as
     the tag's release on GitHub (step 5).
   - The owner then adds the links to the release's security advisories
     below the notes, once those are published, by editing that release.
5. The tag starts `.github/workflows/release.yml`, which does the rest.
   - It refuses a tag that is not `v` and the version in `Cargo.toml`.
   - It refuses a commit that is not one `main` took from a pull request.
     A commit inside the merged branch is refused.
   - It refuses a commit whose `verify` job did not pass on `main`. A tag
     pushed right after the merge waits for that job.
   - It refuses a tag with no `docs/releases/X.Y.Z.md`, before anything is
     published.
   - Then it runs `just package`, and `just publish --no-verify`. The publish is
     `cargo publish --workspace`, which uploads the crates in dependency
     order: `core`, `code`, `shell`, `file`, `url`, `secrets`, `script`,
     `milo-guards`.
   - Once every crate is on crates.io, its `notes` job creates the tag's
     release on GitHub from that page, titled `milo-guards X.Y.Z`. A second
     run leaves a release that is already there alone.
   - Only that job may write to the repository, and it holds no crates.io
     token.

   `release_notes.rs` in `tools/repo-check/tests` checks that every version
   in the changelog from 0.2.0 on has its page.

Those checks are shell inside the workflow's steps. They are one of the
exceptions to "Rust only" in [GUIDELINES.md](../GUIDELINES.md). A Rust tool
would be compiled in the job that holds the publishing token. `just verify`
does not run them. So a change to them is tried by hand against real
commits and crates.io's index, and the pull request says how.

The workflow holds no crates.io token. Each crate names a trusted publisher
at crates.io: this repository, `release.yml` and the `release` environment.
In return, crates.io hands the publish job a token that lasts thirty
minutes. It does not look at which branch or tag ran the workflow. The
`release` environment does, and it admits `v*` tags only.

A version on crates.io cannot be replaced, and one version comes from one
commit. So a release tag is pushed once and never moved. The workflow may
stop after some crates were uploaded:
- If what stopped it is outside the repository (a setting at crates.io or
  on GitHub), mend it. Then run the failed `publish` job again from the
  run's page. It leaves out every crate already on crates.io at that
  version, and publishes the rest.
- If the mend needs a commit, it is the next version, with a tag of its
  own. The workflow refuses a new run for a version already on crates.io.
- When crates.io answers that the token "is not valid for crate" one of
  them, that crate's trusted publisher is missing. Or it names another
  repository, workflow or environment.

crates.io refuses a new crate from that token. It sets a trusted publisher
only on a crate that exists. So the release that adds a crate to the
workspace stops at it. Then:
1. Publish the new crate by hand from the tagged commit (`cargo login`,
   then `cargo publish -p <crate> --locked`).
2. Give it the same trusted publisher.
3. Run the `publish` job again for the rest.

Until the crate is on crates.io, `just semver` has no release to compare it
with. So it leaves the crate out (`--exclude` in the `justfile`). The first
pull request after that release removes the `--exclude`, so the crate is
checked from then on.

## The required checks

For the owner: the ruleset on `main` requires two checks, `verify` and
`timing`. The `timing` check is added beside `verify` in its required status checks
once the job has passed on 10 runs on `main` in a row. To add it: Settings,
Rules, the `main` ruleset, "Require status checks to pass", then add the
check `timing` from GitHub Actions.

## The gates in CI

What each recipe of `just verify` runs, beyond the table in
[The gates](../CONTRIBUTING.md#the-gates):

- `just features`:
  `cargo hack check --workspace --feature-powerset --no-dev-deps`, without the
  internal `__testing`, so neither the default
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

The code is compiled three times:
- by clippy's check pass;
- by one instrumented build, which every unit and integration test but the
  timing tests runs from;
- by one optimized build of the timing tests alone.

The doctests and rustdoc build what they need on top. The shell guard is
built once more without its `inline` feature (`just no-inline`).

CI runs the gate in two jobs, both on Linux (x86_64). Locally, `just verify`
still runs both.

- The `verify` job runs every recipe of `just verify` but `just timing`, in
  the same order. It reads no clock, so it gives the same answer on any
  machine. The ruleset on `main` requires it. A pull request whose `verify`
  job is red, or has not finished, cannot merge.
- The `timing` job runs `just timing` alone, and it is required too. A
  guard that hangs on a crafted line is a vulnerability
  ([SECURITY.md](../SECURITY.md)). So a red `timing` run is a change that
  cannot merge, as a red `verify` run is.

Each timed row prints how near it came to its bound (`timing: 41.0% <the row>`).
`just timing` shows it for a test that passes too. So the job's log holds
every row's margin on the runner. A row past half of its bound there is
held to how its time grows, or to a count of work. It is not given a wider
bound (below).

The `test` job runs `just test` on Windows and on macOS. It uses the pinned
Rust and no coverage.
- There is one job for each system: `windows-latest` (x86_64, MSVC) and
  `macos-latest` (arm64). One failing does not stop the other.
- The crates have no platform code of their own. But the grammars are C,
  built by each system's compiler, and a caller on Windows or a Mac builds
  them there. This job builds and tests them there first.
- `just test` reads no clock (a debug build ignores the timing tests). So a
  slow runner cannot fail it.
- It is advisory for now: the ruleset on `main` does not require it. A red
  run is a time to look, not a change that cannot merge.

GitHub cancels a Mac job after 15 minutes in the queue with no free machine.
The workflow `.github/workflows/restart-mac.yml` then restarts that job alone,
at most four times a run, unless a newer run of the branch exists.

Once the `test` job has passed on `main` steadily, and its time on these
runners is known, it becomes required:
1. Its two checks, `test (windows-latest)` and `test (macos-latest)`, are
   added to the ruleset's required checks beside `verify`.
2. Then the systems are pinned to the runner labels of that day's images,
   such as `windows-2025` and `macos-26`. The checks' names change with
   them. A `-latest` label moves to a new system without a commit here, and
   a required check should not.

The `oldest-rust` job runs `just oldest-rust` on Linux. It uses the oldest
Rust the crates support (in
[Toolchain details](../CONTRIBUTING.md#toolchain-details)), where every
other job uses the pinned one.
- It is advisory for now: the ruleset on `main` does not require it. A red
  run is a time to look, not a change that cannot merge.
- It is to become a required check. Once it has passed on `main` steadily,
  its check, `oldest-rust`, is added to the ruleset's required checks
  beside `verify`.
- Until then nothing keeps a red run from merging or from being released.
  The release workflow builds with the pinned Rust only. So a release runs
  `just oldest-rust` by hand ([Releasing](#releasing)).

`tools/repo-check/tests/ci_jobs/` holds each job to its recipes:
- `verify` to every recipe of `just verify` but `timing`;
- `timing` to `just timing`;
- `test` to `just test` alone, on those two systems;
- `oldest-rust` to `just oldest-rust` alone, on Linux;
- `grammars` to `just grammars --require bash --entries` alone;
- `advisories`, `semver` and `typos` each to the recipe of its name alone,
  on Linux.

`just verify` runs none of the last four jobs' recipes (below).

`just typos` looks for misspelt words in the prose and the code. It is not
part of `just verify` and not a required check. CI runs it in its own job,
`typos`. A word it flags that the project means goes in `typos.toml`.

## Timing tests

`just timing` runs one command for each crate with a `timing` test:
`cargo test --release --locked --all-features -p <crate> --test timing -- --show-output`.
Those tests are the shell guard's `tests/timing/`, and the secrets guard's
and the code reader's `tests/timing.rs`. Every test that reads the clock is
in one of those, and no other test does. They compare against limits that
describe an optimized build. So they are ignored in the instrumented and
debug builds (`cfg(any(coverage, debug_assertions))`) and run there.

The recipe also runs two kinds of test that read no clock:

- The memory tests of the code reader and the shell guard (`tests/memory.rs`).
  They are ignored in the other builds too, and read the peak memory of
  their process from `/proc` on Linux. Elsewhere they pass, saying so; a
  counting allocator would need `unsafe`.
- The stack tests of the code reader, the script guard and the shell guard
  (`tests/stack.rs`, the shell guard's `tests/stack/`). They run in every
  build, and again here, where each reading runs on a thread of 1 MiB.

A timing test lives in its crate's `timing` test (`tests/timing.rs`, or the
shell guard's `tests/timing/`), and only there. It reads the clock in an
optimized build only, with
`#[cfg_attr(any(coverage, debug_assertions), ignore = "timing: ...")]`. So a
slow build or a busy machine does not fail it.

A test may check both what the guard answers for a line and how long it
takes. Then it is two tests:
- the answer, beside the rules it checks, run in every build;
- the time, in the `timing` test.

The line is made once in the crate's `tests/common`, so both read the same
one. The shell guard's random noise is made in its `tests/noise`.

A timing test holds a shape in one of three ways.

- **Linear time.** It checks that a shape is read in time that grows with
  its length. It compares a line of 16 KB with one of 64 KB, not one line
  with a fixed limit. This is `assert_linear` in the shell guard's
  `tests/timing/main.rs`, over `assert_linear_by` in its `tests/common`.
- **Steady past a count.** Some shapes the guard reads only to a count, and
  stops past it. Then the longer line can be the quicker one, so two
  lengths do not show how it grows. The check `assert_linear` fails when the longer
  takes less than half the time of the shorter. So such a shape is held at
  each of several lengths, below and past the count. At each, the line four
  times as long takes at most ten times as long. A machine's speed cancels
  out of this too. This is `steady_by` in the shell guard's `tests/common`,
  and the rows of `Stops` in its `tests/timing/`.
- **A fixed limit.** The limit leaves room for a machine several times
  slower and busy with another gate. It is about ten times what an
  optimized build takes here. It is never less than four times what it
  takes with another gate running beside it.

A row may come nearer its bound: past half of it on GitHub's runner, or
failed there once. Such a row is not given a wider bound. It is held to how
its time grows instead, or to a count of work, or made quicker.

Each timed row prints its share of its bound. The printing is done by `report` and `under`
in the shell guard's `tests/common`, and `under` in the secrets guard's
`tests/timing.rs`. `just timing` passes `--show-output`. So the timing
job's log shows every row's share, the ones that pass too. Run
`grep 'timing: '` on it and sort the result to find the rows nearest their
bounds.

Some shapes are held to a count of work, not to the clock. cmd's grammar
reads some shapes in quadratic time, below the budget of what its lexer is
handed. That budget is `MAX_LEXED` in the shell guard's
`src/unit/limits.rs`, and it stops them. Such a shape is held to that
count, for two reasons:
- Its time grows with the square of its length up to the budget. So
  neither two lengths nor a fixed limit holds it honestly.
- How much slower a machine reads this grammar is not how much slower it is
  on the rest. For example, cmd's statements after a `;` took about twenty times as long
  on GitHub's runner as here. Rows read in linear time took two to four
  times as long.

A count of work is the same on every machine. So such a test is no timing
test: it runs in every build, in a file named by what it checks.

The shell guard's `tests/lexer_budget.rs` holds every such shape, each with
its answer pinned. Each of these is repeated:
- `cd x; echo y > NUL; `
- `echo y > NUL; `
- `echo y & `
- `echo ` then `$((1<<2)); echo `
- `for %%i in (a) do `
- `@`
- `()`
- `(echo) `

The test holds the bytes handed within `MAX_LEXED`, and within a written
ceiling, so a raise of the budget fails there. It reads them through the
crate's `__testing` feature. Only the crate's own tests turn that feature
on, and it is not for callers.

PowerShell's `${`, left open and nested, is held there too. It is held to
the exact bytes handed at each depth. The recoveries counted, and the depth
a nest is read to, bound it far below the budget. The runner took about
thirty times as long on it as here.

The POSIX grammar's shapes that reach the same budget stay timed. They stay
so until the runner shows them out of line with the machine.

The code reader holds its grammars to a budget of the same kind (Limits in
`docs/design/code.md`). Its `tests/parse_budget.rs` holds the shapes it
stops to that count, each with its answer pinned. It reads them through the
reader's own `__testing` feature.

A timed table names every row that is over its bound before it fails. So
one run on the runner shows them all.

## Advisories, semver and mutation testing

`just advisories` is not part of `just verify`. It checks the RustSec
database (`cargo deny check advisories`), for the workspace's lockfile and
the fuzz tool's. That needs the network, and the database changes without a
commit. So CI runs it as its own job, and a failure there is not a code
failure. Run it when you add or update a dependency.

`just semver` is not part of `just verify` either: it needs the network.
cargo-semver-checks builds the rustdoc JSON of each crate here, and of its
last release on crates.io. It fails on a change that breaks a caller's
build when the next release is not a minor bump. Such a change is:
- an item removed or renamed;
- a signature changed;
- a variant added to an exhaustive enum, which a new rule is.

It takes about two minutes from a cold build.

Between releases `Cargo.toml` still holds the last release's version. So
the versions cannot say whether a minor bump is due. `next_bump` in the
`justfile` says whether a change since the last release breaks a caller's
build:
- Empty: none does. The check allows a compatible release only (0.1.4 to
  0.1.5).
- `minor`: one does. The check allows any change (0.1 to 0.2).
  cargo-semver-checks calls that major at `0.x`, as Cargo does.

`next_bump` is not the bump the next release makes. An addition makes that
a minor one too, but leaves `next_bump` empty. The Unreleased section can
already call the next release a minor while `next_bump` is empty.

The pull request whose change breaks a caller's build sets `next_bump` to
`minor`. It says so in the Unreleased section of `CHANGELOG.md`. It stays
`minor` until the release. The release's commit empties it, since the
version it bumps to then says the bump ([Releasing](#releasing)).

`tools/repo-check/tests/ci_jobs/` fails when `next_bump` is `minor` and the
Unreleased section is empty, as it is in that commit. That check is
one-sided. `minor` set beside entries that break nothing passes it, and
keeps the job green for the rest of the cycle. The gap is accepted: the
release's own run of the recipe, read from the versions, still checks the
bump it makes.

CI's `semver` job runs `just semver` on every pull request and push to
`main`. It is advisory: the ruleset on `main` does not require it. A
release runs the recipe by hand, where it must pass (`release.yml` does not
run it).

Read a red run on a pull request as: this change breaks a caller's build,
and no change before it since the last release did.
- If the change is meant, set `next_bump` and write it in the changelog in
  the same pull request, and the job passes.
- If not, change it so it breaks nothing.

Once `next_bump` is `minor`, no change needs a bigger bump at `0.x`. So the
job passes on every pull request until the release, which checks the bump
it makes. The job is read against `next_bump`, not the versions alone.
Between releases the versions are the same. So without it, every pull
request after the first breaking change would be red for a change not its
own.

What breaks no build passes the job. It is judged by hand, in the
changelog ([Versions](../README.md#versions)):
- An addition is a minor bump. An addition is a new type, function, feature or
  crate, or a field of a `#[non_exhaustive]` struct such as `Paths`.
- A raise of `rust-version` is a minor bump too.
- A change of a rule's wire name never happens once a caller uses it
  ([GUIDELINES.md](../GUIDELINES.md)).
- A change of what a guard answers is a patch.

A crate not yet on crates.io has no release to compare with. So the recipe
leaves it out (`--exclude`) until the release that publishes it. Today
every crate is on crates.io and none is left out.

CI's `semver` job installs the same cargo-semver-checks.
`tools/repo-check/tests/ci_jobs/` fails when the two differ. It reads the
rustdoc JSON of the pinned Rust, whose format changes with Rust's releases.
A bump of the pinned Rust may make it fail to read that JSON (it says which
format it reads). Then bump it here and in the job together.

`just mutants <crate>` is not part of `just verify`, nor of CI. The
coverage floor counts a line that runs. But a line that runs is not a line
a test checks.

cargo-mutants changes one place in the crate's code at a time, builds it,
and runs the crate's tests. A change is, for example:
- a `==` made `!=`;
- a `&&` made `||`;
- a match arm deleted;
- a function made to return a default.

A change no test fails on is a missed mutant: a branch no case would catch
going wrong.

How to run it:
- Run it by hand, one crate at a time, before a release and when a guard's
  rules change.
- A run of a crate's files that changed is quicker
  (`just mutants milo-guards-shell --file crates/shell/src/shell_startup.rs`).
  So is a run of a diff (`--in-diff`).
- `crate` is a package's name, and the recipe refuses any other.
  cargo-mutants alone would test nothing and pass.
- It runs four jobs at once. For fewer, use `just jobs=2 mutants <crate>`,
  or `--jobs 2` among the flags.
- It puts its report in `mutants.out` (`--output DIR` for another folder).
  Its `missed.txt` lists what it found.

Each mutant runs the crate's whole test suite, so a run is slow:
- The URL guard's 183 mutants take about two minutes here at four jobs.
  They take three to four minutes at two or three jobs on a machine busy
  with other builds.
- The file guard has 57, the script guard 341, and the secrets guard about
  900.
- Core has 1,100, the code reader 1,900 and the shell guard 18,000. The total is
  many hours, so the shell guard is run by the files that changed.

A missed mutant becomes one of three things.
- A case line, in the case file of what it checks. It is the input on which
  the changed code answers wrong, with the answer it must get. Long input,
  as a name at a length limit, goes in the Rust test beside the others of
  its kind.
- A written reason, when no input a caller gives can tell the mutant from
  the code as written. It is an entry in `exclude_re` in
  `.cargo/mutants.toml` that says which inputs would. Then the next run
  does not report it again.
- A private report, when it shows a line the guard judges safe and should
  not. Such a line is a vulnerability. Report it as [SECURITY.md](../SECURITY.md)
  says, and write no case or reason for it in the open before the fix.

## Clippy and the oldest Rust

Clippy reads `rust-version`. In `just lint` its `incompatible_msrv` lint
fails on a standard library API newer than it. It does so in the library
and, with `check-incompatible-msrv-in-tests` in `clippy.toml`, in the tests
too.

It does not see two things:
- a language feature newer than it (an `if let` guard on a
  `match` arm, stable since 1.95, passed it with `rust-version` at 1.90);
- a dependency whose own `rust-version` is higher.

A build with that Rust does see them. So `just oldest-rust` needs
a second compiler and is not part of the gate.

This is a library and ships no binary, so there is no notices file here. The
third-party notices travel with the binaries of the programs that use it.

## The grammar-check tool

What `just grammars` compares, and what to do with a difference, is in
[CONTRIBUTING.md](../CONTRIBUTING.md#the-grammars-beside-the-real-shells).
This section is how the tool keeps bash from running anything, and how it
is built.

It never runs a line. bash parses each with `-n`, in a room of empty
folders. Layers keep it from running anything:
- its startup files and the environment it is started from are kept out;
- its input is closed;
- it has a time limit and a cap on what it prints.

The run stops at once if any of these happens:
- a folder of the room stops being empty;
- a program it left holds its output open;
- bash prints anything.

The recipe runs the tool's tests first, which show each of those on canary
lines and plain programs (`tools/grammar-check/tests/`). It runs the tool
only when they pass.

On macOS the recipe runs the tests and the tool under `sandbox-exec` too,
through cargo's runner. It uses the profile the tool writes to
`target/grammar-check/sandbox.sb` (`--sandbox-profile`). The profile allows:
- no network;
- no read under `/Users` but of the checkout, wherever it is;
- no write but to the temporary folder, where the rooms are, and `/dev`.

Run any other way on macOS
(`cargo run --manifest-path tools/grammar-check/Cargo.toml`), the tool
starts no shell while it can read `/Users`. The exception is when it is
given `--unsandboxed`, which the recipe never gives.

On Linux there is no such sandbox. The layers of the room and `-n` are all
there is. So CI runs it on a runner that is thrown away after the
job.

The tool is a package of its own, in `tools/grammar-check`, which the
workspace excludes.
- It starts processes, which no crate under `crates/` may.
- It is never published. So no gate of the workspace builds it, and
  `just package`, `just publish` and the release workflow never see it.
- The recipe formats, lints, tests and runs it.
- `just oldest-rust` does not build it. It is not published, so no caller
  compiles it with an older Rust.
- Its `rust-version` and `edition` are the workspace's
  (`tools/repo-check/tests/contract/` holds them). So clippy's
  `incompatible_msrv` holds its code, tests included, to the oldest Rust as
  it holds the crates'.

Its `Cargo.lock` is its own. `tools/repo-check/tests/contract/` holds every
package in it to `Cargo.lock`, at the same version and from the same
source. The recipe builds it `--locked`. So it builds what the gates build
and what `just advisories` audits.

After a change to `Cargo.lock`, bring it in step. Such a change is a new
dependency, an update, or a release's version bump. Run:

```sh
cp Cargo.lock tools/grammar-check/Cargo.lock
cargo metadata --manifest-path tools/grammar-check/Cargo.toml --format-version 1 > /dev/null
```

This keeps every version and leaves out what the tool does not use. The
same two commands, with `tools/fuzz`, bring the fuzz tool's in step; cargo
puts its fuzzing harness back, which `Cargo.lock` does not hold.

## Fuzzing

Each entry point of the guards has a fuzz target in `tools/fuzz`:
- the shell guard's `judge`, `effect`, `explain` and `effect_paths`, for
  each shell (`shell_posix`, `shell_powershell`, `shell_cmd`);
- the file guard (`file`);
- the URL guard's `judge` and `judge_address` (`url`, `url_address`);
- the secrets guard (`secrets`);
- the code reader's `read`, `understand` and `Budget` (`code`);
- the script guard (`script`).

Each holds the promises true of any input. They are written once in
`crates/guards/tests/common/promises.rs`, and its module documentation
lists them:
- it returns, inside the limits;
- the same input gives the same answer twice;
- a line `judge` calls unreadable is never safe and never reads-only;
- `judge`, `effect`, `explain` and `effect_paths` agree;
- a secrets finding never holds the value, and its spans are inside the
  text;
- each guard's own promises hold, as its `robust` test holds them.

An input's first byte picks the machine it is judged on (and the access or
the language), and the rest is the text. The case files are a target's
seeds: the text of every case of its guard. Each runs on the test machine
nearest the one its case names.

A run starts from at most 3,500 distinct seeds (`MOST_SEEDS` in
`tools/fuzz/src/run.rs`). A target with more seeds takes an even spread over
all of them. The spread moves on each week, so the weekly runs in turn start
from every seed. The tool's `seeds` command still writes every one.

libFuzzer replays the seeds before it makes a new input, and the run's time
counts that. What earlier runs left in `target/fuzz/corpus/<target>` is
replayed too, and counts in the time. A run that tries nothing new in its time
fails: give it more seconds. A run with `--keep-going` is not checked for this.

The gate holds the same promises. `crates/guards/tests/promises.rs` runs
the same functions, with no fuzzer and no nightly. It runs them on the case
lines changed at random by a seeded generator: 300 inputs for each target,
a few seconds in all. The fuzz targets go further, after coverage into the
rarer branches, which a seeded generator never does. So they run outside
the gate:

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

The recipe runs these steps:
1. It formats, lints and tests the tool with the pinned Rust.
2. Its runner writes the seeds the run starts from to
   `target/fuzz/seeds/<target>`.
3. It builds the target with cargo-fuzz and that nightly. It names the
   nightly to the cargo-fuzz it starts: the workspace never builds with it.
   It also passes `--target`, the host of that nightly's `rustc`. Otherwise a
   prebuilt cargo-fuzz, which is a musl binary on Linux, would build for musl.
4. It runs the target under libFuzzer. Each input is held to five seconds
   and 2 GB (`-timeout=5`, `-rss_limit_mb=2048`). What it learns goes in
   `target/fuzz/corpus/<target>`.

It never runs an input in a shell or an interpreter: a target only calls the
guards' functions. `--out DIR` puts those folders elsewhere.

What a run finds is a security report. A finding is an input that breaks a
promise, a hang, a crash, or a run out of memory. It goes through
[SECURITY.md](../SECURITY.md) until the fix is public. It never goes into
an issue, a pull request, a case file or a commit message before then.

libFuzzer prints the input it found, and the panic names it. So the runner
prints none of what libFuzzer prints:
- it keeps it in a log, `target/fuzz/found/<target>/log.txt`, beside the
  input;
- it says only that it found something, and where it kept it;
- it fails.

`--private` prints the log too, on a machine of your own. Once the fix is
public, the input that broke the promise becomes a case line. It goes with
the answer it must get, in the case file of what it checks
([Case files](../CONTRIBUTING.md#case-files)).

CI runs every target for five minutes, in `.github/workflows/fuzz.yml`.
- It runs once a week, and when started by hand; never on a push or a pull
  request.
- It has one job for each target (`fuzz (<target>)`), none a required
  check.
- A job that finds something fails. Its last step keeps that target's
  `found` folder, the inputs and the log, as an artifact of the run,
  `found-<target>`. It keeps it for three days. Nothing of it is in the
  job's log.

Anyone who can read the repository can download an artifact. So a
maintainer downloads it, reports what it holds as
[SECURITY.md](../SECURITY.md) says, and deletes it from the run.

Two tests hold the fuzz job:
- `tools/repo-check/tests/ci_jobs/` holds the job to `just fuzz` alone, for
  every target `tools/fuzz/Cargo.toml` names, with its one `if:` on that
  last step.
- `tools/repo-check/tests/toolchain/` holds the nightly it installs to the
  one `tools/fuzz/rust-toolchain.toml` names, by its date.

The tool is a package of its own, which the workspace excludes, as
`tools/grammar-check` is.
- It is never published, and no gate builds it.
- It has the workspace's lints, edition and `rust-version`.
- Its lockfile is its own. `tools/repo-check/tests/contract/` holds it to
  `Cargo.lock`, but for the fuzzing harness. The exception is `libfuzzer-sys` and
  what it alone builds on. It is under the NCSA licence of LLVM's
  libFuzzer, which `deny.toml` allows for it alone.
- Its one file that starts a process is `src/run.rs`, which starts
  cargo-fuzz and the nightly's `rustc`.

Move its nightly to a newer date by hand, in `rust-toolchain.toml` and the
fuzz workflow together.
