# Guidelines

`milo-guards` is a set of guards for AI agents working on your own
machine, written in Rust. A guard reads what an agent is about to do and says
whether it is safe to do without asking, or risky and why. Guards are built
for small local models: offline, deterministic, no model calls.

This page is the short version of how the code is organised and the rules that
keep it that way. Each rule links to the page that explains it. These rules win
on any conflict with other guidance. How to build, test and submit a change is
in [CONTRIBUTING.md](CONTRIBUTING.md).

## How it fits together

The workspace has these kinds of crate: the core, the guards, a reader of code
that guards build on, and the front door:

- `crates/core` (`milo-guards-core`) - what every guard shares:
  - the `Paths` a command is judged against;
  - the verdict types (`Assessment`, `Finding`, and the `RuleName` trait
    with its stable wire names);
  - the path model;
  - a test kit behind the `__testing` feature.

  [Its design](docs/design/core.md).
- `crates/code` (`milo-guards-code`) - a reader, not a guard: `read` and
  `understand`. It reads Python, JavaScript, Ruby and Perl and says what the code
  is certain to do, or that it does not understand it. It judges nothing. The
  shell guard builds on it for inline code, behind its `inline` feature, and
  the script guard builds on it for the code it judges. Behind its
  `__testing` feature, which is not for callers, it tells its own tests how
  much work its parses do.
  [Its design](docs/design/code.md).
- `crates/shell` (`milo-guards-shell`) - the shell guard, `judge`. It
  parses POSIX shell, PowerShell and cmd and judges programs, flags, operands
  and redirects; `locate` says where in the line each finding is. Behind its
  `__testing` feature, which is not for callers, it tells its own tests how
  much its grammars' lexers read and how much work `locate` does.
  [Its design](docs/design/shell.md).
- `crates/file` (`milo-guards-file`) - the file guard, `judge`. It judges one
  read or write of a path through a file API. [Its design](docs/design/file.md).
- `crates/url` (`milo-guards-url`) - the URL guard, `judge`. It reads a URL
  with a WHATWG parser. It judges the host, the scheme and the user-info
  as the parser reads them, never as they are spelled. Its `judge_address` judges the
  address a fetch connected to, with the same tables.
  [Its design](docs/design/url.md).
- `crates/secrets` (`milo-guards-secrets`) - the secrets guard, `find`. It reads
  a text with a table of credential shapes and returns what it holds and where,
  masked, never the secret. [Its design](docs/design/secrets.md).
- `crates/script` (`milo-guards-script`) - the script guard, `judge`. It
  judges Python, JavaScript, Ruby or Perl code an agent runs directly, act
  by act, with the shell guard's rule names and reasons. When the code starts a
  program, the finding is `run_program`. Its target is the command line,
  which the caller can then ask the shell guard about. [Its design](docs/design/script.md).
- `crates/guards` (`milo-guards`) - the one crate a caller depends on.
  It re-exports each guard behind a feature; `secrets` is the one that is off by
  default.

A caller hands a guard what the agent wants to do and the places it may work
in, and gets an assessment back. The caller decides what to do with it. How the
crates depend on each other and how that is enforced is in
[docs/design/architecture.md](docs/design/architecture.md).

## Rules

### The contract

