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
same `JudgedLine`: one split and one set of findings.

`split_on` reads the line in up to three passes:

- `first_pass` always runs;
- `again_for_psdrives` runs when the line makes a PowerShell drive;
- `again_for_extended_options` runs when a body may run with `extendedglob`
  or `autocd` on.

The pre-parse limits run inside the split, not before it. The function
`script_in` in `unit/driver.rs` calls `may_read_script` on each script before
it is parsed: the line itself, and every script nested in it.
`may_read_script` calls `over_pre_parse_limit`.

## The modules

One line for each `mod` in `lib.rs`.

| Module | What it holds |
| --- | --- |
| `arg` | `Arg`, the word type every module shares, and the readers of an argument list |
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

## The layers

The modules sit in four layers. The modules of a row name only what the row
allows: a whole module (`arg`), or one item of a module (`unit::Unit`). A
test in `tools/repo-check/tests/code_map.rs` reads this table. It holds
every file of the crate to it, comments included.

| Layer | Modules | May name |
| --- | --- | --- |
| The word | `arg` | no other module |
| The leaves | `words`, `path`, `programs` | `arg`, `words`, `path` and `programs`; and three items: `unit::Unit`, `unit::Split` and `powershell::Params` |
| The split | `unit`, `posix`, `powershell`, `cmd`, `launch`, `inline_code`, `variable_values`, `shell_startup`, `git_bash`, `pre_parse_limits`, `finding_message`, `testing` | any module but `detect` and `effect` |
| The answers | `detect`, `effect`, `located`, `explain` | any module |

- **The word.** `arg` holds `Arg`, what a program receives as one argument,
  and `OPAQUE`, what stands for an expansion in a template. It also holds
  the readers of an argument list: its flags, options and operands.
- **The leaves.** Each reads one word, one path or one program. A leaf may
  take a `Unit`, the walk's `Split` or a cmdlet's `Params` as an argument.
  It calls nothing in the walks.
- **The split.** It reads a line into units before any rule runs, so it
  never names the rules (`detect`) or the `effect` answer. What both stages
  need is lower down. For example, `programs/option_effects.rs` says what a
  wrapper's options do, and `words/expansions.rs` finds the expansions in a
  word. The values a loop gives a unit are in `variable_values/substitution.rs`.
- **The answers.** They read the split's units. `located` is one, but the
  split names it too: the walk keeps the ranges `locate` asks for.

`unit` names `Arg` and its readers again. So a module above the leaves
imports them with the rest of `unit`.

The answers only read the line's `Split`. `detect`, `effect` and `explain`
are handed a `&Split`, and its `&self` methods are all they use. The test
in `code_map.rs` keeps it so: no file of theirs names `&mut Split` or has an
`impl Split` block. The file `located/split_ranges.rs` holds steps of
`KeptRanges`, the `ranges` group. The walk calls them through `Split`'s
`launch`, `launch_at`, `locate_finding` and `locate_unread`, in
`unit/split/steps/ranges.rs`. One kind of code in the answers makes a
`Split` of its own, in three files:

