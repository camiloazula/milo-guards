# The rules

Part of [the shell guard's design](../shell.md).

This page lists the shell guard's rules and what each finds.
It covers what to do instead, how stopping processes is judged, and git's tags, submodules and abbreviated options.
It also covers running a download through `Invoke-Expression`, the Windows firewall, and why the rule enum is exhaustive.

Contents:

- [What to do instead](#what-to-do-instead)
- [Stopping processes by name](#stopping-processes-by-name)
- [Git tags and submodules](#git-tags-and-submodules)
- [Git's abbreviated long options](#gits-abbreviated-long-options)
- [Running a download through Invoke-Expression](#running-a-download-through-invoke-expression)
- [The Windows firewall](#the-windows-firewall)
- [The rule enum is exhaustive on purpose](#the-rule-enum-is-exhaustive-on-purpose)

A rule reads a unit's program, its flags, its operands and its redirects.
It never reads the raw text.
`echo "rm -rf /"` is safe, because the program is `echo`.

| Wire name | What it finds |
| --- | --- |
| `delete` | Deletes files beyond the workspace, the workspace itself, a sensitive or protected file, a dynamic path, or on another machine over `ssh`; archives such files with an option that deletes what it archives, or compresses them in place (`gzip ~/.bashrc`). More below the table. |
| `wipe_disk` | Formats, repartitions or writes over a disk, or over its free space (`cipher /w:C:\`, `sdelete -z C:`, `-c`), "wipes the free space of a disk"; `dd` writes to a dynamic file ([below](unknown-values.md#dynamic-values)). |
| `overwrite` | Writes into a file beyond the workspace, or a sensitive or protected one, or one a tool runs on its own; unpacks an archive into such a folder; writes an archive or a compressed file to such a file; changes files in a folder that holds a protected path. More below the table. |
| `git_discard` | Throws away work git cannot give back: uncommitted changes, untracked files, stashes, unmerged branches, tags deleted or moved, a submodule's changes. |
| `git_remote` | Rewrites or deletes branches on a remote. |
| `git_history` | Rewrites the repository's history, or what git keeps to recover it. |
| `permissions` | Changes permissions or ownership beyond the workspace or of a protected file, or opens files to everyone. |
| `system_settings` | Changes how the system runs: the registry, boot settings, restore points, accounts, the firewall, antivirus, script policy, scheduled tasks and jobs, and services on Windows; on macOS and Linux also security switches, the kernel's settings, the boot loader, services the system runs, Time Machine backups and machine-wide preferences ([below](machine-settings.md#machine-settings-on-macos-and-linux)). More below the table. |
| `read_secret` | Reads a key or a credential: a file a program opens, or a `<` redirect, that lands on a place core marks as holding one (a secret the caller names among them); also a disk, and what the kernel serves. See [Reading a key](secrets.md#reading-a-key). |
| `elevated` | Runs as root or administrator. |
| `run_downloaded` | Runs a script it downloads, through a pipe, `Invoke-Expression`, or code built from it (`[scriptblock]::Create((iwr …))`). |

More of the `delete` row:
- A delete of what a search finds in a folder that holds a protected path counts too (`find . -name x -delete`).
- So does [a delete `ssh` runs on another machine](databases.md#a-delete-ssh-runs-on-another-machine), where only temporary files are clear.
- Sysinternals' `sdelete` and `sdelete64` delete their operands that are no option.
  The options are `-s`, `-r`, `-q`, `-a`, `-p PASSES`, and the same with a `/`.
  Such a delete is judged as `Remove-Item -Recurse` judges it.

More of the `overwrite` row:
- A write through a database client counts too (`\o`, `.output`, `COPY … TO`).
- Copying files into such a folder counts as unpacking (`cpio -p`, `pax -rw`, `ditto`).
- So does unpacking to the absolute paths stored in an archive: `tar -xP`, `cpio --absolute-filenames`, `jar xP`, `unrar -ep3`.
  GNU `cpio -i`, `pax -r` and `python -m tarfile -e` without `--filter` do so by default.
- So does unpacking to paths renamed as it runs (`pax -s`).
- An archive or a compressed file written to such a file: `tar -cf ~/.bashrc src`, `gzip -d ~/.bashrc.gz`.
- A folder that holds a protected path, the workspace itself included, is changed by a patch, a checkout of paths or a move of a branch.
  A recursive copy or an unpack into it changes it too.
  Examples are `git apply p.diff`, `git pull` and `cp -r tmpl/. .`.

More of the `system_settings` row:
- On macOS and Linux a write to the account or sudoers files is one (`echo x >> /etc/passwd`, `sudo tee /etc/sudoers.d/me`). See [Settings files](machine-settings.md#settings-files).
- A scheduled task or job is a setting, since its action runs later.
  `schtasks /create`, `/change`, `/run` and `/delete` change one, with `-` for `/` too.
  So do `Register-ScheduledTask`, `Set-ScheduledTask`, `Register-ScheduledJob` and `Set-ScheduledJob`, whatever the action.
- A service on Windows is one too: `sc create`, `config` and `delete`, and `New-Service` ("creates a system service").
  In PowerShell the program is `sc.exe`, since `sc` is `Set-Content` there.
| `run_input` | Runs commands read from its input (a pipe, a here-document), whether or not the line shows them. |
| `stop_system` | Shuts the computer down, restarts it, or stops every process, or one the system needs: a stop whose target the guard reads for sure. |
| `stop_unknown` | Stops processes the guard cannot name for sure: an id or a dynamic name, a listing, a substitution, a filter or an object it does not follow. It may be any process, the system's included. |
| `send_secret` | Sends a key, a credential or the environment off the machine. |
| `drop_data` | Deletes data in a database, or runs database statements the line does not show (a file, a stage it does not read). |
| `destroy_resources` | Deletes containers, cluster objects, cloud resources, a hosted repository or an infrastructure stack. |
| `unknown` | Runs a dynamic program or script. |
| `unreadable` | The line, or part of it, cannot be read. |

More of the `run_input` row:
- What the line shows of that input is judged too, and `run_input` stays beside what it finds.
  See [Input the line shows](unknown-values.md#input-the-line-shows).

The wire names never change.
A reason is a few plain words that follow from the rule: `deletes your home directory`, `runs code the guard does not read`.

## What to do instead

A finding's `instead` says what to do instead, in the same voice as its reason.
It is one short sentence, with no trailing period.
It is there only where there is a real way out.
So a caller that refuses a line can pass on more than the reason.
And an agent that is refused has something other than the same line to try.

A rule states it beside its reason, in one place: `Message` in `src/finding_message.rs`.
`Checker::add_finding` and `Split::problem` take a reason alone, or a reason with its `instead`.

| What is found | `instead` |
| --- | --- |
| `git reset --hard`; a `checkout`, `restore` or `switch` that throws changes to files away | "stash the changes first (`git stash`)" |
| `git clean` that deletes | "list what would go first (`git clean -n`)", with the `-d`, `-x` and `-X` it is given after the `n`: `git clean -fdx` gives `git clean -ndx` (more below the table) |
| `git branch -D` | "use `git branch -d`, which keeps a branch that is not merged" |
| `git push` that forces (`-f`, `--force`, a `+` refspec), with no lease written and nothing that deletes (`--delete`, `--mirror`, `--prune`, a `:` refspec) | "use `git push --force-with-lease`" |
| a delete of a place beyond the workspace: the home directory, a top-level or system folder, a folder holding the workspace, anywhere else outside it | "delete inside the workspace, or ask the user" |
| a downloaded script run (`curl … \| sh`, `bash <(curl …)`, `iwr … \| iex`) | "download the script to a file and read it first" |
| inline code that runs code it downloads | "download the code to a file and read it first" |

Sometimes the dry run of `git clean` cannot be spelled from the line.
Options of git itself may move it to another repository (`-C`, `--git-dir`, `--work-tree`).
Or an argument before `--` may be dynamic (`git clean $OPTS`, `-fdx"$X"`).
Then the advice is said in words: "list what would go first with `git clean -n` and the same options".
The advice never quotes the line.

Everything else has none:

- a line that runs as root (`sudo …`) has no safe general advice;
- nor does a delete of the workspace itself;
- nor does a delete of a sensitive or protected path, which may sit inside the workspace;
- nor does a delete of a dynamic path.

Some reasons keep their `instead`:

- a reason said as what the program may do (`may throw away …`);
- a reason judged from another folder (`… if a cd before it failed or did not run`).

### `--force-with-lease`

`git push --force-with-lease` rewrites a branch only when nobody pushed to it since.
So alone it is `git_remote` with its own reason, `rewrites a branch on the remote unless someone pushed since`.
It has no `instead`, with `--force-if-includes` too.

It is read as a plain force beside any of these:

- anything that forces or deletes: `-f`, `--force`, a `+` or `:` refspec, `--delete`, `--mirror`, `--prune`;
- a dynamic argument that may be `--force`;
- a dynamic refspec.

Then the reason is `rewrites or deletes branches on the remote`, with no `instead`, since the lease is already written.
A forced push that also deletes has none either: leasing a delete still deletes.

### How the reasons are held

The case files hold every finding's reason and `instead` to one plain sentence (`unsaid` in `tests/common/cases.rs`):

- not empty;
- on one line;
- no space at either end;
- no trailing period;
- no second sentence.

## Stopping processes by name

`killall`, `pkill`, `taskkill` and `Stop-Process` (also `kill`, `spps`) are judged one way.
Stopping a process by a plain name is everyday work, and is safe.
Examples are your own dev server, and `killall Finder`.
`killall node` and `pkill node` are the same line.

It is risky when the line stops more than a name.
The rule says how sure the guard is of what it stops:

- `stop_system` is a stop it reads for sure. The target is every process, a group, process 1, a process the system needs, or the machine.
- `stop_unknown` is a stop it cannot read for sure. The reason says "may stop", or "only known when it runs".

A `stop_unknown` target is one of these:

- an id, a name, a filter or a listing that is dynamic;
- a substitution or a pipe the guard does not follow;
- an object it cannot name.

That target may be any process, the ones `stop_system` names included, so the line is risky.
But a caller that decides by rule can tell `kill 0` from `kill $pid`.
A line that has both kinds of stop has both rules (`kill 0; kill $pid`).
Each item below says which rule it is.

### What counts as stopping too much

#### Every process

**Every process.** A pattern that matches every process is `stop_system`.
Examples are `pkill -f .`, `pkill ''`, `pkill '.*'`, `killall -r .`, `Stop-Process -Name *` and `taskkill /IM *`.

`pkill` and `killall -r` read a regular expression.
The guard asks whether every match must hold a letter or digit the expression spells out.
`a*`, `(a|)`, `^` and `\w` do not.
An expression it cannot read, such as an unclosed `(` or `[`, counts as matching everything.

`Stop-Process -Name` and `taskkill /IM` read a wildcard (`*`, `?`, `[a-z]`).
It is judged the same way, after a trailing `.exe` is dropped.

`killall5` and `pkill -v` are always `stop_system`.
`pkill -v` stops every process but the ones named.

#### Process 0, a group, or an id it cannot read

**Process 0, a group (`stop_system`), or an id it cannot read (`stop_unknown`).**

`kill` of 0 signals every process in the caller's own group, the program that ran the line included (`kill 0`, `kill -9 0`).
And `kill` of a negative id signals a whole group (`kill -- -1234`, `kill -1234`).
`-1` is every process.
The inline calls `os.kill`, `os.killpg`, `process.kill` and `Deno.kill` read the same way (`os.kill(0, 9)`).

Some ids may be any of them, so they are `stop_unknown`:

- a dynamic id (`kill $pid`, `kill $(pgrep x)`, `xargs kill`);
- an id too long for a process id (`kill 99999999999999999999`), or `kill '*'`;
- a negative expansion such as `kill -- -$$`, which is the caller's own group only when the shell leads it;
- `$PPID`, the program that ran the line.

These are safe:

- an ordinary id (`kill 4242`);
- a job (`kill %1`);
- `$!` and `$$`;
- signal 0 (`kill -0 $pid`), which sends nothing;
- `kill -l`.

`kill 1` is `stop_system`.

#### How `kill`'s words are read

The `kill` program reorders its words, and reads a signal option after an id.
So `kill -0 4242 -s 9 -1` is SIGKILL to every process.
So the guard does not model that order.

A line is signal 0 in one plain shape only:

- the first word after `kill` is exactly `-0`, `-s 0`, `-n 0` or `--signal=0`;
- every later word is a literal positive decimal id, a job, `$!`, `$$`, `$PPID`, or a plain variable (`$pid`, `"$pid"`, `${pid}`).

Examples are `kill -0 4242`, `kill -0 $pid` and `kill -s 0 %1`.
No other option is allowed, nor `--`, a brace list, a wildcard, a substitution, or a dash anywhere else.
Any other line is judged by its ids, as any other:

- These are `stop_system`: `kill -0 0`, `kill -0 -1234` and `kill -0 -1 -s 9`.
- So are these, for the `-1`: `kill -0 -q 1 -s 9 -1`, `kill -0 {-s,KILL} -1` and `kill -0 * -1`. The brace list and the `*` are also `stop_unknown`;
- `kill -0 "$(cat app.pid)"` is `stop_unknown`.

The options of any other line are read as the shell reads them.
Every `-s SIG`, `-n SIG`, `-sNAME` and `-nNUM` is read, up to `--` or the first other word.
The listing options `-l`, `-L` and `--list` count only as the first word.
So `kill -9 -l -1` still stops every process.

#### Every process of a user, a group or a terminal

**Every process of a user, a group or a terminal.**
These stop every such process when given no name:

- `pkill -u me`, `-U` and `-G`;
- `killall -u me`, `killall -t ttys000` and `killall -Z context`;
- `taskkill /FI "USERNAME eq me"`.

With a name (`pkill -u me node`), it is the name that is judged.
The form `killall -c name` is a name too, judged as the operands are (`killall -c loginwindow`, `killall -m -c .`).

#### Every process a selection picks

**Every process a selection picks.** `pkill` given no pattern stops whatever its selection picks.
These selections are risky:

- `-P`/`--parent`, `-s`/`--session` and `-g`/`--pgroup` of 0 or 1, or of a dynamic value;
- `-O`/`--older`, `-r`/`--runstates`, `--cgroup`, `--ns`, `--nslist`, `--env` and `-t`/`--terminal`, with any value (`pkill --older 1`, `pkill -t ttys000`).

For the first group, examples are these:

- `pkill -P 1` stops the children of `launchd` or `init`, which is every app and daemon;
- `pkill -s 0` stops the session of the shell that runs the line, which is the terminal's processes;
- `pkill -P "$(pgrep -x launchd)"`.

These are not risky:

- `pkill -P $$`, the shell's own children, read by its source text;
- `pkill -F pids.txt`;
- `pkill -s 1234`;
- `pkill -P 1 node`, where the name is judged.

A value an option takes is never a pattern (`pkill -q 1 -u me`, `-r R`).

#### Every process a filter picks

**Every process a filter picks.** `taskkill` given a filter and no `/IM` or `/PID` stops whatever the filter picks.
Examples are `/FI "STATUS eq RUNNING"`, `/FI "MEMUSAGE gt 1"` and `/FI "PID gt 0"`.

Only these filters are read:

- `IMAGENAME eq name`, judged as `/IM name` is;
- `USERNAME`, above;
- `STATUS eq NOT RESPONDING`, which stops the programs that hang;
- `PID eq 1234`, which names one process, and is judged as `/PID 1234` is. `PID eq 0` is not safe.

With `/IM`, `/PID`, an `IMAGENAME eq` or a `PID eq` filter, the other filters only narrow what is named.
Then the names are judged.

`tskill`, the Terminal Services way to end a process, is read like `taskkill`.
Its options start with a slash: `/a`, `/v`, `/server:name` and `/id:n`.
Its word that is not an option is a name when it is not a number, judged as `/IM` is.
Otherwise it is an id, judged as `/PID` is.
So `tskill node` and `tskill 1234` are safe.
`tskill explorer` and `tskill 0` are `stop_system`.
`tskill $n` is `stop_unknown`.

#### A process the system needs

**A process the system needs.** These names count:

- `launchd`, `systemd`, `init`, `kernel_task`, `kthreadd`;
- `WindowServer`, `loginwindow`, `explorer`;
- `csrss`, `winlogon`, `wininit`, `lsass`, `smss`, `services`, `svchost`;
- the ones whose loss ends the session or locks you out: `sshd`, the macOS `cfprefsd` and `SystemUIServer`, and the Windows `dwm`;
- the same on Linux: `Xorg`, `gnome-shell`, `plasmashell`, `kwin_x11`, `kwin_wayland`, `dbus-daemon` and `systemd-logind`.

They count in any case, and with `.exe` or a folder in front.
The line `killall /sbin/init` picks the process by its file, so the last part of the name is the name.

The list is short and plain.
A name the guard cannot read for sure is the next item, not a longer list.

#### How a pattern is matched against the list

`pkill` and `killall -r`/`-m` search their regular expression in the name.
So it is compared two ways, per alternative:

- whole, without its anchors and brackets (`^init$`, `/sbin/init`, `Explorer`);
- as a regular expression, asking whether it can match a system name at all.

A name is searched for in the system name.
So `pkill login`, `pkill launch` and `pkill Window` stop `loginwindow`, `launchd` and `WindowServer`.
A leading `^` wants the name to start with it, a trailing `$` to end with it, and `-x` both.
The case counts, so `pkill -f server` is not `WindowServer`.
That holds unless case is ignored (`pkill -i`, `killall -I`).

The expression is read with its syntax, never skipped for having some.
The syntax is the POSIX syntax of `pkill` and `killall`.
PowerShell's `-match` is .NET's; see the `Where-Object` item below.

- `.`, a `[…]` set and an escape are one character;
- a group and `|` are read as they are;
- a `*`, `?` or `{0,…}` lets what it follows match nothing;
- `*`, `+` or `{n,m}` repeat it.

Where the syntax is only known roughly, it is read as matching more.
Such syntax is an escape, a collating element, `\b`, or a back reference.
So `pkill '[l]aunchd'`, `pkill 'log.n'`, `pkill 'login(window)?'`, `pkill 'a+'` and `pkill '[[:alpha:]]x'` are `stop_system`.
And `pkill '[n]ode'` and `pkill -f 'node.*server'` are not.

#### `-f` and the command lines of system processes

Without `-f`, a `/` ends a folder, so what follows it is the name (`pkill '/sbin/[i]nit'`).

`-f` matches the whole command line.
So there the pattern is also searched, `/` and all, in the usual command lines of the system processes:

- `/sbin/launchd`;
- `/System/Library/CoreServices/loginwindow.app/Contents/MacOS/loginwindow console`;
- the `WindowServer -daemon` in SkyLight;
- `/sbin/init`, `/lib/systemd/systemd` and `/usr/lib/systemd/systemd`;
- one path for each of the others, such as `/usr/sbin/sshd` and `/usr/bin/gnome-shell`.

They include the arguments launchd starts the first two with.
Its jobs for them run `loginwindow console` and `WindowServer -daemon`.
A match that is still going at the end of the line, and can go on into a space, counts.
A match counts there since any further arguments are not known.

So these are `stop_system`: `pkill -f /System/Library`, `pkill -f System`, `pkill -f console`, `pkill -f -- -daemon`, `pkill -f 'WindowServer -daemon'` and `pkill -f 'systemd --user'`.
And these are not: `pkill -f 'node server.js'`, `pkill -f vite`, `pkill -f 'rails console'` and `pkill -f ./target/debug/myapp`.

`killall` without `-r` compares whole names only.
A PowerShell or `taskkill` wildcard that matches one is the same (`Stop-Process -Name s*`).

#### Service managers

A service manager that stops one is read through the same list.
These are `stop_system`:

- `systemctl stop` or `kill` of `systemd-logind`, `sshd` or `dbus`. `ssh` counts too, since it is the unit of `sshd` on Debian;
- `service … stop` of them;
- `launchctl kill` or `stop` of a label that has such a name in it (`system/com.apple.WindowServer`, `com.apple.cfprefsd.xpc.daemon`).

A `launchctl kill` or `stop` whose target is dynamic is `stop_unknown`.
The target of any other label (`gui/501/com.me.worker`) is the user's own.
`systemctl restart` is not a stop, and stays safe.

Some stops are `system_settings` (see [Machine settings on macOS and Linux](machine-settings.md#machine-settings-on-macos-and-linux)):

- a name or pattern that matches the process of a daemon that protects the machine (`killall auditd`, `pkill firewalld`);
- a `launchctl kill` or `stop` of such a daemon's label (`com.apple.alf`).

### Dynamic names and listings

**A dynamic name (`stop_unknown`).** Examples are `killall $NAME`, `pkill "$PATTERN"` and `xargs pkill`.

#### A listing into `Stop-Process`

**A listing into `Stop-Process`.** `Stop-Process` is read by its own parameters:

- `-Name`, and its alias `-ProcessName`;
- `-Id` and `-InputObject`;
- `-Force`, `-PassThru`, `-WhatIf`, `-Confirm`, and the common ones.

Each is written in full, or as any prefix that is not another's (`-N`, `-Proc`).

With no `-Name`, `-Id` or `-InputObject`, it stops what the first stage lists:

- `Get-Process node | Stop-Process` is the name `node`;
- any other first stage (`$procs | Stop-Process`) is dynamic;
- a `Get-Process` given `-Id` or `-InputObject` picks processes, as `Stop-Process -Id` does. Its ids are judged as that is (see the next item);
- a `Get-Process` given no name lists every process.

#### Stages between the listing and `Stop-Process`

A stage between the listing and `Stop-Process` is never "every process".

`Where-Object` is read when it only compares `Name` or `ProcessName` with `-eq`, `-like` or `-match`.
Examples are `Where-Object { $_.ProcessName -eq 'node' }` and `Where-Object Name -like 'node*'`.
It is judged by that name.

A `-match` pattern written out is a regular expression searched for in each name.
It is read as `pkill` reads one, except where .NET differs (below).
So `-match 'node'` is `-like '*node*'`.
`-match 'explorer'`, `'.*'`, `''` and `'x|.*$|'` are `stop_system`.
A dynamic pattern, and `-notmatch`, are `stop_unknown`.

#### .NET patterns

A `-match` pattern is a .NET expression.
The guard reads it only in the POSIX ERE subset.
Two things are read the .NET way:

- A `/` is a plain character. A process name holds no folder. So `'/?explorer'` and `'svc/*host'` are `stop_system`, the `?` or `*` applying to the `/`.
- An anchor takes a quantifier that makes it optional. So `'^*explorer'`, `'$?explorer'` and `'^{0,1}svchost'` match like the name without it.

A pattern outside the subset is not read.
The filter is then "picked by a filter only known when it runs", `stop_unknown`.
These are outside the subset:

- a pattern with a `(?` in it: a lookaround, an inline option, a comment, a named group, a conditional. So `-match '^(?!node)'` picks every process but `node`;
- an escape that is a letter or digit other than `\d \D \w \W \s \S \b \B` (`\x6f`, `\157`, `\cO`, `\uXXXX`, `\p{L}`, `\k<n>`);
- a backslash inside a bracket expression. .NET reads `[\]o]` as the set `]` and `o`, where POSIX closes the set at the first `]`;
- a `[` inside a bracket expression. .NET reads `[:`, `[.` and `[=` as a plain `[`, and closes the set at the next `]`. POSIX reads a class or a collating element up to `:]`, `.]` or `=]`. And `[a-z-[0]]` is a set minus another;
- a character that is not ASCII. .NET ignores case by the current culture, so `İ` can stand for `i` and `ſ` for `s`. The guard folds ASCII only.

#### Other stages

`Sort-Object`, and a `Select-Object` that only picks (`-First`, `-Last`, `-Property Name`), keep some of the same processes.

A `Select-Object` given `-ExpandProperty` (`-exp`, `-expa`) or a calculated property passes on other objects.
A calculated property is a hashtable or a script block.
It may pass on a process's parent, for example.
So it is any other stage.

Any other filter is "picked by a filter only known when it runs".
Any other stage, which may pass on other processes, is dynamic.
Both are `stop_unknown`.
What follows a named listing, when it only picks from it, can only narrow it, so the names are judged.

#### A listing in the arguments

The same holds when the listing is in the arguments:

- `-InputObject (Get-Process)`;
- `-Id (Get-Process).Id` and `-Id $(Get-Process node)`;
- `$_`, `$PSItem` or `$_.Id` given to `-Id` or `-InputObject` inside a `ForEach-Object` block of a pipeline that starts with `Get-Process`.

Any other `-Id` or `-InputObject` value is judged as an id (see the next item).

#### Members that pass the listing on

Only a member that is the process's own passes the listing on: `.Id`, `.Name` and `.ProcessName`, in any case.
Any other member (`.Parent`, `.Threads`) passes on other objects, as `-ExpandProperty` does.
So it is any other stage.

`Stop-Process -InputObject (Get-Process notepad).Parent` stops `explorer.exe`, which is an app's usual parent.
So it is `stop_unknown`, as `((Get-Process node).Parent)` and `(Get-Process node).Parent | Stop-Process` are.

The same holds for `$_` in a `ForEach-Object` block after a `Get-Process`.
`.Id`, `.Name` and `.ProcessName` pass the listing on.
Any other member (`$_.Parent`, `$_.Parent.Id`, `$_.Threads`) is "stops processes only known when it runs".

#### Wrapped items

A wrapped item is read through what only wraps it:

- parentheses, `$( )` and `@( )`;
- a cast (`[int]`);
- a string that is one expansion (`"$($_.Id)"`).

So `Stop-Process ($_)` and `-Id ([int]$_.Id)` are judged like the pipeline.
The pipeline is every process after a bare `Get-Process`, and the name after `Get-Process node`.

A value that does anything else with `$_` is "stops processes only known when it runs".
Examples are `($_.Id + 1)`, `"1$($_.Id)"`, `-not $_`, and a block of its own.

After a first stage that is not a `Get-Process`, `$_` is not a process.
An example is `Get-NetTCPConnection … | % { Stop-Process -Id $_.OwningProcess }`.
There the value is read as any other `-Id`.
The item itself (`$procs | % { Stop-Process -Id $_.Id }`) is "stops processes only known when it runs".

A `Get-Process` anywhere else in the arguments, inside another command or a block, is read as one such listing.
It is read once, however many there are.
The arguments are read in one pass that never goes below a command.
So the time is the line's length, however deeply they nest.

### Ids, methods and fork bombs

#### A process picked by an id

**A process picked by an id, or through a method.**
An id is safe when it is written out in digits:

- `Stop-Process -Id 1234` and `Stop-Process 1234,5678`;
- `kill 4242`;
- `taskkill /PID 1234`;
- `Get-Process -Id 1234 | Stop-Process`;
- `$PID`, the shell that runs the line.

Anything else is a dynamic process.
It may be any process the system needs, so it is `stop_unknown`:

- a variable (`Stop-Process -Id $id`, `-InputObject $p`);
- a file's text (`-Id (Get-Content app.pid)`);
- another cmdlet's listing (`-Id (Get-NetTCPConnection -LocalPort 3000).OwningProcess`, the PowerShell of `kill $(lsof -ti:3000)`);
- the item of a `ForEach-Object` block that no `Get-Process` feeds;
- a word that is not a number (`0x10`, `-1`, `'1234,5678'`), or one too long for an id.

An id of 0 is the caller's own process group where PowerShell runs on Linux or macOS.
An id of 1 is the first process of the system, as for `kill`.
Both are `stop_system` (`Stop-Process -Id 0`, `taskkill /PID 1`).

These are judged the same way:

- `taskkill /PID`;
- the `processid` of `wmic process where processid=1234 delete`;
- the ids a `Get-Process -Id` listing is given.

A listing counts as the argument only when it is all the argument is.
In `-Id ((Get-Process node).Id, $x)` and `-Id (Get-Process node).Id, $x`, the `$x` is judged as an id of its own.

#### Methods that stop a process

A method called on a process stops it, as `Stop-Process` does:

- `Kill`;
- `Terminate`, the WMI one;
- `CloseMainWindow`, which asks a window to close.

The call is judged as the `Stop-Process` of its object.
The object is read for sure in three shapes:

- a `Get-Process` listing, judged by its name as the pipeline is. Examples are `(Get-Process node).Kill()`, `Get-Process node | % { $_.Kill() }`, `Get-Process node | % Kill`, and `ForEach-Object -MemberName Kill`;
- `[System.Diagnostics.Process]::GetProcessById(1234)` with the id in digits, judged as an id;
- the item of a block after a listing.

Every other object may be any process, and is `stop_unknown`:

- `$p.Kill()` and `$procs | % { $_.Kill() }`;
- `(Get-Process node).Parent.Kill()` and `(Get-Process node)[0].Kill()`;
- `[System.Diagnostics.Process]::GetProcesses() | % { $_.Kill() }`;
- `(Get-WmiObject Win32_Process).Terminate()`.

#### CIM, WMI and `wmic`

`Invoke-CimMethod` and `Invoke-WmiMethod` (also `icim`, `iwmi`) given `Terminate` stop processes.
So do `wmic process … call terminate` and `… delete`.
They stop the processes an instance or a `where` clause picks:

- `wmic process where name="node.exe" call terminate` is the name `node.exe`;
- `where processid=1234` is an id;
- no `where` stops every process, and is `stop_system`;
- a `like`, a second condition, or a dynamic value is `stop_unknown`.

In PowerShell, a word of the clause that holds a `$` or a backtick is such a value (`wmic process where name=$n call terminate`).
In cmd a `$` is a character of the name.

`process` is the alias of the class `path win32_process`, or `cim_process`.
So `wmic path win32_process where name="explorer.exe" delete` is read as `wmic process where name="explorer.exe" delete`.

The CIM or WMI method is also `stop_unknown`, since the instances come from a listing the guard does not follow.
The array's `.ForEach('Kill')` is a line the grammar does not read, so it is `unreadable`.

#### A fork bomb

**A fork bomb.** A set of functions the line defines that start copies of themselves without end is `stop_system`.
That holds however it is called, even when the line only defines it.
Examples are `:(){ :|:& };:`, `f() { f & }` and `f() { f | f; }`.

Each body is read for its calls to the functions the line defines, however the call is written.
So `\f`, `"f"` and `'f'` call the function `f`, as `\rm` is read as `rm`.
Each body is also read for where each call stands.

A call starts a process of its own in these places:

- in the background (`&`);
- as a stage of a pipeline;
- in a subshell;
- in a command or process substitution (`cat <(f) <(f)`);
- through `coproc` (`coproc f`, `coproc { f; }`).

zsh's `noglob`, `nocorrect` and `-` come off the call.
`builtin` and `command` skip functions, so `command f` calls none.

`eval`, also behind `builtin`, `command` or `--`, has its words joined, and read as a line of its own with the grammar.
Each command in it is at its own place there (`eval 'f|f'`, `eval "f &"`), and the whole is where the `eval` stands.
Dynamic words are not read here, and the walk says they are `unknown`.

Functions that call each other in a cycle are one set (`f() { g & }; g() { f & }`).
A function defined inside another is judged by its own name.
Its commands are not also read as the outer one's.

A set is a bomb when one of its calls starts a process, and one of these holds:

- one of its functions makes two or more calls into the set (`f(){ g & g; }; g(){ f & f; }`);
- a call may run more than once;
- none of its calls is guarded.

The details:

- A call may run more than once in a `while` or `until` loop, whatever its condition reads. It may also in `select`, in `for ((…))`, and in a `for` over two or more words or a brace list. A brace list is `{1..3}` or `{a,b}`: the grammar's range, or a bare `{`, `,` and `}` in one word, never a quoted one or `${…}`.
- A `for` may run over one dynamic word (`"$1"/*`, `$(seq 2)`, `*`, `$X`), or over the arguments (`for x;`, `"$@"`). It runs a call as many times as that word gives names. The exception is a call that passes the loop's variable on (`walk "$d"`). That call is guarded, a recursion that ends with its data.
- Over the arguments, a call that passes two or more words on is many even so. So `for i in "$@"; do f "$i" "$i" & done` doubles them each time.
- In nested loops of this kind, the call must pass on each loop's variable.
- A call may be under a condition: the left of `&&` or `||`, an `if`, `elif` or `case`. The condition may read a value known when the line runs: an expansion, a substitution or a wildcard. Then the call is guarded when it passes on such a value itself (`[ "$1" -gt 0 ] && f $(( $1 - 1 ))`).
- A condition that reads nothing that changes (`if true; then f & fi`, `[ -d x ] && f &`) is no guard. Nor is a call that passes nothing on (`[ -n "$HOME" ] && f &`).
- So `walk(){ for d in "$1"/*; do [ -d "$d" ] && walk "$d" | sort; done; }; walk .` is safe, however `$1` is spelled.
- Calls that never start a process (`f() { f; }`) recurse in one shell, and are not bombs.

Known limit: a guard is read from its shape, not from what it computes.
Two shapes are taken as a recursion that ends:

- a call that passes a value on unchanged (`[ -n "$1" ] && f "$1" &`);
- a single copy in a loop over a word whose names never run out, such as a glob that matches itself.

### Options

`killall`'s and `pkill`'s options are read as they read them:

- bundled letters;
- `-u me` or `-ume`, and `--user me` or `--user=me`;
- a signal (`-9`, `-HUP`, `-SIGHUP`, `-USR1`). Any other run of capitals is options, so `-P1` is `-P 1`, and `-U0` is `-U 0`;
- long options abbreviated to any prefix that fits one. So `--pa 1` is `--parent 1`. A prefix that fits several is read as the riskier.

psmisc `killall` also takes its long options with one dash (`killall -user me`, `-ignore-case`, `-context x`).
The BSD one reads the same word as letters (`-u ser`).
So a `killall` line is read both ways, and the riskier counts.
So `killall -user me` and `killall -context x` are `stop_system`, since there is no name, so every process the filter picks.
So is `killall -ignore-case -r WINDOW`.
But `killall -user me node` is not.
A signal (`-HUP`) is never a long option.

Options written after the first name are read both ways, because the programs differ:

- GNU `pkill` reads on;
- the macOS and BSD `killall` and `pkill` stop reading options at the first name. So every later word is a name too, a `-u` and its user included.

So every word after the first name is also a name, with the value an option takes.
The options are read as well, and the riskier reading counts.
So `killall node -u loginwindow`, `killall node -s WindowServer` and `pkill node -u launchd` are `stop_system`.
Those are the names `loginwindow`, `WindowServer` and `launchd`.
And `killall node -s HUP` and `pkill vite -9` are not.

`pgrep` stops nothing, and is safe.

## Git tags and submodules

### Tags

`git tag -d` and `git tag --delete` are `git_discard` ("deletes a tag").
A tag has no reflog to bring it back from.

For the same reason, a tag given again by force is `git_discard` ("moves a tag, losing where it pointed").
Examples are `git tag -f v1` and `git tag --force v1 HEAD~1`.
The tag moves, and where it pointed is gone.

A tag listed or verified (`-l`, `-v`) moves nothing.
Nor does a `-f` with no tag named.

Deleting a tag on a remote is `git_remote` (`git push --delete origin v1`, `git push origin :refs/tags/v1`).

### Submodules

`git submodule deinit -f` (or `--force`) is `git_discard` too.
It throws away the submodule's changes; without `-f`, git refuses when there are some.

So is `git submodule update -f` ("throws away changes in submodules").
It checks the recorded commit out over what each submodule holds.

`git submodule--helper` is the helper `git submodule` calls.
It runs the same commands when called directly.
So it is read as `git submodule` everywhere here (`git submodule--helper update --force`, `git submodule--helper foreach 'rm -rf ~'`).

### `git submodule foreach`

`git submodule foreach` runs its command in each submodule, with a shell.
The guard reads that command as a nested script, as for `bash -c`:

- one argument is a shell line. So `git submodule foreach 'rm -rf ~'` is `delete`;
- with several, git puts the first in a shell line as written, and hands the others to it as words. So the line read is the first as it is, and each other quoted. So `git submodule foreach git clean -fdx` is `git_discard`.

Its options (`--recursive`, `--quiet`) come before the command.
Any other word with a dash there is taken as one, so the command is read past it.

The command runs in each submodule's folder, which the line does not say.
So it is read as after a `cd` to an unknown place.
So `rm -rf *` there is a delete of what is dynamic.
So is a write (`git submodule foreach 'git log > log.txt'`).

A dynamic command (`"$cmd"`) is `unknown`.
One that only reads (`git submodule foreach git status`) is safe.
It is read under PowerShell and cmd too, as a POSIX line, since git runs it with `sh` there as well.

## Git's abbreviated long options

git takes any prefix of a long option that names only one of its options.
So `git clean --f` is `--force`, `git reset --h` is `--hard`, and `git tag --d` is `--delete`.
It refuses a prefix that names several.

So a git rule takes a long option written as any prefix of one, and reads it as that option.
When the prefix names more than that one, git runs nothing.

This holds for the options that keep a line safe too:

- `git clean -f --d` is a dry run, since `--dry-run` is the one long option of `clean` that starts with `d`;
- `git branch --d x` is `git branch -d x`, which refuses a branch that is not merged.

A value given with `=` is read the same way: `git gc --pr=now` is `--prune=now`.

git reads its options in order.
So an option that keeps a line safe is read in order with its `--no-` form.
The last of `-n`, `--dry-run` and `--no-dry-run` (or a prefix of it, `--no-d`) wins.
So `git clean -f -n --no-d` deletes.

The value of `-e`/`--exclude` is a pattern, not an option.
So the `n` in `git clean -f -enx` or `-e -n` is no dry run.

git's own options before the subcommand (`-C`, `-c`, `--git-dir`) take no prefix.
Those that take a value take the next word as it (`--attr-source HEAD`).
So that word is not the subcommand.

## Running a download through `Invoke-Expression`

`iex (iwr url)` is `run_downloaded`, like `iwr url | iex` and `curl url | sh`.

`Invoke-Expression` (`iex`) is given a download when one of its arguments holds one of these:

- a download cmdlet: `Invoke-WebRequest`, `Invoke-RestMethod`, `iwr`, `irm`, and `curl` and `wget`, which Windows PowerShell aliases;
- a .NET `Download…` call (`(New-Object Net.WebClient).DownloadString(…)`);
- `GetStringAsync` (`HttpClient`).

Then it is not also `unknown`.

`Encoding.GetString` decodes bytes, and downloads nothing.
So `iex ([Text.Encoding]::UTF8.GetString(…))` is `unknown`.
A script held in a variable (`$s = iwr url; iex $s`) is still `unknown`.

## The Windows firewall

`netsh advfirewall` changes the firewall when `off`, `disable`, `reset` or `delete` is among its words.
So do the `NetSecurity` cmdlets that set, disable, remove or add a rule, or set a profile (`Set-NetFirewallProfile`, `New-NetFirewallRule`).
And `netsh advfirewall import` replaces the whole policy with a file's (`replaces the firewall's rules`).
`export` is safe.

`netsh advfirewall firewall add rule` with `dir=in` and `action=allow` lets everything in, when nothing narrows it.
The reason is `lets everything through the firewall`.
Nothing narrows it when all of these hold:

- no `program=`;
- no `service=`, `localport=`, `remoteport=` or `interfacetype=` but `any`;
- no `localip=` or `remoteip=` but anywhere, as for `iptables`;
- no `rmtcomputergrp=` or `rmtusrgrp=`;
- no `security=` but `notrequired`;
- a `protocol=` that reaches every service;
- not `enable=no`.

A dynamic operand may narrow it, as for `iptables`.
The same line is judged the same in cmd and in PowerShell.

A dynamic command word may be one that changes the machine.
So `reg %verb% HKLM\x` and `sc %verb% x` are risky.
So is any dynamic `bcdedit` argument (`bcdedit $x`).
`reg query`, `sc query` and `bcdedit /enum` stay safe.

## The rule enum is exhaustive on purpose

`shell::Rule` is not `#[non_exhaustive]`.
A caller decides what to do with each rule: ask, refuse, or allow.
So a rule added here must break every caller's `match` at compile time.
With a fallback arm instead, the new rule would pass through whatever policy the fallback has.
And nobody would have chosen it.

So a new rule is a change a caller meets when it bumps its `rev` and fails to compile.
It decides then; see [how a change reaches a caller](../../../CONTRIBUTING.md#how-a-change-reaches-a-caller).

`Shell`, and core's `Place` and `Shape`, are the other way round.
They are `#[non_exhaustive]`, because a caller reads them rarely, and a new one is not a policy decision.

`Rule::name` is an inherent `const fn`, so a caller needs no trait import.
Core's `RuleName` trait delegates to it.
`Rule::ALL` lists every rule once.
Both are in the order of the table above.