- **Every guard keeps the contract**: no I/O and no environment reads,
  deterministic, no policy, what cannot be read is risky, never panics.
  - No I/O, and the direction of the dependencies, are enforced by
    `tools/repo-check/tests/contract/` and clippy.
  - Never panics, and unreadable-is-risky, are enforced by each guard's
    `robust` test.
  - For any input, they are also held by the front door's
    `tests/promises.rs`, and by the fuzz targets of `tools/fuzz`
    ([Fuzzing](docs/maintainers.md#fuzzing)).

  [Architecture](docs/design/architecture.md)
- **Policy stays with the caller.** A guard reports findings; it never decides
  to ask, refuse or allow, and has no modes.
  [Architecture](docs/design/architecture.md)
- **What cannot be read is risky**, never safe by default.
  [Architecture](docs/design/architecture.md)

### Structure

- **A guard depends on `core` and its own parsers only**, never on another
  guard. A caller gets them together through `crates/guards`. The one
  exception is a reader of code (`crates/code`), which judges nothing and
  depends on no guard: a guard may build on it as on a parser.
  [Architecture](docs/design/architecture.md)
- **Code that is not understood is never harmless.** The code reader keeps
  every act it finds. It says `Understood` only for a few plain statements it
  reads in full. A caller that finds no act in code that is not understood
  says unknown. [Code](docs/design/code.md)
- **Every shell rule reads structure, never raw text**: the program, its flags,
  operands and redirects, and where each path lands. [Shell](docs/design/shell.md)
- **A finding's range is what its rule judged, never a search.** It is the
  word of the argument the rule was handed, identified by its place in
  memory. Otherwise it is the part of the line the finding came from. No
  range is found by searching the line for a word's text.
  [Shell](docs/design/shell/finding-ranges.md#where-a-finding-is)
- **The secrets guard judges the value, never the spelling, and never shows
  it.** Escapes are read before the table runs. A shape that is common never
  decides alone. A finding carries a masked target and offsets, not the
  text. [Secrets](docs/design/secrets.md)
- **A rule's wire name never changes once a caller uses it.** Add a new rule
  rather than renaming one. [Core](docs/design/core.md)
- **A guard's `Rule` enum is exhaustive**, never `#[non_exhaustive]`: a new
  rule must break each caller's `match` at compile time, so the caller decides
  what to do with it. These are exhaustive for the same reason:
  - the shell guard's `Effect`, the answer of `effect` (reads only,
    changes, unknown);
  - the `Reach` of a reads-only answer;
  - core's `Place`, `TopKind` and `Sensitivity`.

  So a `match` on a `Place` names every variant. It has no `_` arm that
  would read a new place as harmless.
  [Shell](docs/design/shell.md)
- **Every public function that returns a value is `#[must_use]`**, so a
  caller who drops an answer is told.
  - A guard's entry point says what the answer is in the attribute's reason.
    The entry points are `judge`, `find`, `effect`, `explain`, `locate` and
    `judge_address`.
  - Any other function carries a plain `#[must_use]`.
  - The lints `clippy::must_use_candidate` and `return_self_not_must_use`
    warn on a public function without it. The gate runs clippy with
    `-D warnings`, so the warning fails it.
  - The types (`Assessment` and the other answers) are `#[must_use]`
    already.
- **Reasons are a few plain words a permission prompt can show**, such as
  `deletes your home directory`. [Core](docs/design/core.md)

### Dependencies

- **No `unsafe`.** The workspace forbids it. [Architecture](docs/design/architecture.md)
- **Permissive dependencies only** (MIT, Apache-2.0, BSD and the like); no GPL,
  AGPL, LGPL or source-available licence, and `just deny` fails on one.
  [Architecture](docs/design/architecture.md)
- **tree-sitter moves only with its callers.** Its `links` key allows one
  version in a lockfile. So a caller that also links it holds it to the same
  version, and a bump here is a bump there.
  [Architecture](docs/design/architecture.md)
- **Rust only.** Checks and tools are Rust tests or binaries, never scripts in
  another language. [Architecture](docs/design/architecture.md) There are
  four exceptions:
  - The shell inside the steps of `.github/workflows/release.yml`. It
    decides whether a tag is a release, and which crates are still to
    publish. A Rust tool there would be compiled in the job that holds the
    publishing token.
  - The few lines of PowerShell that `tools/grammar-check` hands `pwsh`, to
    reach PowerShell's own parser. Only PowerShell (or .NET) can call it.
    The lines are embedded in its Rust, take every line as data, and run
    none.
  - The shell inside `.github/workflows/issue-labels.yml`. It only reads and
    labels issues through GitHub's API, so there is nothing to build.
  - The shell inside `.github/workflows/restart-mac.yml`. It only restarts a
    Mac job that got no machine, through GitHub's API.

  No other workflow and no file of the repository holds a script. [Releasing](docs/maintainers.md#releasing),
  [Shell](docs/design/shell/grammars.md#the-grammars-beside-the-real-shells)

### Tests

- **A new rule comes with cases of safe and risky lines**, each line with
  the verdict and the reason it should get, in a case file. The steps to
  add a shell rule are in
  [A new rule](docs/design/shell/code-map.md#a-new-rule).
  [Shell](docs/design/shell.md)
- **A test file is named by what it checks, never by a ticket, an issue or a
  review**.
  - A source file's own helpers are tested in its `#[cfg(test)] mod tests`.
  - What a crate does, and its edge cases, are tested in
    `crates/<crate>/tests/<what-it-checks>.rs`, with shared helpers in
    `tests/common`.
  - The front door is tested end to end in `crates/guards/tests`.

  A new
  file is added to the crate's `tests/suite.rs`, the binary that runs most
  of them. A file that must run alone (timing, process-wide state) is a
  `[[test]]` of the crate's `Cargo.toml` instead.
  [Architecture](docs/design/architecture.md#where-a-test-goes)
- **A plain case goes in a case file**, one line to a case, never in a Rust
  table. The file is `crates/<crate>/tests/cases/<what-it-checks>.cases`,
  checked by the test file of the same name. Every guard, the path model
  and the code reader have them. A line holds, in order:
  - the shell, and the paths;
  - the answer: `safe`, or the rules it must find, with a reason or effect
    where it matters;
  - ` | ` and the line exactly as written, with a few fixed escapes.

  The runner refuses a malformed line, an unknown field and a case that
  repeats another. These stay in Rust:
  generated cases, timing, tests of the API and of a structure, and the
  secrets guard's credential-shaped values. Rust builds those values, so
  that none sits in the repository. [CONTRIBUTING.md](CONTRIBUTING.md#case-files)
- **A fix adds a case line, not Rust**: the line that was judged wrong, with
  the answer it must get, in the case file of what it checks. Write Rust only
  when the case cannot be one line of a case file.
  [CONTRIBUTING.md](CONTRIBUTING.md#case-files)
- **Do not re-enable the disabled clippy lints**, and gate a deliberate panic
  behind `#[allow(..., reason = "...")]`.
- **A function stays under the line limit** (`too-many-lines-threshold` in
  `clippy.toml`, which denies `too_many_lines`). Logic is split into named
  steps. Only a genuine data table, one arm or row per program or rule, read
  top to bottom, carries
  `#[allow(clippy::too_many_lines, reason = "a table of ..., one arm each")]`.
  The limit only goes down.
  [Architecture](docs/design/architecture.md)
- **The coverage floor never goes down.**
  [CONTRIBUTING.md](CONTRIBUTING.md#the-gates)

### Comments

- **A comment starts with one summary line**: what the item is or does, in
  15 words at most, ending with a full stop. Details follow after a blank
  comment line. The test `tools/repo-check/tests/comment_style/` counts
  two kinds of doc comment in each crate. The first has a summary that is
  missing or longer. The second runs its summary into a second sentence
  before the blank line. Every crate's count is 0.
- **A summary is a sentence with a verb** that says what the item is, does
  or returns. The same test counts the summaries that open as no such
  sentence does, and every crate's count is 0:
  - "As [`place`], for a write";
  - a bare link, such as "[`read`] `code` in `language`";
  - "More of", "That is" or "Also whether";
  - an example, such as "`os.open(path, flags)`: a read";
  - a code span, on a function, such as "`text` single-quoted".
- **A function's summary opens with a verb in the third person**:
  "Returns", "Judges", "Reads", never "Return", "Judge" or "The …". A
  function that returns a `bool` may open with "Whether". The same test
  keeps two counts of function summaries:
  - an imperative: a capitalised first word that does not end in "s" and is
    not on the test's short list of other words, such as "The", "Whether"
    and "Python";
  - a noun phrase: any first word but "Whether" or a capitalised word
    ending in "s" (not "ss"). A short list of plural nouns, such as "Lines"
    and "Words", does not count as a verb.

  A summary that opens with a code span or a link is left to the count of
  summaries with no verb. Every crate's two counts are 0.
- **The summary rules hold in tests and tools too.** The test keeps the five
  summary counts for each crate's `tests` and `examples`. It keeps them for
  each package under `tools/` too.
  Every count is 0.
- **One idea per sentence, 30 words at most.**
  `tools/repo-check/tests/comment_style/` counts the sentences over 30
  words in each crate, and every crate's count is 0. A sentence with a
  second "which", a nested parenthesis, or a colon followed by a list cut by
  semicolons is two sentences or a list.
- **Three or more parallel cases are a list**, one case per line, each with
  its example in backticks.
- **Say what and why, not history.** No "used to", no ticket, no review.
  The test `tools/repo-check/tests/doc_style.rs` refuses the word review
  on a page. It allows only the few uses it lists, which name a process
  and not a past review.
- **Keep every fact and every example.** Shortening a comment never drops a
  case it named, nor a link.
- **Plain words.** Prefer the common word. A project term is defined once,
  in [Words](#words), rather than coined again.
- **Each sentence has a subject, a verb and an object**, so it reads once.
  The same test counts two kinds of compressed sentence in each crate, and
  every crate's count is 0:
  - a link followed by at most five words, such as "[`split_on`] a host
    with no drives";
  - a sentence that points back with "is that one".
- **A sentence names its subject.** One that opens with "That is" or "It is
  when" points back at the sentence before, so the reader reads that one
  twice. Write "The cwd is the folder it starts in", not "That is the folder
  it starts in". The same test counts these sentences in each crate and in
  each test or tool folder. Every count is 0. On a page, such a sentence is
  a compressed one.
- **Frozen files keep their code, not their docs.** A frozen file holds a
  hand-written quote or heredoc lexer, whose code is never changed:
  - `crates/code/src/pre_parse_scan/` and every file under it;
  - `crates/shell/src/pre_parse_limits/posix_literals.rs` and
    `cmd_literals.rs`;
  - `crates/shell/src/posix/line_continuations.rs`.

  The rule tables of `crates/shell/src/detect/` keep the bodies of their
  `match` arms too. A frozen file's doc comments (`///` and `//!`) follow
  every rule here, and the tests count them. Its plain `//` comments are
  part of the code, so they are not counted.
- **Pages follow the same rules.** `tools/repo-check/tests/doc_style.rs`
  counts the sentences over 30 words in each design page and each top-level
  page, and a page's count only goes down. It counts compressed sentences
  the same way. A design page over 800 lines starts with a "Read this
  first" section, and the test checks that too. No table cell holds more
  than 60 words: a longer one is prose below its table.

## Words

A few words mean one thing everywhere in the code:

| Word | Means |
|---|---|
| `at` | A position being read: a byte offset in a text, or an index in a list. Never anything else. A function that holds two positions names each by what it indexes (`word`, `byte`, `arg`), and neither is `at`. |
| unit | One program a command line runs, with its words, whichever grammar split the line. The shell guard judges a line unit by unit. |
| split | The walk of a line into units. `Split` holds everything the walk learns of the line, in groups. |
| reading | One way a command is read: as written, with braces spelled out, or with the values of its variables. When a line can be read two ways, both readings are judged and the riskier counts. |
| place, folder, location | A place is where a path lands, a `core::Place` (inside a workspace, home, a system folder). A folder is a directory on disk. A location is where the shell is, the folder its `cd`s moved it to. |
| dynamic | A value known only at run time: a variable (`$HOME`), a substitution (`$(pwd)`) or a glob (`*.txt`). Comments and pages say dynamic. A finding's reason, shown to the person, says "only known when it runs". |
| cwd, working folder | The folder a command starts in: the `cwd` field of `Paths`. Its `cd`s may then move the shell to another location. |
| lands, resolves to | Where a path ends up once `~`, `..`, links and the cwd are applied. A path lands in a place. |
| read whole, read in full | The code reader parsed every statement of the code and understood each one: `understand` says `Understood`. Code that is not read whole is never harmless. |

## Where to look

- Design pages: [docs/design/](docs/design/). They are
  [architecture](docs/design/architecture.md), [core](docs/design/core.md),
  [code](docs/design/code.md), [shell](docs/design/shell.md),
  [file](docs/design/file.md), [url](docs/design/url.md),
  [secrets](docs/design/secrets.md) and [script](docs/design/script.md).
- What belongs here: only what the code and `cargo`/`clippy` cannot tell you.
- A convention a coding agent gets wrong: add the fix here, as one line, with
  its detail on a design page.
