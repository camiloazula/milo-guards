# Code reader: code map

Where each part of `milo-guards-code` lives in `crates/code/src`. What the
reader does, and why, is in [the design page](../code.md). Paths below are
relative to `crates/code/src`.

## A question's route

Every public question starts in `lib.rs` and goes through a `Budget`, which
bounds the work one piece of code may cost. Each row names the file and the
function to start reading at.

| Step | Where | Start at |
| --- | --- | --- |
| Take the question, make a budget | `lib.rs` | `read`, `understand`, `parses`, `gives_input`, `gives_shell_a_list` |
| Pick the language's reader | `reader.rs` | `reader`, the `LanguageReader` trait |
| Scan the text before parsing, and refuse code too deep or too slow to parse | `pre_parse_scan/javascript.rs`, `pre_parse_scan/ruby/raw.rs`, `pre_parse_scan/perl.rs`; `pre_parse_scan.rs` re-exports them | `javascript_refusal`, `ruby_refusal`, `perl_refusal`; Python's checks are in `python.rs` |
| Parse within the budget | `parse_budget.rs` | `parse`, `Budget` |
| Walk the tree and find the calls | `python/walk.rs`, `javascript/walk.rs`, `ruby/walk.rs`, `perl/walk.rs` | `walk_all`, or the walk of each |
| Say what a call does | `python/calls.rs`, `javascript/calls.rs`, `ruby/calls.rs`, `perl/calls.rs` | `call` |
| Work out a path argument | `python/values.rs`, `javascript/values.rs`, `ruby/values.rs`, `perl/values.rs` | the values of each |
| Turn a file call into acts | `file_ops.rs` | `apply_file_op` |
| Mark the acts that change the environment | `literals.rs` | `mark_environment` |
| Answer `understand`: is it read whole? | `read_whole.rs` and `read_whole/` | `reads_whole` |

`read` gives the acts. `understand` runs the strict subset in `read_whole/`,
which is a separate allow-list: it never looks at what `read` found.

## The modules

One line for each `mod` in `lib.rs`.

| Module | What it holds |
| --- | --- |
| `act_sink` | Where the Python and JavaScript readers put the acts they find. |
| `arg` | `Arg`, one value the code hands to a call, as far as the reader knows it. |
| `argument_words` | The argument lists a call that starts a program may run with, one for each choice of a word's values, and their bounds. |
| `constants` | The strings each name is set to in the code, found before the walk. |
| `file_ops` | The calls that act on one or two paths the same way in Python and JavaScript: remove, move, link and the rest. |
| `javascript` | The JavaScript reader (Node, Bun, Deno). Its folder holds the walk, calls, imports, values and tables. |
| `literals` | What a literal stands for: environment names, modes, signals, and the modules a load names. |
| `node_kinds` | The grammar node kinds the readers compare with. Each language keeps its own list in its `node_kinds.rs`. |
| `parse_budget` | The `Budget`, the parse within it, and the helpers that walk a tree. |
| `perl` | The Perl reader, behind the `perl` feature. |
| `pre_parse_scan` | The scan of the text before a parse: bracket depth and the marks of slow shapes. Its lexers are frozen. |
| `python` | The Python reader. Its folder holds the walk, calls, imports, values, tables and the coding declaration. |
| `read_whole` | The strict subset `understand` holds code to, one file per language. |
| `reader` | The `LanguageReader` trait, and one reader for each language. |
| `resolved_names` | The names a Python or JavaScript reader works out once and keeps (`NameCache`). |
| `ruby` | The Ruby reader, behind the `ruby` feature. |
| `ruby_perl_shared` | What the Ruby and Perl readers share: a node's text, adding an act, the paths an argument names. |
| `source` | Where an act's path comes from: a node's ancestors and the parts a path is built of. |
| `testing` | Counts only the crate's own tests read, behind the internal `__testing` feature. |

## Inside a language's folder

Python and JavaScript are laid out the same way. Ruby and Perl are smaller.

| File | Python and JavaScript | Ruby | Perl |
| --- | --- | --- | --- |
| The walk | `walk.rs` | `walk.rs` | `walk.rs` |
| What each call does | `calls.rs` | `calls.rs`, `opens.rs`, `processes.rs` | `calls.rs`, `opens.rs` |
| Which name means which call | `call_kinds.rs` | `known.rs` | `calls.rs` and `tables.rs` |
| Methods on a value | `methods.rs` | in `calls.rs` | in `calls.rs` |
| Imports | `imports.rs` | none | none |
| Path and text values | `values.rs` | `values.rs`, `strings.rs` | `values.rs`, `shape.rs` |
| Lists of known names | `tables.rs` | `tables.rs` | `tables.rs` |
| The grammar's node kinds | `node_kinds.rs` | `node_kinds.rs` | `node_kinds.rs` |

## Where do I add…

- **A call that deletes, writes, moves or runs.** Add its name to the
  language's call table:
  - Python: `kind` in `python/call_kinds.rs` (`"shutil.rmtree"`).
  - JavaScript: `kind` in `javascript/call_kinds.rs` (`"rmSync"`).
  - Ruby: `known` in `ruby/known.rs`, with the names in `ruby/tables.rs`
    (`"rm_rf"`).
  - Perl: `call` in `perl/calls.rs`, with the names in `perl/tables.rs`
    (`"rmtree"`).

  Then add a case line to `crates/code/tests/cases/acts.cases`, with the
  acts it must give.
- **A call that is safe to read whole.** Add it to the language's file in
  `read_whole/`, and a case line to `crates/code/tests/cases/understand.cases`.
- **A new kind of path argument.** The language's `values.rs`.
- **A limit.** `parse_budget.rs` for the work a parse may do, and
  `pre_parse_scan.rs` for the depth and the slow shapes. The
  [Limits](../code.md#limits) section says what each bounds.

Every case file is checked by the test file of its name in `crates/code/tests`.