- `detect/data/behind.rs` (`judge_remote_command`, `judge_ssh`),
  `detect/data/remote_deletes.rs` (`judge_remote_input`, `judge_nested_ssh`)
  and `detect/data/options.rs` (`words_split`, `program_split`) each make a new
  `Split` for a command the line hands on. A database client runs it, or a container or another machine
  does. A shell may read it from its input, or git may be given it in its
  config. They walk it with `launch::add` or the split, then judge it. They
  never write the line's own `Split`.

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
| `programs/option_effects.rs` | `OptionKind`: whether a program's options make it read or change; what a wrapper's own options do |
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
| `words/brace_expansion/lists.rs` | the words the brace lists of a scanned word stand for, and their bound |
| `words/dotglob.rs` | the options that let a wildcard match a leading dot |
| `words/expansions.rs` | the expansions in a word as written (`$x`, `${x:-y}`), and a part of a word as it was written |
| `words/extended_glob.rs` | zsh's `extendedglob` and how a word reads under it |
| `words/fish_words.rs` | fish's words, spelled as the POSIX grammar reads them |
| `words/fish_words/blocks.rs` | fish's `begin` and `end` blocks, spelled as the groups the grammar reads |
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
| `git` | `launch/read/git.rs` (its own options, `submodule foreach`) | `detect/git_and_embedded_code.rs` and `detect/git_and_embedded_code/` (`git_config.rs`, `git_hooks.rs`, `git_work_tree.rs`); `effect/programs.rs` |
| `tar` | `programs/archives/tar.rs`; the commands it runs, added in `launch/read/programs.rs` | `detect/archives.rs` (unpacks and writes), `detect/send/archives.rs` (packing a secret) |
| `rm` | its operands, in `detect/files.rs` (`judge_if_deletes`) | `detect/removes.rs` (`judge_delete`, `judge_delete_link`) |
| `ssh` | `launch/read/named_commands/ssh.rs` (the remote command, the files its settings name) | `detect/containers_and_ssh.rs` (`judge_ssh_configuration`), `detect/data/behind.rs` and `detect/data/remote_deletes.rs` (what it runs there), `detect/send/tables.rs` (`scp`, `sftp`) |
| `docker` | with the rules, in `detect/containers_and_ssh.rs` | `detect/containers_and_ssh/` (mounts, a mounted command, build, copy), `detect/resources/containers.rs` (containers and images it destroys) |
| `python` | `launch/read/interpreters/names.rs`, `launch/read/interpreters/options.rs`; inline code in `inline_code/` | `detect/runs.rs` (a script it runs) |
| `find` | `launch/read/find.rs`, `launch/read/find/` (what it searches and acts on); `-exec` in `launch/add/program_steps.rs` | `detect/files/handlers.rs` (`judge_find_deletes`), `detect/listings.rs`; `effect/operands/listed_paths.rs` |
| `sed` | `programs/sed_script.rs` (its script) | `detect/files/sed.rs` (`sed -i`) |

## The rules' entry points

`detect::judge::findings` runs the rules. It builds a `Checker`, the state
of one judging, and a `Judging`, which walks the line's units and redirects
with it. Its steps run in this order:

### The steps of `findings`

| Step | Type | File |
| --- | --- | --- |
| `inherit_writes_from` | `Checker` | `detect/judge.rs` |
| `note_writes` | `Checker` | `detect/judge.rs` |
| `trace_secrets` | `Checker` | `detect/send.rs` |
| `judge_units` | `Judging` | `detect/judge.rs` |
| `judge_reads` | `Judging` | `detect/judge.rs` |
| `judge_writes` | `Judging` | `detect/judge.rs` |
| `add_unread` | `Judging` | `detect/judge.rs` |
| `into_judged` | `Judging` | `detect/judge.rs` |

`inherit_writes_from` runs only for a program a database client runs, which
is judged as a line of its own. `judge_units` calls `judge_unit_in_each_parsing`
(`detect.rs`) for each unit. That calls `judge_unit` once for the unit, or
once for each way a Windows host reads it.

### The rules `judge_unit` calls

`judge_unit` calls one method per kind of rule, each in its own file:

