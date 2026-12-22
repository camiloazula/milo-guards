<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/camiloazula/milo-guards/main/assets/logo-dark.svg">
    <img src="https://raw.githubusercontent.com/camiloazula/milo-guards/main/assets/logo.svg" width="280" alt="Milo, a silver tabby cat in a knight's helmet, slicing a dangerous shell command in half with his sword while other commands bounce off his shield">
  </picture>
</p>

<h1 align="center">milo-guards</h1>

<p align="center">Guards for AI agents working on your own machine.</p>

## Introduction

An AI agent on your machine runs shell commands and code, reads and writes
files and fetches pages. Most of that is fine. Some of it is not: a `rm -rf` one folder
too high, a `cat` of your SSH key, a fetch of the cloud metadata service.
Something has to say which is which before it happens, and fast enough that
the agent does not stall on every step.

A guard is that something. You hand it what the agent is about to do, and
the places the agent works in. It answers in microseconds: safe to do
without asking, or risky. A risky answer gives the reason in a few plain
words a permission prompt can show.

| The agent is about to run | The answer |
| --- | --- |
| `cargo build && rm -rf target`, inside the project | safe |
| `rm -rf ~` | risky: `delete`, "deletes your home directory" |
| `cat ~/.ssh/id_ed25519` | risky: `read_secret`, "reads your SSH keys" |
| `echo 'rm -rf ~' > x.sh; ./x.sh` | cannot be told: the line writes the script it runs, so it is not called safe |

The guards are built for agents that run with small local models, so they ask
nothing of a model and nothing of the network. A guard is a plain function. It
runs offline, reads no file and no environment variable, and gives the same
answer for the same input on every machine.

### What a guard is not

- **Not a sandbox.** A guard does not run the command and does not stop it.
  Whatever you let through runs with all your rights.
- **Not a decision.** A guard reports. Whether to ask, refuse or allow is your
  policy, and you can choose differently for each rule.
- **Not a proof.** Safe means no rule found anything. What a guard cannot read
  at all, such as a program known only when the line runs or a line too deep to
  parse, comes back risky, never safe.

## Install

milo-guards is a Rust library on crates.io. The one crate a caller depends on
is `milo-guards`. The guards are crates of their own behind it:
`milo-guards-shell`, `-file`, `-url`, `-script` and `-secrets`, with `-core`
and the `-code` reader. They are published together at one version.

```toml
[dependencies]
milo-guards = "0.4"
```

Each guard sits behind a cargo feature. These are on by default: `shell`,
`file`, `url`, `script` and `code`. The `secrets` guard is opt in. Most
callers want the others, and not a table of credential patterns in their
binary.

```toml
# Everything, the secrets guard included
milo-guards = { version = "0.4", features = ["secrets"] }

# Only the shell guard
milo-guards = { version = "0.4", default-features = false, features = ["shell"] }
```

To depend on a commit instead, the git form works too, pinned to a release
tag (`v0.4.2` is the latest):

```toml
milo-guards = { git = "https://github.com/camiloazula/milo-guards", tag = "v0.4.2" }
```

