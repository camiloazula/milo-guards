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

`split_on` reads the line in up to three passes:

- `first_pass` always runs;
- `again_for_psdrives` runs when the line makes a PowerShell drive;
- `again_for_extended_options` runs when a body may run with `extendedglob`
  or `autocd` on.

The pre-parse limits run inside the split, not before it. The function `script_in` in
`unit/driver.rs` calls `over_pre_parse_limit` on each script before it is
parsed: the line itself, and every script nested in it.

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
`KeptRanges`, the `placing` group. The walk calls them through `Split`'s
`launch`, `launch_at`, `place_finding` and `place_unread`, in
`unit/split/steps/placing.rs`. One kind of code in the answers makes a
`Split` of its own, in two files:

- `detect/data/behind.rs` (`judge_remote_command`) and `detect/data/options.rs`
  (`program_split`) each make a new `Split` for a command the line hands
  on. A database client runs it, or a container or another machine does.
  They walk it with `launch::add`, then judge it. They never write the
  line's own `Split`.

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
`judge_units` calls `judge_unit_with_views` (`detect.rs`) for each unit. It
calls `judge_unit` once for the unit, or once for each way a Windows host
reads it. `judge_unit` calls one method per kind of rule, each in its own
file:

| Method | File | What it judges |
| --- | --- | --- |
| `powershell_program_secret` | `detect/secrets.rs` | a file PowerShell runs or dot-sources as the program |
| `elevated` | `detect/elevation.rs` | `sudo` and the other programs that run as root |
| `runs_its_input` | `detect/runs_its_input.rs` | a shell that runs what it reads from its input |
| `secrets` | `detect/secrets.rs` | the keys and credentials a program opens |
| `ruby_loaders` | `detect/loads.rs` | the variables Ruby and Perl load code through |
| `write_then_run` | `detect/runs.rs` | a script the line writes, then runs |
| `program_then_run` | `detect/runs.rs` | a script run by its path |
| `startup_then_run` | `detect/runs.rs` | a shell that runs a startup file (`BASH_ENV`) |
| `file_ops` | `detect/files.rs` | deleting, moving, copying, archiving and writing files |
| `secrets_sent` | `detect/send.rs` | sending a secret to another machine |
| `databases` | `detect/data.rs` | database clients and the tools that drop data |
| `resources` | `detect/resources.rs` | containers, clusters, stacks and cloud resources |
| `mounts` | `detect/containers_and_ssh.rs` | a container that mounts a path of this machine |
| `builds` | `detect/containers_and_ssh/build.rs` | what an image build is sent |
| `container_copy` | `detect/containers_and_ssh/copy.rs` | a copy into or out of a container |
| `ssh_configuration` | `detect/containers_and_ssh.rs` | the files `ssh -F` and its kin read and write |
| `disks_permissions_and_power` | `detect/system.rs` | disks, permissions, shutting down, and Windows' settings |
| `macos_and_linux_settings` | `detect/settings.rs` | services, the firewall and the system's settings on macOS and Linux |
| `git_and_embedded_code` | `detect/git_and_embedded_code.rs` | git's commands and config, awk, expect, `AppleScript` |

`file_ops` dispatches again, by program, to methods in `detect/files.rs`,
`detect/files/`, `detect/removes.rs`, `detect/writes.rs`,
`detect/archives.rs` and `detect/editors.rs`. A finding is added by
`Checker::add` in `detect/note_finding.rs`.

`detect.rs` holds `Checker`, its constructor, `judge_unit` and the list of
rule files. The helpers the rules share are in files of their own:

- `detect/landings.rs`: where a path lands, as the rules ask it;
- `detect/pipeline_input.rs`: what a pipeline stage is handed;
- `detect/written_patterns.rs`: the files the line writes, by name or by
  pattern;
- `detect/shell_starts.rs`: which programs start a shell, and so run
  `BASH_ENV`.

## `Checker`'s methods by file

`Checker` has one `impl` block in each file below. The table names every
method of each block, so a method can be found without a search. A test in
`tools/repo-check/tests/code_map.rs` keeps it true: it fails on a method
missing here or named here and not there.