| Method | File | What it judges |
| --- | --- | --- |
| `judge_powershell_program_secret` | `detect/secrets.rs` | a file PowerShell runs or dot-sources as the program |
| `judge_elevated` | `detect/elevation.rs` | `sudo` and the other programs that run as root |
| `judge_if_program_printed` | `detect/runs_its_input.rs` | a program whose name an `echo` in a substitution prints |
| `judge_runs_its_input` | `detect/runs_its_input.rs` | a shell that runs what it reads from its input |
| `judge_input_shown` | `detect/runs_its_input.rs` | the text the line shows that a shell reads and runs |
| `judge_secrets` | `detect/secrets.rs` | the keys and credentials a program opens |
| `judge_ruby_loaders` | `detect/loads.rs` | the variables Ruby and Perl load code through |
| `judge_write_then_run` | `detect/runs.rs` | a script the line writes, then runs |
| `judge_program_then_run` | `detect/runs.rs` | a script run by its path |
| `judge_startup_then_run` | `detect/runs.rs` | a shell that runs a startup file (`BASH_ENV`) |
| `judge_file_ops` | `detect/files.rs` | deleting, moving, copying, archiving and writing files |
| `judge_secrets_sent` | `detect/send.rs` | sending a secret to another machine |
| `judge_databases` | `detect/data.rs` | database clients and the tools that drop data |
| `judge_resources` | `detect/resources.rs` | containers, clusters, stacks and cloud resources |
| `judge_mounts` | `detect/containers_and_ssh.rs` | a container that mounts a path of this machine |
| `judge_builds` | `detect/containers_and_ssh/build.rs` | what an image build is sent |
| `judge_container_copy` | `detect/containers_and_ssh/copy.rs` | a copy into or out of a container |
| `judge_ssh_configuration` | `detect/containers_and_ssh.rs` | the files `ssh -F` and its kin read and write |
| `judge_disks_permissions_and_power` | `detect/system.rs` | disks, permissions, shutting down, and Windows' settings |
| `judge_macos_and_linux_settings` | `detect/settings.rs` | services, the firewall and the system's settings on macOS and Linux |
| `judge_git_and_embedded_code` | `detect/git_and_embedded_code.rs` | git's commands and config, awk, expect, `AppleScript` |

`judge_file_ops` tries each kind of file program in turn: `judge_if_deletes`,
`judge_if_moves_or_copies`, `judge_if_archives`, `judge_if_writes_content`
and `judge_if_writes_elsewhere`, in `detect/files.rs`. The first that knows
the program judges it. They call methods in `detect/files/`,
`detect/removes.rs`, `detect/writes.rs`, `detect/archives.rs` and
`detect/editors.rs`. A finding is added by `Checker::add_finding` in
`detect/note_finding.rs`.

A rule that changes what it found marks where its findings start with a
`FindingsMark` (in `detect/note_finding.rs`). Each step only adds to the end
of the findings, so a mark is all a step needs to name its own. The type's doc
names the marks the judging of a unit takes: `unit_start`, `others_start`
and `copy_start`.

`detect.rs` holds `Checker`, its constructor, `judge_unit` and the list of
rule files. The helpers the rules share are in files of their own:

