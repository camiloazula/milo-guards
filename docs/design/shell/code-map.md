# Code map of the shell guard

This page says where each part of `crates/shell/src` lives. It is part of
[the shell guard's design](../shell.md). Paths below are under
`crates/shell/src/`.

## A line's journey

A line passes these steps in order. Each row names the folder that does the
step and the function to start reading at.

| Step | Where | Start at |
| --- | --- | --- |
| Split the line into units | `unit/driver.rs` | `split_on` |
| Refuse a script too tangled to parse | `pre_parse_limits.rs` | `over_pre_parse_limit` |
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

The pre-parse limits run inside the split, not before it. `script_in` in
`unit/driver.rs` calls `over_pre_parse_limit` on each script before it is
parsed: the line itself, and every script nested in it.

## The modules

One line for each `mod` in `lib.rs`.

| Module | What it holds |
| --- | --- |
| `cmd` | The walk of a cmd line, with tree-sitter-batch |
| `detect` | The rules: one file or folder per kind of risk |
| `effect` | The `effect` answer: does the line only read, and where |
| `explain` | The `explain` answer: the line as the rules saw it |
| `finding_message` | `Message`: a finding's reason and what to do instead |
| `git_bash` | A Windows program a POSIX line starts in Git Bash |
| `inline_code` | Code given inline to an interpreter (`python3 -c`) |
| `launch` | Wrappers, interpreters and scripts: what a program runs |
| `located` | Where in the line each finding is, for `locate` |
| `path` | Where a path argument lands, by its spelling |
| `posix` | The walk of a POSIX line, with tree-sitter-bash |
| `powershell` | The walk of a PowerShell line, its aliases and parameters |
| `pre_parse_limits` | The counts taken before a parse, and their limits |
| `programs` | What the guard knows of a program, read by both the split and the rules |
| `shell_startup` | Variables a shell runs later: `PS4`, `BASH_ENV` and more |
| `testing` | What only the crate's own tests read (`__testing`) |
| `unit` | A unit, the walk that makes units, and its helpers |
| `variable_values` | What a POSIX line sets its variables to |
| `words` | Helpers that read one word as a shell does: braces, globs, trimming |

## The split never imports the rules

The split stage reads a line into units before any rule runs. So no file
outside `detect/`, `effect/`, `located/`, `explain.rs` and `lib.rs` names
`crate::detect`. What both stages need to know of a program is in
`programs/`, and both import it from there. A test in
`tools/repo-check/tests/code_map.rs` keeps this true.

## `programs/`: what the guard knows of a program

Each file holds one family of programs. It reads their arguments and
says what they start, run or write. It judges nothing: the rules in
`detect/` do.

| File | What it holds |
| --- | --- |
| `programs/archives.rs`, `programs/archives/` | how `tar` and `zip` read their arguments; the commands they run through a shell |
| `programs/builtins.rs` | `STARTS_NOTHING`: the shell builtins that start no program |
| `programs/cloud_copies.rs` | how `rclone`, `gsutil` and `gcloud` name a local place; gcloud's release track |
| `programs/downloaders.rs`, `programs/downloaders/` | `DOWNLOADERS`; how `curl`, `wget` and `aria2c` read their options, where they save, what they log |
| `programs/editors.rs` | `EDITORS`; how `ex`, `vim` and their kin read their command line |
| `programs/gnu_long_options.rs` | GNU long options, and the starts of them that GNU accepts |
| `programs/item_cmdlets.rs` | which arguments of a PowerShell cmdlet name its items |
| `programs/sed_script.rs` | what a `sed` script runs, writes and reads |
| `programs/written_files.rs` | `written_by`: the files a program names as the ones it writes |
| `programs/zip_env_options.rs` | the options `zip` reads from `ZIPOPT` and `ZIP` |

What an interpreter or a wrapper runs is read in `launch/read/` instead,
with the rest of the launch readers. That includes the option lists of
Ruby and the JVM (`launch/read/interpreters/option_lists.rs`).

## `words/`: reading one word

`words/` holds helpers that read one word, or the text of the line, as a
shell does. None walks a line or judges a command.

| File | What it holds |
| --- | --- |
| `words/brace_expansion.rs` | the words a POSIX shell makes of `{a,b}` and `{1..3}` |
| `words/dotglob.rs` | the options that let a wildcard match a leading dot |
| `words/extended_glob.rs` | zsh's `extendedglob` and how a word reads under it |
| `words/fish_words.rs` | fish's words, spelled as the POSIX grammar reads them |
| `words/host_char_classes.rs` | the characters a grammar reads by the host's C library |
| `words/parameter_trimming.rs` | what `${x%p}`, `${x#p}` and `${x/p/w}` make of a value |
| `words/source_text.rs` | small helpers over the text of the line |

## Where each program lives

A program is read in one place and judged in others. This table names the
files for the programs asked about most. To find another, search for its
name in quotes (`"rsync"`).

| Program | Read (what it runs, writes, reads) | Judged |
| --- | --- | --- |
| `curl` | `programs/downloaders.rs`, `programs/downloaders/saves.rs`, `programs/downloaders/tables.rs` | `detect/send/web.rs` (what it sends), `detect/secrets/fetchers.rs` (keys it reads), `detect/files/outputs.rs` (files its settings name) |
| `wget` | the same as `curl` | the same as `curl` |
| `git` | `launch/read/git.rs` (its own options, `submodule foreach`) | `detect/code.rs` and `detect/code/` (config, hooks, work tree); `effect/programs.rs` |
| `tar` | `programs/archives/tar.rs`; the commands it runs, added in `launch/read/programs.rs` | `detect/archives.rs` (unpacks and writes), `detect/send/archives.rs` (packing a secret) |
| `rm` | its operands, in `detect/files.rs` (`deleting`) | `detect/removes.rs` (`delete`, `delete_link`) |
| `ssh` | `launch/read/named_commands/ssh.rs` (the remote command, the files its settings name) | `detect/containers_and_ssh.rs` (`ssh_configuration`), `detect/send/tables.rs` (`scp`, `sftp`) |
| `docker` | with the rules, in `detect/containers_and_ssh.rs` | `detect/containers_and_ssh/` (mounts, build, copy), `detect/resources/containers.rs` (containers and images it destroys) |
| `python` | `launch/read/interpreters/names.rs`, `launch/read/interpreters/options.rs`; inline code in `inline_code/` | `detect/runs.rs` (a script it runs) |
| `find` | `launch/read/find.rs`, `launch/read/find/` (what it searches and acts on); `-exec` in `launch/add/program_steps.rs` | `detect/files/handlers.rs` (`find_deletes`), `detect/listings.rs`; `effect/operands/listed_paths.rs` |
| `sed` | `programs/sed_script.rs` (its script) | `detect/files/sed.rs` (`sed -i`) |

## The rules' entry points

`detect::judge::findings` runs the rules. Its steps are methods of
`Checker` in `detect/judge.rs`: `note_writes`, `trace` (in `detect/send.rs`),
`judge_units`, `judge_reads`, `judge_writes`, `add_unread` and `finish`.
`judge_units` calls `judge_unit` (`detect.rs`) for each unit. That calls one
method per kind of rule, each in its own file:

| Method | File | What it judges |
| --- | --- | --- |
| `powershell_program_secret` | `detect/secrets.rs` | a file PowerShell runs or dot-sources as the program |
| `elevated` | `detect.rs` | `sudo` and the other programs that run as root |
| `reads` | `detect.rs` | a shell that runs what it reads from its input |
| `secrets` | `detect/secrets.rs` | the keys and credentials a program opens |
| `ruby_loaders` | `detect/loads.rs` | the variables Ruby and Perl load code through |
| `write_then_run` | `detect/runs.rs` | a script the line writes, then runs |
| `program_then_run` | `detect/runs.rs` | a script run by its path |
| `startup_then_run` | `detect/runs.rs` | a shell that runs a startup file (`BASH_ENV`) |
| `files` | `detect/files.rs` | deleting, moving, copying, archiving and writing files |
| `send` | `detect/send.rs` | sending a secret to another machine |
| `data` | `detect/data.rs` | database clients and the tools that drop data |
| `resources` | `detect/resources.rs` | containers, clusters, stacks and cloud resources |
| `mounts` | `detect/containers_and_ssh.rs` | a container that mounts a path of this machine |
| `builds` | `detect/containers_and_ssh/build.rs` | what an image build is sent |
| `container_copy` | `detect/containers_and_ssh/copy.rs` | a copy into or out of a container |
| `ssh_configuration` | `detect/containers_and_ssh.rs` | the files `ssh -F` and its kin read and write |
| `system` | `detect/system.rs` | disks, permissions, shutting down |
| `settings` | `detect/settings.rs` | services, the firewall and the system's settings |
| `code` | `detect/code.rs` | git's commands and config, awk, expect, `AppleScript` |

`files` dispatches again, by program, to methods in `detect/files.rs`,
`detect/files/`, `detect/removes.rs`, `detect/writes.rs`,
`detect/archives.rs` and `detect/editors.rs`. A finding is added by
`Checker::add` in `detect/note_finding.rs`.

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
`saved_places.rs` (`SavedLocation`, `Pwd`, `Moved`, `Exit`) and `location_stacks.rs`.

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
  GNU long options, `programs/gnu_long_options.rs`.
- **What both stages need to know of a program** (a list of names, how it
  reads its arguments): a file of its family in `programs/`.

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

