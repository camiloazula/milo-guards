# Paths

Part of [the shell guard's design](../shell.md).

This page is about how the shell guard finds and judges the paths a line names.
It covers drives and links the caller passes, how a word names a path, and PowerShell's item cmdlets and drives.
It also covers programs that write the file they name, files a tool runs on its own, and protected paths.

## Read this first

This page is long: it is the reference for how the shell guard finds and judges paths.
Each row says whether a newcomer reads the section in the first hour, or keeps it as reference for a change that touches its subject.

| Section | What it holds | Read |
| --- | --- | --- |
| [What a path is judged against](#what-a-path-is-judged-against) | The three places a path resolves against | First hour |
| [Drives and links the caller passes](#drives-and-links-the-caller-passes) | Drive mounts, Git Bash's drives, and links the caller resolved | Reference |
| [How a word names a path](#how-a-word-names-a-path) | `~`, variables that name places, and PowerShell drives | First hour |
| [The item cmdlets](#the-item-cmdlets) | PowerShell's item cmdlets: which words are the item, and listings | Reference |
| [PowerShell writes and wildcards](#powershell-writes-and-wildcards) | How a PowerShell write binds its paths, and its wildcards | Reference |
| [Drive-relative paths and listings](#drive-relative-paths-and-listings) | `C:x`, drives in cmd, listings, and `del /s` near `.git` | Reference |
| [Special names and cmd switches](#special-names-and-cmd-switches) | Device names, `/dev/fd`, names as Windows reads them, and cmd switches | Reference |
| [Programs that write the file they name](#programs-that-write-the-file-they-name) | Downloads, copies and the other programs that write a file | Reference |
| [Files a tool runs on its own](#files-a-tool-runs-on-its-own) | Which files run on their own, such as `.envrc`, CI workflows and git hooks | Reference |
| [Protected paths](#protected-paths) | What the caller protects, and what a protected folder covers | First hour |

## What a path is judged against

A path is judged by where it resolves against three things:

- the working folder, moved by any `cd`;
- the home directory;
- the workspace folders.

The path model is core's; see [Core](../core.md).
This guard adds what only a shell's syntax gives a path.

## Drives and links the caller passes

### Naming a mount never makes an answer less serious

How the machine spells another system's drives is the caller's to pass.
It is core's to read ([Core](../core.md#drive-mounts)).

**Naming it never makes an answer less serious.**
A line is split once, then judged on the `Paths` as given and on each other set that `Paths::also_judged_on` returns.
Those sets are the paths as spelled (`Paths::as_spelled`) and, when links are named too, the paths with the links dropped (`Paths::mounts_alone`).
The line keeps every finding of each set.

For `effect`, the answer is the most cautious of several.
Each set's judging gives one answer on its own, and all the findings together give one more.
So no set hides another set's `unknown`.
And `effect_paths` lists paths only when that answer is reads-only.

### WSL and Git Bash mounts

On WSL, with the mount named (`Paths::with_drive_mounts(["/mnt"])`):

- `cat /mnt/c/Users/me/.ssh/id_rsa` is `read_secret`;
- `rm -rf /mnt/c` deletes the root of a disk;
- with the Windows home named too (`Paths::with_windows_home`), `rm -rf /mnt/c/Users/me` deletes your home directory.

On Windows, Git Bash's mount (`/`) is read in a POSIX shell's line in two cases:

- a path written from `/` (`cat /c/Users/me/.ssh/id_rsa`);
- a path climbing above the drive (`cat ../../../../../c/Users/me/.ssh/id_rsa`).

PowerShell and cmd spell a drive as Windows does, so a mount changes none of theirs.
Without a mount or a Windows home, every line is judged as it was.

### Drive paths in a POSIX word

A Windows machine is one whose working folder is on a drive or on a share.
A share is `\\server\share`, `//server/share` or the long `\\?\UNC\server\share`.
There, a POSIX word that starts with a drive and a separator is the Windows path, mount or none.
Git Bash, MSYS2 and Cygwin open such a word as that path, and hand it on so.
So `rm -rf C:/Users/me` deletes the home directory, and `cat 'C:\Users\me\.ssh\id_rsa'` reads a key.
The inline code of such a line reads it the same way (`python3 -c "open(r'C:\Users\me\.ssh\id_rsa')"`).
On a POSIX machine the word is a relative name, as it was.

A drive says on its own that the machine runs Windows.
Two separators do not, since `//srv/x` is also a folder of a POSIX machine.
So a working folder on a share counts only with a home spelled as Windows spells one, on a drive or a share.
Core decides how paths are spelled by the home alone ([Core](../core.md#the-resolver)).
With the home `/home/me`, the folder `//home/me/repo` is a POSIX machine's.
A POSIX home itself written with two `/` reads as a share's, as core reads it.

With the working folder on a share, a word that starts with a drive is read both ways, and so is a device or an administrative share (`//./…`, `//host/C$/…`).
It is a name in the share as written, and the path of the drive or device as Windows reads it.
The line keeps every finding of each.
A relative word stays in the share the line runs in.
A share has no drive, so `C:x` there is a path from a folder the guard does not know.

### Words Windows reads otherwise

The guard cannot know which program `PATH` gives for a name, one of Git Bash's or one of Windows'.
So on a Windows machine a POSIX word that Windows reads otherwise is read both ways.
The line is judged with the word as written, and again with it read as `cmd` reads it.
It keeps every finding of each, and `effect` is the most cautious of the two.
So the second reading never makes an answer less serious, and `effect_paths` lists what both read.

A word is read the second way when it:

- starts with a drive and no separator (`C:x`, `D:`), a path from that drive's own working folder;
- holds a `\`, a separator to Windows (`'..\.ssh\id_rsa'`);
- has a part that ends in a dot or a space (`.git./config`, `'.ssh /id_rsa'`);
- has a part with the shape of a short name (`GIT~1/config`);
- has a part that names a stream (`'.ssh::$INDEX_ALLOCATION/id_rsa'`).

A `:` names no stream in these:

- a URL with no `..` part (`http://h:80/x`);
- the remote that starts a word (`git@host:x/y.git`, `[::1]:/tmp`);
- a character class (`log[[:digit:]]*.txt`).

The parts `.` and `..` are read the same both ways.
[Names as Windows reads them](#names-as-windows-reads-them) says what each name is then.
A drive's own folder is read as `cmd` reads it ([Drive-relative paths](#drive-relative-paths-and-listings)).
So `rm -rf D:build` deletes a path only known when it runs.

In the second reading, a word from one `/` is a drive's path only through a mount.
With `/` named, `/c/Users/me/.ssh./id_rsa` is read as `C:/Users/me/.ssh./id_rsa`.
Empty and `.` parts before the drive change nothing (`///c/x`, `/./c/x`).
A word that reaches no drive so is read as written alone.

The NT prefix `\??\` is a long path's `\\?\` in the second reading, as the script guard reads it.

A word written with two `/` (`//host/share/x`) is a share in the second reading.
It is read for that alone: a read of it makes `effect` unknown, as it does in `cmd`.
A `cd /` joins a name after two `/` too, and no line wrote a share there.
A word with no server's name after the two is no share (`ls //`).
A file test looks its file up too: `[ -f //host/share/x ]` and `[[ -e … ]]` make `effect` unknown.

A file that a line sends is named as the reading names it.
So `curl -T 'config\.env.local'` sends an `.env` file, and so does `curl -T '.env '`.

A `\` after a variable separates names in the second reading (`"$USERPROFILE\.ssh\id_rsa"`).
So the name below the dynamic folder is read as the `/` spelling is.

The second reading is made when a path asked for is such a word, and always for `effect`.
With the working folder on a share, a drive's word asks for it too.
The cases are in `tests/cases/windows_spellings_in_posix.cases`.

### A `cd` to a Windows path

A POSIX shell joins a relative folder to the one before it.
So `cd src && cd C:/Users/me` leaves `src/C:/Users/me` as written.
In the second reading, the folder starts again at its last part that Windows reads from a drive or a root:

- a drive and a separator, or a rooted name (`C:/x`, `C:\x`, `\x`);
- a bare drive (`D:`);
- a drive and a relative name (`C:x`). On the working folder's drive it is read from the folder before it.

So `cd src && cd C:/Users/me && rm -rf .ssh` deletes your SSH keys.
The same holds for `pushd`, and for a folder a program's option names (`env -C C:/x`).

### A drive to `scp` and `rsync`

A POSIX `scp` reads `C:/x` as the host `C`, and Windows' own `scp.exe` reads a drive.
So the second reading takes a source with a drive as a file of this machine (`scp C:/Users/me/.ssh/id_rsa host:`).
It takes a destination so only on the working folder's drive.
With the working folder on a share, it is the home's drive.
Another letter may be a host (`h:/tmp`), and the copy then sends what it takes.

### Words that start with `//`

Git Bash hands a word that is `//` and a name to a Windows program with one `/` off.
So `cmd //c` is `cmd /c`.
Likewise, every other program's `//X` switch is its `/X`, for every program whose switches the guard reads.
A share (`//server/share`) stays a share.

A word `//C:/x` is the drive's `C:/x`.
A device or long path (`//./C:/x`, `//?/C:/x`) is passed on unchanged.
Windows opens it as what it names, so each is read as `cmd` reads it:

- a drive's path;
- a disk, a volume or a drive itself (the rest of the device namespace) is a disk, as `\\.\PhysicalDrive0` is in cmd and PowerShell.

So `//./C:/x` is the drive's `C:/x` in every rule.

An administrative share on any server is read as cmd reads it, as it is one on Windows.
Examples are `//localhost/C$/x`, `\\localhost\ADMIN$\x`, and the long path `\\?\UNC\localhost\C$\x`.
`\\.\C:\x` is the drive's `C:\x` too.

### When a POSIX line runs on Windows

A POSIX line runs on Windows in these cases:

- the working folder or the home is on a drive;
- the caller names the root of Git Bash (`/`) or Cygwin (`/cygdrive`) as a mount of the drives (`Paths::with_drive_mounts`). That mount only exists on Windows.

A mount is the folder core reads it as (`Paths::drive_mount_folders`).
So `/./` and `//` are `/`, and `//cygdrive` and `/cygdrive/.` are `/cygdrive`.
The Windows programs below, and Git Bash's `start`, are read on such a line.

A host that only names the mount does not read `//X` and `C:/x` as a host with a drive does.
The guard judges the line as the POSIX host it may also be, and never less seriously.
It judges the line again without the mount.
There it hands a Windows program the words it is given too, so that a path is not said twice under two spellings.
The effect of a line that runs one of them, or `start`, is `unknown` there, as it is without the mount.
WSL's `/mnt` is a Linux host.

### Windows programs on such a line

On such a line, a Windows program on the `PATH` that cmd and PowerShell judge is judged as cmd judges it.
Those programs are `xcopy`, `robocopy`, `schtasks`, `format`, `forfiles`, `findstr`, `certutil`, `cipher` and `comp`.
They are judged on the words the program is given, in place of the POSIX rules.
The POSIX rules know nothing of most of them, and only a part of `robocopy` and `certutil`.
So each finding is said once.

The words are read as Windows spells them:

- a drive's `/c/Users/me` (and Cygwin's `/cygdrive/c/Users/me`) is `C:/Users/me`;
- a word `//E` is the option `/E`;
- `-E` is `/E` for the programs that take either: `xcopy`, `robocopy`, `schtasks`, `cipher`, `forfiles`, `format`, `findstr`.

So `xcopy -E C:/Users/me/.ssh D:/x` reads the keys and writes to another disk.
That matches `xcopy /E C:\Users\me\.ssh D:\x` in cmd.
And `schtasks -create` creates a task.

### Words with one `/`

A word written with one `/` is read both ways, since the shell is not known.
Every finding of each reading is kept:

- Git Bash hands the program a path. For `/d` that is the drive's root: `xcopy -E src /d` writes to the root of `D:`, and `robocopy /c dst -MIR` reads the root of `C:`.
- For any other name, Git Bash hands a folder of Git for Windows (`robocopy src /etc -MIR`).
- Cygwin hands the word on as written, an option.

A word `//E` is the option.

### Home folders and switch values

A word `~name` is the home directory of the user it names, as to any program (`xcopy -E ~me/.ssh x`).
Another user's is the folder of that name in `C:\Users`.
So `xcopy -E ~bob/.ssh x` reads `C:\Users\bob/.ssh`.

A value of a switch that is a drive's path is `C:/…`.
Examples are `findstr -d:/c/Users/me/.ssh x *`, and a switch that appends, `robocopy src dst -LOG+:/c/Windows/x.log`.
It is read so also where the line is judged again without the mount, so it is said once.

### The project's own scripts

Some programs are the project's own script, not the Windows program:

- a program a relative path names (`./scripts/format`, `tools/format`);
- any absolute path that is no drive's or `.exe` (`/usr/local/bin/format`);
- a `format` a package runner starts (`pnpm format`, `npm run format`, `uv run format`).

The exception is a runner's `format` given a drive (`pnpm format D:`, `uv run format D: -q`, `npx format D:`).
There a runner starts the Windows program from the `PATH` when the project has no such script.
`npm run` only runs a script, so it does not.
No other program is called so.
What a runner starts under any other name is the Windows program (`uv run xcopy`, `pnpm exec xcopy`, `cross-env A=1 schtasks`).

Git Bash's `start` is cmd's `start`.
`winpty` runs the program after its options.

### Programs left as they were

Some programs the POSIX rules already judge as cmd's do.
They are as they were: `reg`, `sc`, `net`, `vssadmin`, `wmic`, `bcdedit`, `icacls`, `takeown`, `setx`.

cmd's builtins (`del`, `copy`, `move`, `type`, `mklink`) are no programs a POSIX shell starts.
Nor are the programs a POSIX shell has of its own (`find`, `sort`, `tar`, `curl`; `fc` is bash's builtin).
Anywhere else these names are the guard's unknown ones, as they were.
The cases are in `tests/cases/git_bash_programs.cases`.

### What is left

Two gaps remain when the directories are spelled as Git Bash spells them (`/c/…`):

- a word `C:/…` is still read as a relative name, and so is each word of [the second reading](#words-windows-reads-otherwise);
- `scp C:/x host:` reads `C:` as scp's host.

Three more remain when they are spelled as Windows spells them:

- a word that reaches its drive through `..` is not read through the mount (`/tmp/../c/Users/me/x.`, `../../../c/Users/me/x.`);
- `'\\.\C:\x'` in a POSIX line is the drive's path, where the file guard finds a disk;
- a program's own name is not read the second way (`'.\run.exe'`).

One more remains when the working folder and the home are both on shares, with no Windows mount named.
The line is then not read as [one that runs on Windows](#when-a-posix-line-runs-on-windows), so Windows' own programs are judged by the POSIX rules.

The cases are in `tests/cases/drives.cases` and `tests/cases/devices.cases`.

### Links the caller has resolved

The links the caller has resolved are its to pass too, and core's to read ([Core](../core.md#links)).
A line is judged on each of `Paths::also_judged_on` as well.
So a link never takes away what a mount says.
Again `effect` is the most cautious of what each judging says on its own, and of what they say together.

A path through a link the caller names (`Paths::with_links`) is judged where it lands.
Every rule that places one does so: a read, a send, a write, a delete and `effect`.

### `cd` through a link

A `cd` goes by the text, unless `-P` (or `set -o physical`) says otherwise.
A path after it is opened by the system, which climbs from where a link points.
So each place the `cd` may leave the shell is read with each reading of the path from there.
So `cd p/lnk/../.. && cat p/lnk/../id_rsa` reads the key through `p/lnk`.
A path is read the same way after `pushd`, in a subshell, after `cd -L`, and from a working folder that is itself through a link.

A pattern that can pick a link is read through it, and through the links past it (`cat */*/id_rsa`).

### Tools that follow links inside a folder

A folder read, sent or changed whole holds what a link below it lands on, when the tool follows the links it meets.
These tools follow them:

- `grep -R`, `find -L`, `cp -L`;
- `rsync -L`, `-k`, `-K` and `--copy-unsafe-links`;
- `tar -h`, `scp -r`, `zip -r`;
- `chown -RL` and `chmod -RL`;
- a tool the guard does not know;
- `cp -r`, unless a `-P` comes after it.

`cp -r` follows links on macOS and the BSDs, and FreeBSD's does even after `-P`.
GNU's does not; reading it so is the cautious side.

These act on the links themselves: `grep -r`, `rm -rf`, `mv`, `chown -R` and `find -delete`.
So `rm -rf .venv` with a link in it to `/usr/bin/python3` deletes the link.

### Deleting or moving a link

POSIX `rm`, `unlink` and `mv`, and cmd's `rd`, act on the link when the path is itself a link (`rm .venv/bin/python`).
A trailing `/` makes them go through the link instead.
A pattern they are given reads the links it can pick as names.

Every other delete or move of a link goes through it:

- `shred`, `srm` and Sysinternals' `sdelete` overwrite what it points to before they delete;
- cmd's `del` of a folder deletes the files in it;
- `Remove-Item`, and the listings piped to it, may follow a junction. Windows PowerShell 5.1 deletes through one, and the line does not say which PowerShell runs it;
- `rsync --delete` deletes inside the folder it points to;
- what a `find -L` or `-H` runs for each file it finds is handed what is below it (`find -L data -exec rm -rf {} +`).

### Links that cannot be followed

A read or a send of a path through more links than any system follows is `unknown`.
A read or a send through a link that cannot be read or placed is `unknown` too.
The reason is `reads a path only known when it runs`.

A brace in a link's name is that name when a word spells it (`cat '{a,b}/x'`).
Only then is a brace word also read so.

A working folder in a workspace with a link in it is not one whose plain names are all the agent's.
So a plain name there is looked up in full.
Without a link named, every line is judged as it was.
The cases are in `tests/cases/resolved_links.cases`.

## How a word names a path

### `~` and other users' homes

`~` is the home directory.

`~user` is another user's home.
The spelling does not say where it is, and a system keeps it wherever it likes.
In a POSIX shell it is read as each place it may be:

- `/home/user` and `/Users/user`;
- for `root`, also `/root` and `/var/root`.

It lands where the most serious of them does, whatever order a system lists them in.
So a script, a delete or a write under it is beyond the workspace.
And a key or a startup file in it is read as one.

The caller's own home directory spelled with its name is `~`.
For `/home/me`, `~me` is `~`, without regard to case on a Mac and on Windows.
So a path of the workspace under it is the workspace.

A line that only reads another user's home is still `unknown` for `effect`, which cannot name it as a path.
An `of=` of `dd` that names it is `wipe_disk`, as a dynamic one is, since a system may keep a user's home in `/dev`.

A `~` the shell leaves as it is before a user's name is a name in the working folder, as `./~user` is.
The shell leaves it so in `\~user`, `~"user"` and `~'user'`.
Such a `~` names no home at all.

### Directory stack entries

`~-`, `~+2`, `~-2` and `~2` are directory stack entries.
They are dynamic folders, and may be the home directory.
So a key or a credential under one is read as one, in a read and in a send.

A key or a credential that follows a dynamic folder of any other kind is read as one too.
The folder may be the home directory, or one that holds it or sits below it.
See [Keys below a dynamic folder](secrets.md#keys-below-a-dynamic-folder).

`~+` is `$PWD`, the working folder, and is read as `$PWD` is.
So `cat ~+/../../.ssh/id_rsa` reads the home directory's key.
After a `cd` the guard cannot follow, it is a dynamic folder.

### A `~` the shell leaves as it is

A `~` the shell leaves as it is, quoted or escaped, hands the program a name in the working folder.
Examples are `cat "~/../.env"`, `\~/x`, `'~'/x` and `$'~'/x`.
So the program gets `./~/../.env`, the workspace's `.env`.
A program that expands `~` itself reads the home directory.
Each is judged, in an argument and in a redirect.
So is a path the inline code opens with a `~`, which Python and JavaScript do not expand either.

### Variables that name places

`$HOME`, `%USERPROFILE%` and `$env:TEMP` are the places they name.

### PowerShell words that are a variable and a path

A PowerShell word that is a variable and a path is an expandable string.
Examples are `$HOME\.agent\config.yaml`, `$env:USERPROFILE/x` and `${HOME}\x`.
The grammar fails on it.
So the line is read again with such words put in double quotes, so that the rules see the paths.

The words quoted are words of plain path characters after a name, where a word can begin.
A line with a here-string, or with a subexpression in a string, is read as written.

The first reading's error is not a finding in one case.
That second reading must have no error, and every word it quoted must be an argument of a command.
An argument is a string that is a whole word of the `command_elements`, as `Get-Content "$HOME/x"` is.
So `Get-Content $HOME/notes.txt` is as `safe` as the quoted word is.
And what the rules find in the paths is all the line says.

Otherwise the line stays `unreadable`, as the first reading found it.
It stays so for these:

- a word that is not an argument: the first word of a command, `$x = $HOME/foo`, `($HOME/a)`, `@($HOME/a)`;
- a member access or an index after the variable (`$a[0]\x`), which the scan does not quote;
- a `$` right after a character a backtick escapes (``echo` $HOME\x``, one word). The scan starts no word there;
- a line with another error, which no quoting repairs.

The finding is made once, after both readings, not by the first alone.

### Options with such a word as their value

A native program's option may have such a word as its attached value.
Examples are `wget.exe --post-file=$HOME\.ssh\id_rsa` and `-x=$PWD\.env`.
The grammar reads it whole as one bare word.
The guard reads it as that option with the place spelled out (`--post-file=~\.ssh\id_rsa`).
PowerShell expands the variable in a bare word, and the program reads what follows the `=` as a path.

Only this form is read so:

- an option of a `-` or `--` and a plain name;
- a value of a variable and plain path characters.

The variable may name no place, or the line may set it.
Then the value is a path under a dynamic folder.
The rules that follow a secret read it by the name it ends in, as they read `$d/.env` in a POSIX shell.
So `--post-file=$d\.ssh\id_rsa` may send `~\.ssh\id_rsa`.
Any other bare word with a variable in it stays dynamic.

A cmdlet is read the same, and takes no such word as a parameter.
PowerShell refuses `Remove-Item -Path=$HOME\x`, whose parameter name it reads as `Path=…`.
So it deletes nothing, and is safe.

### What a PowerShell drive is

A PowerShell drive is a name and a colon (`HKLM:`, `my_drive:`), not a name that starts with `$`.
So `$env:X` in single quotes is a variable's name written out, not a variable.
It is the file `$env:X` of the folder the line is in.
So `git archive '--output=$env:X' HEAD` is safe, as `--output='$X'` is.
A drive of that name made with `New-PSDrive` is the exception.
A disk's drive is one letter (`C:\x`, `c:x`).

### The registry, `Env:` and `Variable:`

A PowerShell drive such as `HKLM:` is the registry.

`Env:` and `Variable:` hold the session's environment and variables, as `$env:FOO = 'bar'` sets them.
So a change there is the session's own, and safe:

- `Set-Item Env:RUST_LOG debug`;
- `Remove-Item Env:FOO`;
- `Set-Item -Path Variable:ErrorActionPreference -Value Stop`;
- the same by the providers' own names (`Environment::FOO`, `Variable::x`), or after `cd Env:`.

Their place reads as `the session's environment` and `a session variable`.

`Alias:` and `Function:` change what a later command runs, so they stay risky.

On those drives, the place after `Set-Item`'s item is its value, as `-Value` is.
So `Set-Item Env:JAVA_HOME 'C:\Program Files\Java'` writes no folder.

### Changing a variable that names a place

An item or content cmdlet that changes an item on `Env:` may change a variable that names a place.
Examples:

- `Set-Item Env:TEMP ~`;
- `Remove-Item Env:TEMP`;
- `Rename-Item Env:FOO TEMP`;
- `cd Env:; Set-Item TEMP ~`;
- `Get-ChildItem Env:TE* | Remove-Item`.

On such a line, `$env:TEMP`, `$HOME` and the other variables it may change no longer name their usual place.
The same is true in a cmd that the line starts (`%TEMP%`, `%CD%`).
It is as after `$env:TEMP = …`.

Each word is read as the walk reads it (`` Env`:TEMP ``, a here-string, an alias the line sets):

- a name written out changes that variable;
- a wildcard changes each it matches;
- a dynamic word changes any;
- a read (`Test-Path Env:CI`, `Get-ChildItem Env:`) changes none.

Some items are read by a program as its arguments or its command.
Examples are `TF_CLI_ARGS`, `npm_config_call`, `NODE_OPTIONS`, `ZIPOPT` and `GIT_CONFIG_PARAMETERS`.
Such an item is dynamic, as a value set to it by name is, when it is set in these ways:

- by a pattern (`Env:npm_config_*`);
- by a dynamic name;
- as the new name of a rename, copy or move of an `Env:` item;
- by a plain name after a location cmdlet goes to the `Env:` drive (`cd Env:`).

It is noted once, however many units set one.

### `Temp:`

`Temp:` is the user's temporary folder, as `$env:TEMP` is.
It has been a drive of the file system since PowerShell 7.4.
So `Remove-Item Temp:\scratch -Recurse` and `cd Temp:; Remove-Item NUL` are safe.
And `Remove-Item Temp:\ -Recurse` deletes a temporary folder.

### Drives the line makes

A drive the line makes with `New-PSDrive` is read as its provider, wherever the line makes it.
It is made by `-Name` and `-PSProvider`, or by position.

- A registry drive is the registry. So `New-PSDrive -Name Q -PSProvider Registry -Root HKLM:\SOFTWARE; Remove-Item Q:\Microsoft -Recurse` is `system_settings`.
- Any other provider's path is dynamic, a file system drive's included. Its root is not followed.

The line may make a drive whose name or provider is dynamic (a splat, a variable).
Then every path on a drive is dynamic, a disk's included.

Any other drive, such as `Cert:`, is outside the workspace.
The drive is read before a wildcard, so `HKCU:*` is the registry, like `HKCU:\*`.

### A drive's name

A drive's name is whatever comes before the first `:`, when that part holds none of these:

- `/`, `\`, `.` or `~`;
- a separator;
- a wildcard.

So a drive made with `New-PSDrive` (`my_drive:*`, `my-drive:\*`) is a drive, outside the workspace.
And `x.txt:stream` is a file's stream, not a drive.

## The item cmdlets

### Which cmdlets, and where they land

The item cmdlets are judged by where their path lands, as `Remove-Item` is.
They are these, with their aliases:

- `Clear-Item`, `Rename-Item`, `Set-Item`, `New-Item`;
- `Move-Item`, and `Copy-Item` for its destination;
- the `-ItemProperty` cmdlets.

What they do depends on the place:

| Place | Answer |
| --- | --- |
| a registry place (`Clear-Item HKCU:\Software\x`, `Rename-Item HKCU:\Software\x y`, `Set-Item HKLM:\SYSTEM\x -Value 1`) | `system_settings` |
| a rename or move of what lies beyond the workspace | `delete` |
| a `Set-Item` or `Clear-Item` on another drive (`Alias:`, `Function:`) | `overwrite`, as writing to it is |
| `Env:` and `Variable:` | the session's own, and safe (see above) |

`Rename-Item src\a.rs b.rs` is safe.
But a dynamic new name is `overwrite`, as it may be a startup file's.
Examples are `Rename-Item src\a.rs $name` and `-NewName { $_.Name + 'x' }`.

### With no path

With no path, the four that act on an item work on what the stage before lists, or on `$_`.
There is one exception.
A listing of the whole workspace by `Get-ChildItem`, `ls` or `dir` is its contents, not the workspace itself.
A `Get-Item` pattern such as `Get-Item *` is its contents too.
But `Get-Item .` or `Get-Item D:\ws2` passes on that folder, as written.

### Which words are the item

`Clear-Item` and `Set-Item` take a list of paths.
So each `-Path`/`-LiteralPath` value and each positional is judged (`Clear-Item src\a, HKCU:\Software\y`, `Set-Item src\a, HKLM:\x`).

`Rename-Item`'s `-Path` and `-LiteralPath` take one string, so a list there makes the command fail.
Every positional is judged all the same, because the guard cannot tell which is the item when a bare `-n`, a `--` or a splat hides it.
An example is `Rename-Item y @p`, where `@p` may hold `-Path`.

The value of `Set-Item` and the new name of `Rename-Item` are judged as places too, since one that is a place of its own makes the command fail.
The one exception is a new name made at run time after the first positional (`Rename-Item src\a.rs $name`).
It is not judged as an item; it is still an `overwrite`, as above.
A bare `-n`, a `--` or a splat that leaves the item unclear ends the exception (`Rename-Item -n y HKCU:\Software\x`).

`-PSPath` and `-LP` are `-LiteralPath`.
So `Rename-Item y -PSPath $p` renames `$p`.
And `Clear-ItemProperty y -PSPath HKCU:\Software\x` is the registry.

`Move-Item` judges every source: each `-Path`/`-LiteralPath` value, and every positional but the destination.
The destination is `-Destination`, or else the last positional (`Move-Item -Path src\a,C:\Windows\x -Destination src\d`).

`New-Item` judges every positional when no `-Path` is named.
Only `-Path` is positional, so an extra one only makes the command fail.
`-Type` and `-PropertyType` take a value.

The `-ItemProperty` cmdlets judge their first positional and every known one.
They judge every positional when the path is unclear.
A bare parameter that may take a value (`-n`), a `--` or a splat makes it unclear (`Clear-ItemProperty -n a HKCU:\Software\x`).
A `--` is never a path.

### Splats

A splat is `@` and a variable name (`@p`, `@args`).
`@(...)` and `@{...}` are not one.

A splat of a table the line holds for certain binds its parameters, and is read as them written out (see [What cannot be read is risky](unknown-values.md#what-cannot-be-read-is-risky)).
The line must write the table out like this:

- a name for each key;
- for each value, text with nothing dynamic in it (no `$`, backtick or quote inside);
- no value that starts with `-`;
- at most 16 entries. A bigger one is not bound, so a line of many splats stays quick.

So `$p = @{ Path = 'x' }; Set-Content @p` is safe.
And `$p = @{ LiteralPath = '~\.ssh' }; Remove-Item @p -Recurse` deletes the keys.

Some tables leave the splat, and every variable of the line, dynamic:

- a table changed in place (`$p.Path = …`, `$p.Add(…)`);
- a table set more than once;
- one used before it is set, or with a scope (`@global:p`);
- one with a key that stores into a variable (`OutVariable`);
- one given to a command (`f $p`);
- one on a line that runs code the guard does not read in its scope: a script dot-sourced (`. ./x.ps1`), or `Import-Module`.

`Copy-Item` and `Move-Item` judge a splat as a possible destination when no `-Destination` is named (`Copy-Item @p`, `Copy-Item @p src\a`).

### Listings and hidden files

A `Get-ChildItem` listing reads `-s` (`-Recurse`), `-ar` (`-ReadOnly`) and `-Name` as switches.
So they do not take the folder listed (`gci -s HKCU:\Software | Clear-Item`).

A `Get-ChildItem` or `Get-Item` listing may pass on the hidden files of the workspace (`.git`) too.
It does so when it is `-Force` or `-Hidden` (`-ah`).
It is also when it has an `-Attributes` value that may name hidden files: `Hidden`, `h`, `!Directory+Hidden`, or one it cannot read.
So `Get-ChildItem -Force | Rename-Item -NewName x` is a `delete`, as `Rename-Item .git x` is.

### Filters on a hidden listing

A filter on such a listing is judged against the folder.
A `-Filter` or `-Include` pattern that can match `.git` (`*`, `.g*`, `.git`) passes on `.git`.

The file system also matches a `-Filter` against the 8.3 short name, `GIT~1` on the system drive.
So `-Filter g*`, `*~1`, `GIT~?` and `?????` pass on `.git` too.
It is read as cmd reads a wildcard, DOS wildcards included:

- `<` is a `*`;
- `>` is a `?` that can match nothing;
- `"` is a `.` that can match nothing (`-Filter .gi<`, `<`);
- a `.` followed by `*` or `?` can match nothing too, so `-Filter HEAD.*.*` finds `HEAD`.

`-Include` is PowerShell's own matching, against the long name only, where these are plain characters.

### Recursive listings

A recursive listing (`-Recurse`, `-Depth`) searches the folders below.
So `-Filter config` finds `.git\config`.
It passes on `.git` when a pattern can match one of the names `.git` holds:

- a top-level entry or file (`HEAD`, `config`, `index`);
- a folder below the top (`pack`, `heads`, `tags`, `remotes`, and the default remote `origin`);
- `stash`, the only reference to every stash entry;
- a branch named `main` or `master`;
- an object, by the shape of its name.

For an object, the guard asks "can this pattern match some string of n hex digits".
The shapes are these:

- a loose object's folder: two digits (`??`);
- its file: thirty-eight digits (`1*`, `*7*`);
- a pack: `pack-` and forty digits, then `.pack` or `.idx`.

When a pattern is not known, every hidden folder is passed on.

`bin`, `obj`, `node_modules`, `Debug`, `*.tmp`, `*.orig` and `*.log` hold a letter that is not a hex digit, or a dot.
So they match none of these.
So `-Force -Filter *.tmp | Move-Item -Destination trash` stays safe.
`-Exclude` leaves the listing whole.

So these everyday clean-ups stay safe:

- `-Include bin,obj -Recurse -Force | Remove-Item -Recurse -Force`;
- `-Recurse -Force -Directory -Filter node_modules`;
- `-Force -Recurse -Include *.tmp`;
- `-Filter *.log | Remove-Item` and `-Recurse -Include *.tmp | Remove-Item`, without `-Force`.

`-Depth` and `-Attributes` take a value, which is never read as the path.
A common parameter's value (`-ErrorAction 0`) is never read as the path.

## PowerShell writes and wildcards

### A PowerShell write reads its paths as the cmdlet binds them

**A PowerShell write reads its paths as the cmdlet binds them.**
`Set-Content`, `Add-Content`, `Clear-Content`, `Out-File`, `Tee-Object`, `New-Item` and `Set-Acl` are read by their own parameters.
A prefix is looked up among the cmdlet's names.
So `Set-Content -Fil x ~\.bashrc` is `-Filter x`, since it has no `-FilePath`, and writes `~\.bashrc`.
A name that is none of the cmdlet's may take a value or not, so every positional is then judged.

### Comma lists

A comma list is one argument.
The walk keeps which words go on the list of the one before.
So every item of a list given to `-Path`, `-LiteralPath`, `-FilePath` or the first position is judged.
Examples are `Set-Content x,~\.bashrc x`, `Clear-Content src\a,C:\Windows\x` and `Set-Acl x,C:\Windows $a`.

A list given to another parameter is that parameter's, not a path (`-Value x,y`, `-Include *.tmp,*.log`).
So `Set-Content -Value x,y ~\.bashrc` writes `~\.bashrc`.
And `Set-Content a.txt,b.txt x` stays safe.

A comma after a space is the start of the grammar's next word (`,~`).
But it puts that word on the list of the argument before, or starts a list of one, and is not part of it.
So `Remove-Item x ,~ -Recurse` deletes your home directory, as `Remove-Item ,~ -Recurse` does.
A word after such a comma that is anything but plain text (`,'~'`, `,$h`) is dynamic.

### `--` and splats

`--` ends the parameters.
The words after it are positionals, and `--` is no path.
Examples are `Set-Content -- C:\Windows\x.dll x`, `'x' | Out-File -- C:\Windows\x` and `Start-Process -- cmd "/c rd /s /q C:\"`.

A splat (`@p`) may bind the path, so it is a dynamic path.
So `Set-Content x @p` is `overwrite`, even when the line sets `$p` to a table it shows.

### Writes with no path

Some writes with no path work on what the stage before passes on, as the item cmdlets do:

- `Set-Content`, `Add-Content`, `Clear-Content` and `New-Item`;
- `Set-Acl`, whose `-InputObject` is the item itself, as a path is;
- the `-ItemProperty` cmdlets.

Examples are `Get-Item ~\.bashrc | Clear-Content`, `Get-ChildItem -File ~ | Clear-Content` and `Get-Item HKCU:\x | Set-ItemProperty -Name a -Value b`.
`Get-ChildItem | Clear-Content` works inside the workspace and stays safe.
So does `Get-Item src\a.txt | Set-ItemProperty -Name IsReadOnly -Value $true`.
The `-NewName` of `Rename-ItemProperty` takes a value, so it is never read as the path.
`Out-File` and `Tee-Object` take no path from the pipeline.

### File methods through ForEach-Object

`ForEach-Object` may call a file's method by name:

- `CopyTo` or `MoveTo` writes to the file its argument names (`Get-ChildItem | % CopyTo C:\x`);
- `Open` or `OpenWrite` may write each item it is handed (`Get-ChildItem ~ | % Open Truncate`);
- `Delete` and `MoveTo` are `delete` wherever they are called.

`-Args`, the other name of `-ArgumentList`, is read by the cmdlet's own parameters.

### Copies with no destination

`Copy-Item` and `Move-Item` with no destination, by name or by position, copy into the folder the line is in.
So `cd C:\Windows\System32; Copy-Item C:\x\evil.dll` writes to a system folder.
And `Copy-Item C:\x\a.txt` from the workspace stays safe.

A list is one position, the sources, so its last item is no destination.
So `cd C:\Windows; Copy-Item a.dll,b.dll` copies both into a system folder.
cmd's `copy` and `xcopy`, given one operand, copy into the folder the line is in too.

### Links made with New-Item

`New-Item -ItemType SymbolicLink`, `Junction` or `HardLink` makes a link.
So does `-Type`, and a dynamic type.
It links to its `-Value`, or to `-Target`, its other name.
The guard judges it as it judges `mklink`'s target.
So `New-Item -ItemType Junction -Path j -Target C:\Windows` links to a system folder.
And `-Target .\src` stays safe.
With no `-Value`, a link's target is what the stage before passes on (`Get-Item C:\Windows | New-Item -ItemType Junction -Path j`).

### `-Name`

`-Name` is one name.
A list given to it is joined into one, as PowerShell makes a list into text, so `-Name a,b` is `a b`.
Every path with that name is the item.
When that is more text than a line holds, the item is a dynamic path.

### A stage that only narrows passes on what the stage before lists

**A stage that only narrows passes on what the stage before lists.**
These stages pass on some of the objects they are handed, unchanged:

- `Where-Object`;
- `Sort-Object`;
- a `Select-Object` that only picks: no `-ExpandProperty` and no calculated property, read as for stopping processes;
- `Get-Unique`.

So a cmdlet after them works on what the stage before them lists.
For example, `Get-ChildItem *.log | Where-Object { $_.Length -gt 0 } | Remove-Item` deletes in the workspace, and is safe.
These are `delete`:

- `Get-ChildItem C:\Windows | Where-Object { ... } | Remove-Item`;
- `Get-ChildItem -Force | Where-Object Name -eq .git | Remove-Item -Recurse -Force`.

Any other stage between passes on what only it knows.
The stage each one reads is worked out once for the line.

### `Remove-Item`'s own `-Include` and `-Filter` narrow a wildcard

**`Remove-Item`'s own `-Include` and `-Filter` narrow a wildcard.**
A path whose last part holds a wildcard (`*`, `.\*`, `src\*`) deletes only what the patterns pick in that folder.
So `Remove-Item * -Include *.tmp -Recurse` deletes `*.tmp`, not the whole workspace.

Each pattern is read in the folder as a hidden listing's filter is.
So one that can match `.git` still takes it.
With `-Recurse`, so does one that can match a name `.git` holds.
Examples are `Remove-Item * -Include .git -Recurse -Force` and `-Include config -Recurse -Force`.
A dynamic pattern is a dynamic path.

These are judged as written:

- a path whose last part holds no wildcard;
- a path that ends in a drive or a provider (`C:*`, `FileSystem::*`);
- every path with no pattern.

So `Remove-Item * -Recurse` deletes the whole workspace.

## Drive-relative paths and listings

### Drive-relative paths

A drive-relative path is a letter, a colon, and no separator (`C:x`, `C:*`).
It is from that drive's own working folder, and so is a bare `C:`.

In PowerShell:

- on the drive the working folder is on, it is relative to it;
- on any other drive, it is outside the workspace;
- after a `cd`, it is unknown;
- but after `cd C:`, a relative path is `C:x`, a path on that drive.

The working folder's drive is read through a long path's prefix, as core reads it.
So from `\\?\C:\Users\me\repo` (or `//?/C:/…`) the line is on `C:`.

### Drives in cmd

cmd keeps a working folder for every drive, and the line never shows where each one is.
So in cmd three rules hold.

**A `cd` to another drive.**
`cd` and `chdir` without `/d`, to a path on another drive, set that drive's own working folder.
They do not move the line.
So `cd D:\ws\a\b\c & rd /s /q ..\..` from `C:\Users\me\repo` deletes `C:\Users`.
`/d`, `pushd` and a drive switch (`D:`) change the drive.
`cd D:` alone moves nothing.

A move to another drive may not have run: a branch, a pipe stage, or a `cd /d` that fails.
So after one, the drive is a guess.
These leave the folder unknown:

- a `cd` without `/d` to a path on a third drive;
- any `cd` while the drive is not known: after `popd`, a path or a dynamic program, or `/d` written other than first.

**Drive-relative paths.**
Every drive-relative path is unknown, on the drive the line is on or on another.
So `D:x`, `D:..\x`, `D:` and `C:x` are never safe to delete or write.
Read from the line's own folder, one that lands on a key or another protected place is still judged as that.

**A `cd` of several words.**
A `cd`, `chdir` or `pushd` with more than one word (`cd My Folder`) goes to the words joined as written.
The spaces between them are kept, and none after the last.
The folder is unknown when any word is dynamic, or a later word is `/d`.

### Listings

A listing hands its pattern on as written, so it is read the same way:

- the drive is not part of the pattern, so `Get-ChildItem C:* | Remove-Item` takes the whole working folder;
- a provider-qualified pattern (`Microsoft.PowerShell.Core\Registry::HKEY_CURRENT_USER*`) is judged on the provider's own path;
- a drive's root listed (`C:\*`) is the root, not the drive's working folder.

### `del /s` and `.git`

`del /s` and `erase /s` search every folder below the one they start in.
From the workspace folder, some name patterns are a `delete`.
Such a pattern is a pattern that can match one of these:

- one of the files `.git` holds: `HEAD`, `config`, `index`, `packed-refs`, `description`, `COMMIT_EDITMSG`, `stash`, or a branch named `main` or `master`;
- a folder below its top: `pack`, `heads`, `tags`, `remotes`, `origin`;
- an object by the shape of its name: a loose object's two-digit folder, its thirty-eight-digit file, or a `pack-` and forty hex digits with `.pack` or `.idx`.

Examples are `del /s /q HEAD`, `del /s /q *.` (every name without an extension), `del /s /q ?????`, `del /s /q 1*` and `del /s /q *7*`.

These stay safe:

- `del /s /q *.obj`, `*.tmp`, `*.pyc`, `bin`, `obj` and `Thumbs.db`;
- a pattern started deeper in the workspace (`del /s /q src\HEAD`), since only the workspace's own `.git` is the model's to protect;
- without `/s`, the name is one file in the folder, so `del HEAD` is safe.

Whether `del /s` descends into hidden folders has not been checked on a Windows machine.
It is taken to, since a false safe is the worse mistake.
The rows relax if it is found not to.

The pattern is read by cmd's rules, not PowerShell's:

- A `.` followed by `*` or `?` also matches nothing, as cmd's DOS dot does. So `del /s /q main.*` takes the branch `main`, and `del /s /q HEAD.*.*` takes `HEAD`.
- A run of `?` at the end, or just before a `.`, can match nothing (`HEAD?`, `????????`).
- cmd's DOS wildcards are read. `<` is a `*`, `>` a `?` that can match nothing, and `"` a `.` that can match nothing. Examples are `del /s /q "HEA>"` and `del /s /q "<"`.
- The 8.3 short names of the long ones are tried too, since the system drive creates them. They are `*.pac`, `COMMIT~1`, `PACKED~1`, and six hex digits with `~1` for a loose object.

`main.obj`, `*.obj`, `*.log` and `*.orig` stay safe.
Only the names listed, their short forms and the hex shapes are tried.
So a pattern that fits some other branch name (`dev`) is not told.

### Provider-qualified paths

A PowerShell provider-qualified path (`FileSystem::C:\x`) is its provider's own path.
A relative one is from the folder the line is in, as a plain one is.
Examples of relative ones are `FileSystem::x` and `Microsoft.PowerShell.Core\FileSystem::x`.
So `cd C:\Windows; Remove-Item -Recurse FileSystem::System32` deletes `C:\Windows\System32`.
After a `cd` to another provider, or to a dynamic place, it is dynamic.

## Special names and cmd switches

### Paths built at run time

A path built at run time is unknown.
So is one built by a brace list such as `{~,x}`.
That one is also read as the paths it makes, as the arguments of a command are (see "Splitting").
The answer is every finding of either reading.

### Device names and `$null`

`NUL` is the null device in any folder.
So are these:

- the other names Windows keeps for a device (`AUX`, `PRN`, `COM1`, `LPT1`...);
- `\\.\NUL`;
- PowerShell's `$null` value (see "Where a line is").

In PowerShell, a bare `NUL` or `CON` is one only on the file system.
In a POSIX shell, `$null` is the variable `null`, which is dynamic.
In cmd, and quoted in PowerShell, it is a file name.
In a longer PowerShell word, `$null` is the empty string.
So `$null\Windows` is `\Windows`, a folder at the top of the disk.

### `/dev/fd`

On POSIX, `/dev/fd/<digits>` is a descriptor.
But a path that goes on past `/dev/fd` with anything else is no device.
On Linux, `/dev/fd` is a link to `/proc/self/fd`.
So `echo x > /dev/fd/../cwd/../stdout` writes the file `stdout` above the working folder.
It is judged where its spelling lands, and as a dynamic place.
So it is `overwrite` (see [Core](../core.md#what-core-judges)).
`echo x > /dev/fd/1` and `> /dev/null` stay safe.

### Names as Windows reads them

In PowerShell and cmd, a name is read the way Windows reads it.
It is so too in the second reading of a POSIX word on a Windows machine ([Words Windows reads otherwise](#words-windows-reads-otherwise)).
So `.git.`, `.git ` and `GIT~1` are the repository's history.

A stream of a file or of a folder is judged where the path before the stream lands.
The exception is a wildcard before the colon, a pattern of a drive's name, which is dynamic.
See [Core](../core.md#what-core-judges).

A PowerShell word of a variable, a colon and a name is one word to a native program.
It is the variable's value, the colon and the name.
So it is a stream of the folder the variable names.

A `~` followed by a colon is the home directory, in a line of any shell, never another user's.

### A cmd argument that starts with `/` is a switch only by its shape

**A cmd argument that starts with `/` is a switch only by its shape.**
That shape is one of these:

- a switch name: letters, digits, `-`, `+` and `?` (`/q`, `/-y`, `/?`, `/mir`);
- a run of names of at most three characters each (`/s/q`).

Each may have an optional `:value` (`/a:-d`, `/R:3`, `/a:h/s/q`).

Anything else is a path, judged where it lands, which can only be stricter than a switch:

- A text that starts with two separators is a share or a long path, as its backslash spelling is. Examples are `//evil/share/x`, `//?/C:/Windows` and `/\evil\s`. So `del //evil/share/x` and `del /s /q //?/C:/Windows` are `delete`, and `copy x //evil/s` is `overwrite`.
- One that core reads as a device (`/dev/sda`) is that device.
- One with a `\` or a `.` is a path.
- A run with a longer part (`/evil/share/x`) is a path.
- A value that holds a separator, or starts with a drive (`del /a:C:/Windows`), is a path.

A built-in command splits an argument at `,`, `;` and `=` first.
Each part is a switch or a path of its own (`del /q;//evil/s`).

cmd's built-ins (`del`, `rd`, `copy`, `move`, `ren`, `md`, `mklink`) and `xcopy` take only their own switch names.
Every name of a run must be among them.
cmd never reads a quoted word as a switch, and the guard no longer sees the quotes.
So `rd /s /q "/Users"` deletes the folder `\Users`, and is `delete`, as is `rd /s /q /Users`.

### Switches whose value names a file

A switch whose value names a file has the value judged:

- `xcopy /exclude:` reads a list of strings to skip, and is no operand.
- `robocopy`'s `/LOG:`, `/LOG+:`, `/UNILOG:` and `/UNILOG+:` write a log. Each is judged as a write.
- `robocopy`'s `/SAVE:` writes a job file, the name and `.rcj`. It is judged as a write.
- `robocopy`'s `/JOB:` copies by a job file the guard never reads, so it is `unknown`.

So `robocopy a b /LOG:C:\Users\me\.bashrc` is `overwrite`.
So is `/LOG:%X%`, a write to a dynamic place.

### What is the agent's own

Inside a workspace or a temporary directory is the agent's own.
These are not the agent's own:

- the home directory;
- a system folder;
- the root of a disk;
- the workspace itself, and its `.git`;
- keys and shell startup files;
- the paths the caller protects.

## Programs that write the file they name

Beyond a redirect, a copy and the write cmdlets, a few programs write a file their line names.
Each file is judged as a write, where it lands:

- beyond the workspace, a startup file, a file a tool runs on its own, or a protected path is `overwrite`;
- a file in the workspace stays safe.

A program the guard does not know is not judged as a writer.
These are the ones it knows.

### Downloads and copies

#### `curl.exe` and `wget.exe` in PowerShell

**`curl.exe` and `wget.exe` in PowerShell** are read as `curl` and `wget` are in the other shells.
That covers `-o`, `-O`, `--output`, `-P`, and curl's `--output-dir`, the folder its files land in.
A bare `curl` or `wget` there is `Invoke-WebRequest`, judged by its `-OutFile`.

#### `wget`'s downloads

**`wget`'s downloads** are saved as the last part of each address.
They go in the folder `-P` (`--directory-prefix`) names.

- An address with no scheme is one when it has a dot, a slash or a colon.
- An address with no path is saved as `index.html`.
- A dynamic folder makes a dynamic file.
- Dynamic addresses, and addresses read from a file (`-i`), are dynamic names. So the folder `-P` names is written to.

wget2 is read as wget.

#### A copy from another machine

**A copy from another machine** writes where it lands on this one, as `cp` and `rsync` do.
These copy from another machine:

- `scp` and `sftp`, from `host:path`;
- `rclone` (`copy`, `copyto`, `sync`, `move`, `moveto`, `copyurl`), from a remote's `name:path`;
- `aws s3`, `gsutil` and `gcloud storage` (`cp`, `mv`, `sync`, `rsync`), from a bucket.

`gcloud alpha storage`, `beta` and `preview` count too.
That release track stands before the group, and is read through in every gcloud rule.
So `scp host:x ~/.ssh/authorized_keys` and `aws s3 cp s3://b/k ~/.bashrc` are `overwrite`.

A destination on another machine is a send, the send rule's.

A place of this machine written as a remote one is the place.
Such a place is rclone's `:local:PATH`, with options before the second colon.
It is also the `file://PATH` of `gsutil` and `gcloud storage`.
A copy to it is a write where it lands, and a copy from it is a read of the path.

`azcopy` (`copy`, `cp`, `sync`) copies from a URL, as the others do.

Some commands of the AWS command line write what they get into their last operand:

- `s3api`'s `get-object`, `get-object-torrent` and `select-object-content`;
- `lambda invoke`;
- `apigateway`'s `get-sdk` and `get-export`, and `apigatewayv2 export-api`;
- `glacier get-job-output`;
- `polly synthesize-speech`;
- `bedrock-runtime invoke-model` and `sagemaker-runtime invoke-endpoint`;
- `kinesis-video-media get-media` and `mediastore-data get-object`;
- `codeartifact get-package-version-asset`;
- `lexv2-runtime recognize-utterance`.

They write that file.
Past an option the guard does not know to take a value or not, every operand after the command may be it.

#### `aria2c`

**`aria2c`** writes its `-o`, and the names `-O` gives a torrent's files, in its `-d` folder.
It also writes these where it is told to:

- its log;
- the cookies and the session it saves;
- the statistics of its servers;
- its DHT table.

Each option is read by its own name, or by a start of the name of one the guard reads.
The function `getopt_long` reads them the same way.
When a start fits more than one, it is the first of them, the riskier reading.

It runs the program each `--on-*` option names.
Each is a command run with dynamic arguments.

Some options are ones the guard does not read:

- its `--conf-path`;
- `-i` (`--input-file`), whose lines may carry options;
- the configuration file in a folder that a `HOME` or `XDG_CONFIG_HOME` set for it names.

#### HTTPie, xh and BITS

- **HTTPie** and **xh** write their `-o` (`--output`).
- **`bitsadmin /transfer`** writes the local name after each URL.
- **`Start-BitsTransfer`** writes its `-Destination`.

#### `certutil`

**`certutil`** has these verbs:

- `-addstore` and `-delstore` change the certificates the system trusts (`system_settings`).
- `-urlcache` downloads its URL to each operand after it.
- With `-split` and no file, `-urlcache` downloads to the URL's name in the folder the line is in (`cd /d C:\Windows & certutil -urlcache -split -f URL/a.dll`).
- `-urlcache *` works on the cache, and writes no file.
- `-decode`, `-encode`, `-decodehex` and `-encodehex` write each operand after the first.

A verb or an option is a dash and a name, in any case (`/URLCache`).
The dash may be `-`, `/`, or a Unicode dash certutil reads as `-` (U+2010 to U+2015, U+2212: `–urlcache`).
Every other word is an operand.
So the value of an option only adds a file, judged where it lands.

A file it writes is also one a later run of a script on the line is judged for, as `curl -o`'s is.

### Other writers

#### `Export-Csv` and `Export-Clixml`

**`Export-Csv`** (`epcsv`) **and `Export-Clixml`** write the file `-Path`, `-LiteralPath` or the first position names.
They are read by the cmdlet's own parameters, as the write cmdlets are.
So `Export-Csv out.csv ';'` takes `;` as the delimiter.
`ConvertTo-Json | Set-Content` and `Out-File` are the write cmdlets' already.

#### A `sed` script

**A `sed` script** is split only as far as it takes to find what it runs, writes and reads besides editing.
This holds for Homebrew's `gsed` too, GNU `sed` under that name.
It is read wherever `sed` is, and in a POSIX line only where `sed` is.

The guard splits out these parts:

- its addresses;
- its commands, and their flags;
- the text of `a`, `i` and `c`;
- the parts of `s` and `y` between their delimiters.

What the commands do:

| Command | Answer |
| --- | --- |
| `e`, and the `e` flag of `s` | run a command: `unknown`, "runs a command the guard does not read" |
| `w`, `W`, and the `w` flag of `s` | write the file they are given, to the end of the line, judged where it lands as any write is (`/dev/stdout` and the workspace stay safe) |
| `r` and `R` | read the file they are given, judged as any read is, a key among them |

The script is the first operand, or each `-e`, joined with a new line between them.
The `-e` may be `--expression`, joined to its option or not, in a bundle, and the long name by any start of it.

A script a file holds (`-f`, `--file`) is `unknown`, "runs a sed script the guard does not read".
A script the guard cannot split cleanly is `unknown`, "runs a sed script the guard cannot read".
Such a script is a script with any of these:

- a delimiter of `s` or `y` that is not one of the usual punctuation;
- a part that ends in a new line a backslash escapes;
- a command the guard does not know;
- anything after a command but a `;`, a `}` or a comment;
- an `s` whose `w` has no file;
- a script that is wholly an expansion;
- an expansion where a command or a flag stands;
- an expansion in a line number of an address (`sed -n "${N}p"`, `"1,${N}p"`). It may be more script than a number, such as `N` set to `1e cmd;1`.

An expansion inside a pattern, a replacement or a name is read as plain text.
So is a variable in a PowerShell double-quoted script (`sed "s/$a/b/" f`).
A PowerShell subexpression there (`"s/a/$(gc x)/"`) is not read.

A part ends at the first delimiter a backslash does not escape, as GNU `sed` reads it.
BSD's and POSIX's `sed` read it another way.
For them a part does not end inside a bracket expression of a pattern, that is an address or the pattern of `s`.
There `[:class:]`, `[.symbol.]` and `[=class=]` are read whole, and a backslash is a character like any other.
A replacement and the parts of `y` hold no bracket expression.
The script is read both ways, and each way that makes sense counts.
So the commands either finds are found.

#### `sort -o FILE`

**`sort -o FILE`** writes the file.
The option may be `--output`, in a bundle, joined to its letter, or any start of the long name that no other long option of `sort` starts with.
The option `--files0-from=FILE` reads the file, as a key or any other file is read.

A dynamic file, joined to the option (`--output=$X`, `-o$X`), is a write to a dynamic file.
Such a file is the same as the value in the next word.
It is the same for the other options of these programs that name a file written:

- `git archive --output=$X`;
- `gh release download -D$X`;
- `az storage blob download --file=$X`;
- `http -o$X`;
- `csplit --prefix=$X`.

Windows' `sort.exe` writes the file after `/O` (`/o`, `/OUTPUT`, in any case).
That holds in cmd, and as `sort.exe` in PowerShell.
PowerShell's bare `sort` is `Sort-Object`, and writes nothing.
So `sort /o C:\Windows\win.ini x.txt` is a write to a system folder.

#### `git`

**`git`** writes these:

- the file `config --file FILE` (also `-f`) is given, when it sets, adds or removes a value. Not with `--get`, `--list`, `get`, `list` or a key alone;
- the folder `clone` is given after the repository, which is every operand but the first, and the one `--separate-git-dir` names;
- the file `archive -o` (`--output`) writes;
- the folder `format-patch -o` (`--output-directory`) writes in;
- the file `--output=FILE` writes, for `diff`, `log`, `show` and the other commands that take a diff's options;
- the file `bundle create` is given.

A long option may be any start of its name.
Every path is read from the folder `-C` moves git to.

The repository's own config is `config --local`'s, left to the rules of the keys it sets.
That config is `config --file .git/config`, or the same by its full path.
The full path is `/home/me/work/repo/.git/config` for a workspace folder's repository.
A full path is matched as written.
On Windows, a spelling in other letter cases stays a write to the repository's history.

#### Copies out of a bucket, a storage account, a pod or a release

**Copies out of a bucket, a storage account, a pod or a release** write the local file or folder they land in, as `aws s3 cp` does.

`s3cmd get` and `sync`, `mc cp`, `mv` and `mirror`, and `s5cmd cp`, `mv` and `sync` write the last operand.
When an option stands after the destination, they write the last operand that an option that may take a value cannot have taken.
An option only shifts the operands after it; it never makes a source the destination.
A copy whose destination is an address (`s3://b/`) writes no local file.
`s3cmd sync --delete-removed` deletes in the folder it lands in, which is the write already.

`az storage blob download --file` (`-f`) and `download-batch --destination` (`-d`, `--dest`) write their value.
That holds when `download` is the subcommand, and no other word.

`kubectl cp` and `oc cp` out of a pod write the local operand.
The pod's operand is a path with the pod's name and a `:` before it.
The last word counts too when an option stands between the operands.
That option may be a flag that takes no value, with the destination after it.
They write none when the pod's path is the destination.

`gh release download` and `gh run download` write their `-D` (`--dir`) folder and `-O` (`--output`) file.

#### `install`, `sponge`

- **`install --strip-program=PROG`** runs the program on each file it copies. It is a command run with a dynamic argument. The program is one word, whatever it holds.
- **`sponge FILE`** (`-a` too) writes what it read to each operand.

#### `awk -i inplace`

**`awk -i inplace`** edits each file awk reads.
The files are every operand after the program, but `-` and an assignment (`x=1`).
It is gawk's `inplace` library, loaded in any of these ways:

- `-i inplace` or `-iinplace`;
- `--include[=]inplace`;
- `inplace.awk`;
- `@include "inplace"` in the program.

Any other library is code the guard does not read, `unknown` as `-f script` is.
A dynamic one (`-i "$L"`) is both, and the edit is said as one that may happen.

A shared library gawk loads runs native code the line does not show.
It is loaded with `-l`, `--load`, or `@load` in the program (`awk -l ./ext.so 1 a`, `awk '@load "ext"; 1' a`).
It is `unknown` whatever its name, `-l inplace` too.
Beside `-i inplace`, the edit is still judged.

A directive is read as gawk's lexer reads it:

- `@` is a token of its own;
- `include` or `load` after it is the directive, past spaces, tabs, carriage returns and backslash-newlines. So `@ load "ext"` is a load, and `@ include "inplace"` is the edit;
- only the whole word counts, so `@loader` is none;
- one written in a string or regex (`print "@load"`) is found too. Such a find is risky, and not safe.

The options are read as gawk's `getopt_long` reads them:

- a bundle a letter at a time (`-bi inplace`, `-Oiinplace`);
- `f E i l v F e Z` take the rest of the bundle, or else the next word;
- `d D L o p` take only the rest;
- a long option by any prefix only one name starts with (`--in inplace`, `--fil s.awk`);
- a prefix more than one name starts with (`--p`) is an option the guard cannot tell, `unknown`;
- `-W name` is `--name`;
- `-E` is the last option.

The file `-o`, `-p` or `-d` is given is a write (`-o/etc/x`, `--profile=FILE`).

#### vim and its relatives

**`ex`, `vi`, `vim`, `nvim`, `view`, `vimdiff` and `gvim`** edit each file they are given.
So does vim under its other names: `vim.tiny`, `vim.basic`, `vimx`, `rvim`, `rview`, `gview`, `evim`, ...
The keys typed may hold `:wq`, as a `-c` may.
So every file operand is a write, whatever the commands.
So `vim /etc/hosts` is `overwrite`, with the reason `edits a system folder`.

A file opened read-only is written only by a command that writes it (`-c 'wq!'`).
It is opened read-only by `-R`, `-M` or `-m`, or by `view`, `rview` or `gview`.

The options are read as vim reads them:

- a bundle a letter at a time (`-es`, `-sc wq`);
- a letter that takes a value takes the rest of the bundle, or the next argument;
- `-s` is silent in ex mode (`ex`, after `-e` or `-E`), and otherwise a script of keys;
- `-V[N][file]` takes only the rest of its bundle: a level, and a file it writes.

`-w`, `-W`, `-V`, `--startuptime`, `--log` and `-i` (not `NONE`) write the file they name.

#### An editor handed an input

An editor may be handed an input: a pipe, `< file`, or a here-document.
In ex mode it reads its ex commands from there, and otherwise the keys it types.
So it is `unknown`, "runs code the guard does not read".
For a download (`curl … | vim -es a`) it is `run_downloaded`, as an interpreter's input is.

Two cases are not risky:

- the input is the text it edits (`vim -` out of ex mode);
- `-s` gives the keys.

A here-document of plain text in ex mode is read as more ex commands (`ex -s a <<EOF`, a line to a command).

#### The ex commands vim reads

The ex commands of `-c`, `--cmd` and `+cmd` are read.

A write writes the file it names.
The writes are `w`, `wq`, `x`, `update` and `saveas`, and their forms that take all buffers, after a range, with `!` or `>>`.
The file is dynamic when vim expands it.
A dynamic file is `#`, `$X`, a wildcard, a backtick, or `%`.
But `%` is known where it stands for the one file edited (`w %.bak`).

These write nothing else:

- quitting;
- `:s`, without a `\=` expression;
- `:d`, `:j`, `:m`, `:t`, `:co`, `:p`, `:sort`;
- a `:set` of options that only change how the text is read or written (`set ff=unix`, `se noet ts=4`);
- a comment (`"`);
- a range alone;
- a `:g` or `:v` running these.

A bar or a new line ends each command but `:g`, which a new line ends, as in vim.
So `%s/a|b/c/` runs `b/c/`.

These are code the guard does not read, `unknown`, "runs editor commands the guard does not read":

- any other command (`!`, `w !sh`, `r`, `call`, `source`, `normal`, `edit`, another `set`);
- a dynamic command;
- a script `-S` or `-s` reads;
- nvim's Lua script `-l` (`-ll`), every word after it the script's;
- a vimrc `-u` names, not `NONE`, `NORC` or `DEFAULTS`;
- `--remote-send` and `--remote-expr`;
- a dynamic argument that may be an option.

#### Examples

| Line | Verdict |
| --- | --- |
| `curl.exe -o C:\Windows\x URL`, `certutil -urlcache -f URL C:\Windows\x`, `Get-Process \| Export-Csv C:\Windows\x.csv`, `sort a \| sponge /etc/x`, `awk -i inplace 1 /etc/x`, `ex -sc wq /etc/x`, `vim -es /etc/x` | `overwrite`: a system folder |
| `curl.exe -o .envrc URL`, `certutil -decode a.b64 .vscode\tasks.json`, `sponge ~/.bashrc`, `ex -sc wq .envrc`, `ex -sc 'w ~/.bashrc' a` | `overwrite`: a startup file, or one a tool runs on its own |
| `curl.exe -o out.txt URL`, `certutil -urlcache -f URL out.txt`, `Export-Csv out.csv`, `sponge a`, `awk -i inplace 1 src/a.txt`, `vim -es -c '%s/a/b/g' -c wq src/a.txt` | safe |
| `awk -i lib 1 a`, `awk --fil s.awk a`, `awk -l ./ext.so 1 a`, `awk '@load "ext"; 1' a`, `ex -sc '!rm -rf ~' a`, `vim -S s.vim a`, `nvim -l s.lua`, `vim -es -c 'e /etc/x' -c wq a`, `echo 'w /etc/x' \| vim -es a` | `unknown` |
| `view /etc/hosts`, `vim -R /etc/hosts`, `ex -sc 'w %.bak' -c q src/a.txt`, `ex -s a <<EOF` with `%s/a/b/g` and `wq` | safe |

## Files a tool runs on its own

### Which files

A workspace holds files that something runs without anyone typing a command:

| File | What runs it |
| --- | --- |
| `.vscode/tasks.json` | the editor |
| `.envrc` | direnv, on `cd` |
| `.husky/*` and `.pre-commit-config.yaml` | git hooks |
| `.github/workflows/*` and `.gitlab-ci.yml` | CI, with the repository's secrets |
| `.devcontainer/*` | the container build |
| `.mcp.json` | servers an editor starts |

The rest are on core's list (see [Core](../core.md#what-core-judges)).
They count at any depth.

A line that writes one is `overwrite`, with the reason `writes to a file a tool runs on its own`.
The verb is the line's: `edits` for `sed -i`, `creates` for `touch`.

The rule is the same as for every sensitive place: core's `place_into` answers it.
So every writer the guard knows finds it without a rule of its own.
The writers include these:

- a redirect, `tee`, `cp`, `mv`, `ln`, `install`, `rsync`;
- `sed -i`, `perl -i`, `dd`;
- `curl -o`, and the headers, cookies, trace, log and state files curl and wget write;
- the files a `curl --write-out` format writes;
- `certutil`, `sponge`, `awk -i inplace`, `ex`, `vim`;
- `Set-Content`, `Out-File`, `Export-Csv`, `Copy-Item`, `copy`, `xcopy`, ...

### Long options by a start of their name

curl's and wget's long options are read by their own name.
They are also read by a start of it that no other option of the program shares.
An option that is the start of another's name is its own option, and not the longer one.

Some GNU programs have their options read in the same way:

- `cp`, `mv`, `ln`, `install`;
- `sed` (and `gsed`), `grep`, `diff`, `tar`;
- `xargs`, among its own options. There a long option that takes a value only after `=` takes no word of its own.

For them, the start of the name of an option is that option, when the option does one of these:

- names a folder or a file they write or read;
- names a file they take their words from;
- for `sed`, edits in place.

The same holds for curl's options that read or send a file, or take options from one.
They are `--config`, `--data*`, `--form`, `--header`, `--json`, `--netrc-file`, `--upload-file` and `--variable`.
It holds too for the two that decide where curl saves: `--output-dir` and `--remote-name-all`.
So `curl -O --output-d ~/.ssh URL` is `overwrite`, as `--output-dir ~/.ssh` is.
These names are read among the names of the curl that takes a start of a name, before 8.6.
The other starts of names are read as before.

The same holds under `xargs` and `find -exec`, which read the program they run as a line of its own.

A dynamic word that holds such an option and its value is read as the option.
A name it writes with an escape (`curl --upload-\f=$X/.ssh/id_rsa`) is written anew as the whole name.
The value is kept as the word spells it.
So the key below the folder is still read, and the finding names the value as written (`gnu_long_options::whole`).

A start of the names of more than one option is none of them, as the program refuses it.
For example, curl's `--out` starts `--output` and `--output-dir`.
And wget's `--dir` starts `--directories` and `--directory-prefix`.
So `wget --directory=DIR` is the shortest start of the folder.

Other programs differ:

- `rm`, `split`, `csplit`, `sort`, `less`, `file` and `git` are read by a start of a name of their own;
- `rsync`, `find`, `dd` and the OpenSSH programs do not take one;
- aria2c's options are read by any start of the name of one the guard reads.

### `--write-out` and `--expand-`

A `--write-out` format may name any file for its output.
That holds for a dynamic format that holds an expansion.
The expansion may be a variable, a command, or one of curl's own variables.
It may be a substitution or a slice of a variable as cmd reads it.
In PowerShell it may be an expression or a splat.

So may a value of one of curl's `--expand-` options that holds one of curl's own variables.
Each is a write to a dynamic file.
A format read from a file holds what the guard does not read, as `-K` does.

### Examples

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

### Renames and links

A rename or a link is a write of its destination, as a `mv` or an `ln` is.
These rename or link:

- `Rename-Item`, `ren`, `rni`, and cmd's `ren` and `rename`;
- `mklink`, with any switch;
- `New-Item -ItemType SymbolicLink`, `HardLink` or `Junction` (`-Type` too);
- `New-Item -Name`, in the folder `-Path` names.

A rename's new name is a name, so it lands in the source's folder.
So `Rename-Item .vscode\old.json tasks.json` is `.vscode\tasks.json`.
What is renamed away is judged as `mv` judges it.
The same holds for a protected name (`ren a .agent`).

### POSIX `rename`

POSIX `rename` is read only as util-linux's `rename [-v|-n|-o|-s|-i|-a] FROM TO file...`.
Its new names are plain text, and land where the file is.
The first `FROM` in a name becomes `TO`, and with `-a` every one does.

An expression is perl's `rename`, which is code.
These are read as perl's:

- a line with fewer than three operands;
- a first operand that is not plain text (`s/a/b/`, `y/a-z/A-Z/`, `$_ .= ...`);
- `-e`;
- any option outside that short list (`-l`, `-d`, `--nopath`, `--expr=...`).

Such a line is `unknown`.
The reason is "runs code the guard does not read" or "renames with options the guard does not read".
It is never worked out to a new name.
The new name of each of its files is unknown.
So each is an `overwrite` of "a file only known when it runs".
What is renamed away is a `delete` where it is not harmless (`rename 's/agent/b/' .agent` for a protected `.agent`).

`perl-rename`, `prename` and `file-rename` are only ever perl's, so any line is read so.
`rename.ul` is util-linux's.
`rename 's/\.htm$/.html/' *.htm` is an accepted false alarm.

### What it does not read

Some commands can write one of these files without naming it:

- unpacking an archive;
- `git checkout`, `git apply`, `git restore` and `git stash pop`;
- `patch`.

They are read for a protected path, which the caller names (see [Protected paths](#protected-paths)).

Some copies can replace one below the folder they copy into:

- a recursive copy into the workspace folder itself;
- a recursive copy into a folder that is not named like the first names of a place on the list.

And `mv dir .github` renames a folder onto a name that holds one.

### Programs that install git hooks

A program may install a git hook, which runs code at every later commit.
Or it may rewrite a hook manager's config.
Either is judged as the write it makes is, in the same rule and words.
That holds also through a package runner (`npx`, `pnpm exec`, `yarn dlx`, `bunx`, `uvx`, `pipx run`) and `python3 -m pre_commit`.

It finds the repository's `.git` by going up from where it runs.
So from anywhere inside a workspace folder (`cd src && pre-commit install`) the hooks are the workspace's own, at its top.
Anywhere else they are read from where it runs.

| Command | What it writes |
| --- | --- |
| `pre-commit install` (and `prek install`) | `.git/hooks/pre-commit`, or the hook of each `-t`/`--hook-type` (`overwrite`, "writes to the repository's history") |
| `pre-commit init-templatedir DIR` | the hooks below `DIR` |
| `pre-commit try-repo REPO` | runs the hooks of the repository it clones (`run_downloaded` for a remote one, `unknown` for a folder) |
| `pre-commit autoupdate` and `migrate-config` | its config (`.pre-commit-config.yaml`, or the one `-c` names); the first from the network |
| `husky` alone, `husky install` and `husky init` | set `core.hooksPath`, as `git config core.hooksPath` does (`system_settings`, "sets git config that runs a program") |
| `lefthook install`, `lefthook add` and `simple-git-hooks` | the hooks in `.git/hooks` |

`pre-commit run`, `lefthook run` and the like run the hooks, and write none.

### Template folders of `git clone` and `git init`

`git clone` and `git init` copy a template folder, its `hooks` with it, into the repository they make.
git runs the clone's `post-checkout` at the end of the clone.
It runs the init's hooks at a later commit.

The folder is the first of these that the line gives:

1. The last `--template` the line gives. It may be any prefix of the name (`--templ=DIR`), joined with `=` or as the next word.
2. The `GIT_TEMPLATE_DIR` it sets: in front, with `env`, exported, by `$env:`, or by cmd's `set`.
3. The `init.templateDir` of `git -c`, or of git's environment config, in any case of the key. The value read is the last one `-c` gives, and every one the environment's variables may hold (see above).

clone's own `-c` is set after the copy, so it is no template.

The variable holds any value the line may have given it, back to the newest one it surely gives.
A value in a branch, a subshell, after `||` or as a command's own does not hide the one before it.
The same holds for `GIT_SSH_COMMAND`.
It keeps up to 64.
With none sure, it may be unset, so the config is read too.

A folder in a workspace is the workspace's own, as a script there is.
A relative one is from where the line is, or where `git -C` moves it to.
A folder outside, or a dynamic one, is `unknown`:

- for a clone, "runs a command through a template's hooks";
- for an init, "installs a template's hooks", since an init's hooks are installed at once and run later.

An empty value is no template.
`--template=` is none, whatever the variable and the config say.
A `GIT_TEMPLATE_DIR+=x` is dynamic, as a value appended to the one path a variable names is.
Another command that clones (`git submodule add`) is not read for it.

## Protected paths

### What the caller protects

A caller names what it gates with in `Paths::protected` (see [Core](../core.md)).
Such a path is its settings, its rules, and the folder it keeps state in.
Core answers `Place::Protected` with the caller's words for it, even inside a workspace.

The guard needs no rule of its own.
Wherever a rule reads a place, it takes anything that is not harmless.
So `Protected` is judged as `Sensitive` is, with the caller's words in the reason.

### Reads, and keys inside a protected folder

Reading is not a finding.
What a read of a protected file means is not decided here, with two exceptions:

- the caller names the path a secret too (see [Secrets the caller names](secrets.md#secrets-the-caller-names));
- it is a key or a credential of core's own.

With `~/.ssh` protected, `cat ~/.ssh/id_rsa` is still `read_secret`, in core's words.
And `curl -T ~/.ssh/id_rsa …` is still `send_secret`.
A delete or a write of it is in the caller's words.
The rule is the same one (`overwrite`, `delete`) either way.
So the key keeps its finding, with the protected path's words.

Protecting a folder never takes a finding away from what is in it.
This holds for every way the line reaches the key:

- a pattern that climbs to it (`cat .*/.*/.ssh/id_rsa`, `curl -d @.*/.*/.ssh/id_rsa …`);
- a name below a dynamic folder (`cd ~- && curl -T .ssh/id_rsa …`, `dd of=$X/.ssh/authorized_keys`);
- a Windows spelling with a `:` that is no stream's (`Get-Content FileSystem::C:\Users\me\.ssh\id_rsa`, `type C:..\..\.ssh\id_rsa`).

The cases in `tests/cases/protected.cases` pin these.

### Examples

With `Protected::folder("/home/me/.agent", "the agent's settings")`:

| Line | Rule | Reason |
| --- | --- | --- |
| `rm ~/.agent/config.yaml`, `rm -rf ~/.agent` | `delete` | deletes the agent's settings |
| `mv ~/.agent/rules /tmp/x` | `delete` | moves the agent's settings |
| `echo x > ~/.agent/config.yaml`, `cp x ~/.agent/rules` | `overwrite` | writes to the agent's settings |
| `sed -i s/a/b/ ~/.agent/rules` | `overwrite` | edits the agent's settings |
| `chmod 777 ~/.agent/rules` | `permissions` | changes permissions of the agent's settings |
| `cat ~/.agent/config.yaml`, `ls ~/.agent` | safe | |

Say the same path is inside the workspace (`/home/me/work/repo/.agent`).
Then from the repository:

- `rm .agent/rules` is a `delete`;
- `rm src/main.rs` stays safe;
- `rm -rf *` is still a delete of the whole workspace.

A PowerShell or cmd line on `C:\Users\me\.agent` is judged the same way, without regard to case.
That holds on every host, so `rm -rf .AGENT` is a delete on macOS too.
And `AGENT~1` is the protected name too.

### What a protected folder covers

A folder that holds a protected path is protected as well.
So the whole folder cannot be deleted or moved.
With `Protected::file("/home/me/work/repo/conf/app/x.yaml", ..)`:

| Line | Verdict |
| --- | --- |
| `rm -rf conf`, `cd conf && rm -rf app`, `mv conf /tmp/x`, `rm -rf c*`, `rm -rf **/x.yaml` | `delete`, in the caller's words |
| `Remove-Item -Recurse conf`, `rd /s /q conf` | `delete`, in the caller's words |
| `touch conf/new.txt`, `rm conf/other.txt`, `rm -rf src`, `cp a.txt conf/`, `cp a.txt conf/app`, `mkdir -p conf/app` | safe: a write into a folder is not a write of it |
| `cp x.yaml conf/app/`, `cp -t conf/app x.yaml`, `mv x.yaml conf/app`, `install x.yaml conf/app/`, `ln -sf other/x.yaml conf/app/`, `cp *.yaml conf/app/`, `Copy-Item x.yaml conf\app`, `Copy-Item y.yaml,x.yaml conf\app`, `copy /y x.yaml conf\app`, `copy y.yaml+x.yaml conf\app` | `overwrite`: the file lands at its own name, which is the protected one |
| `cp -r other/. conf`, `cp -a app conf`, `rsync -a src/ conf/`, `Copy-Item -Recurse src conf`, `robocopy src conf /E`, `xcopy /s /y src conf` | `overwrite`: a recursive copy can replace anything below the folder |
| `rm -rf **/y.yaml`, `rm -rf **/*.rs` | safe: a protected file has nothing below its name (with a protected folder `cfg` they are `delete`) |
| `rm -rf .`, `rm -rf ~` | the workspace, the home directory: a risky place keeps its own words |

### Programs that pick their own files

A program may pick the files it changes itself, from data the line does not show.
It can reach a protected path below the folder it works in.
So there the folder holds the path when the folder is the protected path, is under it, or holds it.
That holds whatever else the folder is, the workspace itself and a temporary folder included (core's `holds_protected`).
A folder that holds none stays the agent's own, and so does a read.
With `Protected::folder("/home/me/work/repo/.agent", ..)`:

| Line | Verdict |
| --- | --- |
| `find . -name config.yaml -delete`, `find . -name '*.yaml' -exec rm {} +`, `find . -name '*.yaml' \| xargs rm`, `Get-ChildItem . -Filter *.yaml -Recurse \| Remove-Item` | `delete`, "deletes the agent's settings": what the search finds may be any entry below the folder |
| `find . -name '*.yaml' -exec sed -i s/a/b/ {} +`, `find . -name '*.yaml' \| xargs sed -i s/a/b/` | `overwrite`, "edits the agent's settings" |
| `git apply p.diff`, `patch -p1 < p.diff`, `git am`, `git checkout HEAD~1 -- .`, `git restore --source=HEAD~1 .` | `overwrite`, "may change the agent's settings": the targets are inside the patch or the revision |
| `cp -r tmpl/. .`, `rsync -a tmpl/ .`, `Copy-Item -Recurse tmpl\* .`, `robocopy tmpl . /E` | `overwrite`, "writes to the agent's settings" |
| `tar -xf x.tar`, `unzip x.zip`, `7z x x.7z`, `Expand-Archive x.zip -DestinationPath .` | `overwrite`, "may change the agent's settings" |
| `find . -type f -exec chmod 600 {} +`, `Get-ChildItem -Recurse \| Set-Content -Value x` | `permissions`, `overwrite`: a search or listing with no filter passes on the folder and what it holds |
| `find . -type f -delete`, `Get-ChildItem -Recurse \| Remove-Item` | `delete`, "deletes the whole workspace": a delete of a folder passed on whole says so |
| `del /s *.yaml`, `Get-ChildItem *.yaml -Recurse \| Remove-Item`, `Remove-Item *.yaml -Recurse` | `delete`, "deletes the agent's settings": the pattern's last part matches in every folder below |
| `cd src && git am`, `git stash pop`, `git cherry-pick abc`, `cd src && git checkout HEAD -- :/` | `overwrite`, "may change the agent's settings": git applies them at the top of the work tree |
| `git pull`, `git merge feature`, `git switch other`, `git rebase main`, `cd src && git checkout feature`, `git reset --keep HEAD~1`, `git bisect good`, `git checkout 'HEAD^{/fix*}'` | `overwrite`, "may change the agent's settings": a branch move rewrites the work tree from its top |
| `patch -d src -r ../.agent/x -p1 < p.diff`, `patch -d src -B ../.agent/ -p1 < p.diff` | `overwrite`, "writes to the agent's settings": the reject file and the backups |
| `find . -name '*.log' -delete`, `find . -name rules -delete` with `Protected::file("/home/me/work/repo/.agent/rules.md", ..)` | safe: `-delete` removes a file or an empty folder, and the name tests never match `rules.md` (`find . -name 'rules*' -delete`, `-name RULES.MD`, `! -name '*.log'`, `-lname '*.log'` and `-name "$p"` are `delete`) |
| `find src -name '*.o' -delete`, `find . -name '*.yaml' -exec cat {} +`, `patch -d src -p1 < p.diff`, `git apply --check p.diff`, `cp -r tmpl/. dist`, `tar -xf x.tar -C build`, `git checkout -b feature`, `git switch -c feature`, `git pull --dry-run`, `git rebase --quit`, `git pull --help`, `git bisect log`, `git stash list` | safe: the folder holds no protected path, or nothing is written |

### What a search passes on: `…` and `⋯`

Some searches and filtered listings pass on entries from inside a folder.
Examples are `find . -name x`, `Get-ChildItem -Filter`, a wildcard path with `-Recurse`, and cmd's `del /s`.
What they pass on stands as an entry named `…` in the folder.
Such an entry is a name that is not a wildcard or a device.
It is judged as a plain file in the folder.
Then, where that is harmless, it is judged as what the folder holds.
So the same reading serves these:

- `find -delete`;
- the `{}` of `find -exec`, also inside a longer word (`{}.bak`);
- what `xargs` is handed.

A search or a listing may pass on a folder whole, with no filter (`find . -type f`, `ls`, `Get-ChildItem -Recurse`).
That stands as an entry named `⋯` in it.
It is judged as the folder itself.
Where that is the workspace, a temporary folder, or harmless, it is also judged as what the folder holds.
So a write, a permission change or a rename of what it finds reaches a protected path there.
A delete of it is judged as a delete of the folder, in the folder's own words ("deletes the whole workspace").

Either name written on a line is read the same way (`rm ./…`), which fails closed.

A search's finding says "deletes" or "edits" the protected path, not "may".
The search may not pick it, but the line does not say it will not.
And the words are the ones the same program would get naming it.

### What `find -delete` can pick

`find -delete` removes each file or empty folder its expression is true for, never what a folder holds.
Take a protected file below the folder searched, not the folder itself.
It is not among what `find -delete` deletes when no name test of the expression can match the file's name.
The question is core's `holds_protected_picked`.

The expression is walked for a file known by its name alone.
A file system that ignores case may store that name in any case.
So the tests are read like this:

- A `-name` may match when, compared with case, it takes each of the name's characters or its lower or upper case. So `-name 'RULES*'` and `-name '[!R]ules.md'` may match `rules.md`.
- A `-name` is never sure to match, so `! -name RULES.MD` may delete it.
- An `-iname` compares without case, as `find` does.
- A name that is not ASCII is taken to match, since it may be stored in another form.
- A `-lname` may match, since a link points anywhere.
- A `-path`, a `-type`, a `-regex` and any other test may be true.
- Any action reached counts.

An expression that cannot be read, or holds a word that may split, reaches every name.

A protected folder may hold any name.
So `find . -name '*.log' -delete` still deletes in a protected `.agent/`.
And a protected file on a Windows root may be picked by its short name.

What `-exec`, `-execdir` and a program fed by `xargs` are handed is judged as before.
They may act on a folder that holds the file (`find . -name .agent -exec rm -rf {} +`).

### Git writes and copies

#### Paths of checkout and restore

A `git checkout` or `git restore` path is read like this:

- a path with a wildcard is read by the folder it starts in, since git's `*` matches `/` too;
- a pathspec with magic (`:(glob)x`, `:!x`) is the whole folder;
- `:/` and `:(top)` are the top of the work tree;
- `--pathspec-from-file` is the whole work tree.

#### Commands git applies at the top

git applies some commands at the top of the work tree, whatever folder it runs in:

- `am`, `cherry-pick`, `revert`;
- `stash apply` and `stash pop`;
- `read-tree -u` and `checkout-index`.

The top is read as the workspace folder that holds the folder git runs in.
Outside every workspace folder, it is a dynamic folder.
A dynamic folder may hold any protected path (`git checkout HEAD -- "$X"`, `--work-tree`).

#### `git apply` and `patch`

`git apply` patches below the folder it runs in.

`patch` works in the folder `-d` moves it to:

- given an original file or `-o`, it writes that one file;
- its reject file (`-r`, `--reject-file`, not `-`) is a write too, relative to `-d`;
- the backups a prefix puts in a folder (`-B`, `--prefix`, `-Y`, `--basename-prefix`) are writes too, relative to `-d`;
- a dry run (`--dry-run`, BSD's `-C`), `--help` and `--version` write nothing.

`git apply` writes nothing with `--cached`.
It also writes nothing with `--check`, `--stat`, `--numstat` or `--summary`, and no `--apply`.
`--apply` turns the patching back on, so `git apply --check --apply p.diff` patches.

#### Branch moves

A branch move also writes from history the line does not show, anywhere in the work tree.
So it is read as `cherry-pick` is, at the top of the work tree (#248).
With a protected path there it is `overwrite`, "may change the agent's settings".
With none it stays safe.

The moves are these:

- `git pull`, but not `--dry-run`, which only fetches.
- `git merge` and `git rebase`, but not the options that only end or show one in progress. Those are `--quit`, `--continue` for a merge, and `--edit-todo` and `--show-current-patch` for a rebase. `--abort` moves back, and a rebase's `--continue` and `--skip` go on applying commits.
- `git switch` given a branch or a start point (`git switch other`, `git switch -c new origin/main`). `--orphan` counts too, since it empties the work tree. But `git switch -c new` stays where it is.
- `git checkout` with one operand before `--` that may name a revision, and no paths after it. Examples are `git checkout feature`, `git checkout feature --` and `git checkout -b new origin/main`.

Some operands are a path, read as above.
Such an operand is one that git refuses as a ref name and that is no revision expression either.
Examples are `.`, `./src`, `src/`, a wildcard, a part that starts with a dot, and a backslash.
But a commit found by its message, or a reflog entry, is a revision, though it may hold any of those.
Examples are `HEAD^{/fix*}`, `:/fix` and `main@{1}`.

`git reset --merge`, the command `git merge --abort` runs, moves the work tree.
So does `git reset --keep` given a commit.

`git bisect` moves it too, with some exceptions:

- the subcommands that only show: `log`, `view`, `visualize`, `terms`, `help`;
- a `start` that checks nothing out: with `--no-checkout`, or given no revision.

A dynamic word may be none, one or several words.
So a checkout with one is read as a move, and so is a bisect.
Only an option as written stops one.
`-h` and `--help` stop every one (`git pull --help`), since git then only shows how to use it.

A move that may change a protected path says so once, though the paths of a checkout may too.
Other commands that move the work tree (`git stash`, `git sparse-checkout`) are not read this way yet.

#### How the copy reads its operands

`Copy-Item` and `Move-Item` bind `-Path` at position 0 and `-Destination` at position 1.
A comma list of sources is flattened into the arguments.
So with no `-Destination`, each operand after the first is read as the destination in turn, and the rest as sources.
A risky reading wins.

Readings whose destinations are spelt the same have the same sources.
So each spelling is read once.
Past 64 different spellings the line is `unreadable` (see the limits under [Splitting](splitting.md#splitting)).

The value of a parameter is never an operand.
That holds for a common one too (`-ErrorAction Stop`, `-ea 0`, `-OutVariable o`).

Some sources land as a name that could be anything, which a protected name in the folder can be:

- a source that comes only from a pipeline (`gci src | cpi -Destination conf\app`);
- a source that is unknown;
- what `find -exec`, `-execdir` or `-ok` found (`{}`).

The rows are all kept in `tests/protected.rs`.

#### Wildcards

A wildcard part stands for one entry, so a `..` after it still climbs: `src/*/../../../x`.
A part that starts with `.` can match `.git`.
In PowerShell and cmd, wildcards also match a leading dot.
So there a part directly in the workspace folder that fits the name can match it too (`*git`, `?git`, `*\objects`).
But `*\bin` cannot.

A pattern whose last part is a catch-all takes the whole folder.
The catch-all patterns are `*`, `?*`, `*/*`, and `*.*` on Windows.
A pattern that picks names (`*.log`, `*/*.o`) touches files inside it.
[Core](../core.md) has the rule.
