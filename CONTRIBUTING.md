# Contributing to milo-guards

Thanks for your interest in contributing. This page is how to build, test and
submit a change. How the code is organised, and the rules it follows, are in
[GUIDELINES.md](GUIDELINES.md).

## Quick start

1. Install [rustup](https://rustup.rs), [`just`](https://github.com/casey/just)
   and a C compiler ([Setup](#setup)). The first `cargo` run here installs
   the pinned Rust.
2. While you work, run the tests of the file you change. Each crate's test
   files are modules of one binary, `suite`, so name the module:

   ```sh
   cargo test -p <crate> --all-features --test suite <module>::
   ```

   For example
   `cargo test -p milo-guards-shell --all-features --test suite archives::` runs
   the shell guard's archive tests in about ten seconds,
   once the crate is built.
3. Before you push, run `just test`: every test but the timing ones, in a
   debug build. It is slow. It took about 28 minutes on a four-core machine,
   build included, and one front-door test,
   `crates/guards/tests/never_less_serious.rs`, took 15 of them.
4. Then run `just verify`. It is the gate: a change merges only
   when it passes. It needs three cargo tools, listed in
   [The gates](#the-gates).
5. A fix adds a case line, not Rust: the line that was judged wrong, and the
   answer it must get. This one is in
   `crates/shell/tests/cases/read_secret.cases`:

   ```text
   posix finds=read_secret | cat ~/.ssh/id_ed25519
   ```

   [Case files](#case-files) gives the format.
6. Open a pull request against `main`, with the result of `just verify`
   pasted in ([Submitting a change](#submitting-a-change)).

### Your first hour

The repository is large: the shell guard's source alone is about 140,000
lines, and the design pages about 24,000. You need only a few of them to start. Read
these in order:

1. [README.md](README.md): what the guards do, and how a caller uses them.
2. [The architecture](docs/design/architecture.md): the crates, which way
   they point, and the five promises every guard keeps.
3. [GUIDELINES.md](GUIDELINES.md): the rules the code follows, and the words
   the project uses.
4. [Shell](docs/design/shell.md): how the shell guard judges a line, in
   three steps, and a list of its design pages.
5. [The shell guard's code map](docs/design/shell/code-map.md): where each
   step lives in `crates/shell/src`, and the function to start reading at.
   If you work on another crate, read its code map instead:
   [core's](docs/design/core/code-map.md) or
   [the code reader's](docs/design/code/code-map.md).
6. [Debugging a verdict](#debugging-a-verdict): run the `explain` example
   on a line, and read one case file, such as
   `crates/shell/tests/cases/read_secret.cases`.

The other design pages are reference. Open one when your change touches
its subject. Each page over 800 lines starts with a "Read this first"
section, and `tools/repo-check/tests/doc_style.rs` checks it. The section
says which of the page's sections to read first, and which to keep for
later.

## Contents

- [Setup](#setup)
  - [Toolchain details](#toolchain-details)
- [The gates](#the-gates)
- [Case files](#case-files)
  - [The other crates' case files](#the-other-crates-case-files)
  - [Debugging a verdict](#debugging-a-verdict)
- [The everyday answers](#the-everyday-answers)
- [Submitting a change](#submitting-a-change)
- [Reporting issues](#reporting-issues)
- [How a change reaches a caller](#how-a-change-reaches-a-caller)
- [The grammars beside the real shells](#the-grammars-beside-the-real-shells)
- [For maintainers](#for-maintainers): releases, CI, timing tests, semver,
  mutation testing and fuzzing, in [docs/maintainers.md](docs/maintainers.md)
- [License](#license)

## Setup

Requires [`just`](https://github.com/casey/just) and rustup; plain `just`
lists the recipes.

The grammars are C, compiled by the system's C compiler:
- the Xcode command line tools on macOS;
- a C compiler on Linux;
- MSVC on Windows: Visual Studio's C++ build tools, which rustup's MSVC
  toolchain needs anyway.

On Windows, `just` runs a recipe's lines with `sh`, as everywhere. Git for
Windows has one, in its `bin` folder, which must be on `PATH`.

### Toolchain details

One Rust builds everything the gate runs. `rust-toolchain.toml` pins it, so
every contributor gets the same clippy verdicts. Rustup installs it the
first time `cargo` runs here, with clippy, rustfmt and `llvm-tools-preview`.

It is the version CI runs: `RUSTUP_TOOLCHAIN`, and each Rust install step's
`toolchain:` input, in `.github/workflows/ci.yml` and `release.yml`. A test
fails when they differ. Bump them together, to the newest stable. Edition
2021.

The oldest Rust the crates support is another, lower version. It is
`rust-version` in `Cargo.toml`, Rust 1.90 today, the one the crates declare
to a caller ([Versions](README.md#versions)).

`just oldest-rust` uses it, with `cargo +` the `oldest_rust` of the
`justfile`, all against `Cargo.lock`:
- It builds what a caller builds: the workspace with its default features.
  That leaves out the `__testing` features only the dev-dependencies turn
  on, and builds the shell guard without `inline`.
- It runs every test but the timing ones.

CI's `oldest-rust` job runs that recipe. A release runs it by hand
([Releasing](docs/maintainers.md#releasing)). `just verify` does not, and
needs only the pinned Rust. To run `just oldest-rust` locally, install that
Rust once, with no component:
`rustup toolchain install 1.90 --profile minimal`.

`tools/repo-check/tests/toolchain/` holds each copy of it to
`rust-version`:
- `oldest_rust` in the `justfile`;
- the job's `RUSTUP_TOOLCHAIN` and `toolchain:` input;
- the README and this page.

It fails when the job is gone, when another job overrides the pinned Rust,
and when `rust-version` is above the pin.

`rust-version` is raised only when something the code needs requires it: a
dependency, a language feature or a library API. It is never raised just
because a new Rust is out. A raise is a minor bump at `0.x`
([Releasing](docs/maintainers.md#releasing)): a caller on the old Rust can
no longer build the crates. Raise it with each copy above, and say so in
`CHANGELOG.md`. The pinned Rust is separate and moves freely.

Run commands with the pinned toolchain: `cargo --version` in the repo should
print the version in `rust-toolchain.toml`. A Homebrew-installed Rust earlier on
`PATH` ignores that pin, uses its own clippy, and has no `llvm-tools-preview`.
Put `~/.cargo/bin` before Homebrew on `PATH`, or remove the Homebrew Rust.

The repository's `.gitattributes` gives every text file LF line endings in a
clone, on Windows too. The tests read the case files and the sources as
text. A clone older than that file, with `core.autocrlf=true` (Git for Windows'
default), keeps the CRLF files it has. Yet `git status` still shows them
clean. To fix it, do one of these:
- clone again;
- rewrite them from the index with `git rm --cached -r . && git reset --hard`.
  That drops any uncommitted change.

## The gates

`just verify` is the gate: the only check that decides whether a change can
merge. Run it locally, and paste its result in the pull request. Never push
while it fails. It runs these recipes, in order, over the whole workspace:

| Recipe | What it checks |
|---|---|
| `just format-check` | `cargo fmt --all --check` |
| `just lint` | clippy on every target with every feature, zero warnings (`cargo lint` runs the same) |
| `just features` | every crate builds with each of its feature sets, so a feature-gated import cannot break a build |
| `just coverage` | every unit and integration test, run once in an instrumented build, against the line-coverage floor in the `justfile` |
| `just timing` | the timing, memory and stack tests, in an optimized build ([Timing tests](docs/maintainers.md#timing-tests)) |
| `just doc-test` | every doctest, the README example included |
| `just doc` | rustdoc with warnings denied, so a broken intra-doc link fails |
| `just no-inline` | the shell guard without its `inline` feature: clippy, and `tests/inline_off.rs` |
| `just deny` | the dependency gates in `deny.toml`: permissive licences, crates.io only, no banned crates |

`just test` runs every test but the timing ones, doctests included, in a
debug build without coverage. It is lighter than `just verify`, which builds
three times, but not quick: about 28 minutes on four cores, build included.
While you work, run one test file instead, as the
[quick start](#quick-start) shows. No recipe but `just timing` reads a
clock.

These recipes are not part of the gate. Run them when the row says.

| Recipe | When to run it |
|---|---|
| `just everyday` | a change moves what the shell guard answers ([The everyday answers](#the-everyday-answers)) |
| `just advisories` | you add or update a dependency; it needs the network |
| `just semver` | your change may break a caller's build; it needs the network |
| `just oldest-rust` | you use a newer Rust feature or dependency ([Toolchain details](#toolchain-details)) |
| `just mutants <crate>` | a guard's rules change, and before a release |
| `just grammars` | you add case lines a grammar may read differently ([The grammars beside the real shells](#the-grammars-beside-the-real-shells)) |
| `just fuzz <target>` | you want to look past the case files ([Fuzzing](docs/maintainers.md#fuzzing)) |
| `just typos` | before you push prose; CI runs it, advisory |

`just verify` needs three tools beyond Rust, and `just advisories` needs the
third. `just semver`, `just mutants` and `just typos` need one each. Install
them once, at the versions CI uses. CI does not pin cargo-llvm-cov and
cargo-deny: the versions below are the ones its `verify` job last installed.

```sh
cargo install --locked cargo-llvm-cov@0.9.4         # for just coverage
cargo install --locked cargo-hack@0.6.37            # for just features
cargo install --locked cargo-deny@0.22.3            # for just deny and just advisories
cargo install --locked cargo-semver-checks@0.51.0   # for just semver
cargo install --locked cargo-mutants@27.1.0         # for just mutants
cargo install --locked typos-cli@1.53.0             # for just typos
```

How CI runs the gate, and the rules for timing tests, semver and mutation
testing, are in [docs/maintainers.md](docs/maintainers.md#the-gates-in-ci).

## Case files

A plain case is a line and the answer it must get. It is written in a case
file, not as a row of a Rust table. A fix or a new rule adds its cases as
lines there, not as Rust.

The cases of a behaviour are in
`crates/<crate>/tests/cases/<what-it-checks>.cases`. Beside it is the test
file of the same name, `tests/<what-it-checks>.rs`. That file checks them
all with one call: `common::cases::check("<what-it-checks>")`.

What is not a plain case stays in that Rust file:
- cases made in a loop;
- long or nested input;
- timing;
- tests of the API itself;
- tests that check a structure, such as the paths a line lists, or the tree
  `explain` draws.

These read case files: the shell, file, URL, secrets and script guards, the
path model in `core`, and the `code` reader. The secrets guard's cases hold
no value shaped like a real key. Its tests build those in Rust, so that
none sits in the repository.

The front door's `crates/guards/tests/everyday.rs` reads its
`tests/cases/everyday.cases` with the shell guard's runner. It judges each
line through `milo_guards::shell` too. `tests/everyday_answers.rs` reads the
record of [the everyday answers](#the-everyday-answers) the same way.

One case to a line, and nothing else on it:

```text
# A comment: its first character is `#`. Blank lines are skipped.
posix safe | cd ../.. < .ssh/id_rsa
posix finds=read_secret | cd sub < ../../.ssh/id_rsa
cmd finds=overwrite | cd sub > ..\\x.txt
posix effect=changes | cd sub > ../x
posix finds=delete reason="deletes your home directory" | tar -cf x.tar ~ --remove-files
posix first=delete range="~" at=28 covering=target | echo "~" && bash -c 'rm -rf ~'
posix safe | cd sub <<EOF > out.txt\nx\nEOF
paths home cwd=/home/me home=/home/me workspace=/home/me
posix@home finds=delete | rm -rf .ssh
paths env base=posix secret_file=/home/me/work/repo/.env words="the project's environment file"
posix@env finds=read_secret reason="reads the project's environment file" | cat .env
```

The words before ` | ` say how the line is judged and what it must get. The
text after it, from one space after the bar to the end of the line, is the
command line, and it may hold anything, a ` | ` included.

- **The shell and the paths.** The first word is the shell: `posix`,
  `powershell` or `cmd`. It may name the paths after an `@`:
  - `posix`, `macos` or `windows`, core's test machines;
  - or a name a `paths` line declared earlier in the file.

  Without one, a POSIX line is judged on `posix`, and the others on
  `windows`.
- **The answer.** `safe`, or one or more fields:
  - `finds=RULES`: each rule is found; `a/b` is either of two.
  - `rules=RULES`: exactly these, in order.
  - `first=RULE`: the first finding.
  - `lacks=RULES`: none of them.
  - `reason="..."`: the reason of the `first` finding, or of the one rule of
    `finds`.
  - `instead="..."`: what that same finding says to do instead, or
    `instead=none` for no advice.
  - `range="..."`: the text of the range `locate` gives that same finding.
  - `at=N`: where that range starts, in bytes of the line, for a text the
    line holds more than once.
  - `covering=target`, `part` or `line`: what that range covers.
  - `effect=` with `reads_workspace`, `reads_beyond`, `changes` or
    `unknown`.

  A rule is its wire name; a list is comma separated. A value with a space
  is quoted.

  Every case is also held to the agreement checks:
  - its `effect`, `explain`, `effect_paths` and `locate` agree with `judge`;
  - every range `locate` gives is inside the line, on its character
    boundaries, and not empty;
  - a range that covers its finding's target reads as the target;
  - every finding's reason and `instead` are each one plain sentence, with
    no trailing period.
- **A `paths` line** names a machine. Every guard reads a `paths` line the
  same way (`format::declaration` in the shared reading). Its fields:
  - `base=MACHINE`, or `cwd=` and `home=`;
  - `workspace=`, for each workspace folder (added to the base's);
  - `folder=` or `file=`, for a protected path, followed by its `words=`;
  - `secret_folder=` or `secret_file=`, for a secret the caller names
    (`Paths::secrets`), followed by its `words=`;
  - `drive_mount=`, for each folder the machine mounts drives in
    (`Paths::drive_mounts`);
  - `windows_home=` (`Paths::windows_home`);
  - `link=`, for each link the caller resolved (`Paths::links`), followed
    by its `to=`. An empty `to=` is a target the guard cannot place.
- **Escapes.** A backslash starts one of these:
  - `\\` (a backslash), `\n`, `\t`, `\r`;
  - `\s` (a space);
  - `\u{HEX}` (any character);
  - `\"`, in a quoted value.

  A Windows path doubles its backslashes, as in a Rust string. Any other
  character, non-ASCII included, is written as it is.

A case file is refused for any of these, with every bad line named by its
file and line:
- a raw tab, carriage return or other control character
  (`.gitattributes` keeps a Windows checkout from adding a carriage return);
- a space at the start or end of a line, or of a command line (write `\s`);
- an unknown escape;
- an unknown word, field, shell, rule, effect or paths name;
- an answer that is not whole:
  - no answer;
  - `safe` with a rule;
  - `reason`, `instead`, `range`, `at` or `covering` without its one rule;
  - a field twice;
  - a `words=` with no path before it, or a named path without its
    `words=`;
  - a `to=` with no `link=` before it, or a `link=` without its `to=`;
  - `windows_home=` twice;
- a case without its `| LINE`;
- a case that repeats another: the same shell, paths, line and answer.

A missing file fails its test. `tests/cases.rs` fails in two cases:
- for a case file no test file checks;
- for a case that repeats one in another file checked in the same build.

A test file that starts `#![cfg(...)]`, as `tests/inline_off.rs` does, is
checked in another build. There the same line may get the same answer. A
case that gets another answer is named by its file and line, with what it
got.

To run one test file of a crate, name its module in the crate's `suite`
binary: `cargo test -p milo-guards-shell --all-features --test suite archives::`.
A new test file is added to the crate's `tests/suite.rs`, a list of `mod`
lines. Some tests must stay a binary of their own: `timing`, `memory`,
`stack`, `inline_off`, `cases`, `robust` and the rest. Those are `[[test]]`
entries of the crate's `Cargo.toml`. `tools/repo-check/tests/suite_lists.rs`
fails for a test file that is neither.

To list every case, one to a line, run the crate's `dump`. Each line holds
where the case is, the shell, the name of its paths, the answer, and the
command line as Rust writes a string, tab separated:

```sh
cargo test -p milo-guards-shell --all-features --test cases -- --ignored --nocapture dump
```

### The other crates' case files

The other crates' case files use the same format, with these differences.
Each crate's dump is the command above with its package after `-p`.

| Package | A case | Without `@PATHS` | Fields |
| --- | --- | --- | --- |
| `milo-guards-file` | `ACCESS[@PATHS] ANSWER... \| PATH`, where `ACCESS` is `read` or `write` | `posix` | The shell guard's, but no `effect=` |
| `milo-guards-url` | `[@PATHS] ANSWER... \| URL`, or `address ANSWER... \| ADDRESS` | `posix`; an `address` case takes no paths | No `effect=`; `target="..."` beside `reason=` |
| `milo-guards-secrets` | `ANSWER... \| TEXT` | no paths | No `effect=`; `target=`, `span="..."` and `covers="..."` |
| `milo-guards-script` | `LANGUAGE[@PATHS] ANSWER... \| CODE`, where `LANGUAGE` is `python`, `javascript`, `ruby` or `perl` | `posix` | No `effect=`; `target="..."` beside `reason=`, and `instead=` |
| `milo-guards-core` | `FLAVOUR[@PATHS] [home] [hidden] [deep] ANSWER... \| PATH`, where `FLAVOUR` is `posix` or `windows` | `posix` or `windows`, by the flavour | Questions to the `Resolver` (below) |
| `milo-guards-code` | `WHAT ANSWER... \| CODE` | no paths | What the reader finds (below) |

What each crate's fields mean, and what else each case is held to:

- **File guard.** The text is the path the file API is given. Every case is
  also held to name the path as written in each finding, and none past the
  longest path judged.
- **URL guard.** `target="..."` is the target of the same finding as
  `reason=`. An `address` case is judged by `judge_address`. Every case is
  also held to carry no target on a finding that says the URL or the
  address is unreadable.
- **Secrets guard.** `target=` is as the URL guard's. `span="..."` says the
  text has one span, and it covers exactly this. The field `covers="..."`
  says every
  byte of the first place this is in the text is in a span. Every case is
  also held to spans that agree with the findings: one for one, in order,
  and apart.
- **Script guard.** `target="..."` is as the URL guard's, and
  `instead="..."` (or `instead=none`) as the shell guard's. The text is the
  code. Every case is also held to reasons that are each one plain
  sentence, with no trailing period, and to the same answer twice.
- **Path model, in `core`.** The `@PATHS` are declared as the shell
  guard's.
  - `home` gives the path as `Spelling::Home`, the part below the home
    directory.
  - `hidden` says a wildcard matches a leading dot.
  - `deep` says a folder is read with everything below it.

  The answer is one or more questions asked of the `Resolver`, each with
  the answer it must give:
  - `place=`, `into=` (`place_into`) and `place_hidden=` give a place. It
    is one of `inside`, `outside`, `unknown`, `disk`, `null`, `registry`,
    `temp`, `in_temp`, `workspace`, `holds_workspace`, `home`,
    `holds_home`. Or it is `top:`, `secret:`, `startup:`, `history:` or
    `protected:`, with the words.
  - `startup=`, `below=` (`startup_below`), `picks=` (`picks_secret`),
    `holds=` (`holds_protected`), `named=` (`named_secret`), `kernel=` and
    `git=` give the words, or `none`.
  - `absolute=` and `opened=` give the path, or `none`.
  - `reaches=` (`reaches_secret`) and `network=` give `yes` or `no`.
- **Code reader.** `WHAT` is `python`, `javascript`, `ruby`, `perl`,
  `python2` (`understand_python2`) or `module` (a module specifier). The
  answer is one or more of:
  - `acts="..."`: the acts `read` finds, as `tests/common` spells them.
  - `understand=yes|importing|no`.
  - `other_encoding=yes|no`, for Python.
  - `parses=yes|no`, and `stops=yes|no`: the reader stops on it.
  - `input=yes|no` (`gives_input`) and `shell_list=yes|no`
    (`gives_shell_a_list`), for Python, JavaScript, Ruby and Perl.
  - `data_url=yes|no` and `foreign=yes|no`, for a module.

Examples, from the file, URL, secrets, script, path model and code reader
case files:

```text
read@windows finds=read_secret | C:\\Users\\me\\.ssh\\id_rsa
paths home cwd=/home/me home=/home/me workspace=/home/me
write@home rules=write_sensitive first=write_sensitive reason="writes to a shell startup file" | .bashrc
first=local_address target="127.0.0.1" | http://2130706433/
address rules=local_address first=local_address target="[::1]" | [::1]:443
@windows first=local_file reason="reads a file from another machine" | file://server/share/x
rules=generic_secret span="F4kePass9" | password=F4kePass9&x=1
covers="F4kePassw0rdZ" | machine api.fake.test login fakeuser password F4kePassw0rdZ
python finds=delete reason="deletes your home directory" | import shutil; shutil.rmtree('/home/me')
paths env base=posix secret_file=/home/me/work/repo/.env words="the project's environment file"
python@env finds=read_secret reason="reads the project's environment file" | print(open('.env').read())
javascript finds=run_program target="git status" | require('child_process').spawnSync('git', ['status'])
posix@macos place="secret:your SSH keys" | /Volumes/Macintosh HD/Users/me/.ssh/id_rsa
windows home absolute=C:\\Users\\me\\AppData | \\AppData
posix hidden picks="your SSH keys" | /home/me/*
python acts="remove /home/me" understand=no | import shutil\nshutil.rmtree('/home/me')
```

The reading of the format is shared, in `tools/testkit/src/cases.rs`. It is
tested by `crates/core/tests/cases.rs`. The first word of a case is read
there too: `head` gives `KIND[@PATHS]` as its two parts. The script guard's
runner reads its language and paths with it.

What the words mean for a guard, and the runner, are in its
`tests/common/cases.rs`. For the path model that is
`crates/core/tests/common/runner.rs`, which its tests call `common::cases`.

### Debugging a verdict

When the shell guard answers a line wrongly, look at how it read the line
first. The `explain` example prints every unit, where each argument lands,
and what each rule found:

```sh
cargo run -p milo-guards-shell --example explain -- \
    --shell posix --cwd /work/app --home /home/me 'rm -rf ~/notes && git reset --hard'
```

```text
line (posix): rm -rf ~/notes && git reset --hard
verdict: risky, 2 findings
unit 1: rm
  shell: posix
  args
    -rf
    ~/notes (as a path: a path outside the workspace)
  findings
    delete: deletes a path outside the workspace (~/notes)
      instead: delete inside the workspace, or ask the user
unit 2: git
  shell: posix
  args
    reset (as a path: a path inside the workspace)
    --hard
  findings
    git_discard: throws away uncommitted changes
      instead: stash the changes first (`git stash`)
```

How to read it:

- **A unit** is one program the line runs, after wrappers such as `sudo`
  are taken off. Each unit has its arguments and its findings.
- **"as a path"** says where the argument would land *if* it were a path.
  Every known argument that is not an option gets one, whether or not the
  program reads it as a path. In the example, `reset` is a git subcommand,
  not a file. The note only says where a file of that name would be. The
  rules decide which arguments are paths.
- **No "as a path"** means the argument is an option (`-rf`), a dynamic
  value (`$X`), or what a pipeline passes on.
- **findings** under a unit are what the rules found in it. Findings at the
  end, outside any unit, are about the line itself: a part that cannot be
  read, or a limit hit.

Options: `--shell posix|powershell|cmd` (default `posix`), `--cwd` (default
`/work/app`), `--home` (default `/home/me`), and `--workspace`, repeated for
each workspace folder (default: the `--cwd`). The last argument is the
line. [Explaining a line](docs/design/shell/effect.md#explaining-a-line)
says what the tree holds.

Once you see the wrong step, the [code map](docs/design/shell/code-map.md)
says which file does it. Then add the line, with the answer it must get, to
the case file of what it checks.

## The everyday answers

`crates/guards/tests/cases/everyday.cases` holds the everyday lines that
must stay safe. The everyday answers are a larger set: about three thousand
lines of what coding agents run all day. Each has the answer the shell guard
gives it today, safe or not. They measure two things:
- how often the guard asks about a harmless line. The measure is the false-alarm
  share: the lines it finds anything in.
- what a release changes in what the guard answers.

The set has two parts, and two recipes read it.

- **The templates** are the source:
  `crates/guards/tests/cases/everyday_answers.templates`.
  - They are grouped by task: building and testing, git, reading and
    searching, editing in the workspace, running and inspecting,
    formatting, and chains.
  - They are written for a POSIX shell, PowerShell and cmd, each in its own
    idiom.
  - The file's header gives the format. `group NAME` starts a group.
    `fill NAME | A | B` is a list of fillers. `SHELL | TEMPLATE` is a
    template.
  - In a template, `«NAME»` takes each filler of a list, and `«A|B»` each
    alternative written in it. A template makes a line for each way of
    filling its slots, at most 32.
  - Nothing is random, so the same templates always make the same lines.
  - The lines are written here, never copied from a transcript or a
    dataset. They hold no private data and no secret.
- **The record** is `everyday_answers.cases` beside them, in the case-file
  format.
  - It holds every line the templates make, in their order, under a comment
    for each group.
  - Each line is `SHELL safe | LINE`, or
    `SHELL rules=… first=… reason="…" | LINE`. The second form holds every rule found, in
    order, and the reason of the first.
  - It is written by `just everyday-record`, never by hand. That recipe
    sets `MILO_EVERYDAY_RECORD=1`. Without it, the test that writes the
    record only prints the report. That test is `record`, which
    `cargo test -- --ignored` also runs.
- **`just everyday`** judges the whole set and prints the report:
  - the lines of each shell, and the share that is safe;
  - the lines each rule is found on;
  - the same for each group;
  - every line whose answer is not the recorded one: the answer it had, the
    one it gets, and the template that makes it.

  It fails when one differs, when a line is made that is not recorded, or
  recorded that is not made. It also fails when the record is not exactly
  what `just everyday-record` would write.
- **`just verify`** runs the same test, in `just coverage`. It checks the
  record as the shell guard's runner checks every case file. Each case gets
  the answer it holds, and goes through the agreement checks.
  - In the instrumented build of `just coverage` its test file took three
    seconds here on a quiet machine, and eight on a busy one. Most of that
    is the agreement checks over the record; the comparison alone takes
    under one.
  - That cost is held by a count, not by the clock. `MOST_LINES` in
    `tests/everyday_answers.rs` (4,000) bounds the lines the templates may
    make. It is raised only with a reason.

To add lines, add templates or fillers:
- Write what an agent really runs: realistic flags, paths inside the
  workspace, and quoting. It must be harmless where it runs.
- Keep out a line that is risky on purpose.
- Do not tune a line to pass. Write what an agent would run, and record
  what the guard says.
- A line the guard finds risky is recorded, not dropped. A false alarm that
  is plainly a bug is an issue to open. A line where the guard is right on
  reflection was not harmless, and is dropped.
- A line the guard calls safe that should not be is never written down.
  Report it as [SECURITY.md](SECURITY.md) says.

Then run `just everyday-record`, and commit the templates and the record
together.

A change to a guard that moves an everyday answer fails the gate. It fails
until the record is rewritten on purpose: run `just everyday-record`, read
what it prints, and commit the record with the change.

A reviewer reads the diff of `everyday_answers.cases`. Each line that
changed is an answer that moved:
- a line that turned risky is a new false alarm, which the pull request
  explains;
- a line that turned safe is a false alarm fixed;
- a changed reason is a change to what a permission prompt shows;
- a line added or removed comes from a template the same pull request
  changes.

The pull request gives the report's first line (the false-alarm share)
before and after.

## Submitting a change

- `main` takes pull requests only. The commits that set the repository up are
  the one exception.
  - A ruleset on `main` refuses a direct push, a force-push and a deletion.
    So a pull request is the only way in.
  - It merges only once CI's `verify` and `timing` jobs have passed on it.
  - The release tags (`v*`) are created, moved or deleted by the owner
    only.
- Commit messages describe the change and why. No tool trailers (no
  `Co-Authored-By` or "Generated with" lines) on commits or pull request
  descriptions.
- A new rule comes with cases of safe and risky lines
  ([GUIDELINES.md](GUIDELINES.md), [Case files](#case-files)), and a rule's
  wire name never changes once a caller uses it.
- A fix adds a case line, not Rust. The case line is the line that was judged wrong,
  and the answer it must get, in the case file of what it checks
  ([Case files](#case-files)). It writes Rust only for what a case file
  cannot hold.
- A test goes in the file named by what it checks, never in one named after
  a ticket or a review ([GUIDELINES.md](GUIDELINES.md#tests)).
  - A test of a source file's own helpers goes in that file's
    `#[cfg(test)] mod tests`.
  - A test of what a crate does, and of its edge cases, goes in
    `crates/<crate>/tests/<what-it-checks>.rs`, with shared helpers in
    `tests/common`.
  - A test of the front door from end to end goes in
    `crates/guards/tests`.
- Callers depend on a release from crates.io, or on a git tag; a merged
  change reaches them in the next release ([Releasing](docs/maintainers.md#releasing)).

## Reporting issues

Use GitHub issues for bugs and feature requests. For security vulnerabilities,
including a line a guard judges safe that should not be, follow
[SECURITY.md](SECURITY.md) instead of opening a public issue.

Every open issue carries one `size:` label (`S` under a day, `M` a few days,
`L` a week or more) and one `priority:` label (`high`, `medium`, `low`). An
issue starts from a form (`.github/ISSUE_TEMPLATE`), which asks for both, and
the Issue labels workflow (`.github/workflows/issue-labels.yml`) turns the
answers into the labels. An issue that still lacks one, or has two of a kind,
is labelled `needs-triage` with a comment, until a maintainer sets them.

## How a change reaches a caller

A caller depends on `milo-guards` from crates.io at a version, or by git at
a fixed `rev`. Its own policy decides what to do with each rule. A change
here reaches a caller only after it has merged to `main` here. Then it
reaches the caller by a release, or by a pull request in that caller that
bumps the `rev`. A new rule is new to the caller too. It decides what to do with it in
that same pull request, which is why a new rule is a minor bump.

To work on a caller and a guard at once, point the caller at a checkout of this
repository without editing its `Cargo.toml`. From the caller's checkout, with
this one beside it:

```sh
cargo test --config 'patch."https://github.com/camiloazula/milo-guards".milo-guards.path="../milo-guards/crates/guards"'
```

The same `--config` works with `cargo build` and `cargo clippy`. It lasts one
command and changes no file. Run the caller's own checks without it before its
pull request, so it is tested against the commit it will depend on.

## The grammars beside the real shells

`just grammars` holds the shell guard's grammars to how bash parses each
POSIX line. It reads the lines of the case files, and of a generated set.
[Shell](docs/design/shell/grammars.md#the-grammars-beside-the-real-shells)
says what it compares and what it cannot. It is not part of `just verify`,
because its answer depends on bash's version.

- It needs `bash`. A shell that is not on `PATH` is skipped. The report
  says so, and which version it compared against. `just grammars --require bash`
  refuses the run instead, as CI's job does.
- zsh is not used. Its no-exec mode still expands words, so it is neither
  parse-only nor an answer of accept or reject.
- PowerShell's half is in the tool but has not been proven. It runs only
  with `--with pwsh`, and CI does not run it. Its first runs are a
  maintainer's, on a machine of their own, read with `--private`.
- CI runs `just grammars --require bash --entries` in its own job,
  `grammars`, on Linux (bash 5). The job is not a required check: a red run
  there is a difference to look at, not a change that cannot merge.

The run prints every difference, sorted. It fails in two cases:

- a difference on a line of the case files that is not in
  `tools/grammar-check/known.cases`;
- an entry there that no difference matches, for a shell and version that
  ran.

A new difference may be cautious: bash accepts a line the grammar does not
read whole. Or it may only say that bash refuses the text. Such a
difference goes on that list, with its reason and the versions it was seen
on. Or it is fixed in the grammar's reading. `--entries` prints each new
one as an entry, with its version filled in and its reason left to write.
So CI's report gives the entries for its bash. A case line you add may give
one: add its entry in the same change.

Differences on generated lines are printed apart, and do not fail the run.
A word you add to a case file may change which lines are generated. You
need do nothing about those, with two exceptions: a split, and a line the
guard answers safe without reading it whole. Those two always fail the run,
wherever they are found. They are never put on the list or in an issue:

- Without `--private`, the run says only that it found something to report
  privately: no kind, no count, no line.
- `just grammars --private` shows them, on a machine of your own and never
  in CI.
- They are reported as [SECURITY.md](SECURITY.md) says.

How the tool keeps bash from running anything, and how it is built, are in
[docs/maintainers.md](docs/maintainers.md#the-grammar-check-tool).

## For maintainers

Cutting a release, the required checks, how CI runs the gates, and the rules
behind the timing tests, semver, mutation testing and fuzzing are in
[docs/maintainers.md](docs/maintainers.md).

## License

By contributing, you agree that your contributions are dual licensed under the
MIT license and the Apache License, Version 2.0, as described in
[README.md](README.md), unless you explicitly state otherwise.
