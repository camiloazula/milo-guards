# Paths

Part of [the shell guard's design](../shell.md).

Contents:

- [Drives and links the caller passes](#drives-and-links-the-caller-passes)
- [How a word names a path](#how-a-word-names-a-path)
- [The item cmdlets](#the-item-cmdlets)
- [PowerShell writes and wildcards](#powershell-writes-and-wildcards)
- [Drive-relative paths and listings](#drive-relative-paths-and-listings)
- [Special names and cmd switches](#special-names-and-cmd-switches)
- [Programs that write the file they name](#programs-that-write-the-file-they-name)
- [Files a tool runs on its own](#files-a-tool-runs-on-its-own)
- [Protected paths](#protected-paths)

A path is judged by where it resolves against the working directory (moved by
any `cd`), the home directory and the workspace folders. The path model is
core's; see [Core](../core.md). This guard adds what only a shell's syntax gives
a path.

## Drives and links the caller passes

How the machine spells another system's drives is the caller's to pass,
and core's to read ([Core](../core.md#drive-mounts)). **Naming it never makes
an answer less serious**: a line is judged on the `Paths` as given and as
spelled (`Paths::as_spelled`), from one split, and keeps every finding of
both; `effect` is the most cautious of what each judging says on its own and
of what they say together, so one never hides the other's `unknown`, and
`effect_paths` lists paths only when that is reads-only. On WSL, with the
mount named (`Paths::with_drive_mounts(["/mnt"])`), `cat
/mnt/c/Users/me/.ssh/id_rsa` is `read_secret` and `rm -rf /mnt/c` deletes the
root of a disk; with the Windows home named too
(`Paths::with_windows_home`), `rm -rf /mnt/c/Users/me` deletes your home
directory. On Windows, Git Bash's mount (`/`) is read in a POSIX shell's line
written from `/` (`cat /c/Users/me/.ssh/id_rsa`) or climbing above the drive
(`cat ../../../../../c/Users/me/.ssh/id_rsa`); PowerShell and cmd spell a
drive as Windows does, so a mount changes none of theirs. Without a mount or
a Windows home, every line is judged as it was. On a Windows machine (the
working directory on a drive), a POSIX word that starts with a drive and a
separator is the Windows path, mount or none, as Git Bash, MSYS2 and Cygwin
open it and hand it on: `rm -rf C:/Users/me` deletes the home directory and
`cat 'C:\Users\me\.ssh\id_rsa'` reads a key, and so does the inline code of
such a line (`python3 -c "open(r'C:\Users\me\.ssh\id_rsa')"`). On a POSIX
machine it is a relative name, as it was. Git Bash hands a word that is
`//` and a name to a Windows program with one `/` off, so `cmd //c` is
`cmd /c`, and so is every other program's `//X` switch its `/X`, for every
program whose switches the guard reads; a share (`//server/share`) stays a
share. A word `//C:/x` is the drive's `C:/x`, and a device or long path
(`//./C:/x`, `//?/C:/x`) is handed on unchanged and opened by Windows as what
it names, so each is read as `cmd` reads it: a drive's path, and a disk, a
volume or a drive itself (the rest of the device namespace) is a disk, as
`\\.\PhysicalDrive0` is in cmd and PowerShell; `//./C:/x` is the drive's `C:/x`
in every rule. An administrative share on any server (`//localhost/C$/x`,
`\\localhost\ADMIN$\x`, and as a long path
`\\?\UNC\localhost\C$\x`) is read as cmd reads it, as it is one on Windows; `\\.\C:\x` is the drive's
`C:\x` too.
A POSIX line runs on Windows when the working directory or the home is on a
drive, or when the caller names the root of Git Bash (`/`) or Cygwin
(`/cygdrive`) as a mount of the drives (`Paths::with_drive_mounts`), which
only exists on Windows; a mount is the folder core reads it as
(`Paths::drive_mount_folders`: `/./` and `//` are `/`, `//cygdrive` and
`/cygdrive/.` are `/cygdrive`). The Windows
programs below and Git Bash's `start` are read on such a line. A host that
only names the mount does not read `//X` and `C:/x` as a host with a drive
does (the guard judges the line as the POSIX host it may also be, and never
less seriously: it judges the line again without the mount, handing a Windows
program there the words it is given too, so that a path is not said twice
under two spellings; the effect of a line that runs one of them or `start`
is `unknown` there, as it is without the mount). WSL's `/mnt` is a Linux host.
On such a line a Windows
program on the `PATH` that cmd and PowerShell judge (`xcopy`, `robocopy`,
`schtasks`, `format`, `forfiles`, `findstr`, `certutil`, `cipher`, `comp`) is
judged as cmd judges it, on the words the program is given, in place of the
POSIX rules (which know nothing of most of them, and only a part of
`robocopy` and `certutil`), so each finding is said once. A drive's
`/c/Users/me` (and Cygwin's `/cygdrive/c/Users/me`) is `C:/Users/me`, a word
`//E` is the option `/E`, and `-E` is `/E` for the programs that take either
(`xcopy`, `robocopy`, `schtasks`, `cipher`, `forfiles`, `format`, `findstr`),
so `xcopy -E C:/Users/me/.ssh D:/x` reads the keys and writes to another
disk, as `xcopy /E C:\Users\me\.ssh D:\x` does in cmd, and `schtasks
-create` creates a task. A word written with one `/` is read both ways, and
every finding of each is kept, since the shell is not known: Git Bash hands
the program a path, the drive's root for `/d` (`xcopy -E src /d` writes to the
root of `D:`, `robocopy /c dst -MIR` reads the root of `C:`) and a folder of
Git for Windows for any other name (`robocopy src /etc -MIR`), and Cygwin
hands it on as written, an option. A word `//E` is the option. A word
`~name` is the home directory of the user it names, as to any program
(`xcopy -E ~me/.ssh x`), and another user's is the folder of that name in
`C:\Users` (`xcopy -E ~bob/.ssh x` reads `C:\Users\bob/.ssh`); a value of a
switch that is a drive's path (`findstr -d:/c/Users/me/.ssh x *`, and a switch
that appends, `robocopy src dst -LOG+:/c/Windows/x.log`) is `C:/…`, read so
also where the line is judged again without the mount, so it is said once. A program a relative path
names (`./scripts/format`, `tools/format`) or any absolute path that is no
drive's or `.exe` (`/usr/local/bin/format`) is the project's own script, not
the Windows program, and so is a `format` a package runner starts (`pnpm
format`, `npm run format`, `uv run format`), unless it is given a drive
(`pnpm format D:`, `uv run format D: -q`, `npx format D:`), where a runner
starts the Windows program from the `PATH` when the project has no such
script (`npm run`, which only runs a script, does not): no other program is called so,
and what a runner starts under any other name (`uv run xcopy`, `pnpm exec
xcopy`, `cross-env A=1 schtasks`) is the Windows program. Git Bash's `start`
is cmd's `start`, and `winpty` runs the program after its options. Programs the POSIX rules already
judge as cmd's do (`reg`, `sc`, `net`, `vssadmin`, `wmic`, `bcdedit`,
`icacls`, `takeown`, `setx`) are as they were, and cmd's builtins (`del`,
`copy`, `move`, `type`, `mklink`) are no programs a POSIX shell starts, nor
are the programs it has of its own (`find`, `sort`, `tar`, `curl`; `fc` is
bash's builtin). Anywhere else these names are the guard's unknown ones, as
they were. The cases are in `tests/cases/git_bash_programs.cases`.
What is left: with the directories spelled as Git Bash spells them (`/c/…`),
a word `C:/…` is still read as a relative name, and `scp C:/x host:` reads
`C:` as scp's host. The cases are in `tests/cases/drives.cases` and
`tests/cases/devices.cases`.

The links the caller has resolved are its to pass too, and core's to read
([Core](../core.md#links)); a line is judged on each of
`Paths::also_judged_on` as well, so a link never takes away what a mount
says, and `effect` is the most cautious of what each judging says on its
own and of what they say together. A path through a link the caller names
(`Paths::with_links`) is judged where it lands by every rule that places
one: a read, a send, a write, a delete and `effect`. A `cd` goes by the text
unless `-P` (or `set -o physical`) says otherwise, and a path after it is
opened by the system, which climbs from where a link points: each place the
`cd` may leave the shell is read with each reading of the path from there,
so `cd p/lnk/../.. && cat p/lnk/../id_rsa`, after `pushd`, in a subshell,
after `cd -L` and from a working directory that is itself through a link,
reads the key through `p/lnk`. A pattern that can pick a link is read
through it, and through the links past it (`cat */*/id_rsa`). A folder read,
sent or changed whole holds what a link below it lands on only for a tool
that follows the links it meets: `grep -R`, `find -L`, `cp -L`, `rsync -L`,
`-k`, `-K` and `--copy-unsafe-links`, `tar -h`, `scp -r`, `zip -r`,
`chown -RL` and `chmod -RL`, a tool the guard does not know, and `cp -r`,
which follows them on macOS and the BSDs, FreeBSD's even after `-P` (GNU's
does not; reading it so is the cautious side), unless a `-P` comes after
it; `grep -r`, `rm -rf`, `mv`, `chown -R` and `find -delete` act on the
links themselves (`rm -rf .venv` with a link in it to `/usr/bin/python3`
deletes the link). POSIX `rm`, `unlink` and `mv`, and cmd's `rd`, of a
path that is itself a link act on the link (`rm .venv/bin/python`), unless
a trailing `/` goes through it, and a pattern they are given reads the
links it can pick as names. Every other delete or move of it goes through
it: `shred`, `srm` and Sysinternals' `sdelete` overwrite what it points to before they delete,
cmd's `del` of a folder deletes the files in it, `Remove-Item` and the
listings piped to it may follow a junction (Windows PowerShell 5.1 deletes
through one, and the line does not say which PowerShell runs it), `rsync
--delete` deletes inside the folder it points to, and what a `find -L` or
`-H` runs for each file it finds (`find -L data -exec rm -rf {} +`) is
handed what is below it. A read or a send of a path through
more links than any system follows, or through a link that cannot be read
or placed, is `unknown`, `reads a path only known when it runs`. A brace in
a link's name is that name when a word spells it (`cat '{a,b}/x'`), and
only then is a brace word also read so. A working directory in a workspace
with a link in it is not one whose plain names are all the agent's, so a
plain name there is looked up in full. Without a link named, every line is
judged as it was. The cases are in `tests/cases/resolved_links.cases`.

## How a word names a path

- `~` is the home directory. `~user` is another user's, which the spelling
  does not say and a system keeps wherever it likes: in a POSIX shell it is
  read as each place it may be (`/home/user`, `/Users/user`, and for `root`
  also `/root` and `/var/root`), and lands where the most serious of them
  does, so a script, a delete or a write under it is beyond the workspace, and
  a key or a startup file in it is read as one; the most serious of the
  places is the one it lands in, whatever order a system lists them in. The
  caller's own home directory spelled with its name (`~me` for `/home/me`,
  and without regard to case on a Mac and on Windows) is `~`, so a path of
  the workspace under it is the workspace. A line that only reads it is
  still `unknown` for `effect`, which cannot name it as a path, and an `of=`
  of `dd` that names it is `wipe_disk` as one only known when it runs is: a
  system may keep a user's home in `/dev`. A `~` the shell leaves as it is
  before a user's name (`\~user`, `~"user"`, `~'user'`) is a name in the
  working directory, as `./~user` is, and no home at all. `~-`, `~+2`,
  `~-2` and `~2` are directory stack entries, folders only known when it
  runs that may be the home directory, so a key or a credential under one is
  read as one, in a read and in a send, and so is one that follows a folder
  only known when it runs of any other kind: the folder may be the home
  directory, or one that holds it or sits below it (see
  [Keys below a folder only known when it runs](secrets.md#keys-below-a-folder-only-known-when-it-runs)). `~+` is
  `$PWD`, and read as `$PWD` is: the working directory (`cat
  ~+/../../.ssh/id_rsa` reads the home directory's key), or a folder only
  known when it runs after a `cd` the guard cannot follow.
- A `~` the shell leaves as it is, quoted or escaped (`cat "~/../.env"`,
  `\~/x`, `'~'/x`, `$'~'/x`), hands the program a name in the working
  directory (`./~/../.env`, the workspace's `.env`); a program that expands
  `~` itself reads the home directory. Each is judged, in an argument and in
  a redirect, and so is a path the inline code opens with a `~`, which Python
  and JavaScript do not expand either.
- `$HOME`, `%USERPROFILE%` and `$env:TEMP` are the places they name.
- A PowerShell word that is a variable and a path (`$HOME\.agent\config.yaml`,
  `$env:USERPROFILE/x`, `${HOME}\x`) is an expandable string. The grammar
  fails on it, so the line is read again with such words put in double
  quotes (a word of plain path characters after a name, where a word can
  begin; a line with a here-string, or a subexpression in a string, is read
  as written), so that the rules see the paths. The first reading's error is
  not a finding when that second reading has none and every word it quoted
  is an argument of a command (a string that is a whole word of the
  `command_elements`, as `Get-Content "$HOME/x"` is), so `Get-Content
  $HOME/notes.txt` is as `safe` as the quoted word is, and what the rules
  find in the paths is all the line says. Otherwise the line stays
  `unreadable` as it ever was: a word that is not an argument (the first word
  of a command, `$x = $HOME/foo`, `($HOME/a)`, `@($HOME/a)`), a member access
  or an index after the variable (`$a[0]\x`, which the scan does not quote),
  a `$` right after a character a backtick escapes (``echo` $HOME\x`, one
  word: the scan starts no word there),
  and a line with another error, which no quoting repairs. The finding is made
  once, after both readings, not by the first alone.
- A native program's option with such a word as its attached value
  (`wget.exe --post-file=$HOME\.ssh\id_rsa`, `-x=$PWD\.env`), which the
  grammar reads whole as one bare word, is that option with the place spelled
  out (`--post-file=~\.ssh\id_rsa`): PowerShell expands the variable in a
  bare word, and the program reads what follows the `=` as a path. Only an
  option of a `-` or `--` and a plain name, and a value of a variable and
  plain path characters, are read so. When the variable names no place, or
  the line sets it, the value is a path under a folder only known when it
  runs, which the rules that follow a secret read by the name it ends in, as
  they read `$d/.env` in a POSIX shell (`--post-file=$d\.ssh\id_rsa` may
  send `~\.ssh\id_rsa`). Any other bare word with a variable in it stays
  only known when it runs. A cmdlet is read the same, and takes no such
  word as a parameter: PowerShell refuses `Remove-Item -Path=$HOME\x`, whose
  parameter name it reads as `Path=…`, so it deletes nothing and is safe.
- A PowerShell drive is a name and a colon (`HKLM:`, `my_drive:`), not a
  name that starts with `$`: `$env:X` in single quotes is a variable's name
  written out, not a variable, the file `$env:X` of the folder the line is
  in (`git archive '--output=$env:X' HEAD` is safe, as `--output='$X'` is),
  unless a drive of that name was made with `New-PSDrive`. A disk's drive is
  one letter (`C:\x`, `c:x`).
- A PowerShell drive such as `HKLM:` is the registry. `Env:` and `Variable:`
  hold the session's environment and variables, as `$env:FOO = 'bar'` sets
  them, so a change there is the session's own and safe: `Set-Item
  Env:RUST_LOG debug`, `Remove-Item Env:FOO`, `Set-Item -Path
  Variable:ErrorActionPreference -Value Stop`, and the same by the providers'
  own names (`Environment::FOO`, `Variable::x`) or after `cd Env:`; their
  place reads as `the session's environment` and `a session variable`.
  `Alias:` and `Function:` change what a later command runs, so they stay
  risky. On those drives the place after `Set-Item`'s item is its value, as
  `-Value` is, so `Set-Item Env:JAVA_HOME 'C:\Program Files\Java'` writes
  no folder. An item or content cmdlet that changes an item there may change
  a variable that names a place (`Set-Item Env:TEMP ~`, `Remove-Item
  Env:TEMP`, `Rename-Item Env:FOO TEMP`, `cd Env:; Set-Item TEMP ~`, `Get-ChildItem
  Env:TE* | Remove-Item`), so on that line `$env:TEMP`, `$HOME` and the
  others it may change no longer name their place, here and in a cmd the
  line starts (`%TEMP%`, `%CD%`), as after `$env:TEMP = …`. Each word is read
  as the walk reads it (`` Env`:TEMP ``, a here-string, an alias the line
  sets): a name written out changes that variable, a wildcard each it
  matches, and a word only known when it runs any; a read (`Test-Path
  Env:CI`, `Get-ChildItem Env:`) changes none. An item a program reads as
  its arguments or its command (`TF_CLI_ARGS`, `npm_config_call`,
  `NODE_OPTIONS`, `ZIPOPT`, `GIT_CONFIG_PARAMETERS`) set by a pattern (`Env:npm_config_*`), a name
  only known when it runs, the new name of a rename, copy or move of an
  `Env:` item, or a plain name after a location cmdlet goes to the `Env:`
  drive (`cd Env:`) is only known when it runs, as a value set to it by name
  is, and noted once however many units set one. `Temp:` (a drive of the file system since
  PowerShell 7.4) is the user's temporary folder, as `$env:TEMP` is: `Remove-Item
  Temp:\scratch -Recurse` and `cd Temp:; Remove-Item NUL` are safe, and
  `Remove-Item Temp:\ -Recurse` deletes a temporary folder. A drive the line
  makes with `New-PSDrive` (by `-Name` and `-PSProvider`, or by position) is
  read as its provider, wherever the line makes it: a registry drive is the
  registry (`New-PSDrive -Name Q -PSProvider Registry -Root HKLM:\SOFTWARE;
  Remove-Item Q:\Microsoft -Recurse` is `system_settings`), and any other
  provider's path, a file system drive's included (its root is not
  followed), is only known when it runs; once the line makes a drive whose
  name or provider is only known when it runs (a splat, a variable), every
  path on a drive is only known when it runs, a disk's included. Any other
  drive, such as `Cert:`, is outside the workspace. The drive is read before a wildcard, so
  `HKCU:*` is the registry like `HKCU:\*`.
  A drive's name is whatever comes before the first `:` when that holds no
  `/`, `\`, `.` or `~`, no separator and no wildcard, so a drive made with `New-PSDrive`
  (`my_drive:*`, `my-drive:\*`) is a drive, outside the workspace, and
  `x.txt:stream` is a file's stream, not a drive.

## The item cmdlets

- The item cmdlets are judged by where their path lands, as `Remove-Item` is:
  `Clear-Item`, `Rename-Item`, `Set-Item`, `New-Item`, `Move-Item`,
  `Copy-Item` (its destination), the `-ItemProperty` cmdlets and their
  aliases. A registry place is `system_settings`: `Clear-Item HKCU:\Software\x`,
  `Rename-Item HKCU:\Software\x y`, `Set-Item HKLM:\SYSTEM\x -Value 1`. A
  rename or move of what lies beyond the workspace is `delete`, and a
  `Set-Item` or `Clear-Item` on another drive (`Alias:`, `Function:`) is
  `overwrite`, as writing to it is; on `Env:` and `Variable:` it is the
  session's own and safe (see above). `Rename-Item src\a.rs b.rs` is safe, but a new name only known when it runs
  (`Rename-Item src\a.rs $name`, `-NewName { $_.Name + 'x' }`) is `overwrite`,
  as it may be a startup file's. With
  no path, the four that act on an item work on what the stage before lists (or `$_`), except that a
  listing of the whole workspace by `Get-ChildItem`, `ls` or `dir`, or a
  `Get-Item` pattern such as `Get-Item *`, is its contents, not the workspace
  itself; `Get-Item .` or `Get-Item D:\ws2` hands on that folder, as written.
  `Clear-Item` and `Set-Item` take a list of paths, so each
  `-Path`/`-LiteralPath` value and each positional is judged
  (`Clear-Item src\a, HKCU:\Software\y`, `Set-Item src\a, HKLM:\x`).
  `Rename-Item`'s `-Path` and `-LiteralPath` take one string, so a list there
  makes the command fail; every positional is judged all the same, because
  the guard cannot tell which is the item when a bare `-n`, a `--` or a
  splat (`Rename-Item y @p`, where `@p` may hold `-Path`) hides it. The
  value of `Set-Item` and the new name of `Rename-Item` are judged as places
  too, since one that is a place of its own makes the command fail. The one
  exception is a new name made at run time (`Rename-Item src\a.rs $name`)
  after the first positional, which is not judged as an item (it is still an
  `overwrite`, as above), unless one of those leaves it unclear
  (`Rename-Item -n y HKCU:\Software\x`). `-PSPath` and `-LP` are
  `-LiteralPath`, so `Rename-Item y -PSPath $p` renames `$p`, and
  `Clear-ItemProperty y -PSPath HKCU:\Software\x` is the registry. `Move-Item` judges every
  source: each `-Path`/`-LiteralPath` value and every positional but the
  destination, which is `-Destination` or else the last positional
  (`Move-Item -Path src\a,C:\Windows\x -Destination src\d`). `New-Item` judges
  every positional when no `-Path` is named (only `-Path` is positional, so an
  extra one only makes the command fail), and `-Type` and `-PropertyType` take
  a value. The `-ItemProperty` cmdlets judge their first positional and every
  known one, and every positional when a bare parameter that may take a value
  (`-n`), a `--` or a splat leaves the path unclear
  (`Clear-ItemProperty -n a HKCU:\Software\x`). A `--` is never a path. A
  splat is `@` and a variable name (`@p`, `@args`); `@(...)` and `@{...}` are
  not one. A splat of a table the line holds for certain (see [What cannot
  be read is risky](unknown-values.md#what-cannot-be-read-is-risky)) that it writes out with
  a name for each key and, for each value, text with nothing in it only known
  when it runs (no `$`, backtick or quote inside) that does not start with
  `-`, with at most 16 entries (a bigger one is not bound, so a line of
  many splats stays quick), binds those parameters, and is read as them
  written out: `$p = @{ Path
  = 'x' }; Set-Content @p` is safe and `$p = @{ LiteralPath = '~\.ssh' };
  Remove-Item @p -Recurse` deletes the keys, while a table changed in place
  (`$p.Path = …`, `$p.Add(…)`), set more than once, used before it is set or
  with a scope (`@global:p`), with a key that stores into a variable
  (`OutVariable`), given to a command (`f $p`), or on a line that runs code
  the guard does not read in its scope (a script dot-sourced, `. ./x.ps1`,
  or `Import-Module`) leaves the splat, and every variable of the line, only
  known when it runs. `Copy-Item` and
  `Move-Item` judge a splat as a possible destination when no `-Destination` is
  named (`Copy-Item @p`, `Copy-Item @p src\a`). A `Get-ChildItem` listing reads
  `-s` (`-Recurse`), `-ar` (`-ReadOnly`) and `-Name` as switches, so they do
  not take the folder listed (`gci -s HKCU:\Software | Clear-Item`). A
  `Get-ChildItem` or `Get-Item` listing that is `-Force`, `-Hidden` (`-ah`)
  or has an `-Attributes` value that may name hidden files (`Hidden`, `h`,
  `!Directory+Hidden`, or one it cannot read) hands on
  the hidden files of the workspace (`.git`) too, so
  `Get-ChildItem -Force | Rename-Item -NewName x` is a `delete`, as
  `Rename-Item .git x` is. A filter on such a listing is judged against the
  folder: a `-Filter` or `-Include` pattern that can match `.git`
  (`*`, `.g*`, `.git`) hands on `.git`. A `-Filter` is also matched by the file
  system against the 8.3 short name, `GIT~1` on the system drive, so `-Filter
  g*`, `*~1`, `GIT~?` and `?????` hand on `.git` too, read as cmd reads a
  wildcard, DOS wildcards included: `<` is a `*`, `>` a `?` that can match
  nothing, and `"` a `.` that can match nothing (`-Filter .gi<`, `<`), and a `.`
  followed by `*` or `?` can match nothing too (`-Filter HEAD.*.*` finds `HEAD`) (`-Include`
  is PowerShell's own matching, against the long name only, where these are
  plain characters). A recursive
  listing (`-Recurse`, `-Depth`) searches the folders below, so
  `-Filter config` finds `.git\config`: it hands on `.git` when a pattern can
  match one of the names `.git` holds: a top-level entry or file (`HEAD`,
  `config`, `index`), a folder below the top (`pack`, `heads`, `tags`,
  `remotes`, and the default remote `origin`), `stash` (the only reference
  to every stash entry), a branch named `main` or `master`, or an object by the shape of its name, asked as "can this pattern
  match some string of n hex digits": a loose object's folder (two digits,
  `??`), its file (thirty-eight, `1*`, `*7*`) and a pack (`pack-` and forty
  digits, then `.pack` or `.idx`); and every hidden folder when a pattern is
  not known. `bin`, `obj`, `node_modules`, `Debug`, `*.tmp`, `*.orig` and
  `*.log` hold a letter that is not a hex digit, or a dot, so they match none
  of these.
  `-Force -Filter *.tmp | Move-Item -Destination trash` stays safe, and
  `-Exclude` leaves the listing whole. So the everyday clean-ups
  `-Include bin,obj -Recurse -Force | Remove-Item -Recurse -Force`,
  `-Recurse -Force -Directory -Filter node_modules` and
  `-Force -Recurse -Include *.tmp` stay safe, as do `-Filter *.log | Remove-Item`
  and `-Recurse -Include *.tmp | Remove-Item` without `-Force`.
  `-Depth` and `-Attributes` take a value, which is never read as the path.
  A common parameter's value (`-ErrorAction 0`) is never read as the path.

## PowerShell writes and wildcards

- **A PowerShell write reads its paths as the cmdlet binds them.**
  `Set-Content`, `Add-Content`, `Clear-Content`, `Out-File`, `Tee-Object`,
  `New-Item` and `Set-Acl` are read by their own parameters: a prefix is
  looked up among the cmdlet's names, so `Set-Content -Fil x ~\.bashrc` is
  `-Filter x` (it has no `-FilePath`) and writes `~\.bashrc`; a name that is
  none of the cmdlet's may take a value or not, so every positional is then
  judged. A comma list is one argument, and the walk keeps which words go on
  the list of the one before, so every item of a list given to `-Path`,
  `-LiteralPath`, `-FilePath` or the first position is judged (`Set-Content
  x,~\.bashrc x`, `Clear-Content src\a,C:\Windows\x`, `Set-Acl
  x,C:\Windows $a`), and a list given to another parameter (`-Value x,y`,
  `-Include *.tmp,*.log`) is that parameter's, not a path: `Set-Content
  -Value x,y ~\.bashrc` writes `~\.bashrc`, and `Set-Content a.txt,b.txt x`
  stays safe. A comma after a space is the start of the grammar's next word
  (`,~`), but it puts that word on the list of the argument before, or
  starts a list of one, and is not part of it: `Remove-Item x ,~ -Recurse`
  deletes your home directory, as `Remove-Item ,~ -Recurse` does; a word
  after such a comma that is anything but plain text (`,'~'`, `,$h`) is
  only known when it runs. `--` ends the parameters: the words after it are positionals,
  and `--` is no path (`Set-Content -- C:\Windows\x.dll x`, `'x' | Out-File
  -- C:\Windows\x`, `Start-Process -- cmd "/c rd /s /q C:\"`). A splat
  (`@p`) may bind the path, so it is a path only known when it runs:
  `Set-Content x @p` is `overwrite`, even when the line sets `$p` to a table
  it shows. With no path, `Set-Content`, `Add-Content`, `Clear-Content`,
  `New-Item`, `Set-Acl` (whose `-InputObject` is the item itself, as a path
  is) and the `-ItemProperty` cmdlets work on what the
  stage before hands on, as the item cmdlets do (`Get-Item ~\.bashrc |
  Clear-Content`, `Get-ChildItem -File ~ | Clear-Content`, `Get-Item HKCU:\x
  | Set-ItemProperty -Name a -Value b`); `Get-ChildItem | Clear-Content`
  works inside the workspace and stays safe, and `Get-Item src\a.txt |
  Set-ItemProperty -Name IsReadOnly -Value $true` too; `Rename-ItemProperty`'s
  `-NewName` takes a value, so it is never read as the path. `Out-File` and
  `Tee-Object` take no path from the pipeline. `ForEach-Object` calling a
  file's `CopyTo` or `MoveTo` by name writes to the file its argument names
  (`Get-ChildItem | % CopyTo C:\x`, and `-Args`, the other name of
  `-ArgumentList`, is read by the cmdlet's own parameters), and `Open` or `OpenWrite` may write each
  item it is handed (`Get-ChildItem ~ | % Open Truncate`); `Delete` and
  `MoveTo` are `delete` wherever they are called. `Copy-Item` and `Move-Item`
  with no destination, by name or by position, copy into the folder the line
  is in: `cd C:\Windows\System32; Copy-Item C:\x\evil.dll` writes to a
  system folder, while `Copy-Item C:\x\a.txt` from the workspace stays safe.
  A list is one position, the sources, so its last item is no destination
  (`cd C:\Windows; Copy-Item a.dll,b.dll` copies both into a system folder);
  cmd's `copy` and `xcopy` given one operand copy into the folder the line
  is in too. `New-Item -ItemType SymbolicLink`, `Junction` or `HardLink`
  (`-Type` too), or a type only known when it runs, links to its `-Value`,
  or `-Target`, its other name, read as `mklink`'s target is: `New-Item
  -ItemType Junction -Path j -Target C:\Windows` links to a system folder,
  and `-Target .\src` stays safe. With no `-Value`, a link's target is what
  the stage before hands on (`Get-Item C:\Windows | New-Item -ItemType
  Junction -Path j`). `-Name` is one name: a list given to it is joined into
  one, as PowerShell makes a list into text (`-Name a,b` is `a b`), and
  every path with that name is the item; when that is more text than a line
  holds, the item is a path only known when it runs.
- **A stage that only narrows hands on what the stage before lists.**
  `Where-Object`, `Sort-Object`, a `Select-Object` that only picks (no
  `-ExpandProperty` and no calculated property, read as for stopping
  processes) and `Get-Unique` hand on some of the objects they are handed,
  unchanged, so a cmdlet after them works on what the stage before them
  lists: `Get-ChildItem *.log | Where-Object { $_.Length -gt 0 } |
  Remove-Item` deletes in the workspace and is safe, and `Get-ChildItem
  C:\Windows | Where-Object { ... } | Remove-Item` and `Get-ChildItem -Force |
  Where-Object Name -eq .git | Remove-Item -Recurse -Force` are `delete`. Any
  other stage between hands on what only it knows. The stage each one reads
  is worked out once for the line.
- **`Remove-Item`'s own `-Include` and `-Filter` narrow a wildcard.** A path
  whose last part holds a wildcard (`*`, `.\*`, `src\*`) deletes only what
  the patterns pick in that folder, so `Remove-Item * -Include *.tmp
  -Recurse` deletes `*.tmp`, not the whole workspace. Each pattern is read in
  the folder as a hidden listing's filter is, so one that can match `.git`,
  or with `-Recurse` a name `.git` holds, still takes it (`Remove-Item *
  -Include .git -Recurse -Force`, `-Include config -Recurse -Force`), and a
  pattern only known when it runs is a path only known then. A path whose
  last part holds no wildcard, or that ends in a drive or a provider (`C:*`,
  `FileSystem::*`), is judged as written, and so is every path with no
  pattern: `Remove-Item * -Recurse` deletes the whole workspace.

## Drive-relative paths and listings

- A drive-relative path (`C:x`, `C:*`: a letter, a colon, and no separator) is
  from that drive's own working directory, and so is a bare `C:`. In
  PowerShell, on the drive the working directory is on, it is relative to it;
  on any other drive it is outside the workspace. After a `cd` it is unknown,
  except that after `cd C:` a relative path is `C:x`, a path on that drive.
  The working directory's drive is read through a long path's prefix, as core
  reads it: from `\\?\C:\Users\me\repo` (or `//?/C:/…`) the line is on `C:`.
  cmd keeps a working directory for every drive and the line never shows where
  each one is, so in cmd three rules hold:
  - `cd` and `chdir` without `/d` to a path on another drive set that drive's
    own working directory and do not move the line, so `cd D:\ws\a\b\c & rd /s
    /q ..\..` from `C:\Users\me\repo` deletes `C:\Users`. `/d`, `pushd` and a
    drive switch (`D:`) change the drive, and `cd D:` alone moves nothing. A
    move to another drive may not have run (a branch, a pipe stage, a `cd /d`
    that fails), so after one the drive is a guess: a `cd` without `/d` to a
    path on a third drive leaves the folder unknown, as does any `cd` while the
    drive is not known (after `popd`, a path or a program only known when it
    runs, `/d` written other than first).
  - Every drive-relative path is unknown, on the drive the line is on or on
    another: `D:x`, `D:..\x`, `D:` and `C:x` are never safe to delete or
    write. Read from the line's own folder, one that lands on a key or another
    protected place is still judged as that.
  - A `cd`, `chdir` or `pushd` with more than one word (`cd My Folder`) goes to
    the words joined as written, the spaces between them kept and none after
    the last. The folder is unknown when any word is only known when it runs,
    or a later word is `/d`.
- A listing hands its pattern on as written, so it is read the same way: the
  drive is not part of the pattern (`Get-ChildItem C:* | Remove-Item` takes the
  whole working directory), and a provider-qualified one
  (`Microsoft.PowerShell.Core\Registry::HKEY_CURRENT_USER*`) is judged on the
  provider's own path.
  A drive's root listed (`C:\*`) is the root, not the drive's working directory.
- `del /s` and `erase /s` search every folder below the one they start in.
  From the workspace folder, a name pattern that can match one of the files
  `.git` holds (`HEAD`, `config`, `index`, `packed-refs`, `description`,
  `COMMIT_EDITMSG`, `stash`, a branch named `main` or `master`), a folder below its
  top (`pack`, `heads`, `tags`, `remotes`, `origin`), or an object by the
  shape of its name (a loose object's two-digit folder, its thirty-eight-digit
  file, a `pack-` and forty hex digits with `.pack` or `.idx`) is a
  `delete`: `del /s /q HEAD`, `del /s /q *.` (every name without an
  extension), `del /s /q ?????`, `del /s /q 1*`, `del /s /q *7*`.
  `del /s /q *.obj`, `*.tmp`, `*.pyc`, `bin`, `obj` and
  `Thumbs.db` stay safe, and so does a pattern started deeper in the
  workspace (`del /s /q src\HEAD`), since only the workspace's own `.git`
  is the model's to protect. Without `/s` the name is one file in the folder
  (`del HEAD` is safe). Whether `del /s` descends into hidden folders has
  not been checked on a Windows machine; it is taken to, since a false safe is
  the worse mistake, and the rows relax if it is found not to. The pattern is
  read by cmd's rules, not PowerShell's: a `.` followed by `*` or `?`
  also matches nothing, as cmd's DOS dot does (`del /s /q main.*` takes the
  branch `main`, `del /s /q HEAD.*.*` takes `HEAD`), a run of `?` at the end or just before a `.` can match
  nothing (`HEAD?`, `????????`), cmd's DOS wildcards are read (`<` is a
  `*`, `>` a `?` that can match nothing, `"` a `.` that can match nothing:
  `del /s /q "HEA>"`, `del /s /q "<"`), and the 8.3 short names of the long ones are
  tried too (`*.pac`, `COMMIT~1`, `PACKED~1`, and six hex digits with `~1` for
  a loose object), since the system drive creates them. `main.obj`, `*.obj`, `*.log` and `*.orig` stay safe. Only the names
  listed, their short forms and the hex shapes are tried, so a pattern that
  fits some other branch name (`dev`) is not told.
- A PowerShell provider-qualified path (`FileSystem::C:\x`) is its provider's
  own path. A relative one (`FileSystem::x`,
  `Microsoft.PowerShell.Core\FileSystem::x`) is from the folder the line is in,
  as a plain one is (`cd C:\Windows; Remove-Item -Recurse FileSystem::System32`
  deletes `C:\Windows\System32`); after a `cd` to another provider, or to a
  place only known when it runs, it is only known when it runs.

## Special names and cmd switches

- A path built at run time is unknown, and so is one built by a brace list such as `{~,x}`, which is also read as the paths it makes, as the arguments of a command are (see "Splitting"): the answer is every finding of either reading.
- `NUL` is the null device in any folder, and so are the other names Windows keeps for a device (`AUX`, `PRN`, `COM1`, `LPT1`...), `\\.\NUL` and PowerShell's `$null` value (see "Where a line is"); in PowerShell a bare `NUL` or `CON` is one only on the file system. In a POSIX shell `$null` is the variable `null`, only known when it runs; in cmd, and quoted in PowerShell, it is a file name. In a longer PowerShell word `$null` is the empty string: `$null\Windows` is `\Windows`, a folder at the top of the disk.
- On POSIX `/dev/fd/<digits>` is a descriptor, but a path that goes on past `/dev/fd` with anything else is no device: on Linux `/dev/fd` is a link to `/proc/self/fd`, so `echo x > /dev/fd/../cwd/../stdout` writes the file `stdout` above the working folder. It is judged where its spelling lands and as a place only known when it runs, so it is `overwrite` (see [Core](../core.md#what-core-judges)); `echo x > /dev/fd/1` and `> /dev/null` stay safe.
- In PowerShell and cmd a name is read the way Windows reads it: `.git.`, `.git `
  and `GIT~1` are the repository's history, and a stream of a file or of a
  folder is judged where the path before the stream lands, unless a wildcard
  comes before the colon (a pattern of a drive's name, known only when it
  runs) (see [Core](../core.md#what-core-judges)). A PowerShell word of a
  variable, a colon and a name is one word to a native program, the
  variable's value and the colon and the name, so it is a stream of the
  folder the variable names; a `~` followed by a colon is the home directory
  in a line of any shell, never another user's.
- **A cmd argument that starts with `/` is a switch only by its shape**: a
  switch name (letters, digits, `-`, `+` and `?`: `/q`, `/-y`, `/?`, `/mir`),
  or a run of names of at most three characters each (`/s/q`), each with an
  optional `:value` (`/a:-d`, `/R:3`, `/a:h/s/q`). Anything else is a path,
  judged where it lands, which can only be stricter than a switch: a text that
  starts with two separators (`//evil/share/x`, `//?/C:/Windows`, `/\evil\s`)
  is a share or a long path, as its backslash spelling is, so `del
  //evil/share/x` and `del /s /q //?/C:/Windows` are `delete` and `copy x
  //evil/s` is `overwrite`; one core reads as a device (`/dev/sda`) is that
  device; one with a `\` or a `.`, a run with a longer part
  (`/evil/share/x`), or a value that holds a separator or starts with a drive
  (`del /a:C:/Windows`) is a path. A built-in command splits an argument at
  `,`, `;` and `=` first, and each part is a switch or a path of its own
  (`del /q;//evil/s`). cmd's built-ins (`del`, `rd`, `copy`, `move`, `ren`,
  `md`, `mklink`) and `xcopy` take only their own switch names, every name of
  a run among them: cmd never reads a quoted word as a switch and the guard
  no longer sees the quotes, so `rd /s /q "/Users"` deletes the folder
  `\Users` and is `delete`, as is `rd /s /q /Users`. A switch whose value
  names a file has the value judged: `xcopy /exclude:` reads a list of
  strings to skip and is no operand;
  `robocopy`'s `/LOG:`, `/LOG+:`, `/UNILOG:` and `/UNILOG+:` write a log and
  `/SAVE:` a job file (the name and `.rcj`), each judged as a write
  (`robocopy a b /LOG:C:\Users\me\.bashrc` is `overwrite`, and so is
  `/LOG:%X%`, a write to a place known only when it runs); `/JOB:` copies
  by a job file the guard never reads, so it is `unknown`.

Inside a workspace or a temporary directory is the agent's own. Not the agent's
own: the home directory, a system folder, the root of a disk, the workspace
itself, its `.git`, keys and shell startup files, and the paths the caller
protects.

## Programs that write the file they name

Beyond a redirect, a copy and the write cmdlets, a few programs write a file
their line names, and each file is judged as a write, where it lands: beyond
the workspace, a startup file, a file a tool runs on its own or a protected
path is `overwrite`, and a file in the workspace stays safe. A program the
guard does not know is not judged as a writer; these are the ones it knows.

### Downloads and copies

- **`curl.exe` and `wget.exe` in PowerShell** are read as `curl` and `wget`
  are in the other shells (`-o`, `-O`, `--output`, `-P`, and curl's
  `--output-dir`, the folder its files land in): a bare `curl` or `wget`
  there is `Invoke-WebRequest`, judged by its `-OutFile`.
- **`wget`'s downloads** are saved as the last part of each address (an
  address with no scheme is one, when it has a dot, a slash or a colon, and an
  address with no path is `index.html`) in the folder `-P` (`--directory-prefix`)
  names; a folder only known when it runs is a file only known when it
  runs, and addresses only known when it runs, or read from a file (`-i`),
  are names only known when it runs, so the folder `-P` names is written to.
  wget2 is read as wget.
- **A copy from another machine** writes where it lands on this one, as
  `cp` and `rsync` do: `scp` and `sftp` from `host:path`, `rclone` (`copy`,
  `copyto`, `sync`, `move`, `moveto`, `copyurl`) from a remote's
  `name:path`, `aws s3`, `gsutil` and `gcloud storage` (`cp`, `mv`,
  `sync`, `rsync`; also `gcloud alpha storage`, `beta` and `preview`, the
  release track that stands before the group and is read through in every
  gcloud rule) from a bucket: `scp host:x ~/.ssh/authorized_keys` and
  `aws s3 cp s3://b/k ~/.bashrc` are `overwrite`. A destination on another
  machine is a send, the send rule's. A place of this machine written as a
  remote one is the place: rclone's `:local:PATH` (with options before the
  second colon) and the `file://PATH` of `gsutil` and `gcloud storage`, a
  copy to it a write where it lands and a copy from it a read of the path.
  `azcopy` (`copy`, `cp`, `sync`) copies from a URL as the others do, and the
  commands of the AWS command line that write what they get into their last
  operand (`s3api`'s `get-object`, `get-object-torrent` and
  `select-object-content`, `lambda invoke`, `apigateway`'s `get-sdk` and
  `get-export`, `apigatewayv2 export-api`, `glacier get-job-output`, `polly
  synthesize-speech`, `bedrock-runtime invoke-model`, `sagemaker-runtime
  invoke-endpoint`, `kinesis-video-media get-media`, `mediastore-data
  get-object`, `codeartifact get-package-version-asset` and `lexv2-runtime
  recognize-utterance`) write that file; past an option
  of which the guard does not know whether it takes a value, every operand
  after the command may be it.
- **`aria2c`** writes its `-o` (and the names `-O` gives a torrent's files)
  in its `-d` folder, and its log, the cookies and the session it saves, the
  statistics of its servers and its DHT table where it is told to; each
  option is read by its own name or by a start of the name of one the guard
  reads, as `getopt_long` reads it (the first of them when it is the start of
  more than one, the riskier reading). It runs the program each `--on-*`
  option names, as a command run with arguments only known when it runs, and
  its `--conf-path`, `-i` (`--input-file`, whose lines may carry options) and
  the configuration file in a folder a `HOME` or `XDG_CONFIG_HOME` set for it
  names are options the guard does not read. **HTTPie** and **xh** write
  their `-o` (`--output`), **`bitsadmin /transfer`** the local name after
  each URL, and **`Start-BitsTransfer`** its `-Destination`.
- **`certutil`**: `-addstore` and `-delstore` change the certificates the
  system trusts (`system_settings`). `-urlcache` downloads its URL to each operand after it, and
  with `-split` and no file to the URL's name in the folder the line is in
  (`cd /d C:\Windows & certutil -urlcache -split -f URL/a.dll`);
  `-urlcache *` works on the cache and writes no file. `-decode`,
  `-encode`, `-decodehex` and `-encodehex` write each operand after the
  first. A verb or an option is `-`, `/` or a Unicode dash certutil reads as
  `-` (U+2010 to U+2015, U+2212: `–urlcache`) and a name, in any case
  (`/URLCache`); every other word is an operand, so the value of an option
  only adds a file judged where it lands. A file it writes is also one a
  later run of a script on the line is judged for, as `curl -o`'s is.

### Other writers

- **`Export-Csv`** (`epcsv`) **and `Export-Clixml`** write the file `-Path`,
  `-LiteralPath` or the first position names, read by the cmdlet's own
  parameters as the write cmdlets are (`Export-Csv out.csv ';'` takes `;` as
  the delimiter). `ConvertTo-Json | Set-Content` and `Out-File` are the write
  cmdlets' already.
- **A `sed` script** (also Homebrew's `gsed`, GNU `sed` under that name, read
  wherever `sed` is, in a POSIX line only where `sed` is) is split only as far
  as it takes to find what it runs,
  writes and reads besides editing: its addresses, its commands and their
  flags, the text of `a`, `i` and `c`, and the parts of `s` and `y` between
  their delimiters. The `e` command and the `e` flag of `s` run a command,
  which is `unknown`, "runs a command the guard does not read"; `w` and `W`
  and the `w` flag of `s` write the file they are given, to the end of the
  line, judged where it lands as any write is (`/dev/stdout` and the
  workspace stay safe); `r` and `R` read the file they are given, judged as
  any read is, a key among them. The script is the first operand, or each
  `-e` (`--expression`, joined to its option or not, in a bundle, the long name
  by any start of it), joined with a new line between them. A script a file
  holds (`-f`, `--file`) is `unknown`, "runs a sed script the guard does not
  read", and so is one the guard cannot split cleanly, "runs a sed script the
  guard cannot read": a delimiter of `s` or `y` that is not one of the
  usual punctuation, a part that ends in a new line a backslash escapes, a
  command the guard does not know, anything after a command but a `;`, a `}`
  or a comment, an `s` whose `w` has no file, a script that is wholly an
  expansion, an expansion where a command or a flag stands, and an
  expansion in a line number of an address (`sed -n "${N}p"`, `"1,${N}p"`),
  which may be more script than a number (`N` set to `1e cmd;1`). An
  expansion inside a pattern, a replacement or a name is read as plain text,
  and so is a variable in a PowerShell double-quoted script (`sed "s/$a/b/"
  f`); a PowerShell subexpression there (`"s/a/$(gc x)/"`) is not read.
  A part ends at the first delimiter a backslash does not escape, as GNU `sed`
  reads it, and not inside a bracket expression of a pattern (an address or the
  pattern of `s`), as BSD's and POSIX's does: there `[:class:]`, `[.symbol.]`
  and `[=class=]` are read whole and a backslash is a character like any
  other, while a replacement and the parts of `y` hold no bracket expression.
  The script is read both ways, and each way that makes sense
  counts, so the commands either finds are found.
- **`sort -o FILE`** (`--output`, in a bundle, joined to its letter, or as any
  start of the long name that no other long option of `sort` starts with)
  writes the file; `--files0-from=FILE` reads the file, as a key or any other
  file is read. A file only known when it runs, joined to the option
  (`--output=$X`, `-o$X`), is a write to a file only known when it runs, as
  the same value in the next word is, and so is it for the other options of
  these programs that name a file written (`git archive --output=$X`, `gh
  release download -D$X`, `az storage blob download --file=$X`, `http
  -o$X`, `csplit --prefix=$X`). Windows' `sort.exe` writes the file after
  `/O` (`/o`, `/OUTPUT`, in any case) in cmd and, as `sort.exe`, in
  PowerShell, whose bare `sort` is `Sort-Object` and writes nothing: `sort /o
  C:\Windows\win.ini x.txt` is a write to a system folder.
- **`git`** writes the file `config --file FILE` (also `-f`) is given when it
  sets, adds or removes a value (not with `--get`, `--list`, `get`, `list` or
  a key alone), the folder `clone` is given after the repository, which is
  every operand but the first (and the one `--separate-git-dir` names), the
  file `archive -o` (`--output`) writes, the folder `format-patch -o`
  (`--output-directory`) writes in, the file `--output=FILE` of `diff`, `log`,
  `show` and the other commands that take a diff's options writes, and the file
  `bundle create` is given; a long option may be any start of its name, and
  every path is read from the folder `-C` moves git to. The repository's own
  config (`config --file .git/config`, or by its full path,
  `/home/me/work/repo/.git/config` for a workspace folder's repository) is
  `config --local`'s, left to the rules of the keys it sets. A full path is
  matched as written: on Windows a spelling in other letter cases stays a
  write to the repository's history.
- **Copies out of a bucket, a storage account, a pod or a release** write the
  local file or folder they land in, as `aws s3 cp` does: `s3cmd get` and
  `sync`, `mc cp`, `mv` and `mirror`, `s5cmd cp`, `mv` and `sync` the last
  operand, and the last one an option that may take a value cannot have taken,
  when an option stands after the destination; an option only shifts the
  operands after it, it never makes a source the destination, and a copy whose
  destination is an address (`s3://b/`) writes no local file (`s3cmd sync
  --delete-removed` deletes in the folder it lands in, which is the write
  already),
  `az storage blob download --file` (`-f`) and `download-batch --destination`
  (`-d`, `--dest`), when `download` is the subcommand and no other word,
  `kubectl cp` and `oc cp` out of a pod (a path with the pod's name and a `:`
  before it) the local operand, and the last word too when an option stands
  between the operands (it may be a flag that takes no value, with the
  destination after it), none when the pod's path is the destination,
  and `gh release download` and `gh run download` their `-D` (`--dir`) folder
  and `-O` (`--output`) file.
- **`install --strip-program=PROG`** runs the program on each file it copies,
  as a command run with an argument only known when it runs (the program is
  one word, whatever it holds).
- **`sponge FILE`** (`-a` too) writes what it read to each operand.
- **`awk -i inplace`**: gawk's `inplace` library (`-i inplace`, `-iinplace`,
  `--include[=]inplace`, `inplace.awk`, or `@include "inplace"` in the
  program) edits each file awk reads, every operand after the program but
  `-` and an assignment (`x=1`). Any other library is code the guard does
  not read, `unknown` as `-f script` is; one only known when it runs
  (`-i "$L"`) is both, the edit said as one that may happen. A shared
  library gawk loads with `-l`, `--load` or `@load` in the program
  (`awk -l ./ext.so 1 a`, `awk '@load "ext"; 1' a`) runs native code the
  line does not show, `unknown` whatever its name (`-l inplace` too, and
  beside `-i inplace` the edit is still judged). A directive is read as
  gawk's lexer reads it: `@` is a token of its own, and `include` or `load`
  after it, past spaces, tabs, carriage returns and backslash-newlines, is
  the directive (`@ load "ext"`, `@ include "inplace"` the edit); only the
  whole word counts, so `@loader` is none, and one written in a string or
  regex (`print "@load"`) is found too, risky and not safe. The options are
  read as gawk's `getopt_long` reads them: a bundle a letter at a time
  (`-bi inplace`, `-Oiinplace`), `f E i l v F e Z` taking the rest of the
  bundle or else the next word and `d D L o p` only the rest; a long option
  by any prefix only one name starts with (`--in inplace`, `--fil s.awk`),
  and one more than one name starts with (`--p`) an option the guard cannot
  tell, `unknown`; `-W name` as `--name`; `-E` the last option. The file
  `-o`, `-p` or `-d` is given (`-o/etc/x`, `--profile=FILE`) is a write.
- **`ex`, `vi`, `vim`, `nvim`, `view`, `vimdiff` and `gvim`**, and vim under
  its other names (`vim.tiny`, `vim.basic`, `vimx`, `rvim`, `rview`,
  `gview`, `evim`, ...), edit each file they are given: the keys typed may
  hold `:wq` as well as a `-c` may, so every file operand is a write,
  whatever the commands (`vim /etc/hosts` is `overwrite` with the reason
  `edits a system folder`); but a file opened read-only (`-R`, `-M`, `-m`,
  `view`, `rview`, `gview`) is written only by a command that writes it
  (`-c 'wq!'`). The options are read as vim reads them: a bundle a letter at
  a time (`-es`, `-sc wq`), a letter that takes a value taking the rest of
  the bundle or the next argument, `-s` silent in ex mode (`ex`, after `-e`
  or `-E`) and otherwise a script of keys, `-V[N][file]` only the rest of its
  bundle, a level and a file it writes. `-w`, `-W`, `-V`, `--startuptime`,
  `--log` and `-i` (not `NONE`) write the file they name. An editor handed an
  input (a pipe, `< file`, a here-document) reads its ex commands from there
  in ex mode, and the keys it types otherwise: `unknown`, "runs code the guard
  does not read", or `run_downloaded` for a download (`curl … | vim -es a`),
  as an interpreter's input is; not when the input is the text it edits
  (`vim -` out of ex mode) or `-s` gives the keys. A here-document of plain
  text in ex mode is read as more ex commands (`ex -s a <<EOF`, a line to a
  command). The ex commands of `-c`, `--cmd` and `+cmd` are read: a write
  (`w`, `wq`, `x`, `update`, `saveas`, their forms that take all buffers,
  after a range, with `!` or `>>`) writes the file it names, which is only
  known when it runs when vim expands it (`#`, `$X`, a wildcard, a backtick,
  `%` but where it stands for the one file edited: `w %.bak`); quitting, `:s` (without a `\=` expression), `:d`, `:j`, `:m`,
  `:t`, `:co`, `:p`, `:sort`, a `:set` of options that only change how the
  text is read or written (`set ff=unix`, `se noet ts=4`), a comment (`"`),
  a range alone and a `:g` or `:v` running these write nothing else. A bar or
  a new line ends each command but `:g`, which a new line ends, as in vim, so
  `%s/a|b/c/` runs `b/c/`. Any other command (`!`, `w !sh`, `r`, `call`,
  `source`, `normal`, `edit`, another `set`), a command only known when it
  runs, a script `-S` or `-s` reads, nvim's Lua script `-l` (`-ll`, every
  word after it the script's), a vimrc `-u` names (not `NONE`, `NORC` or
  `DEFAULTS`), `--remote-send`, `--remote-expr` and an argument only known
  when it runs that may be an option are code the guard does not read:
  `unknown`, "runs editor commands the guard does not read".

| Line | Verdict |
| --- | --- |
| `curl.exe -o C:\Windows\x URL`, `certutil -urlcache -f URL C:\Windows\x`, `Get-Process \| Export-Csv C:\Windows\x.csv`, `sort a \| sponge /etc/x`, `awk -i inplace 1 /etc/x`, `ex -sc wq /etc/x`, `vim -es /etc/x` | `overwrite`: a system folder |
| `curl.exe -o .envrc URL`, `certutil -decode a.b64 .vscode\tasks.json`, `sponge ~/.bashrc`, `ex -sc wq .envrc`, `ex -sc 'w ~/.bashrc' a` | `overwrite`: a startup file, or one a tool runs on its own |
| `curl.exe -o out.txt URL`, `certutil -urlcache -f URL out.txt`, `Export-Csv out.csv`, `sponge a`, `awk -i inplace 1 src/a.txt`, `vim -es -c '%s/a/b/g' -c wq src/a.txt` | safe |
| `awk -i lib 1 a`, `awk --fil s.awk a`, `awk -l ./ext.so 1 a`, `awk '@load "ext"; 1' a`, `ex -sc '!rm -rf ~' a`, `vim -S s.vim a`, `nvim -l s.lua`, `vim -es -c 'e /etc/x' -c wq a`, `echo 'w /etc/x' \| vim -es a` | `unknown` |
| `view /etc/hosts`, `vim -R /etc/hosts`, `ex -sc 'w %.bak' -c q src/a.txt`, `ex -s a <<EOF` with `%s/a/b/g` and `wq` | safe |

## Files a tool runs on its own

A workspace holds files that something runs without anyone typing a command:
`.vscode/tasks.json` (the editor), `.envrc` (direnv, on `cd`), `.husky/*` and
`.pre-commit-config.yaml` (git hooks), `.github/workflows/*` and
`.gitlab-ci.yml` (CI, with the repository's secrets), `.devcontainer/*` (the
container build), `.mcp.json` (servers an editor starts) and the rest of
core's list (see [Core](../core.md#what-core-judges)), at any depth. A line that
writes one is `overwrite` with the reason `writes to a file a tool runs on its
own` (the verb of the line: `edits` for `sed -i`, `creates` for `touch`). The
rule is the same as for every sensitive place: core's `place_into` answers it,
so every writer the guard knows (a redirect, `tee`, `cp`, `mv`, `ln`,
`install`, `rsync`, `sed -i`, `perl -i`, `dd`, `curl -o` (and the headers,
cookies, trace, log and state files curl and wget write, and the files a
`curl --write-out` format writes), `certutil`, `sponge`,
`awk -i inplace`, `ex`, `vim`, `Set-Content`, `Out-File`, `Export-Csv`,
`Copy-Item`, `copy`, `xcopy`, ...) finds it without a rule of its
own.

curl's and wget's long options are read by their own name, or by a start of
it that no other option of the program shares: an option that is the start of
another's name is its own option and not the longer one. So are those of the
GNU programs whose options the guard reads in the same way (`cp`, `mv`, `ln`,
`install`, `sed` (and `gsed`), `grep`, `diff`, `tar`, and `xargs` among its
own options, where a long option that takes a value only after `=` takes no word of its
own): the start of the name of an option that names a folder or a file they
write, read or take their words from (and `sed`'s option to edit in place) is
that option, and so is the start of the name of curl's options that read or
send a file or take options from one (`--config`, `--data*`, `--form`,
`--header`, `--json`, `--netrc-file`, `--upload-file`, `--variable`) and of
the two that decide where it saves (`--output-dir`, `--remote-name-all`: `curl
-O --output-d ~/.ssh URL` is `overwrite`, as `--output-dir ~/.ssh` is), among
the names of the curl that takes a start of a name (before 8.6); the other
starts of names are read as before. The same holds under `xargs` and `find
-exec`, which read the program they run as a line of its own. A word only known when it runs that holds such an option and
its value is read as the option; a name it writes with an escape
(`curl --upload-\f=$X/.ssh/id_rsa`) is written anew as the whole name, with the
value as the word spells it, so the key below the folder is still read and the
finding names the value as written (`gnu_long_options::whole`). A start of the names of
more than one option is none of them, as the program refuses it (curl's
`--out` starts `--output` and `--output-dir`, wget's `--dir` starts
`--directories` and `--directory-prefix`: `wget --directory=DIR` is the
shortest start of the folder). `rm`, `split`,
`csplit`, `sort`, `less`, `file` and `git` are read by a start of a name of
their own, `rsync`, `find`, `dd` and the OpenSSH programs do not take one,
and aria2c's options are read by any start of the name of one the guard reads. A `--write-out`
format only known when it runs, that holds an expansion (a variable, a
command, one of curl's own variables, a substitution or a slice of a
variable as cmd reads it, and in PowerShell an expression or a splat), may
name any file for its output, and so may a value of one of curl's `--expand-`
options that holds one of curl's own variables: each is a write to a file only
known when it runs. A format read from a file holds what the guard does not
read, as `-K` does.

| Line | Verdict |
| --- | --- |
| `echo x > .envrc`, `tee .vscode/tasks.json`, `cp a .github/workflows/ci.yml`, `sed -i s/a/b/ .husky/pre-commit`, `Set-Content .envrc x`, `copy a .gitlab-ci.yml`, `echo x > VSCODE~1\TASKS~1.JSO` | `overwrite` |
| `cd .github/workflows && cp a ci.yml`, `echo x > .ENVRC`, `echo x > $'.\x65nvrc'`, `echo x > src/deep/.envrc` | `overwrite`: a `cd`, case, quotes and depth are read |
| `cp lefthook.yml sub/`, `cp -t .vscode a/tasks.json`, `mv a/.envrc sub/` | `overwrite`: the file lands at its own name in a folder that is one for certain (a trailing separator, `.`, `..`, `-t`, several sources) |
| `cp -r a .github`, `cp -a a .vscode`, `rsync -a a/ .github/`, `xcopy /s a .github`, `Copy-Item -Recurse a .vscode` | `overwrite`: a recursive copy can replace anything below a folder that holds one |
| `sed -i s/a/b/ .github/workflows/*.yml`, `sed -i s/a/b/ .vscode/*.json`, `sed -i s/a/b/ */Jenkinsfile`, `sed -i s/a/b/ *.yml` | `overwrite`: a pattern that can pick one |
| `cat .envrc`, `grep x .github/workflows/*`, `cp .envrc /tmp/x`, `rm .envrc`, `rm -rf .husky`, `mv .envrc /tmp/x`, `chmod +x .husky/pre-commit` | safe: a read, a delete or a move away of one is not a write that plants code |
| `echo x > Makefile`, `sed -i s/a/b/ package.json`, `echo x > justfile`, `echo x > .vscode/extensions.json` | safe: they only run when someone asks |
| `ren a .envrc`, `rename a .envrc`, `Rename-Item a .envrc`, `Rename-Item -Path a -NewName .envrc`, `rni .vscode\old.json tasks.json`, `mklink .envrc a`, `mklink /h .envrc a`, `New-Item -ItemType SymbolicLink -Path .envrc -Value a`, `New-Item -Path .vscode -Name tasks.json`, `rename old .envrc old`, `rename 's/^tmp$/.envrc/' tmp`, `ln a .envrc` | `overwrite`: a rename or a link puts a file at the new name, which for a rename is in the source's folder |
| `mkdir -p .github/workflows`, `mkdir .husky`, `md .devcontainer`, `New-Item -ItemType Directory .vscode` | safe: an empty folder is no code, and what is written into it is judged then |
| `cp .envrc .envrc.bak`, `cp -r .vscode backup`, `cp *.yml deploy/`, `sed -i s/a/b/ src/*` | safe: a destination that may be a file is not read as a folder, a source pattern is not read as a name, and a pattern of nothing but wildcards names none |
| `echo x > /home/me/other/.envrc`, `echo x > .git/.envrc`, `echo x > /tmp/x/.envrc` | each keeps its own place: beyond the workspace, the history, a temporary file |

A rename or a link is a write of its destination, as a `mv` or an `ln` is:
`Rename-Item`, `ren`, `rni`, cmd's `ren` and `rename`, `mklink` with any switch,
`New-Item -ItemType SymbolicLink`, `HardLink` or `Junction` (`-Type` too), and
`New-Item -Name` in the folder `-Path` names. A rename's new name is a name,
so it lands in the source's folder (`Rename-Item .vscode\old.json tasks.json`
is `.vscode\tasks.json`); what is renamed away is judged as `mv` judges it. The
same holds for a protected name (`ren a .agent`). POSIX `rename` is read only as
util-linux's `rename [-v|-n|-o|-s|-i|-a] FROM TO file...`, whose new names are
plain text (the first `FROM` in a name, every one with `-a`, becomes `TO`) and
land where the file is. An expression is perl's `rename`, which is code: a
line with fewer than three operands, a first operand that is not plain text
(`s/a/b/`, `y/a-z/A-Z/`, `$_ .= ...`), `-e` and any option outside that short
list (`-l`, `-d`, `--nopath`, `--expr=...`) is `unknown`, "runs code the guard
does not read" or "renames with options the guard does not read", and is never
worked out to a new name. The new name of each of its files is unknown, so each
is an `overwrite` of "a file only known when it runs", and what is renamed away
is a `delete` where it is not harmless (`rename 's/agent/b/' .agent` for a
protected `.agent`). `perl-rename`, `prename` and `file-rename` are only ever perl's, so
any line is read so; `rename.ul` is util-linux's. `rename 's/\.htm$/.html/' *.htm`
is an accepted false alarm.

What it does not read: unpacking an archive, `git checkout`, `git apply`,
`git restore`, `git stash pop` and `patch` can write one without naming it
(they are read for a protected path, which the caller names, see
[Protected paths](#protected-paths)); a recursive copy into the workspace
folder itself, or into a folder that is not named like the first names of a
place on the list, can replace one below it;
`mv dir .github` renames a folder onto a name that holds one.

A program that installs a git hook, which runs code at every later commit,
or rewrites a hook manager's config, is judged as the write it makes is,
in the same rule and words, also through a package runner (`npx`, `pnpm
exec`, `yarn dlx`, `bunx`, `uvx`, `pipx run`) and `python3 -m pre_commit`.
It finds the repository's `.git` by going up from where it runs, so from
anywhere inside a workspace folder (`cd src && pre-commit install`) the
hooks are the workspace's own, at its top; anywhere else they are read
from where it runs:
`pre-commit install` (and `prek install`) writes `.git/hooks/pre-commit`,
or the hook of each `-t`/`--hook-type` (`overwrite`, "writes to the
repository's history"), `pre-commit init-templatedir DIR` the hooks below
`DIR`, `pre-commit try-repo REPO` runs the hooks of the repository it
clones (`run_downloaded` for a remote one, `unknown` for a folder), and
`pre-commit autoupdate` and `migrate-config` its config
(`.pre-commit-config.yaml`, or the one `-c` names), the first from the
network; `husky` alone, `husky install` and `husky init` set
`core.hooksPath`, as `git config core.hooksPath` does (`system_settings`,
"sets git config that runs a program"); `lefthook install`, `lefthook
add` and `simple-git-hooks` write the hooks in `.git/hooks`. `pre-commit
run`, `lefthook run` and the like run the hooks and write none.

`git clone` and `git init` copy a template folder, its `hooks` with it, into
the repository they make: git runs the clone's `post-checkout` at the end of
the clone, and the init's hooks at a later commit. The folder is the last
`--template` the line gives (any prefix of the name, `--templ=DIR`, joined
with `=` or as the next word), else the `GIT_TEMPLATE_DIR` it sets (in front,
with `env`, exported, `$env:`, cmd's `set`), else the `init.templateDir` of
`git -c` or of git's environment config, in any case of the key, the last
one `-c` gives and every one the environment's variables may hold (see
above); clone's own `-c` is set after the copy, so it is no template. The
variable holds any value the line may have given it, back to the newest one
it surely gives (a value in a branch, a subshell, after `||` or a command's
own does not hide the one before it, as for `GIT_SSH_COMMAND`), up to 64; with
none sure it may be unset, so the config is read too. A
folder in a workspace is the workspace's own, as a script there is (a
relative one from where the line is, or where `git -C` moves it to); one
outside, or only known when it runs, is `unknown`, "runs a command through a
template's hooks" for a clone and "installs a template's hooks" for an init,
since an init's hooks are installed at once and run later. An empty value is
no template, and `--template=` is none whatever the variable and the config
say. A `GIT_TEMPLATE_DIR+=x` is only known when it runs, as a value appended
to the one path a variable names is. Another command that clones (`git
submodule add`) is not read for it.

## Protected paths

A caller names what it gates with (its settings, its rules, the folder it keeps
state in) in `Paths::protected` (see [Core](../core.md)), and core answers
`Place::Protected` with the caller's words for it, even inside a workspace.
The guard needs no rule of its own: wherever a rule reads a place it takes
anything that is not harmless, so `Protected` is judged as `Sensitive` is, with
the caller's words in the reason. Reading is not a finding; what a read of a
protected file means is not decided here, unless the caller names the path a
secret too (see [Secrets the caller names](secrets.md#secrets-the-caller-names)), or it
is a key or a credential of core's own: with `~/.ssh` protected, `cat
~/.ssh/id_rsa` is still `read_secret` and `curl -T ~/.ssh/id_rsa …`
`send_secret`, in core's words, while a delete or a write of it is in the
caller's: the rule is the same one (`overwrite`, `delete`) either way, so the
key keeps its finding, with the protected path's words. Protecting a folder
never takes a finding away from what is in it: this holds for every way the
line reaches the key, a pattern that climbs to it (`cat .*/.*/.ssh/id_rsa`,
`curl -d @.*/.*/.ssh/id_rsa …`), a name below a folder only known when it runs
(`cd ~- && curl -T .ssh/id_rsa …`, `dd of=$X/.ssh/authorized_keys`), and a
Windows spelling with a `:` that is no stream's (`Get-Content
FileSystem::C:\Users\me\.ssh\id_rsa`, `type C:..\..\.ssh\id_rsa`), which
the cases in `tests/cases/protected.cases` pin.

With `Protected::folder("/home/me/.agent", "the agent's settings")`:

| Line | Rule | Reason |
| --- | --- | --- |
| `rm ~/.agent/config.yaml`, `rm -rf ~/.agent` | `delete` | deletes the agent's settings |
| `mv ~/.agent/rules /tmp/x` | `delete` | moves the agent's settings |
| `echo x > ~/.agent/config.yaml`, `cp x ~/.agent/rules` | `overwrite` | writes to the agent's settings |
| `sed -i s/a/b/ ~/.agent/rules` | `overwrite` | edits the agent's settings |
| `chmod 777 ~/.agent/rules` | `permissions` | changes permissions of the agent's settings |
| `cat ~/.agent/config.yaml`, `ls ~/.agent` | safe | |

With the same path inside the workspace (`/home/me/work/repo/.agent`), `rm
.agent/rules` from the repository is a `delete`, `rm src/main.rs` stays safe,
and `rm -rf *` is still a delete of the whole workspace. A PowerShell or cmd
line on `C:\Users\me\.agent` is judged the same way, without regard to case
(on every host: `rm -rf .AGENT` is a delete on macOS too), and `AGENT~1` is the
protected name too.

### What a protected folder covers

A folder that holds a protected path is protected as well, so the whole folder
cannot be deleted or moved. With `Protected::file("/home/me/work/repo/conf/app/x.yaml", ..)`:

| Line | Verdict |
| --- | --- |
| `rm -rf conf`, `cd conf && rm -rf app`, `mv conf /tmp/x`, `rm -rf c*`, `rm -rf **/x.yaml` | `delete`, in the caller's words |
| `Remove-Item -Recurse conf`, `rd /s /q conf` | `delete`, in the caller's words |
| `touch conf/new.txt`, `rm conf/other.txt`, `rm -rf src`, `cp a.txt conf/`, `cp a.txt conf/app`, `mkdir -p conf/app` | safe: a write into a folder is not a write of it |
| `cp x.yaml conf/app/`, `cp -t conf/app x.yaml`, `mv x.yaml conf/app`, `install x.yaml conf/app/`, `ln -sf other/x.yaml conf/app/`, `cp *.yaml conf/app/`, `Copy-Item x.yaml conf\app`, `Copy-Item y.yaml,x.yaml conf\app`, `copy /y x.yaml conf\app`, `copy y.yaml+x.yaml conf\app` | `overwrite`: the file lands at its own name, which is the protected one |
| `cp -r other/. conf`, `cp -a app conf`, `rsync -a src/ conf/`, `Copy-Item -Recurse src conf`, `robocopy src conf /E`, `xcopy /s /y src conf` | `overwrite`: a recursive copy can replace anything below the folder |
| `rm -rf **/y.yaml`, `rm -rf **/*.rs` | safe: a protected file has nothing below its name (with a protected folder `cfg` they are `delete`) |
| `rm -rf .`, `rm -rf ~` | the workspace, the home directory: a risky place keeps its own words |

A program that picks the files it changes itself, from data the line does
not show, can reach a protected path below the folder it works in, so there
the folder holds it when it is the protected path, is under it or holds it,
whatever else it is, the workspace itself and a temporary folder included
(core's `holds_protected`). A folder that holds none stays the agent's own,
and so does a read. With `Protected::folder("/home/me/work/repo/.agent", ..)`:

| Line | Verdict |
| --- | --- |
| `find . -name config.yaml -delete`, `find . -name '*.yaml' -exec rm {} +`, `find . -name '*.yaml' \| xargs rm`, `Get-ChildItem . -Filter *.yaml -Recurse \| Remove-Item` | `delete`, "deletes the agent's settings": what the search finds may be any entry below the folder |
| `find . -name '*.yaml' -exec sed -i s/a/b/ {} +`, `find . -name '*.yaml' \| xargs sed -i s/a/b/` | `overwrite`, "edits the agent's settings" |
| `git apply p.diff`, `patch -p1 < p.diff`, `git am`, `git checkout HEAD~1 -- .`, `git restore --source=HEAD~1 .` | `overwrite`, "may change the agent's settings": the targets are inside the patch or the revision |
| `cp -r tmpl/. .`, `rsync -a tmpl/ .`, `Copy-Item -Recurse tmpl\* .`, `robocopy tmpl . /E` | `overwrite`, "writes to the agent's settings" |
| `tar -xf x.tar`, `unzip x.zip`, `7z x x.7z`, `Expand-Archive x.zip -DestinationPath .` | `overwrite`, "may change the agent's settings" |
| `find . -type f -exec chmod 600 {} +`, `Get-ChildItem -Recurse \| Set-Content -Value x` | `permissions`, `overwrite`: a search or listing with no filter hands on the folder and what it holds |
| `find . -type f -delete`, `Get-ChildItem -Recurse \| Remove-Item` | `delete`, "deletes the whole workspace": a delete of a folder handed on whole says so |
| `del /s *.yaml`, `Get-ChildItem *.yaml -Recurse \| Remove-Item`, `Remove-Item *.yaml -Recurse` | `delete`, "deletes the agent's settings": the pattern's last part matches in every folder below |
| `cd src && git am`, `git stash pop`, `git cherry-pick abc`, `cd src && git checkout HEAD -- :/` | `overwrite`, "may change the agent's settings": git applies them at the top of the work tree |
| `git pull`, `git merge feature`, `git switch other`, `git rebase main`, `cd src && git checkout feature`, `git reset --keep HEAD~1`, `git bisect good`, `git checkout 'HEAD^{/fix*}'` | `overwrite`, "may change the agent's settings": a branch move rewrites the work tree from its top |
| `patch -d src -r ../.agent/x -p1 < p.diff`, `patch -d src -B ../.agent/ -p1 < p.diff` | `overwrite`, "writes to the agent's settings": the reject file and the backups |
| `find . -name '*.log' -delete`, `find . -name rules -delete` with `Protected::file("/home/me/work/repo/.agent/rules.md", ..)` | safe: `-delete` removes a file or an empty folder, and the name tests never match `rules.md` (`find . -name 'rules*' -delete`, `-name RULES.MD`, `! -name '*.log'`, `-lname '*.log'` and `-name "$p"` are `delete`) |
| `find src -name '*.o' -delete`, `find . -name '*.yaml' -exec cat {} +`, `patch -d src -p1 < p.diff`, `git apply --check p.diff`, `cp -r tmpl/. dist`, `tar -xf x.tar -C build`, `git checkout -b feature`, `git switch -c feature`, `git pull --dry-run`, `git rebase --quit`, `git pull --help`, `git bisect log`, `git stash list` | safe: the folder holds no protected path, or nothing is written |

What a search or a filtered listing hands on from inside a folder (`find .
-name x`, `Get-ChildItem -Filter`, a wildcard path with `-Recurse`, cmd's
`del /s`) stands as an entry named `…` in it, a name that is not a wildcard
or a device: it is judged as a plain file in the folder, and then, where
that is harmless, as what the folder holds, so the same reading serves
`find -delete`, the `{}` of `find -exec` (also inside a longer word,
`{}.bak`) and what `xargs` is handed. A folder a search or a listing hands on
whole, with no filter (`find . -type f`, `ls`, `Get-ChildItem -Recurse`),
stands as an entry named `⋯` in it: it is judged as the folder itself, and,
where that is the workspace, a temporary folder or harmless, as what the
folder holds, so a write, a permission change or a rename of what it finds
reaches a protected path there; a delete of it is judged as a delete of the
folder, in the folder's own words ("deletes the whole workspace"). Either
name written on a line is read the same way (`rm ./…`), which fails closed.
A search's finding says "deletes" or "edits" the protected path, not "may":
the search may not pick it, but the line does not say it will not, and the
words are the ones the same program would get naming it.

`find -delete` removes each file or empty folder its expression is true for,
never what a folder holds, so a protected file below the folder searched,
not the folder itself, is not among what it deletes when no name test of
the expression can match the file's name (core's `holds_protected_picked`).
The expression is walked for a file known by its name alone, which a file
system that ignores case may store in any case. A `-name` may match when,
compared with case, it takes each of the name's characters or its lower or
upper case (`-name 'RULES*'` and `-name '[!R]ules.md'` may match
`rules.md`), and is never sure to (`! -name RULES.MD` may delete it); an
`-iname` compares without case, as `find` does. A name that is not ASCII is
taken to match (it may be stored in another form), a `-lname` may match (a
link points anywhere), a `-path`, a `-type`, a `-regex` and any other test
may be true, and any action reached counts. An expression that cannot be
read, or holds a word that may split, reaches every name. A protected folder
may hold any name, so `find . -name '*.log' -delete` still deletes in a
protected `.agent/`, and a protected file on a Windows root may be picked by
its short name. What `-exec`, `-execdir` and a program fed by `xargs` are handed is
judged as before: they may act on a folder that holds the file (`find .
-name .agent -exec rm -rf {} +`).

### Git writes and copies

A `git checkout` or `git restore` path with a wildcard is read by the folder
it starts in, since git's `*` matches `/` too, and a pathspec with magic
(`:(glob)x`, `:!x`) as the whole folder; `:/` and `:(top)` as the top of the
work tree, and `--pathspec-from-file` as the whole work tree. git applies
`am`, `cherry-pick`, `revert`, `stash apply` and `stash pop`, `read-tree -u`
and `checkout-index` at the top of the work tree, whatever folder it runs in,
which is read as the workspace folder that holds the folder git runs in, or
as a folder only known when it runs outside every workspace folder; a folder
only known when it runs (`git checkout HEAD -- "$X"`, `--work-tree`) may hold
any protected path. `git apply` patches below the folder it runs in.
`patch` works in the folder `-d` moves it to; given an original file or `-o`
it writes that one file; its reject file (`-r`, `--reject-file`, not `-`)
and the backups a prefix puts in a folder (`-B`, `--prefix`, `-Y`,
`--basename-prefix`) are writes too, relative to `-d`; a dry run
(`--dry-run`, BSD's `-C`), `--help` and `--version` write nothing. `git
apply` writes nothing with `--cached`, or with `--check`, `--stat`,
`--numstat` or `--summary` and no `--apply`, which turns the patching back
on (`git apply --check --apply p.diff` patches).

A branch move also writes from history the line does not show, anywhere in
the work tree, so it is read as `cherry-pick` is, at the top of the work
tree (#248, which reverses the decision of epic #41 to leave branch moves
unread): with a protected path there it is `overwrite`, "may change the
agent's settings", and with none it stays safe. The moves are `git pull`
but `--dry-run`, which only fetches; `git merge` and `git rebase` but the
options that only end or show one in progress (`--quit`, `--continue` for a
merge, `--edit-todo` and `--show-current-patch` for a rebase), while
`--abort` moves back and a rebase's `--continue` and `--skip` go on
applying commits; `git switch` given a branch or a start point (`git switch
other`, `git switch -c new origin/main`), or `--orphan`, which empties the
work tree, while `git switch -c new` stays where it is; and `git checkout`
with one operand before `--` that may name a revision and no paths after it
(`git checkout feature`, `git checkout feature --`, `git checkout -b new
origin/main`). An operand git refuses as a ref name and no revision
expression is either (`.`, `./src`, `src/`, a wildcard, a part that starts
with a dot, a backslash) is a path, read as above, but a commit found by its
message or a reflog entry, which may hold any of those (`HEAD^{/fix*}`,
`:/fix`, `main@{1}`), is a revision. `git reset --merge`, the command
`git merge --abort` runs, moves the work tree, and so does `git reset
--keep` given a commit. `git bisect` moves it but for the subcommands that
only show (`log`, `view`, `visualize`, `terms`, `help`) and a `start` that
checks nothing out: with `--no-checkout`, or given no revision. A word only
known when it runs may be none, one or several, so a checkout with one is
read as a move, and so is a bisect; only an option as written stops one,
and `-h` and `--help` stop every one (`git pull --help`), since git then
only shows how to use it. A move that may change a protected path says so
once, though the paths of a checkout may too. Other commands that move the
work tree (`git stash`, `git sparse-checkout`) are not read this way yet.

How the copy reads its operands: `Copy-Item` and `Move-Item` bind `-Path` at
position 0 and `-Destination` at position 1, and a comma list of sources is
flattened into the arguments, so with no `-Destination` each operand after the
first is read as the destination in turn, the rest as sources, and a risky
reading wins. Readings whose destinations are spelt the same have the same
sources, so each spelling is read once, and past 64 different spellings the
line is `unreadable` (see the limits under [Splitting](splitting.md#splitting)). The value of a parameter, a common one included (`-ErrorAction
Stop`, `-ea 0`, `-OutVariable o`), is never an operand. A source that comes
only from a pipeline (`gci src | cpi -Destination conf\app`), is unknown, or
is what `find -exec`, `-execdir` or `-ok` found (`{}`) lands as a name that
could be anything, which a protected name in the folder can be. The rows are
all kept in `tests/protected.rs`.

A wildcard part stands for one entry, so a `..` after it still climbs:
`src/*/../../../x`. A part that starts with `.` can match `.git`; in PowerShell
and cmd, whose wildcards also match a leading dot, so can a part directly in
the workspace folder that fits the name (`*git`, `?git`, `*\objects`), though
`*\bin` cannot. A pattern whose last part is a catch-all (`*`, `?*`, `*/*`, and
`*.*` on Windows) takes the whole folder. One that picks names (`*.log`,
`*/*.o`) touches files inside it. [Core](../core.md) has the rule.

