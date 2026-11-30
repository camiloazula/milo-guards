# milo-guards-code

Reads Python, JavaScript and Ruby code and says what it is certain to do
to files and what it runs, or that it does not understand it. Part of
[milo-guards](https://github.com/camiloazula/milo-guards); a reader, not a guard.

A shell line can hand an interpreter code (`python3 -c`, `node -e`, `ruby
-e`), and an agent can write a script or run a snippet directly. What
matters to a guard is which files the code deletes, writes, reads and
moves, and what it runs. This crate reads Python, JavaScript (Node, Bun and
Deno) and Ruby (behind its `ruby` feature, on by default) with their own
tree-sitter grammars and answers two questions of a piece of code:

- **What is it certain to do?** `read` gives the `Act`s the code makes, in
  order: a delete, a write, a read, a move, a program started, an
  environment changed, each with the paths it names. What the reader cannot
  follow comes out as `Act::Unread`, never left out.
- **Does it understand the code?** `understand` holds the code to a strict
  allow-list: a few plain statements whose every call, name and import is on
  a short list that only computes. Anything else is
  `Understanding::NotUnderstood`, and a caller must not take "no acts" for
  "does nothing" for such code.

The reader judges nothing. Whether a delete of a path is risky is the
caller's: the shell guard of milo-guards turns an act into what it already
judges (a delete is `rm -rf PATH`, a command line a script a shell reads).

**Code longer than 16 KiB is not read.** The reader reads at most 16 KiB of
code (`MAX_LEN`), a limit set by measurement that bounds the work any reading
takes: longer code is an `Act::Unread` and not understood. The
script guard calls it `unreadable`, and the shell guard calls such inline
code (`python3 -c`, `node -e`, `ruby -e`, a here-document) `unknown`, though
a line may be longer (64 KiB). The limit is 16 KiB, not longer, because the
costliest shape found past it takes more than the bar from about 24 KiB on
([#402](https://github.com/camiloazula/milo-guards/issues/402)); see "The
length limit" in the repository's
[docs/design/code.md](https://github.com/camiloazula/milo-guards/blob/main/docs/design/code.md#the-length-limit).

## Install

Through the front door, where it is the `code` feature (on by default) and
what the shell guard reads inline code with:

```toml
[dependencies]
milo-guards = "0.3"
```

Or on its own:

```toml
[dependencies]
milo-guards-code = "0.3"
```

If your program also links tree-sitter, it has to be on the 0.26 runtime:
tree-sitter allows one version per lockfile.

## Example

```rust
use milo_guards_code::{read, understand, Act, Arg, Language, Understanding};

// A snippet that computes is understood, and does nothing to a file.
let code = "print(1 + 1)";
assert!(read(Language::Python, code).acts.is_empty());
assert_eq!(
    understand(Language::Python, code),
    Understanding::Understood { imports: true },
);

// A delete is an act with the path it names, kept whatever the code is.
let code = "import shutil\nshutil.rmtree('/home/me')";
let reading = read(Language::Python, code);
assert!(matches!(&reading.acts[..], [Act::Remove(Arg::Known(path))] if path == "/home/me"));
assert_eq!(understand(Language::Python, code), Understanding::NotUnderstood);

// A name only known when the code runs is an argument it does not know.
let reading = read(Language::JavaScript, "require('fs').rmSync(process.argv[1])");
assert!(matches!(&reading.acts[..], [Act::Remove(Arg::Unknown(_))]));
```

Each function parses the code it is given. A caller that asks more than one
question of a piece of code, or reads several pieces of one line, asks them
through one `Budget` made for the whole: the code is parsed once for all its
questions, and all the readings share one bound on the work, so reading the
code inside code, or many pieces, does not multiply it.

```rust
use milo_guards_code::{Budget, Language, Understanding};

let code = "import shutil\nshutil.rmtree('/home/me')";
let budget = Budget::new(code.len());
let reading = budget.read(Language::Python, code);
// Answered from the same parse.
assert_eq!(budget.understand(Language::Python, code), Understanding::NotUnderstood);
assert!(budget.parses(Language::Python, code));
assert_eq!(reading.acts.len(), 1);
assert!(!budget.is_spent());
```

Code with a syntax error is not read through it: `read` gives an
`Act::Unread` alone. Code the reader stops on, past the work its budget
allows (counted, never timed), is not read either, and the budget is then
spent: every later question within it gets the cautious answer.

## Contract

Like every milo-guards crate: no I/O and no environment reads, deterministic
(the same input gives the same answer on every machine), no policy (it
reports, and what to do with a finding is the caller's), what cannot be read
is risky, and nothing it is given makes it panic. The rules are on the
repository's [guidelines](https://github.com/camiloazula/milo-guards/blob/main/GUIDELINES.md).

## License

MIT or Apache-2.0, at your option
([LICENSE-MIT](https://github.com/camiloazula/milo-guards/blob/main/LICENSE-MIT),
[LICENSE-APACHE](https://github.com/camiloazula/milo-guards/blob/main/LICENSE-APACHE)). Part of
[milo-guards](https://github.com/camiloazula/milo-guards); the API is on
[docs.rs](https://docs.rs/milo-guards-code).
