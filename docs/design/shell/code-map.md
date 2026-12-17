# Code map of the shell guard

This page says where each part of `crates/shell/src` lives. It is part of
[the shell guard's design](../shell.md). Paths below are under
`crates/shell/src/`.

## A line's journey

A line passes these steps in order. Each row names the folder that does the
step and the function to start reading at.

| Step | Where | Start at |
| --- | --- | --- |
| Refuse a line too tangled to parse | `pre_parse_limits.rs` | `over_pre_parse_limit` |
| Split the line into units | `unit/driver.rs` | `split_on` |
| Parse and walk a POSIX line | `posix/` | `posix::split` |
| Parse and walk a PowerShell line | `powershell/` | `powershell::split` |
| Parse and walk a cmd line | `cmd/` | `cmd::split` |
| Name a grammar's nodes | `node_kinds.rs` in each of the three | the constants |
| Keep what the walk learns | `unit/split.rs` and `unit/split/` | `Split` |
| Take wrappers off, read scripts | `launch/` | `launch::add` |
| Read inline Python, JavaScript, Ruby, Perl | `inline_code/` | `apply_all` |
| Find where a path lands | `path/`, and core's resolver | `ShellResolver` |
| Run the rules | `detect/` | `detect::judge::findings` |
| Answer `effect` | `effect/` | `effect` in `lib.rs` |
| Answer `explain` | `explain.rs` | `explain` in `lib.rs` |
| Answer `locate` | `located/` | `locate` in `lib.rs` |

`judge`, `effect`, `explain` and `locate` in `lib.rs` all start from the
same `Reading`: one split and one set of findings.

## The modules

One line for each `mod` in `lib.rs`.

| Module | What it holds |
| --- | --- |
| `brace_expansion` | The words a POSIX shell makes of `{a,b}` and `{1..3}` |
| `cmd` | The walk of a cmd line, with tree-sitter-batch |
| `detect` | The rules: one file or folder per kind of risk |
| `dotglob` | The options that let a wildcard match a leading dot |
| `effect` | The `effect` answer: does the line only read, and where |
| `explain` | The `explain` answer: the line as the rules saw it |
| `extended_glob` | zsh's `extendedglob` and how a word reads under it |
| `finding_message` | `Message`: a finding's reason and what to do instead |
| `fish_words` | fish's words, spelled as the POSIX grammar reads them |
| `git_bash` | A Windows program a POSIX line starts in Git Bash |
| `gnu_long_options` | GNU long options, and the starts of them that GNU accepts |
| `host_char_classes` | The characters a grammar reads by the host's C library |
| `inline_code` | Code given inline to an interpreter (`python3 -c`) |
| `launch` | Wrappers, interpreters and scripts: what a program runs |
| `located` | Where in the line each finding is, for `locate` |
| `parameter_trimming` | What `${x%p}`, `${x#p}` and `${x/p/w}` make of a value |
| `path` | Where a path argument lands, by its spelling |
| `posix` | The walk of a POSIX line, with tree-sitter-bash |
| `powershell` | The walk of a PowerShell line, its aliases and parameters |
| `pre_parse_limits` | The counts taken before a parse, and their limits |
| `sed_script` | What a `sed` script runs, writes and reads |
| `shell_startup` | Variables a shell runs later: `PS4`, `BASH_ENV` and more |
| `source_text` | Small helpers over the text of the line |
| `testing` | What only the crate's own tests read (`__testing`) |
| `unit` | A unit, the walk that makes units, and its helpers |
| `variable_values` | What a POSIX line sets its variables to |
| `zip_env_options` | The options `zip` reads from `ZIPOPT` and `ZIP` |

## The groups of `Split`

`Split` (`unit/split.rs`) is the walk's state. Each field is a group of
what belongs together. A method that needs one group is on that group's
type, so a call says which state it touches: `split.options.hide()`,
`split.locations.places()`. `Split`'s own methods are the steps that join
groups: `push`, `problem`, `write_at`, `begin_body` and more.

`unit/split.rs` holds the struct and a table of the groups: what each
holds and who reads it. Each group's type, with its methods, is in
`unit/split/state/`, in the file named here.

- `work` (`work_counts.rs`): how much work the walk did, against its limits.
- `platform` (`platform.rs`): what the caller and the line say of the machine.
- `output` (`output.rs`): the units, the files they read and write, the findings.
- `redirections` (`redirections.rs`): redirects, here-strings and descriptors.
- `locations` (`locations.rs`): the folder the `cd`s moved the line to.
- `powershell` (`powershell_state.rs`): PowerShell's stacks, aliases and drives.
- `cmd` (`cmd_state.rs`): cmd's drive and whether its extensions are on.
- `variables` (`variables.rs`): the shell variables the line sets and reads.
- `options` (`shell_options.rs`): the shell options that change what a word reaches.
- `program_env` (`program_env.rs`): what started programs get in their environment.
- `readings` (`readings.rs`): which reading of a command the units belong to.
- `reading_shell` (`reading_shell.rs`): the shell whose commands are being read.
- `notices` (`limit_notices.rs`): the findings about the line's limits, each said once.
- `depth` (`depth.rs`): how deep the walk is, and in what.
- `lists` (`and_or_lists.rs`): the `&&` and `||` list being read.
- `definitions` (`definitions.rs`): the functions and aliases the line defines.
- `bodies` (`body_records.rs`): loops, function bodies and later actions, to read again.
- `cds` (`cds.rs`): the `cd`s read, and where each is among the units.
- `zsh_repeat` (`zsh_repeat.rs`): zsh's `repeat` bodies.
- `effect_only` (`effect_only.rs`): what only `effect` reads.
- `placing` (`located/ranges.rs`, type `Ranges`): the ranges `locate` asks
  for; empty otherwise.
- `grammar` (`unit/driver.rs`): whether the grammar read the line cleanly; tests only.

`unit/split/state/` also holds the types the groups are made of:
`saved_places.rs` (`Place`, `Pwd`, `Moved`, `Exit`) and `location_stacks.rs`.

The steps that join groups are `impl Split` blocks in `unit/split/steps/`,
one file to a kind of step:

| File | Steps |
| --- | --- |
| `add_unit.rs` | adding a unit: `push`, and what a unit changes for the rest of the line |
| `bodies.rs` | loops, function bodies, traps and zsh `repeat`: reading them again |
| `folders.rs` | `cd`, `pushd`, `popd` and the location cmdlets: where the line is |
| `functions.rs` | functions and aliases: their bodies and their calls |
| `inline_code_notes.rs` | inline code: what it imports and reads, and code not read whole |
| `lists_and_pipes.rs` | `&&` and `\|\|` lists and pipelines |
| `opens_from.rs` | where a redirect or a started program opens its files from |
| `problems.rs` | findings: `problem` and the limits on readings with values |
| `redirects.rs` | redirects: `write_at` and what a redirect reads |
| `shell_flags.rs` | shell options that need more than their group: `extendedglob`, `autocd` |
| `variables.rs` | assigning, appending and carrying variables; `BASH_ENV` files |

Two more files add steps to `Split`: `located/split_ranges.rs` joins
`output` and `placing`, and `unit/driver.rs` keeps the `grammar` field.

## The two layers of `launch`

`launch/` takes the wrappers off a program and reads the scripts it runs. It
is two layers. The edge between them is that no file in `launch/read/` names
`Split`.

- `launch/read/` is pure. Each file reads one program or one family of
  programs, and answers with a `Launch`: what the program does with its
  arguments. `read/families.rs` holds `launch`, which picks the reader by the
  program's name from its `FAMILIES` table. A reader imports from `read/`
  and from the rest of the crate, never from `add/`.
- `launch/add/` is the driver. It takes `&mut Split` and applies a `Launch`.
  It names each reader by its path, such as `crate::launch::read::sudo::sudo`.

`launch.rs` holds the entry points (`add`, `add_readings`, `add_either`,
`starts_node`), the `Launch` enum and the limits. It also holds the list of
names the rest of the crate reads; each is defined in `read/`.

| File in `launch/add/` | What it does |
| --- | --- |
| `wrapper_loop.rs` | takes the wrappers off a unit, one at a time: `add_launched` |
| `outcomes.rs` | adds what the last launch says: the program, a script, inline code, input |
| `scripts.rs` | splits a script in its own grammar; reads `sh` scripts as bash and as dash |
| `alias.rs` | the aliases a line defines, and the uses of them |
| `program_steps.rs` | steps for one program that need the split: `find -exec`, `ZIPOPT` |

## Files with a folder of jobs

Each of these three files is short and holds the entry point. The folder
beside it holds one file to a job.

| File | What it holds |
| --- | --- |
| `posix/command.rs` | one command of the POSIX walk: `command_node`, `command`, and `declare`, `name=value` and `$(<file)` |
| `posix/command/parts.rs` | reading a command's nodes into `CommandParts`: its program, arguments, input and assignments |
| `posix/command/readings.rs` | adding the unit, and its other readings: zsh's, the brace lists', the variables' values |
| `posix/command/msys_words.rs` | `MsysWords`: the `//c` words Git Bash and MSYS2 change for a Windows program |
| `pre_parse_limits.rs` | the limits, `over_pre_parse_limit`, and `Counted`, the text as the counts read it |
| `pre_parse_limits/pipelines.rs` | `Openers` and `Pipelines`: the brackets open at once, and the pipes of each pipeline |
| `pre_parse_limits/posix_literals.rs` | the walk that finds a POSIX script's literal text, so the counts skip it |
| `pre_parse_limits/cmd_literals.rs` | the same for cmd: a string quoted on one line |
| `unit/variables.rs` | re-exports only, so the rest of the crate names each item here |
| `unit/variables/noted.rs` | `Noted`: the values a line gives the variables programs read |
| `unit/variables/known_names.rs` | the names programs read as arguments, settings, a path or a command line |
| `unit/variables/pwd.rs` | values written from the folder the line is in: `from_pwd` |
| `unit/variables/ruby.rs` | the variables Ruby, Perl, the JVM and version managers load code through, and their limits |
| `unit/variables/attributes.rs` | `NodeOptions`, and the `Attributes` that `declare` gives a variable |

## Debugging a verdict

To see how the guard read a line, run the `explain` example
(`crates/shell/examples/explain.rs`). It prints every unit, where each
argument lands, and what each rule found. [CONTRIBUTING.md](../../../CONTRIBUTING.md#debugging-a-verdict)
shows a run and how to read it.

## Where do I add…

- **A rule**: a file in `detect/`, and a case file in `crates/shell/tests/cases/`.
  A new `Rule` variant touches more; see [A new rule](#a-new-rule).
- **A wrapper** (a program that runs another): `launch/read/wrappers/`, and
  its program name in `launch/read/families.rs`.
- **The options of a program**: an `OptionSpec` (`unit/option_spec.rs`); for
  GNU long options, `gnu_long_options.rs`.

### A new rule

A new rule is a new `Rule` variant, and a minor release: it breaks each
caller's `match` on purpose. Do every step. The `match`es in `name`,
`rule_effect` and `names.rs` have no fallback arm, so the compiler stops
you at steps 2 to 4. A variant missing from `ALL` fails `names.rs`.

1. **The variant.** Add it to `Rule` in `lib.rs`, with a doc comment that
   says what it finds.
2. **`ALL` and `name`.** Add it to `Rule::ALL` (and raise the array's
   length), and give it a `snake_case` wire name in `Rule::name`. The name
   never changes once a caller uses it.
3. **Its effect.** Place it in `rule_effect` in `effect.rs`: does a finding
   of it mean the line changes something, only reads, or is unknown?
4. **The name test.** Add it to `expected` and to
   `check_all_lists_every_variant!` in `crates/shell/tests/names.rs`.
5. **The check.** Write a `Checker` method in a file under `detect/`, and
   call it from `judge_unit` in `detect.rs`.
6. **Its cases.** Add safe and risky lines to a case file in
   `crates/shell/tests/cases/`: its own `<rule>.cases`, with the test file
   `crates/shell/tests/<rule>.rs` beside it and a `mod` line in
   `crates/shell/tests/suite.rs`
   ([the test files](tests.md#which-file-holds-a-rules-cases)).
7. **The docs.** Add its wire name to the shell row of the rules table in `README.md`
   ("The rules a finding can carry") and a row to the table in
   [rules.md](rules.md). If it has a page of its own, link it from
   [the shell guard's design](../shell.md).
8. **The release.** Add a line under Unreleased in `CHANGELOG.md`, marked
   **Breaking:**, and set `next_bump := "minor"` in the `justfile`.