| File | Methods |
| --- | --- |
| `detect.rs` | `index_stages`, `judge_unit`, `judge_unit_with_views`, `link_sources`, `new`, `unit_as_read` |
| `detect/archives.rs` | `archive`, `pack_and_remove` |
| `detect/compressors.rs` | `compress`, `compressing`, `outputs_written`, `windows_compress`, `written_beside` |
| `detect/containers_and_ssh.rs` | `beyond_workspace`, `device_reach`, `judge_mounts`, `own_folder_writes`, `ssh_configuration` |
| `detect/containers_and_ssh/build.rs` | `builds` |
| `detect/containers_and_ssh/copy.rs` | `container_copy` |
| `detect/data.rs` | `client_args_as_read`, `client_given`, `client_writes`, `database_client_of`, `databases`, `judge_acts`, `judge_stages`, `judge_statements`, `program_writes`, `reads_program`, `run_program`, `statement_as_read`, `statements_fed_to` |
| `detect/data/behind.rs` | `compose_exec`, `container_exec`, `engine_exec`, `judge_behind`, `judge_remote_command`, `kube_exec`, `ssh` |
| `detect/data/embedded.rs` | `embedded_client`, `is_own_database`, `opens_own_file` |
| `detect/data/feed.rs` | `body_callers`, `enclosing_command`, `file_fed`, `input_redirecting_execs`, `input_source`, `line_input`, `passed_on`, `stage_output`, `stage_readings`, `stage_texts`, `stage_unseen` |
| `detect/data/tools.rs` | `line_scans_keys`, `mysqladmin`, `redis`, `scans_keys` |
| `detect/editors.rs` | `editor` |
| `detect/elevation.rs` | `elevated` |
| `detect/files.rs` | `archiving`, `deleting`, `file_ops`, `moving_and_copying`, `writing_content`, `writing_elsewhere`, `written_in_home` |
| `detect/files/cmd_commands.rs` | `search_deletes` |
| `detect/files/handlers.rs` | `cmd_copy`, `cmd_delete`, `content_targets`, `copy_files`, `dd_writes`, `download_files`, `export_files`, `find_deletes`, `item_content`, `link_files`, `make_files`, `move_files`, `named_outputs`, `other_downloads`, `remote_copies`, `remove_item`, `rename_item`, `robocopy`, `robocopy_files`, `rsync`, `secure_delete`, `sed_edits`, `set_item_property`, `split_files`, `write_content` |
| `detect/files/items.rs` | `copy_item`, `copy_item_to`, `copy_item_unsure`, `file_method`, `moved_items` |
| `detect/files/outputs.rs` | `git_default`, `git_value_ours`, `is_working_folder`, `settings_from_variable` |
| `detect/files/renames.rs` | `links_to`, `rename`, `rename_files`, `renamed_to` |
| `detect/files/sed.rs` | `sed_script_args` |
| `detect/git_and_embedded_code.rs` | `git_and_embedded_code`, `nircmd` |
| `detect/git_and_embedded_code/awk.rs` | `awk`, `awk_given`, `read_awk_programs`, `report_libraries` |
| `detect/git_and_embedded_code/git_commands.rs` | `git`, `git_global_config`, `git_subcommand` |
| `detect/git_and_embedded_code/git_config.rs` | `clone_config`, `git_config_files`, `git_config_includes`, `template_hooks`, `unread_config` |
| `detect/git_and_embedded_code/git_hooks.rs` | `husky`, `installs_hooks`, `pre_commit` |
| `detect/git_and_embedded_code/git_repository.rs` | `beside_workspace`, `git_exec_path`, `git_place_ours`, `git_repository` |
| `detect/git_and_embedded_code/git_work_tree.rs` | `git_work_tree`, `work_tree_folders` |
| `detect/judge.rs` | `inherit_writes_from`, `note_writes`, `take_writes_from` |
| `detect/landings.rs` | `changes_in`, `imports_in_workspace`, `landing_of`, `make_folder`, `place_into`, `protected_in`, `startup_file_words` |
| `detect/listings.rs` | `handed_by_get_item`, `handed_files`, `item_cmdlet_targets`, `list_items`, `listed_items`, `listed_paths` |
| `detect/loads.rs` | `has_templates`, `in_manager_home`, `loader_folders`, `location_template`, `option_loads`, `rake_test_files`, `ruby_loader_value`, `ruby_loaders`, `runs_loads` |
| `detect/note_finding.rs` | `add`, `add_from`, `add_whole`, `hedge_findings_since`, `ident_of`, `judge_loose_read`, `judging`, `keep_new_findings_once`, `moved_off`, `moved_off_from`, `same_ident`, `when_flagged` |
| `detect/patches.rs` | `patch` |
| `detect/pipeline_input.rs` | `pipeline_places`, `source_stage` |
| `detect/processes/unix.rs` | `killall`, `killall_options`, `pkill`, `stop_all`, `stop_named` |
| `detect/processes/windows.rs` | `judge_before`, `judge_listing`, `process_pipeline`, `stop_id`, `stop_picked`, `stop_process`, `taskkill`, `taskkill_filter`, `tskill`, `wmi_method`, `wmic_process` |
| `detect/removes.rs` | `delete`, `delete_found`, `delete_link`, `delete_matching`, `delete_one`, `delete_picked`, `move_away`, `move_from`, `move_link` |
| `detect/resources.rs` | `resources` |
| `detect/runs.rs` | `add_run_written`, `extension_then_run`, `list_separator`, `loads_from`, `names_written`, `program_then_run`, `rake_loads`, `ruby_folders`, `ruby_tool_loads`, `run_files`, `run_scripts`, `runs_descriptor`, `runs_outside`, `runs_outside_from`, `runs_redirected_file`, `runs_written`, `runs_written_from`, `startup_then_run`, `tool_option_loads`, `write_then_run` |
| `detect/runs_its_input.rs` | `runs_its_input` |
| `detect/secrets.rs` | `handed_by_stage_before`, `opened_by`, `powershell_program_secret`, `read_named`, `redirected_read`, `secret_held_below`, `secret_in`, `secret_in_candidates`, `secret_in_homes`, `secret_in_substituted`, `secrets`, `spelled_candidates` |
| `detect/secrets/homes.rs` | `home_path_of`, `home_places`, `homed_unit`, `partly_homed` |
| `detect/send.rs` | `judge_sending_call`, `say_flow_limits`, `say_secret_sent`, `secrets_sent`, `send_emptied`, `send_input`, `send_uploads`, `trace_secrets` |
| `detect/send/copies.rs` | `found_secret`, `found_workspace`, `input_sources`, `judge_remote_copy`, `listed_secret`, `lists_dotfiles`, `printed_before`, `send_copied_sources`, `sftp_batch` |
| `detect/send/secrets.rs` | `archived_secret`, `emptied`, `hit_as_written`, `named_by_caller`, `named_names`, `named_send`, `place_behind`, `secret_named`, `secret_of`, `secret_place`, `secret_read`, `words_by_links`, `words_of_pattern`, `words_of_place`, `words_written`, `workspace_holder` |
| `detect/send/trace.rs` | `all_copies`, `can_send`, `copied_secret`, `follow_calls`, `function_calls`, `placed_copy`, `read_here_texts`, `read_redirects`, `read_units`, `secret_variables`, `secret_writes`, `trace_with`, `with_copied_secrets` |
| `detect/settings.rs` | `macos_and_linux_settings` |
| `detect/settings/daemons.rs` | `chkconfig`, `disable_service`, `init_script`, `launchctl`, `launchctl_defaults`, `launchctl_paths`, `launchctl_stops`, `rc_service`, `rc_update`, `service`, `service_action`, `service_folder`, `shell_runs_init_script`, `stop_service`, `sv`, `systemctl`, `update_rc` |
| `detect/settings/filters.rs` | `accepts_by_default`, `firewall_cmd`, `iptables`, `nft`, `pfctl`, `socketfilterfw`, `ufw` |
| `detect/settings/firewall.rs` | `input_texts`, `loads_may_add_rules`, `nft_loads`, `restore_loads` |
| `detect/settings/macos.rs` | `defaults`, `hostname`, `machine_wide`, `own_domain_file`, `pmset`, `set_commands`, `set_options`, `tmutil` |
| `detect/settings/security.rs` | `apparmor_parser`, `auditctl`, `bootctl`, `csrutil`, `efibootmgr`, `grub_editenv`, `grubby`, `nvram`, `selinux_file`, `selinux_landing`, `semanage`, `semodule`, `setenforce`, `spctl`, `sysctl` |
| `detect/settings/services.rs` | `brew_services`, `dinitctl`, `insserv`, `rcctl`, `s6_rc`, `s6_svc`, `sysrc` |
| `detect/system.rs` | `chmod`, `disks_permissions_and_power`, `diskutil`, `kill` |
| `detect/system/handlers.rs` | `bcdedit`, `cipher`, `crontab`, `format_disk`, `icacls`, `init_runlevel`, `local_group_member`, `net_command`, `netsh`, `permissions`, `recovery_tools`, `registry`, `sc`, `schtasks`, `set_acl`, `shutdown`, `systemctl_power` |
| `detect/writes.rs` | `add_once`, `copy_destination`, `copy_into`, `copy_to`, `copy_to_each`, `write`, `write_as`, `write_folder`, `write_to` |
| `detect/written_patterns.rs` | `add_pattern`, `note_written`, `pattern_written`, `written_anywhere` |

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
- `placing` (`located/ranges.rs`, type `KeptRanges`): the ranges `locate` asks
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
| `placing.rs` | the ranges `locate` asks for: `launch`, `place_finding` and the `placing` group's methods |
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
5. **The check.** Write a `Checker` method in a file under `detect/`, and
   call it from `judge_unit` in `detect.rs`.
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

