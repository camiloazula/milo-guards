# The rules

Part of [the shell guard's design](../shell.md).

Contents:

- [What to do instead](#what-to-do-instead)
- [Stopping processes by name](#stopping-processes-by-name)
- [Git tags and submodules](#git-tags-and-submodules)
- [Git's abbreviated long options](#gits-abbreviated-long-options)
- [Running a download through Invoke-Expression](#running-a-download-through-invoke-expression)
- [The Windows firewall](#the-windows-firewall)
- [The rule enum is exhaustive on purpose](#the-rule-enum-is-exhaustive-on-purpose)

A rule reads a unit's program, its flags, its operands and its redirects. It
never reads the raw text. `echo "rm -rf /"` is safe, because the program is
`echo`.

| Wire name | What it finds |
| --- | --- |
| `delete` | Deletes files beyond the workspace, the workspace itself, a sensitive or protected file, or a path known only when it runs, also what a search finds in a folder that holds a protected path (`find . -name x -delete`), by Sysinternals' `sdelete` and `sdelete64` of the operands that are no option (`-s`, `-r`, `-q`, `-a`, `-p PASSES`, and the same with a `/`), judged as `Remove-Item -Recurse` judges them; archives such files with an option that deletes what it archives, or compresses them in place (`gzip ~/.bashrc`). |
| `wipe_disk` | Formats, repartitions or writes over a disk, or over its free space (`cipher /w:C:\`, `sdelete -z C:`, `-c`), "wipes the free space of a disk"; `dd` writes to a file only known when it runs ([below](unknown-values.md#values-only-known-when-they-run)). |
| `overwrite` | Writes into a file beyond the workspace, or a sensitive or protected one, or one a tool runs on its own, also through a database client (`\o`, `.output`, `COPY … TO`); unpacks an archive into such a folder (or copies files into one, `cpio -p`, `pax -rw`, `ditto`), or to the absolute paths stored in it (`tar -xP`, `cpio --absolute-filenames`, `jar xP`, `unrar -ep3`, and by default GNU `cpio -i`, `pax -r` and `python -m tarfile -e` without `--filter`) or renamed as it runs (`pax -s`); writes an archive or a compressed file to such a file (`tar -cf ~/.bashrc src`, `gzip -d ~/.bashrc.gz`); applies a patch, checks out paths, moves a branch, copies recursively or unpacks in a folder that holds a protected path, the workspace itself included (`git apply p.diff`, `git pull`, `cp -r tmpl/. .`). |
| `git_discard` | Throws away work git cannot give back: uncommitted changes, untracked files, stashes, unmerged branches, tags deleted or moved, a submodule's changes. |
| `git_remote` | Rewrites or deletes branches on a remote. |
| `git_history` | Rewrites the repository's history, or what git keeps to recover it. |
| `permissions` | Changes permissions or ownership beyond the workspace or of a protected file, or opens files to everyone. |
| `system_settings` | Changes how the system runs: the registry, boot settings, restore points, accounts, the firewall, antivirus, script policy, scheduled tasks and jobs, whose action runs later (`schtasks /create`, `/change`, `/run` and `/delete`, with `-` for `/` too, `Register-ScheduledTask`, `Set-ScheduledTask`, `Register-ScheduledJob`, `Set-ScheduledJob`, whatever the action), and services on Windows (`sc create`, `config` and `delete`, `sc.exe` in PowerShell, where `sc` is `Set-Content`, and `New-Service`, "creates a system service"); on macOS and Linux also security switches, the kernel's settings, the boot loader, services the system runs, Time Machine backups and machine-wide preferences ([below](machine-settings.md#machine-settings-on-macos-and-linux)). |
| `read_secret` | Reads a key or a credential: a file a program opens, or a `<` redirect, that lands on a place core marks as holding one (a secret the caller names among them); also a disk, and what the kernel serves. See [Reading a key](secrets.md#reading-a-key). |
| `elevated` | Runs as root or administrator. |
| `run_downloaded` | Runs a script it downloads, through a pipe, `Invoke-Expression`, or code built from it (`[scriptblock]::Create((iwr …))`). |
| `run_input` | Runs commands read from its input (a pipe, a here-document), which the line does not show. |
| `stop_system` | Shuts the computer down, restarts it, or stops every process, or one the system needs: a stop whose target the guard reads for sure. |
| `stop_unknown` | Stops processes the guard cannot name for sure: an id or a name only known when it runs, a listing, a substitution, a filter or an object it does not follow. It may be any process, the system's included. |
| `send_secret` | Sends a key, a credential or the environment off the machine. |
| `drop_data` | Deletes data in a database, or runs database statements the line does not show (a file, a stage it does not read). |
| `destroy_resources` | Deletes containers, cluster objects, cloud resources, a hosted repository or an infrastructure stack. |
| `unknown` | Runs a program or a script known only when it runs. |
| `unreadable` | The line, or part of it, cannot be read. |

The wire names never change. A reason is a few plain words that follow from
the rule: `deletes your home directory`, `runs code the guard does not read`.

## What to do instead

A finding's `instead` says what to do instead, in the same voice as its
reason: one short sentence, no trailing period. It is there only where there
is a real way out, so a caller that refuses a line can pass on more than the
reason, and an agent that is refused has something other than the same line
to try. A rule states it beside its reason, in one place (`Message` in
`src/finding_message.rs`): `Checker::add` and `Split::problem` take a
reason alone or a reason with its `instead`.

| What is found | `instead` |
| --- | --- |
| `git reset --hard`; a `checkout`, `restore` or `switch` that throws changes to files away | "stash the changes first (`git stash`)" |
| `git clean` that deletes | "list what would go first (`git clean -n`)", with the `-d`, `-x` and `-X` it is given after the `n`: `git clean -fdx` gives `git clean -ndx`. Where the dry run cannot be spelled from the line, because git's own options move it to another repository (`-C`, `--git-dir`, `--work-tree`) or an argument before `--` is only known when it runs (`git clean $OPTS`, `-fdx"$X"`), it is said in words: "list what would go first with `git clean -n` and the same options". The advice never quotes the line |
| `git branch -D` | "use `git branch -d`, which keeps a branch that is not merged" |
| `git push` that forces (`-f`, `--force`, a `+` refspec), with no lease written and nothing that deletes (`--delete`, `--mirror`, `--prune`, a `:` refspec) | "use `git push --force-with-lease`" |
| a delete of a place beyond the workspace: the home directory, a top-level or system folder, a folder holding the workspace, anywhere else outside it | "delete inside the workspace, or ask the user" |
| a downloaded script run (`curl … \| sh`, `bash <(curl …)`, `iwr … \| iex`) | "download the script to a file and read it first" |
| inline code that runs code it downloads | "download the code to a file and read it first" |

Everything else has none: a line that runs as root (`sudo …`) has no safe
general advice, and nor does a delete of the workspace itself, of a sensitive
or protected path (which may sit inside the workspace), or of a path only
known when it runs. A reason said as what the program may do (`may throw
away …`) or as judged from another folder (`… if a cd before it failed or did
not run`) keeps its `instead`.

`git push --force-with-lease` rewrites a branch only when nobody pushed to it
since, so alone it is `git_remote` with its own reason, `rewrites a branch on
the remote unless someone pushed since`, and no `instead` (with
`--force-if-includes` too). Beside anything that forces or deletes (`-f`,
`--force`, a `+` or `:` refspec, `--delete`, `--mirror`, `--prune`), an
argument only known when it runs that may be `--force`, or a refspec only
known when it runs, it is read as a plain force: `rewrites or deletes
branches on the remote`, with no `instead`, since the lease is already
written. A forced push that also deletes has none either: leasing a delete
still deletes.

The case files hold every finding's reason and `instead` to one plain
sentence (`unsaid` in `tests/common/cases.rs`): not empty, on one line, no
space at either end, no trailing period and no second sentence.

## Stopping processes by name

`killall`, `pkill`, `taskkill` and `Stop-Process` (also `kill`, `spps`) are
judged one way. Stopping a process by a plain name is everyday work (your own
dev server, `killall Finder`) and is safe: `killall node` and `pkill node` are
the same line. It is risky when the line stops more than a name, and the rule
says how sure the guard is of what it stops. `stop_system` is a stop it reads
for sure: the target is every process, a group, process 1, a process the
system needs, or the machine. `stop_unknown` is a stop it cannot read for sure
(the reason says "may stop", or "only known when it runs"): an id, a name, a
filter or a listing that is known only when the line runs, a substitution or a
pipe it does not follow, or an object it cannot name. That target may be any
process, the ones `stop_system` names included, so the line is risky, but a
caller that decides by rule can tell `kill 0` from `kill $pid`. A line that has
both kinds of stop has both rules (`kill 0; kill $pid`). Splitting the rule
moved no line between safe and risky. Each item below says which rule it is:

### What counts as stopping too much

- **Every process.** A pattern that matches every process: `pkill -f .`,
  `pkill ''`, `pkill '.*'`, `killall -r .`, `Stop-Process -Name *`,
  `taskkill /IM *`. `pkill` and `killall -r` read a regular expression, and the
  guard asks whether every match must hold a letter or digit the expression
  spells out; `a*`, `(a|)`, `^` and `\w` do not. An expression it cannot read
  (an unclosed `(` or `[`) counts as matching everything. `Stop-Process -Name`
  and `taskkill /IM` read a wildcard (`*`, `?`, `[a-z]`), judged the same way
  after a trailing `.exe` is dropped. `killall5` and `pkill -v` (every
  process but the ones named) are always `stop_system`.
- **Process 0, a group (`stop_system`), or an id it cannot read
  (`stop_unknown`).** `kill` of 0 signals every
  process in the caller's own group, the program that ran the line included
  (`kill 0`, `kill -9 0`), and of a negative id a whole group (`kill -- -1234`,
  `kill -1234`; `-1` is every process). The inline calls `os.kill`, `os.killpg`,
  `process.kill` and `Deno.kill` read the same way (`os.kill(0, 9)`). An id
  only known when it runs (`kill $pid`, `kill $(pgrep x)`, `xargs kill`), or too
  long for a process id, may be any of them, so it is `stop_unknown` (`kill
  99999999999999999999`, `kill '*'`), and so is a negative expansion such as
  `kill -- -$$`, which is the caller's own group only when the shell leads
  it, and `$PPID`, the program that ran the line. An ordinary id (`kill 4242`), a
  job (`kill %1`), `$!`, `$$`, signal 0 (`kill -0 $pid`, which sends nothing)
  and `kill -l` are safe; `kill 1` is `stop_system`. The `kill` program
  reorders its words and reads a signal option after an id (`kill -0 4242 -s 9
  -1` is SIGKILL to every process), so the guard does not model that order. A
  line is signal 0 in one plain shape only: the first word after `kill` is
  exactly `-0`, `-s 0`, `-n 0` or `--signal=0`, and every later word is a
  literal positive decimal id, a job, `$!`, `$$`, `$PPID`, or a plain variable
  (`$pid`, `"$pid"`, `${pid}`): `kill -0 4242`, `kill -0 $pid` and `kill -s 0
  %1`. No other option, no `--`, no brace list, wildcard or substitution and
  no dash anywhere else is allowed, and such a line is judged by its ids as
  any other: `kill -0 0`, `kill -0 -1234`, `kill -0 -1 -s 9`, `kill -0 -q 1
  -s 9 -1`, `kill -0 {-s,KILL} -1` and `kill -0 * -1` are `stop_system` (the
  `-1`; the brace list and the `*` are also `stop_unknown`), and `kill -0
  "$(cat app.pid)"` is `stop_unknown`. The options of any other line are read as the
  shell reads them, every `-s SIG`, `-n SIG`, `-sNAME` and `-nNUM` up to `--`
  or the first other word, and the listing options `-l`, `-L` and `--list`
  count only as the first word (`kill -9 -l -1` still stops every process).
- **Every process of a user, a group or a terminal.** `pkill -u me`, `-U`,
  `-G`, `killall -u me`, `killall -t ttys000`, `killall -Z context`,
  `taskkill /FI "USERNAME eq me"`, given no name. With a name
  (`pkill -u me node`) it is the name that is judged. `killall -c name` is a
  name too, judged as the operands are (`killall -c loginwindow`,
  `killall -m -c .`).
- **Every process a selection picks.** `pkill` given no pattern stops whatever
  its selection picks: `-P`/`--parent`, `-s`/`--session` and `-g`/`--pgroup` of
  0 or 1, or of a value only known when it runs (`pkill -P 1`, the children of
  `launchd` or `init`, which is every app and daemon; `pkill -s 0`, the
  session of the shell that runs the line, which is the terminal's processes;
  `pkill -P "$(pgrep -x launchd)"`), and `-O`/`--older`, `-r`/`--runstates`,
  `--cgroup`, `--ns`, `--nslist`, `--env`, `-t`/`--terminal` with any value
  (`pkill --older 1`, `pkill -t ttys000`). `pkill -P $$` (the shell's own
  children, read by its source text), `pkill -F pids.txt`, `pkill -s 1234` and
  `pkill -P 1 node` (the name is judged) are not. A value an option takes is
  never a pattern (`pkill -q 1 -u me`, `-r R`).
- **Every process a filter picks.** `taskkill` given a filter and no `/IM` or
  `/PID` stops whatever the filter picks: `/FI "STATUS eq RUNNING"`, `/FI
  "MEMUSAGE gt 1"`, `/FI "PID gt 0"`. Only `IMAGENAME eq name` (judged as
  `/IM name` is), `USERNAME` (above) and `STATUS eq NOT RESPONDING`, which
  stops the programs that hang, are read, and so is `PID eq 1234`, which
  names one process and is judged as `/PID 1234` is (`PID eq 0` is not
  safe); with `/IM`, `/PID`, an `IMAGENAME eq` or a `PID eq` filter, the other
  filters only narrow what is named, and the names are judged. `tskill`, the
  Terminal Services way to end a process, is read like `taskkill`: its word
  that is not an option (`/a`, `/v`, `/server:name` and `/id:n` start with a
  slash) is a name when it is not a number, judged as `/IM` is, and an id
  otherwise, judged as `/PID` is (`tskill node` and `tskill 1234` are safe,
  `tskill explorer` and `tskill 0` are `stop_system`, and `tskill $n` is
  `stop_unknown`).
- **A process the system needs.** `launchd`, `systemd`, `init`, `kernel_task`,
  `kthreadd`, `WindowServer`, `loginwindow`, `explorer`, `csrss`, `winlogon`,
  `wininit`, `lsass`, `smss`, `services`, `svchost`, and the ones whose loss
  ends the session or locks you out: `sshd`, the macOS `cfprefsd` and
  `SystemUIServer`, the Linux `Xorg`, `gnome-shell`, `plasmashell`,
  `kwin_x11`, `kwin_wayland`, `dbus-daemon` and `systemd-logind`, and the
  Windows `dwm`; in any case and with
  `.exe` or a folder in front (`killall /sbin/init` picks the process by its
  file, so the last part of the name is the name). The list is short and plain:
  a name the guard cannot read for sure is the next item, not a longer list.
  `pkill` and `killall
  -r`/`-m` search their regular expression in the name, so it is compared two
  ways, per alternative: whole, without its anchors and brackets (`^init$`,
  `/sbin/init`, `Explorer`); and as a regular expression, asking whether it
  can match a system name at all. A name is searched for in the system name:
  `pkill login`, `pkill launch` and `pkill Window` stop `loginwindow`,
  `launchd` and `WindowServer`. A leading `^` wants the name to start with it,
  a trailing `$` to end with it, `-x` both. The case counts, so `pkill -f
  server` is not `WindowServer`, unless it is ignored (`pkill -i`, `killall
  -I`). The expression is read with its syntax, never skipped for having
  some (that is `pkill`'s and `killall`'s POSIX syntax; PowerShell's `-match`
  is .NET's, see the `Where-Object` item below): `.`, a `[…]` set and an escape are one character, a group and `|` are
  read as they are, a `*`, `?` or `{0,…}` lets what it follows match nothing
  and `*`, `+` or `{n,m}` repeat it. Where the syntax is only known roughly
  (an escape, a collating element, `\b`, a back reference) it is read as
  matching more, so `pkill '[l]aunchd'`, `pkill 'log.n'`, `pkill 'login(window)?'`,
  `pkill 'a+'` and `pkill '[[:alpha:]]x'` are `stop_system` while `pkill
  '[n]ode'` and `pkill -f 'node.*server'` are not. Without `-f` a `/` ends
  a folder, so what follows it is the name (`pkill '/sbin/[i]nit'`); `-f`
  matches the whole command line, so there the pattern is also searched, `/`
  and all, in the usual command lines of the system processes
  (`/sbin/launchd`, `/System/Library/CoreServices/loginwindow.app/Contents/MacOS/loginwindow console`,
  the `WindowServer -daemon` in SkyLight, `/sbin/init`, `/lib/systemd/systemd`,
  `/usr/lib/systemd/systemd`, and one path for each of the others, such as
  `/usr/sbin/sshd` and `/usr/bin/gnome-shell`), with the arguments launchd
  starts the first two with (its jobs for them run `loginwindow console` and `WindowServer
  -daemon`), and a match that is still going at the end of the line and can
  go on into a space counts, since any further arguments are not known:
  `pkill -f /System/Library`, `pkill -f System`, `pkill -f console`, `pkill
  -f -- -daemon`, `pkill -f 'WindowServer -daemon'` and `pkill -f 'systemd
  --user'` are `stop_system` while `pkill -f 'node server.js'`, `pkill -f
  vite`, `pkill -f 'rails console'` and `pkill -f ./target/debug/myapp` are
  not. `killall` without
  `-r` compares whole names only. A PowerShell or `taskkill` wildcard that
  matches one is the same (`Stop-Process -Name s*`). A service manager that
  stops one is read through the same list: `systemctl stop` or `kill` of
  `systemd-logind`, `sshd` (also `ssh`, which is its unit on Debian) or `dbus`,
  `service … stop` of them, and `launchctl kill` or `stop` of a label that has
  such a name in it (`system/com.apple.WindowServer`,
  `com.apple.cfprefsd.xpc.daemon`) are `stop_system`, while a `launchctl
  kill` or `stop` whose target is only known when it runs is `stop_unknown`;
  the target of any other label (`gui/501/com.me.worker`) is the user's own.
  `systemctl restart` is not a stop and stays safe. A name or pattern
  that matches the process of a daemon that protects the machine
  (`killall auditd`, `pkill firewalld`), and a `launchctl kill` or `stop`
  of such a daemon's label (`com.apple.alf`), is `system_settings` (see
  [Machine settings on macOS and Linux](machine-settings.md#machine-settings-on-macos-and-linux)).

### Names and listings only known when they run

- **A name only known when it runs (`stop_unknown`).** `killall $NAME`,
  `pkill "$PATTERN"`, `xargs pkill`.
- **A listing into `Stop-Process`.** `Stop-Process` is read by its own
  parameters: `-Name` and its alias `-ProcessName`, `-Id`, `-InputObject`,
  `-Force`, `-PassThru`, `-WhatIf`, `-Confirm` and the common ones, each
  written in full or as any prefix that is not another's (`-N`, `-Proc`).
  With no `-Name`, `-Id` or `-InputObject`, it stops what the first stage
  lists: `Get-Process node | Stop-Process` is the name `node`, and any other
  first stage (`$procs | Stop-Process`) is known only when it runs. A
  `Get-Process` that is given `-Id` or `-InputObject` picks processes, as
  `Stop-Process -Id` does, and its ids are judged as that is (see the next item);
  one given no name lists every process. A stage between the listing and `Stop-Process` is never "every
  process": `Where-Object` is read when it only compares `Name` or
  `ProcessName` with `-eq`, `-like` or `-match` (`Where-Object { $_.ProcessName -eq
  'node' }`, `Where-Object Name -like 'node*'`), and judged by that name; a
  `-match` pattern written out is a regular expression searched for in each
  name, read as `pkill` reads one except where .NET differs (below), so
  `-match 'node'` is `-like '*node*'`
  (`-match 'explorer'`, `'.*'`, `''` and `'x|.*$|'` are `stop_system`; a
  pattern only known when it runs, and `-notmatch`, are `stop_unknown`). A
  `-match` pattern is a .NET
  expression, and the guard reads it only in the POSIX ERE subset. Two things
  are read the .NET way: a `/` is a plain character (a process name holds no
  folder, so `'/?explorer'` and `'svc/*host'` are `stop_system`, the `?` or
  `*` applying to the `/`), and an anchor takes a quantifier that makes it
  optional (`'^*explorer'`, `'$?explorer'`, `'^{0,1}svchost'` match like the
  name without it). A pattern outside the subset is not read: one with a
  `(?` in it (a lookaround, an inline option, a comment, a named group, a
  conditional) or an escape that is a letter or digit other than `\d \D \w \W
  \s \S \b \B` (`\x6f`, `\157`, `\cO`, `\uXXXX`, `\p{L}`, `\k<n>`) is not
  read, and the filter is "picked by a filter only known when it runs",
  `stop_unknown` (`-match '^(?!node)'` picks every process but `node`). So is a pattern with
  a backslash inside a bracket expression (.NET reads `[\]o]` as the set `]`
  and `o`, where POSIX closes the set at the first `]`), one with a `[`
  inside a bracket expression (.NET reads `[:`, `[.` and `[=` as a plain `[`
  and closes the set at the next `]`, where POSIX reads a class or a
  collating element up to `:]`, `.]` or `=]`, and `[a-z-[0]]` is a set minus
  another) and one with a
  character that is not ASCII (.NET ignores case by the current culture, so
  `İ` can stand for `i` and `ſ` for `s`, and the guard folds ASCII only);
  `Sort-Object` and a `Select-Object` that only picks (`-First`, `-Last`,
  `-Property Name`) keep some of the same processes; a `Select-Object` given
  `-ExpandProperty` (`-exp`, `-expa`) or a calculated property (a hashtable
  or a script block) hands on other objects, such as a process's parent, and
  is any other stage. Any other filter is "picked by a filter only known when
  it runs", and any other stage, which may hand on other processes, is known
  only when it runs; both are `stop_unknown`. What follows a named listing, when it only picks from it,
  can only narrow it, so the names are judged.
  The same holds when the listing is in the arguments: `-InputObject (Get-Process)`,
  `-Id (Get-Process).Id`, `-Id $(Get-Process node)`, and `$_`, `$PSItem` or
  `$_.Id` given to `-Id` or `-InputObject` inside a `ForEach-Object` block
  of a pipeline that starts with `Get-Process`. Any other `-Id` or
  `-InputObject` value is judged as an id (see the next item).
  Only a member that is the
  process's own passes the listing on: `.Id`, `.Name` and `.ProcessName`, in
  any case. Any other member (`.Parent`, `.Threads`) hands on other objects,
  as `-ExpandProperty` does, and is any other stage: `Stop-Process
  -InputObject (Get-Process notepad).Parent` stops `explorer.exe`, which is
  an app's usual parent, and is `stop_unknown` as `((Get-Process
  node).Parent)` and `(Get-Process node).Parent | Stop-Process` are. The
  same holds for `$_` in a `ForEach-Object` block after a `Get-Process`:
  `.Id`, `.Name` and `.ProcessName` pass the listing on, and any other
  member (`$_.Parent`, `$_.Parent.Id`, `$_.Threads`) is "stops processes only
  known when it runs". A wrapped item is read through what only wraps it,
  parentheses, `$( )`, `@( )`, a cast (`[int]`) and a string that is one
  expansion (`"$($_.Id)"`): `Stop-Process ($_)` and `-Id ([int]$_.Id)` are
  judged like the pipeline (every process after a bare `Get-Process`, the
  name after `Get-Process node`); a value that does anything else with `$_`
  (`($_.Id + 1)`, `"1$($_.Id)"`, `-not $_`, a block of its own) is "stops
  processes only known when it runs". After a first stage that is not a
  `Get-Process` (`Get-NetTCPConnection … | % { Stop-Process -Id $_.OwningProcess }`)
  `$_` is not a process and the value is read as any other `-Id`; the item
  itself (`$procs | % { Stop-Process -Id $_.Id }`) is "stops processes only
  known when it runs". A
  `Get-Process` anywhere else in the arguments, inside another command or a
  block, is read as one such listing, once, however many there are: the
  arguments are read in one pass that never goes below a command, so the time
  is the line's length however deeply they nest.

### Ids, methods and fork bombs

- **A process picked by an id, or through a method.** An id is safe when it
  is written out in digits: `Stop-Process -Id 1234`, `Stop-Process 1234,5678`,
  `kill 4242`, `taskkill /PID 1234`, `Get-Process -Id 1234 | Stop-Process`,
  and `$PID`, the shell that runs the line. Anything else is a process only
  known when it runs, and may be any process the system needs, so it is
  `stop_unknown`: a variable (`Stop-Process -Id $id`, `-InputObject $p`), a
  file's text (`-Id (Get-Content app.pid)`), another cmdlet's listing
  (`-Id (Get-NetTCPConnection -LocalPort 3000).OwningProcess`, the PowerShell
  of `kill $(lsof -ti:3000)`), the item of a `ForEach-Object` block that no
  `Get-Process` feeds, and a word that is not a number (`0x10`, `-1`,
  `'1234,5678'`, one too long for an id). An id of 0 is the caller's own
  process group where PowerShell runs on Linux or macOS, and 1 is the first
  process of the system, as for `kill`: both are `stop_system`
  (`Stop-Process -Id 0`, `taskkill /PID 1`). `taskkill /PID` and the
  `processid` of `wmic process where processid=1234 delete` are judged the
  same way, and so are the ids a `Get-Process -Id` listing is given. A
  listing counts as the argument only when it is all the argument is: in
  `-Id ((Get-Process node).Id, $x)` and `-Id (Get-Process node).Id, $x` the
  `$x` is judged as an id of its own.

  A method called on a process stops it as `Stop-Process` does: `Kill`,
  `Terminate` (the WMI one) and `CloseMainWindow`, which asks a window to
  close. The call is judged as the `Stop-Process` of its object. The object is
  read for sure in three shapes: a `Get-Process` listing (`(Get-Process
  node).Kill()`, `Get-Process node | % { $_.Kill() }`, `Get-Process node |
  % Kill`, also `ForEach-Object -MemberName Kill`), judged by its name as the
  pipeline is; `[System.Diagnostics.Process]::GetProcessById(1234)` with the
  id in digits, judged as an id; and the item of a block after a listing.
  Every other object may be any process, and is `stop_unknown`: `$p.Kill()`, `$procs | % { $_.Kill()
  }`, `(Get-Process node).Parent.Kill()`, `(Get-Process node)[0].Kill()`,
  `[System.Diagnostics.Process]::GetProcesses() | % { $_.Kill() }`,
  `(Get-WmiObject Win32_Process).Terminate()`. `Invoke-CimMethod` and
  `Invoke-WmiMethod` (also `icim`, `iwmi`) given `Terminate`, and `wmic
  process … call terminate` and `… delete`, stop the processes an instance or
  a `where` clause picks: `wmic process where name="node.exe" call terminate`
  is the name `node.exe`, and `where processid=1234` is an id; no `where`
  stops every process and is `stop_system`, and a `like`, a second condition,
  or a value only known when it runs is `stop_unknown` (in PowerShell a word of the clause that holds a `$` or a
  backtick is such a value, `wmic process where name=$n call terminate`; in
  cmd a `$` is a character of the name), and `process` is the alias of the
  class `path win32_process` (or `cim_process`), so `wmic path win32_process
  where name="explorer.exe" delete` is read as `wmic process where
  name="explorer.exe" delete`. The CIM or WMI method is also `stop_unknown` (the instances come from a
  listing the guard does not follow). The array's `.ForEach('Kill')` is a
  line the grammar does not read, so it is `unreadable`.
- **A fork bomb.** A set of functions the line defines that start copies of
  themselves without end is `stop_system` however it is called, even when the
  line only defines it (`:(){ :|:& };:`, `f() { f & }`, `f() { f | f; }`).
  Each body is read for its calls to the functions the line defines, however
  the call is written (`\f`, `"f"` and `'f'` call the function `f`, as `\rm`
  is read as `rm`), and for where each call stands. A call starts a process of
  its own in the background (`&`), as a stage of a pipeline, in a subshell, a
  command or process substitution (`cat <(f) <(f)`), or through `coproc`
  (`coproc f`, `coproc { f; }`). zsh's `noglob`, `nocorrect` and `-` come off
  the call; `builtin` and `command` skip functions, so `command f` calls none.
  `eval`, also behind `builtin`, `command` or `--`, has its words joined and
  read as a line of its own with the grammar, each command in it at its own
  place there (`eval 'f|f'`, `eval "f &"`) and the whole where the `eval`
  stands; words only known when it runs are not read here, and the walk says
  they are `unknown`. Functions that call each other in a cycle are one set
  (`f() { g & }; g() { f & }`), and a function defined inside another is
  judged by its own name, its commands not also read as the outer one's. A
  set is a bomb when one of its calls starts a process and either one of its
  functions makes two or more calls into the set (`f(){ g & g; }; g(){ f &
  f; }`), or a call that may run more than once, or none of its calls is
  guarded.
  - A call may run more than once in a `while` or `until` loop whatever its
    condition reads, in `select`, in `for ((…))`, and in a `for` over two or
    more words or a brace list (`{1..3}`, `{a,b}`: the grammar's range, or a
    bare `{`, `,` and `}` in one word, never a quoted one or `${…}`).
  - A `for` over one word known only when the line runs (`"$1"/*`, `$(seq
    2)`, `*`, `$X`) or over the arguments (`for x;`, `"$@"`) runs a call as
    many times as that word gives names, unless the call passes the loop's
    variable on (`walk "$d"`): then it is guarded, a recursion that ends with
    its data. Over the arguments, a call that passes two or more words on is
    many even so (`for i in "$@"; do f "$i" "$i" & done` doubles them each
    time). In nested loops of this kind the call must pass on each loop's
    variable.
  - A call under a condition (the left of `&&` or `||`, an `if`, `elif` or
    `case`) that reads a value known when the line runs (an expansion, a
    substitution or a wildcard) is guarded when it passes on such a value
    itself (`[ "$1" -gt 0 ] && f $(( $1 - 1 ))`). A condition that reads
    nothing that changes (`if true; then f & fi`, `[ -d x ] && f &`), or a
    call that passes nothing on (`[ -n "$HOME" ] && f &`), is no guard.
  - So `walk(){ for d in "$1"/*; do [ -d "$d" ] && walk "$d" | sort; done; };
    walk .` is safe, however `$1` is spelled. Calls that never start a process
    (`f() { f; }`) recurse in one shell and are not bombs.
  - Known limit: a guard is read from its shape, not from what it computes.
    A call that passes a value on unchanged (`[ -n "$1" ] && f "$1" &`), or
    a single copy in a loop over a word whose names never run out (a glob that
    matches itself), is taken as a recursion that ends.

### Options and what changed for callers

`killall`'s and `pkill`'s options are read as they read them: bundled letters,
`-u me` or `-ume`, `--user me` or `--user=me`, a signal (`-9`, `-HUP`,
`-SIGHUP`, `-USR1`; any other run of capitals is options, so `-P1` is `-P 1`
and `-U0` is `-U 0`), long options abbreviated to any prefix that fits one
(`--pa 1` is `--parent 1`; a prefix that fits several is read as the
riskier). psmisc `killall` also takes its long options with one dash
(`killall -user me`, `-ignore-case`, `-context x`), where the BSD one reads
the same word as letters (`-u ser`), so a `killall` line is read both ways and
the riskier counts: `killall -user me` and `killall -context x` (no name, so
every process the filter picks) and `killall -ignore-case -r WINDOW` are
`stop_system`, `killall -user me node` is not. A signal (`-HUP`) is never a
long option. Options written after the first name are read both ways, because
the programs differ: GNU `pkill` reads on, while the macOS and BSD `killall`
and `pkill` stop reading options at the first name, so every later word is a
name too, a `-u` and its user included. Every word after the first name is
therefore also a name, with the value an option takes, and the options are
read as well, so the riskier reading counts: `killall node -u loginwindow`,
`killall node -s WindowServer` and `pkill node -u launchd` are `stop_system`
(the names `loginwindow`, `WindowServer` and `launchd`), while `killall node -s
HUP` and `pkill vite -9` are not. `pgrep` stops nothing and is safe.

A caller that used to stop on `killall node` stops seeing it: it was
`stop_system` ("stops every process with a name") and is now safe.

## Git tags and submodules

`git tag -d` and `git tag --delete` are `git_discard` ("deletes a tag"): a tag
has no reflog to bring it back from. For the same reason a tag given again by
force (`git tag -f v1`, `git tag --force v1 HEAD~1`) is `git_discard` ("moves
a tag, losing where it pointed"): the tag moves and where it pointed is gone.
A tag listed or verified (`-l`, `-v`) moves nothing, and nor does a `-f` with
no tag named. `git submodule deinit -f` (or `--force`) is `git_discard` too:
it throws away the submodule's changes; without `-f` git refuses when there
are some. So is `git submodule update -f` ("throws away changes in
submodules"): it checks the recorded commit out over what each submodule
holds. `git submodule--helper`, the helper `git submodule` calls, runs the
same commands when called directly, so it is read as `git submodule`
everywhere here (`git submodule--helper update --force`, `git
submodule--helper foreach 'rm -rf ~'`). Deleting a tag on a remote (`git push
--delete origin v1`, `git push origin :refs/tags/v1`) is `git_remote`.

`git submodule foreach` runs its command in each submodule with a shell, and
the guard reads that command as a nested script, as `bash -c`'s: one argument
is a shell line (`git submodule foreach 'rm -rf ~'` is `delete`); with
several, git puts the first in a shell line as written and hands the others
to it as words, so the line read is the first as it is and each other quoted
(`git submodule foreach git clean -fdx` is `git_discard`). Its options
(`--recursive`, `--quiet`) come before the command, and any other word with a
dash there is taken as one, so the command is read past it. The command runs
in each submodule's folder, which the line does not say, so it is read as
after a `cd` to an unknown place: `rm -rf *` there is a delete of what is only
known when it runs, and so is a write (`git submodule foreach 'git log >
log.txt'`). A command only known when it runs (`"$cmd"`) is `unknown`, and one
that only reads (`git submodule foreach git status`) is safe. It is read
under PowerShell and cmd too, as a POSIX line: git runs it with `sh` there as
well.

## Git's abbreviated long options

git takes any prefix of a long option that names only one of its options
(`git clean --f` is `--force`, `git reset --h` is `--hard`, `git tag --d` is
`--delete`) and refuses a prefix that names several. So a git rule takes a
long option written as any prefix of one it reads as that option: when the
prefix names more than that one, git runs nothing. This holds for the options
that keep a line safe too: `git clean -f --d` is a dry run (`--dry-run` is
the one long option of `clean` that starts with `d`), and `git branch --d x`
is `git branch -d x`, which refuses a branch that is not merged. A value
given with `=` is read the same way: `git gc --pr=now` is `--prune=now`.
git reads its options in order, so an option that keeps a line safe is read
in order with its `--no-` form: the last of `-n`, `--dry-run` and
`--no-dry-run` (or a prefix of it, `--no-d`) wins, and `git clean -f -n
--no-d` deletes. The value of `-e`/`--exclude` is a pattern, not an option,
so the `n` in `git clean -f -enx` or `-e -n` is no dry run. git's own options
before the subcommand (`-C`, `-c`, `--git-dir`) take no prefix, and those that
take a value take the next word as it (`--attr-source HEAD`), so that word is
not the subcommand.

## Running a download through `Invoke-Expression`

`iex (iwr url)` is `run_downloaded`, like `iwr url | iex` and `curl url | sh`.
`Invoke-Expression` (`iex`) is given a download when one of its arguments holds
a download cmdlet (`Invoke-WebRequest`, `Invoke-RestMethod`, `iwr`, `irm`,
`curl` and `wget`, which Windows PowerShell aliases) or a .NET `Download…` call
(`(New-Object Net.WebClient).DownloadString(…)`) or `GetStringAsync`
(`HttpClient`), and then it is not also `unknown`. `Encoding.GetString` decodes
bytes and downloads nothing: `iex ([Text.Encoding]::UTF8.GetString(…))` is
`unknown`. A script held in a variable (`$s = iwr url; iex $s`) is still
`unknown`.

## The Windows firewall

`netsh advfirewall` with `off`, `disable`, `reset` or `delete` among its
words changes the firewall, and the `NetSecurity` cmdlets that set, disable,
remove or add a rule or set a profile do (`Set-NetFirewallProfile`,
`New-NetFirewallRule`). `netsh advfirewall import` replaces the whole
policy with a file's (`replaces the firewall's rules`); `export` is safe.
`netsh advfirewall firewall add rule` with `dir=in` and `action=allow` lets
everything in (`lets everything through the firewall`) when nothing narrows
it: no `program=`, no `service=`, `localport=`, `remoteport=` or
`interfacetype=` but `any`, no `localip=` or `remoteip=` but anywhere (as
for `iptables`), no `rmtcomputergrp=` or `rmtusrgrp=`, no `security=` but
`notrequired`, a `protocol=` that reaches every service, and not
`enable=no`. An operand only known when it runs may narrow it, as for
`iptables`. The same line is judged the same in cmd and in PowerShell.

A command word only known when it runs may be one that changes the
machine: `reg %verb% HKLM\x` and `sc %verb% x` are risky, and so is any
`bcdedit` argument only known when it runs (`bcdedit $x`); `reg query`, `sc
query` and `bcdedit /enum` stay safe.

## The rule enum is exhaustive on purpose

`shell::Rule` is not `#[non_exhaustive]`. A caller decides what to do with each
rule (ask, refuse, allow), so a rule added here must break every caller's
`match` at compile time. With a fallback arm instead, the new rule would pass
through whatever policy the fallback has, and nobody would have chosen it. So a
new rule is a change a caller meets when it bumps its `rev` and fails to
compile, and it decides then; see
[how a change reaches a caller](../../../CONTRIBUTING.md#how-a-change-reaches-a-caller).
(`Shell`, core's `Place` and `Shape` are the other way round: they are
`#[non_exhaustive]`, because a caller reads them rarely and a new one is not a
policy decision.)

`Rule::name` is an inherent `const fn`, so a caller needs no trait import, and
core's `RuleName` trait delegates to it. `Rule::ALL` lists every rule once.
Both are in the order of the table above.