- `detect/landings.rs`: where a path lands, as the rules ask it;
- `detect/pipeline_index.rs`: `PipelineIndex`, the stages of the line's
  pipelines, indexed once (a group of `Checker`'s fields);
- `detect/pipeline_input.rs`: what a pipeline stage is handed;
- `detect/written_patterns.rs`: `LineWrites`, the files the line writes, by
  name or by pattern (a group of `Checker`'s fields);
- `detect/runs/script_operands.rs`: which file a shell or an interpreter runs
  as its script;
- `detect/send/copied_secrets.rs`: the copies a line makes, and the files
  they put a secret into;
- `detect/shell_starts.rs`: which programs start a shell, and so run
  `BASH_ENV`;
- `detect/word_owners.rs`: `FindingWords`, the word each finding is about,
  found by where it is in memory (a group of `Checker`'s fields).

## How the methods of `Checker` are named

A method's name says what it does, so a call reads without opening its file:

- `judge_*` judges a program, a word or a part of the line, and adds what it
  finds: `judge_ssh`, `judge_delete_link`. A program's judge is
  `judge_<program>`, such as `judge_sv` or `judge_robocopy`.
- `judge_if_*` judges only when one condition holds, and returns whether it
  held. The condition is in the name:
  - `judge_if_deletes` judges `key` if it is a program that deletes;
  - `judge_if_secret_in_homes` reports a secret if a word names one below
    a dynamic folder.

  No other `judge_*` returns a `bool`.
- `add_*` and `say_*` add one finding: `add_finding`, `add_secret_sent`.
- `note_*` and `trace_*` record what the line writes, or where a secret
  flows, for the rules that run later: `note_writes`, `trace_secrets`.
- A predicate asks a yes-or-no question. It starts with `is_`, `has_`,
  `may_` or `can_`, or with a verb such as `reads_` or `opens_`:
  `is_beside_workspace`, `reads_client_program`.
- A lookup is named for the value it returns: `landing_of`,
  `secret_named_by`, `unit_with_homes_placed`.

## The methods of `Checker` and `Judging` by file

`Checker` has one `impl` block in each file below, and `Judging` has one in
`detect/judge.rs`. The table names every method of each block, so a method
can be found without a search. A test in
`tools/repo-check/tests/code_map.rs` keeps it true. It fails on a method
missing here, or named here and not there. It also checks the two tables of
the entry points against the source.

| File | Type | Methods |
| --- | --- | --- |
| `detect.rs` | `Checker` | `judge_unit`, `judge_unit_as_read`, `judge_unit_in_each_parsing`, `new` |
| `detect/archives.rs` | `Checker` | `judge_archiver`, `judge_pack_and_remove` |
| `detect/compressors.rs` | `Checker` | `files_written_beside`, `judge_compressor`, `judge_compressor_writes`, `judge_if_compressor_outputs`, `judge_windows_compress` |
| `detect/containers_and_ssh.rs` | `Checker` | `device_reach`, `judge_mounts`, `judge_ssh_configuration`, `own_folder_writes`, `place_beyond_workspace` |
| `detect/containers_and_ssh/command.rs` | `Checker` | `judge_container_command` |
| `detect/containers_and_ssh/build.rs` | `Checker` | `judge_builds` |
| `detect/containers_and_ssh/copy.rs` | `Checker` | `judge_container_copy` |
| `detect/data.rs` | `Checker` | `add_statements_fed_to`, `client_args_as_read`, `database_client_of`, `files_client_writes`, `judge_client_acts`, `judge_client_given`, `judge_client_input_stages`, `judge_client_program`, `judge_databases`, `judge_shown`, `judge_shown_line`, `judge_statements`, `note_client_program_writes`, `note_line_writes`, `note_program_writes`, `reads_client_program`, `statement_as_read` |
| `detect/data/behind.rs` | `Checker` | `judge_compose_exec`, `judge_container_exec`, `judge_engine_exec`, `judge_kube_exec`, `judge_remote_command`, `judge_remote_database_clients`, `judge_ssh` |
| `detect/data/embedded.rs` | `Checker` | `is_own_database`, `judge_embedded_client`, `opens_own_file` |
| `detect/data/feed.rs` | `Checker` | `add_line_input`, `callers_of_enclosing_body`, `enclosing_command`, `input_passed_through`, `input_redirecting_execs`, `input_source`, `is_fed_a_file`, `read_stage_output`, `shown_input`, `stage_output`, `stage_output_findings`, `stage_prints_unseen_text` |
| `detect/data/remote_deletes.rs` | `Checker` | `input_given`, `judge_deletes_there`, `judge_nested_ssh`, `judge_remote_deletes`, `judge_remote_input` |
| `detect/data/tools.rs` | `Checker` | `judge_mysqladmin`, `judge_redis`, `line_scans_keys`, `scans_keys` |
| `detect/editors.rs` | `Checker` | `judge_editor` |
| `detect/elevation.rs` | `Checker` | `judge_elevated` |
| `detect/files.rs` | `Checker` | `judge_file_ops`, `judge_if_archives`, `judge_if_deletes`, `judge_if_moves_or_copies`, `judge_if_write_in_home`, `judge_if_writes_content`, `judge_if_writes_elsewhere` |
| `detect/files/cmd_commands.rs` | `Checker` | `judge_del_search` |
| `detect/files/handlers.rs` | `Checker` | `content_targets`, `judge_cmd_copy`, `judge_cmd_del`, `judge_cp`, `judge_dd`, `judge_downloader_files`, `judge_export_files`, `judge_file_splitters`, `judge_find_deletes`, `judge_item_content`, `judge_ln`, `judge_make_files`, `judge_mv`, `judge_named_outputs`, `judge_other_downloads`, `judge_remote_copies`, `judge_remove_item`, `judge_rename_item`, `judge_robocopy`, `judge_robocopy_files`, `judge_rsync`, `judge_sdelete`, `judge_sed`, `judge_set_item_property`, `judge_write_content` |
| `detect/files/items.rs` | `Checker` | `judge_copy_item`, `judge_copy_item_to`, `judge_copy_item_unsure`, `judge_file_method`, `judge_moved_items` |
| `detect/files/outputs.rs` | `Checker` | `is_git_user_config`, `is_git_value_ours`, `is_working_folder`, `settings_from_variable` |
| `detect/files/renames.rs` | `Checker` | `judge_link_to`, `judge_rename`, `judge_rename_tool`, `judge_renamed_to` |
| `detect/files/sed.rs` | `Checker` | `sed_script_args` |
| `detect/git_and_embedded_code.rs` | `Checker` | `judge_git_and_embedded_code`, `judge_nircmd` |
| `detect/git_and_embedded_code/awk.rs` | `Checker` | `judge_awk`, `judge_awk_libraries`, `judge_awk_options`, `judge_awk_programs` |
| `detect/git_and_embedded_code/git_commands.rs` | `Checker` | `git_subcommand`, `judge_git`, `judge_git_global_config` |
| `detect/git_and_embedded_code/git_config.rs` | `Checker` | `judge_clone_config`, `judge_config_commands`, `judge_git_config_files`, `judge_git_config_includes`, `judge_template_hooks`, `judge_unread_config` |
| `detect/git_and_embedded_code/git_hooks.rs` | `Checker` | `judge_hook_install`, `judge_husky`, `judge_pre_commit` |
| `detect/git_and_embedded_code/git_repository.rs` | `Checker` | `is_beside_workspace`, `is_git_target_ours`, `judge_git_exec_path`, `judge_git_repository` |
| `detect/git_and_embedded_code/git_work_tree.rs` | `Checker` | `judge_git_work_tree`, `work_tree_folders` |
| `detect/judge.rs` | `Checker` | `inherit_writes_from`, `note_writes`, `take_writes_from` |
| `detect/judge.rs` | `Judging` | `add_unread`, `fresh_write_findings`, `into_judged`, `judge_other_folders`, `judge_reads`, `judge_units`, `judge_writes`, `new`, `redirect_write_findings` |
| `detect/landings.rs` | `Checker` | `imports_in_workspace`, `judge_changes_in`, `judge_make_folder`, `landing_of`, `protected_words_in`, `startup_file_words`, `write_landing_of` |
| `detect/listings.rs` | `Checker` | `handed_files`, `is_handed_by_get_item`, `item_cmdlet_targets`, `items_of_list_cmdlet`, `listed_items`, `listed_paths` |
| `detect/loads.rs` | `Checker` | `has_templates`, `is_in_manager_home`, `judge_loader_folders`, `judge_loads`, `judge_location_template`, `judge_rake_test_files`, `judge_ruby_loader_value`, `judge_ruby_loaders`, `option_loads` |
| `detect/note_finding.rs` | `Checker` | `add_finding`, `add_finding_read_from`, `add_line_finding`, `drop_repeated_findings`, `findings_mark`, `findings_since`, `hedge_findings_since`, `judge_read_of_unknown_path`, `judge_values_of`, `judge_when_flagged`, `note_failed_cd_except`, `note_failed_cd_since`, `point_at_same_word`, `take_findings_since`, `word_of` |
| `detect/patches.rs` | `Checker` | `judge_patch` |
| `detect/pipeline_input.rs` | `Checker` | `feeding_stage`, `pipeline_places` |
| `detect/processes/unix.rs` | `Checker` | `judge_killall`, `judge_killall_options`, `judge_pkill`, `judge_stop_all`, `judge_stop_named` |
| `detect/processes/windows.rs` | `Checker` | `judge_get_process_listing`, `judge_if_get_process_starts`, `judge_stop_id`, `judge_stop_picked`, `judge_stop_process`, `judge_taskkill`, `judge_taskkill_filter`, `judge_tskill`, `judge_wmi_method`, `judge_wmic_process`, `process_pipeline` |
| `detect/removes.rs` | `Checker` | `judge_delete`, `judge_delete_found`, `judge_delete_link`, `judge_delete_matching`, `judge_delete_one`, `judge_delete_picked`, `judge_move_away`, `judge_move_from`, `judge_move_link` |
| `detect/resources.rs` | `Checker` | `judge_resources` |
| `detect/runs.rs` | `Checker` | `add_run_written_finding`, `judge_extension_then_run`, `judge_loads_from`, `judge_program_then_run`, `judge_rake_loads`, `judge_ruby_folders`, `judge_ruby_tool_loads`, `judge_run_files`, `judge_run_scripts`, `judge_runs_descriptor`, `judge_runs_outside`, `judge_runs_outside_from`, `judge_runs_redirected_file`, `judge_runs_written`, `judge_runs_written_from`, `judge_startup_then_run`, `judge_tool_option_loads`, `judge_write_then_run`, `path_list_separator`, `writes_named_file` |
| `detect/runs_its_input.rs` | `Checker` | `judge_if_program_printed`, `judge_input_shown`, `judge_runs_its_input`, `note_input_writes`, `prints_as_written`, `texts_shown` |
| `detect/secrets.rs` | `Checker` | `handed_by_stage_before`, `judge_files_opened`, `judge_if_secret_held_below`, `judge_if_secret_in_candidates`, `judge_if_secret_in_homes`, `judge_if_secret_in_substituted`, `judge_powershell_program_secret`, `judge_read_named`, `judge_redirected_read`, `judge_secret_in`, `judge_secrets`, `path_candidates` |
| `detect/secrets/homes.rs` | `Checker` | `first_name_in_secret_folder`, `home_path_of`, `home_places`, `unit_with_homes_placed` |
| `detect/send.rs` | `Checker` | `add_flow_given_up`, `add_secret_sent`, `judge_emptied_names_sent`, `judge_input_sent`, `judge_secrets_sent`, `judge_sending_call`, `judge_uploads_sent`, `trace_secrets` |
| `detect/send/copied_secrets.rs` | `Checker` | `all_copies`, `copied_secret`, `placed_copy`, `writes_with_copied_secrets` |
| `detect/send/copies.rs` | `Checker` | `judge_copied_sources_sent`, `judge_input_sources`, `judge_remote_copy`, `judge_sftp_batch`, `listed_secret`, `lists_dotfiles`, `secret_found_by_find`, `text_printed_before`, `workspace_found_by_find` |
| `detect/send/secrets.rs` | `Checker` | `archived_secret`, `hit_if_holds_workspace`, `name_hit_as_written`, `place_behind_dynamic_folder`, `secret_named_by`, `secret_named_by_caller`, `secret_named_by_given_writes`, `secret_unit_reads`, `secret_words_of_place`, `unit_with_empty_values_dropped`, `unit_with_unknown_folders_named`, `unit_with_words_named`, `words_of_pattern`, `words_of_place`, `words_through_links`, `words_written` |
| `detect/send/descriptors.rs` | `Checker` | `descriptor_moves`, `may_open_network`, `redirect_opens`, `redirect_targets`, `secret_redirected_in`, `trace_descriptors` |
| `detect/send/trace.rs` | `Checker` | `can_send`, `function_calls`, `pass_reads_on`, `secret_variables`, `secret_writes`, `trace_calls`, `trace_here_texts`, `trace_redirects`, `trace_secrets_once`, `trace_unit_reads` |
| `detect/settings.rs` | `Checker` | `judge_macos_and_linux_settings` |
| `detect/settings/daemons.rs` | `Checker` | `judge_chkconfig`, `judge_disable_service`, `judge_if_launchctl_defaults`, `judge_init_script`, `judge_init_script_run`, `judge_launchctl`, `judge_launchctl_stops`, `judge_rc_service`, `judge_rc_update`, `judge_service`, `judge_service_action`, `judge_stop_service`, `judge_sv`, `judge_systemctl`, `judge_update_rc`, `launchctl_paths`, `service_folder` |
| `detect/settings/filters.rs` | `Checker` | `accepts_by_default`, `judge_firewall_cmd`, `judge_iptables`, `judge_nft`, `judge_pfctl`, `judge_socketfilterfw`, `judge_ufw` |
| `detect/settings/firewall.rs` | `Checker` | `loads_may_add_rules`, `nft_may_load_rules`, `restore_may_load_rules`, `texts_fed_to` |
| `detect/settings/macos.rs` | `Checker` | `is_own_domain_file`, `judge_defaults`, `judge_hostname`, `judge_pmset`, `judge_set_commands`, `judge_set_options`, `judge_tmutil`, `may_be_machine_wide` |
| `detect/settings/security.rs` | `Checker` | `judge_apparmor_parser`, `judge_auditctl`, `judge_bootctl`, `judge_csrutil`, `judge_efibootmgr`, `judge_grub_editenv`, `judge_grubby`, `judge_nvram`, `judge_semanage`, `judge_semodule`, `judge_setenforce`, `judge_settings_file`, `judge_settings_landing`, `judge_spctl`, `judge_sysctl` |
| `detect/settings/services.rs` | `Checker` | `judge_brew_services`, `judge_dinitctl`, `judge_insserv`, `judge_rcctl`, `judge_s6_rc`, `judge_s6_svc`, `judge_sysrc` |
| `detect/system.rs` | `Checker` | `judge_chmod`, `judge_disks_permissions_and_power`, `judge_diskutil`, `judge_kill` |
| `detect/system/handlers.rs` | `Checker` | `judge_bcdedit`, `judge_cipher`, `judge_crontab`, `judge_disk_tool`, `judge_icacls`, `judge_init_runlevel`, `judge_local_group_member`, `judge_net`, `judge_netsh`, `judge_permission_change`, `judge_recovery_tools`, `judge_reg`, `judge_sc`, `judge_schtasks`, `judge_set_acl`, `judge_shutdown`, `judge_systemctl_power` |
| `detect/writes.rs` | `Checker` | `add_finding_once`, `judge_content_write`, `judge_copy_destination`, `judge_copy_into`, `judge_copy_to`, `judge_copy_to_each`, `judge_folder_write`, `judge_write_as`, `judge_write_to` |
| `detect/written_patterns.rs` | `Checker` | `may_write_by_pattern`, `note_written`, `note_written_anywhere` |

## The groups of `Split`

`Split` (`unit/split.rs`) is the walk's state. Each field is a group of
what belongs together. The groups are private to `unit`. The rest of the
crate calls methods of `Split` named for what they read or do, so a call
never holds a group:

- a method on `&mut self` is how the walk writes a group:
  `split.turn_dotglob_on()`, `split.enter_branches(1)`;
- a method on `&self` reads one: `split.units()`, `split.redirects()`.

Each group's file in `unit/split/state/` ends with that group's
`impl Split` block, the methods the rest of the crate reaches it through.
The steps that join groups are methods of `Split` too: `push`, `problem`,
`write_at`, `begin_body` and more.

Four methods hand out a group, or part of one, by `&mut`, for code outside
`unit` that changes it in place:

- `variable_values_mut`: the POSIX walk notes each value it reads;
- `powershell_aliases_mut` and `powershell_defaults_mut`: the PowerShell
  walk notes aliases, functions and default parameter values;
- `reading_shell_mut`: `launch` picks the shell a script is read as.

`unit/split.rs` holds the struct and a table of the groups. For each group
it says what the group holds, the methods the walk writes it with, and
the methods the answers read it with. Each group's type, with its methods,
is in `unit/split/state/`, in the file named here.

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
- `ranges` (`located/ranges.rs`, type `KeptRanges`): the ranges `locate` asks
  for; empty otherwise.
- `grammar` (`unit/driver.rs`): whether the grammar read the line cleanly; tests only.

`unit/split/state/` also holds the types the groups are made of:
`saved_locations.rs` (`SavedLocation`, `Pwd`, `Moved`, `Exit`) and `location_stacks.rs`.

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
| `ranges.rs` | the ranges `locate` asks for: `launch`, `locate_finding` and the `ranges` group's methods |
| `problems.rs` | findings: `problem` and the limits on readings with values |
| `redirects.rs` | redirects: `write_at` and what a redirect reads |
| `shell_flags.rs` | shell options that need more than their group: `extendedglob`, `autocd` |
| `variables.rs` | assigning, appending and carrying variables; `BASH_ENV` files |

One more file adds steps to `Split`: `unit/driver.rs` keeps the `grammar`
field.

## The two layers of `launch`

`launch/` takes the wrappers off a program and reads the scripts it runs. It
is two layers. The edge between them is that no file in `launch/read/` names
`Split`.

- `launch/read/` is pure. Each file reads one program or one family of
  programs, and answers with a `Launch`: what the program does with its
  arguments. The file `read/families.rs` holds `launch`, which picks the reader by the
  program's name from its `FAMILIES` table. A reader imports from `read/`
  and from the rest of the crate, never from `add/`.
- `launch/add/` is the driver. It takes `&mut Split` and applies a `Launch`.
  It names each reader by its path, such as `crate::launch::read::sudo::sudo`.

`launch.rs` holds the entry points (`add`, `add_readings`, `add_either`,
`starts_node`), the `Launch` enum and the limits. It also holds the list of
names the rest of the crate reads; each is defined in `read/`.

| File in `launch/add/` | What it does |
| --- | --- |
| `wrapper_loop.rs` | takes the wrappers off a unit, one at a time: `add_launched`, one arm for each kind of `Launch` |
| `outcomes.rs` | adds what the last launch says: the program, a script, inline code, input |
| `scripts.rs` | splits a script in its own grammar (`add_script`, between `enter_script` and `leave_script`); reads `sh` scripts as bash and as dash |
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
| `unit/variables/argument_variables.rs` | `ArgumentVariables`: the values a line gives the variables programs read |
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
- **The options of a program**: an `OptionSpec` (`arg/option_spec.rs`); for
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
5. **The check.** Write a `Checker` method named `judge_<what>` in a file
   under `detect/`, and call it from `judge_unit` in `detect.rs`. Add it to
   both tables of [the rules' entry points](#the-rules-judge_unit-calls)
   and [the methods by file](#the-methods-of-checker-and-judging-by-file).
6. **Its cases.** Add safe and risky lines to a case file in
   `crates/shell/tests/cases/`, its own `<rule>.cases`. Put the test file
   `crates/shell/tests/<rule>.rs` beside it, and a `mod` line in
   `crates/shell/tests/suite.rs`
   ([the test files](tests.md#which-file-holds-a-rules-cases)).
7. **The docs.** Add its wire name to the shell row of the rules table in `README.md`
   ("The rules a finding can carry"). Add a row to the table in
   [rules.md](rules.md). If it has a page of its own, link it from
   [the shell guard's design](../shell.md).
8. **The release.** Add a line under Unreleased in `CHANGELOG.md`, marked
   **Breaking:**, and set `next_bump := "minor"` in the `justfile`.