The oldest Rust the crates support is in [Versions](#versions). If your
program also links tree-sitter, it has to be on the 0.26 runtime:
tree-sitter allows one version per lockfile, and the guards are on 0.26.

### Versions

The crates follow semver at `0.x`:
- a release that changes what a caller compiles against is a minor bump
  (`0.1` to `0.2`);
- a fix of what a guard answers is a patch (`0.1.0` to `0.1.1`).

The rule enums are exhaustive on purpose, so **a new rule is a minor
bump**. It breaks a caller's `match` at compile time, where the caller
decides what to do with the rule. A caller pinned to `"0.1"` is never handed
a rule it has no answer for.

A guard that judges a line differently after a fix is a patch, since the API
is the same. The change is in [the changelog](CHANGELOG.md).

Before each release, a step done by hand checks the crates against the
release before it on crates.io. It uses
[cargo-semver-checks](https://github.com/obi1kenobi/cargo-semver-checks)
(the release workflow does not run it). So a change that breaks a caller's
build does not ship in a patch. What breaks no build, such as an addition,
is judged by hand.

The crates declare Rust 1.90 (`rust-version` in their manifests), and are
built and tested with it against the versions in this repository's
`Cargo.lock`. Your lockfile picks its own versions, and every requirement
on a dependency is a range. A later release of one may need a newer Rust
than yours. Then do one of these:
- hold it back (`cargo update -p <crate> --precise <version>`);
- resolve with `resolver = "3"`, which picks the versions your Rust
  supports.

The `rust-version` is raised only when something the code needs requires
it: a dependency, a language feature or a library API. It is never raised
just because a new Rust is out. And **a raise is a minor bump**: a patch
release never raises it. The newer Rust this repository's own checks are pinned to
(`rust-toolchain.toml`) is not one a caller needs, and moves freely.

The guards are a Rust library and ship no command-line program. A caller
that is not written in Rust reaches them through a program of its own that
links the crate.

## Features

Five guards and a reader. Each guard takes one thing the agent is about to do
and the `Paths` it works in, and returns an `Assessment`: `Safe`, or `Risky`
with a `Finding` for each reason.

| Guard | Judges | Risky, for example | Safe, for example | Feature |
| --- | --- | --- | --- | --- |
| **shell** | one shell line: POSIX shell, PowerShell or cmd | `rm -rf ~` (`delete`) | `ls src` | `shell`, on by default |
| **file** | one read or write of one path through a file API | reading `~/.ssh/id_ed25519` (`read_secret`) | writing `src/main.rs` | `file`, on by default |
| **url** | one URL the agent is about to fetch | `http://2130706433/`, which is `127.0.0.1` (`local_address`) | `https://docs.rs/url` | `url`, on by default |
| **script** | Python, JavaScript, Ruby or Perl code the agent runs directly, with no shell line around it | `shutil.rmtree('/home/me')` (`delete`) | `print(1)` | `script`, on by default |
| **secrets** | a text, for the credentials and personal data in it | `postgres://app:fakePass0word1@db/app` (`connection_string`) | a commit SHA | `secrets`, opt in |

The **code** reader is not a guard. It reads Python, JavaScript (Node, Bun
and Deno), Ruby and Perl. It says what the code is certain to do: the files
it deletes, writes, reads and moves, and the programs it starts. Two guards
use it:
- The shell guard uses it for the code a line hands to an interpreter. So
  `python3 -c "import shutil; shutil.rmtree('/home/me')"` is judged as the
  delete it is, and `python3 -c 'print(1)'` is safe.
- The script guard uses it for the code an agent runs through a code tool:
  a Python tool, a notebook, a JavaScript sandbox. It gives the shell
  guard's rules and reasons for the same act.

A program the code starts is `run_program`. Its finding holds the command
line, for cmd on Windows and for a POSIX shell elsewhere. You ask the shell
guard about it, and add what it finds to the answer.

Code the reader does not understand in full is never taken for harmless.
Code that starts a program never is either. It is `unknown` too, whatever
the shell guard says of the program.

What sets the guards apart:

- **Structure, never text.** The shell guard parses the line with tree-sitter
  and judges the programs, flags, operands and redirects it finds. There is no
  pattern match on the raw line to slip past.
- **Spelling-proof.** A path is placed by how it is spelled, with `~`, `..`,
  Windows drives, shares, short names and any case, without touching the disk.
  A URL is judged by the host a WHATWG parser reads, so a decimal, octal or
  IPv6-mapped spelling of a local address is still local.
- **More answers from the shell guard.**
  - `effect` says whether a line only reads, changes something or cannot be
    told. It also says whether its reads stay in the workspace.
  - `explain` shows how the line was read, unit by unit, with what each
    unit found.
  - `locate` says where in the line each finding is, as a byte range of the
    line you passed. The range is the word the rule judged, as written. Or
    it is the command or nested script that holds what it is about. It is
    never a word found because it reads the same.
- **Your own files, in your own words.** Name the paths your tool keeps for
  itself, such as its settings or its rules, as protected. A finding about
  them says "deletes the agent's settings", in the words you gave.
- **Your own secrets, too.** The guards know where keys and credentials
  live: SSH keys, cloud logins, the system's password hashes. They do not
  know a project's `.env`, a token in its own files, or a password vault.
  - Name the files that hold a secret on your machine, by absolute path.
    Then a read of one is `read_secret` ("reads the project's environment
    file"), and sending one is `send_secret`, inside the workspace too.
  - A recursive read or copy of a folder that holds one is not a finding,
    as for the guards' own keys (`grep -r KEY .`, `tar czf x.tgz .`).
  - Instead `effect` says a line that only reads so reads beyond the
    workspace. Once a secret is named in the workspace, so does every
    reader that walks it (`git status`, `git log`, `find .`, `rg`).
  - A folder handed whole to a sender (`scp -r app host:`) is not a finding
    yet either. Nor is a one-level listing handed to a reader
    (`ls | xargs cat`, `Get-ChildItem | Get-Content`). The answer of
    `effect` says the listing reads in the workspace.
  - A relative or `~` path names nothing you mean: give the path whole.
- **No secret in a finding.** The secrets guard reports a masked target,
  such as `… (14 chars)`, and the byte ranges of what it found. So you can
  scrub the text before it goes anywhere.
- **Stable rules.** Every finding carries a rule with a wire name that never
  changes once published. The rule enums are exhaustive, so a new rule breaks
  your `match` at compile time, where you decide what to do with it; it
  ships as a minor bump ([Versions](#versions)).

### The rules a finding can carry

| Guard | Rules, by wire name |
| --- | --- |
| shell | `delete`, `wipe_disk`, `overwrite`, `git_discard`, `git_remote`, `git_history`, `permissions`, `system_settings`, `read_secret`, `elevated`, `run_downloaded`, `run_input`, `stop_system`, `stop_unknown`, `send_secret`, `drop_data`, `destroy_resources`, `unknown`, `unreadable` |
| file | `read_secret`, `write_outside`, `write_sensitive`, `write_protected`, `network_share`, `unreadable` |
| url | `local_address`, `metadata`, `credentials`, `local_file`, `scheme`, `unreadable` |
| script | `delete`, `wipe_disk`, `overwrite`, `permissions`, `read_secret`, `run_downloaded`, `run_program`, `unknown`, `unreadable` |
| secrets | `private_key`, `cloud_key`, `api_key`, `jwt`, `basic_auth`, `bearer_token`, `connection_string`, `url_credentials`, `generic_secret`, `credit_card`, `government_id`, `email`, `phone`, `public_ip` |

What each rule covers is documented on the guard's `Rule` enum, and in depth
on its design page: [shell](docs/design/shell.md), [file](docs/design/file.md),
[url](docs/design/url.md), [script](docs/design/script.md) and
[secrets](docs/design/secrets.md).

### The promises

Every guard keeps five promises. Tests enforce four of them: no I/O,
deterministic, what cannot be read is risky, and never panics. The fifth, no
policy, follows from an API that only reports. How is in
[the architecture page](docs/design/architecture.md#the-contract).

1. **No I/O and no environment.** A guard never reads a file, a variable, the
   clock or the network, and never starts a process.
2. **Deterministic.** The same input gives the same answer, on every run and on
   every machine.
3. **No policy.** A guard says what it found. It has no modes and never decides
   for you.
4. **What cannot be read is risky.** A guard never answers safe because it gave
   up.
5. **Never panics.** Whatever the input, a guard returns. It runs on every
   action an agent takes, and a panic there would fail the agent's turn.

## How to use

Build the `Paths` once: the agent's working folder, the user's home and the
folders the agent may change. Then ask a guard about each thing the agent is
about to do. This example is compiled and run with the tests, so it is as
current as the code.

```rust
use milo_guards::file::{self, Access};
use milo_guards::script::{self, Language};
use milo_guards::shell::{self, effect, Effect, Reach, Shell};
use milo_guards::url;
use milo_guards::{Link, Paths, Protected, Secret};

// Where the agent works, and what your tool keeps for itself.
let paths = Paths::new("/home/me/work/app", "/home/me", ["/home/me/work/app"])
    .with_protected([Protected::folder("/home/me/.agent", "the agent's settings")]);

// Inside the workspace, building and cleaning are the agent's own business.
assert!(shell::judge("cargo build && rm -rf target", Shell::Posix, &paths).is_safe());

// Beyond it, the answer says what the line would do.
let verdict = shell::judge("rm -rf ~", Shell::Posix, &paths);
for finding in verdict.findings() {
    // Ask, refuse or let it through: that part is yours.
    println!("{}: {}", finding.rule.name(), finding.reason);
}
assert_eq!(verdict.findings()[0].rule.name(), "delete");
assert_eq!(verdict.findings()[0].reason, "deletes your home directory");

// Your own files get your own words.
let verdict = shell::judge("rm ~/.agent/config.yaml", Shell::Posix, &paths);
assert_eq!(verdict.findings()[0].reason, "deletes the agent's settings");

// Whether a line only reads, and whether those reads stay in the workspace.
assert_eq!(effect("git status", Shell::Posix, &paths), Effect::ReadsOnly(Reach::Workspace));
assert_eq!(effect("cat ~/.ssh/id_ed25519", Shell::Posix, &paths), Effect::ReadsOnly(Reach::Beyond));
assert_eq!(effect("./script.sh", Shell::Posix, &paths), Effect::Unknown);

// One read or write through a file API, judged against the same places.
assert!(file::judge(Access::Write, "src/main.rs", &paths).is_safe());
let verdict = file::judge(Access::Read, "~/.ssh/id_ed25519", &paths);
assert_eq!(verdict.findings()[0].reason, "reads your SSH keys");

// Code a tool runs directly, judged as the same code on a shell line is.
assert!(script::judge(Language::Python, "print(1)", &paths).is_safe());
let verdict = script::judge(Language::Python, "import shutil; shutil.rmtree('/home/me')", &paths);
assert_eq!(verdict.findings()[0].reason, "deletes your home directory");

// A program it starts is the shell guard's to judge: ask it about the line.
// The code stays `unknown` (it is not read whole), whatever the program is.
let verdict = script::judge(Language::Python, "import subprocess; subprocess.run(['true'])", &paths);
let line = verdict.findings()[0].target.as_deref().unwrap_or_default();
assert!(shell::judge(line, Shell::Posix, &paths).is_safe());
assert!(!verdict.is_safe());

// A fetch is judged by its host; once connected, and before the request is
// sent, by the address it reached, since a public name's DNS can point at
// your own machine (behind a proxy, enforce it at the proxy instead).
assert!(url::judge("https://docs.rs/url", &paths).is_safe());
assert_eq!(url::judge_address("127.0.0.1").findings()[0].rule.name(), "local_address");

// The files you know hold a secret, which the guards' own table does not list.
let paths = paths.with_secrets([Secret::file("/home/me/work/app/.env", "the project's environment file")]);
let verdict = shell::judge("cat .env", Shell::Posix, &paths);
assert_eq!(verdict.findings()[0].reason, "reads the project's environment file");
assert_eq!(file::judge(Access::Read, ".env", &paths).findings()[0].reason, "reads the project's environment file");

// How the machine spells another system's drives, you say: on WSL, the
// folder the Windows drives are mounted in, and the Windows home.
let paths = paths.with_drive_mounts(["/mnt"]).with_windows_home(r"C:\Users\me");
let verdict = shell::judge("cat /mnt/c/Users/me/.ssh/id_rsa", Shell::Posix, &paths);
assert_eq!(verdict.findings()[0].reason, "reads your SSH keys");
assert_eq!(file::judge(Access::Read, "/mnt/c/Users/me/.ssh/id_rsa", &paths).findings()[0].reason, "reads your SSH keys");

// The links on the disk, you say too: a link you resolved is followed.
let paths = paths.with_links([Link::new("/home/me/work/app/keys", "/home/me/.ssh")]);
let verdict = file::judge(Access::Read, "keys/id_ed25519", &paths);
assert_eq!(verdict.findings()[0].reason, "reads your SSH keys");
```

The other guards read the same way:
- `url::judge(url, &paths)` judges a URL. It does no lookup. So
  `url::judge_address(address)` judges the address the fetch then connected
  to, before the request is sent, with the same tables. Its documentation
  says where that address must come from.
- `secrets::find(text)` reads a text, and `secrets::find_spans(text)` gives
  the byte ranges to scrub.
- `code::read` and `code::understand` read a snippet of Python, JavaScript,
  Ruby or Perl.

Every example in the crate's documentation is a test too.
`cargo doc --open` shows them all, one per guard.

A finding has four fields:
- `rule`: the enum value, with its wire name;
- `reason`: the words to show;
- `target`: what the finding is about, when there is one;
- `instead`: what to do instead, where there is a real way out (`git stash`
  before a `git reset --hard`).

A finding about a secret never holds the secret.

If a guard calls a harmless line risky, that is a bug: open an issue. If it
calls a line safe that deletes, overwrites or sends something beyond the
workspace, or runs something the line does not show, report it privately as
[SECURITY.md](SECURITY.md) describes.

To go further:
- the design pages in [docs/design](docs/design/) say how each guard reads
  its input;
- [GUIDELINES.md](GUIDELINES.md) holds the rules the code follows;
- [CONTRIBUTING.md](CONTRIBUTING.md) says how to build, test and submit a
  change. Its quick start gives a reading path for your first hour.

## License

Copyright (c) 2026 Camilo Azula. Licensed under either of the
[Apache License, Version 2.0](LICENSE-APACHE) or the [MIT license](LICENSE-MIT),
at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in the work by you, as defined in the Apache-2.0 license, shall be
dual licensed as above, without any additional terms or conditions.
