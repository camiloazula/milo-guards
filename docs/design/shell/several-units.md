# Reading more than one unit at a time

Part of [the shell guard's design](../shell.md).

Some risks only show when units are read together. A link judges its
target. A script a line writes and then runs is risky. A listing piped into
a delete hands on what it picks. This page covers those cases, with `find`,
git's config and in-place edits.

- **Links.** A link judges its target too. `ln ~/.zshrc z` is risky, since a
  later write to `z` lands on the startup file.

## A script a line writes and then runs

**A script a line writes and then runs** is risky, however it was written:

- a redirect;
- a download: `curl -o`, `curl -O`, `wget`;
- a copy, or `tee`;
- a database client on this machine: `.output`, `.once`, `\o`, `psql -o`,
  `mysql --tee`, and every other file "A file it writes" under the database
  clients lists.

So `curl -fsSLo i.sh URL && sh i.sh` is `unknown`, "runs a script the same
line writes". A download piped into a shell is `run_downloaded` instead. So
is
`sqlite3 x.db '.output run.sh' 'select 1'; sh run.sh`. The guard matches the
two by the file they name (core's `key`).

### Files a database client writes

A client reads the same statements for this as its rule judges: its
options, operands, a here-document, a stage before it.

- A folder it writes into (`EXPORT DATABASE 'DIR'`) holds files by names the
  line does not show. So any script in it may be one.
- A client that moved (`\cd`, `.cd`) wrote its files in a folder the line
  does not say. So a script of the same name, run from any folder, may be
  one of them.
- A program a client runs (`.shell`, `\!`, a pager) is read as a line of its
  own, and the files it writes are files the line writes. So `sqlite3 x.db
  '.shell echo x > run.sh'; sh run.sh` is `unknown`. Each is read for this
  once more, on a budget as large as the one it is judged on. One past the
  budget may write any file.

Such a program runs after the files the line writes. That covers the
client's own files, and those its other programs write too. So `sqlite3 x.db
'.output run.sh' '.shell sh run.sh'` and `psql -c '\! echo x > run.sh' -c
'\! sh run.sh'` are `unknown`.

### Scripts that cannot be placed

When the line writes a file, a script whose path cannot be placed is
`unknown`, since it may be the one the line wrote. A device such as
`/dev/null` does not count as a file written. A path cannot be placed after
a `cd` to somewhere unknown, or as `bash C:x` after a `cd`. A line that
writes nothing has no such script.

### Modules and libraries loaded before the script

These run as the script does:

- a module node, `tsx` or `ts-node` loads before the script: `-r`,
  `--require`, `--import`, `--loader`, `--experimental-loader`;
- one bun or deno loads: `--preload`, `-r`, `--require`, `--import`;
- a library ruby's `-r` or perl's `-M` (`-m`) loads, looked up in each `-I`
  folder with its extension;
- a file php's `-d auto_prepend_file=` or `auto_append_file=` names.

So `echo x > s.js && node -r ./s.js main.js` is `unknown`, as `node s.js`
is. For the libraries, `ruby -I . -r s` loads `./s.rb`, and `perl -Ilib
-MA::B` loads `lib/A/B.pm`. ruby also takes a path: `-r ./s`.

### The folders a run is judged from

A run is judged from every folder the line may be in when it runs.

A `cd` that may not have run may leave the line where it was. Such a `cd`
is in one of these places:

- in a branch;
- after `&&` or `||`, or on the left of `||`;
- in a loop or a function body;
- in a pipeline stage of a POSIX shell or cmd;
- behind a wrapper.

It is not one in an `if true` body, nor in a PowerShell pipeline, whose
stages run in the line's own session. A `cd` on the right side of `&&` or
`||` runs only when the left let it. So the line may also be where that list
began. Each later `cd` moves every one of those folders on.

So these may run the file they wrote, and are `unknown`:

- `echo x > x.sh; false && cd s; bash x.sh`;
- `echo x > x.sh; [ -d s ] && cd s; bash x.sh`;
- `echo x > x.sh; cd a && cd s; bash x.sh`;
- `echo x > x.sh; cd a; false && cd s; bash ../x.sh`.

But `echo x > log.txt; test -d sub && cd sub; ./app` runs no file it wrote,
from any of them, and stays safe.

### Lists of `&&` and `||`

A list of `&&` stops at its first failing command. So it may only end where
it began, or where one of its `cd`s took the line. That is one folder more
than it has `cd`s. A command later in the same list runs only when every
`cd` before it did, so it is in one folder. The folders the list may have
stopped in count for the commands after the list. The list's own later
`cd`s do not move them on.

- `cd a && make > log && cd ../b && make > log && cd .. && ./run` stays
  safe.
- `echo x > log; cd a && cd b && cd c && cd d; ./app` stays safe.
- `echo x > x.sh; cd a && cd b && cd c && cd d; bash ../../x.sh` is
  `unknown`, since the list may have stopped after `cd b`.

An `||` lets its right side run where the list may have stopped. It lets a
command after it run where the left of it left the line. So from an `||`
on, those folders count for the rest of the list too.

A redirect on the last command of a list keeps it one list:

- `cd a && make > log && cd ../b` is still one list of `&&`;
- so is `cd a && make 2>&1 | tee log && cd ../b`, where only `make` is in
  the pipeline.

So this line stays safe:

```sh
cd a && make > log && cd ../b && make > log && cd ../c && make > log && cd ../d && make > log && cd .. && ./run
```

### Files written in more than one folder

A file may be written where the line may already be in more than one
folder, after a `cd` that may not have run. It is judged from each of them
(see "Where a line is"). But a later `cd` may bring the folders together
again. So the guard does not follow which file each folder holds. A later
run of a script of that file's name, in any folder, is `unknown`.

- `false && cd s; echo x > x.sh; cd /home/me/work/repo; bash x.sh` runs the
  file it wrote when `cd s` did not run.
- `false && cd s; echo x > x.sh; cd s; bash x.sh` does not, but is `unknown`
  all the same.
- `test -d build && cd build; make > build.log; ./app` runs no file of a
  name it wrote, and stays safe.

Past eight such folders the line may be anywhere. A run of a script by a
relative path is then `unknown`, once the line writes any file.

### A plain `cd` may fail

A plain `cd` may fail too, since a folder that is not there is an error.
POSIX shells, cmd and PowerShell run the next command where the line was.
PowerShell's `cd` error does not stop the line, whatever `-ErrorAction`
says, since a `try` or a `trap` may go on past it.

So a plain `cd` also leaves the line in every folder it may have been in
before it. That is `cd`, `pushd`, `Set-Location`, an `if true` body's, or
one before `&&`. Each folder is moved on by every later `cd`, and a run is
judged from each. So these may run the file they wrote, and are `unknown`:

- `echo x > x.sh; cd s; bash x.sh`;
- `echo x > x.bat & cd s & x.bat`;
- `'x' > x.ps1; Set-Location s; .\x.ps1`;
- `{ cd s; echo x; } > x.sh; bash x.sh`, since the group's redirect is
  opened before its `cd`.

A file written after such a `cd` is matched to a run by the same folder.
The run may be from where the walk has the line, or from where it stayed.
Each copy of the write is judged where it lands (see "Where a line is"). But
only a run from the folder it was written in can be it.

A command on the right side of the `&&` after the `cd` runs only when the
`cd` ran. So the folders it may have stayed in count only after the list,
or from an `||` on:

- `echo x > x.sh; cd s && bash x.sh` stays safe;
- `echo x > x.sh; cd s && make; bash x.sh` is `unknown`.

When the line writes no file, there is nothing to run where it stayed. So
`cd build; make; ./app` and `cd s; bash x.sh` stay safe.

A `cd` that only steps up (`cd ..`, `cd ../..`, cmd's `cd..`) goes back
through folders the shell came through. It is taken as run. So `cd sub;
echo x > x.sh; cd ..; ./x.sh` stays safe.

A chain of `cd`s into folders, each of which may have failed, may pass eight
folders. Then each file written so far counts as written in every folder,
by its name, as above. A run of a script of that name is `unknown`. A run of
another name stays safe: `echo x > log; cd a; cd b; cd c; cd d; cd e; cd f;
./app`.

### An `||` that ends the shell

An `||` whose right side ends the shell is the exception. In `cd s || exit`
the rest of the line runs only when the left side did not fail. So the `cd`
ran. So did every `cd` on the right of an `&&` before the `||`: `cd a && cd
b || exit`. After the list the line is only where the left side took it.
That holds for a run of a file, and for every other check: where paths are
placed, and where a redirect opens.

- `echo x > x.sh; cd s || exit; bash x.sh` stays safe.
- `cd a || exit; make > log; cd ../b || exit; make > log; cd ../c || exit;
  make > log; cd ../d || exit; ./build.sh` stays safe.
- `echo x > x.sh; cd s || exit; bash ../x.sh` is `unknown`.

The right side itself still runs where the failed `cd` left the line. So
`echo x > x.sh; cd s || { bash x.sh; exit; }` is `unknown`.

A right side ends the shell when it is the builtin `exit`, alone or last in
a `{ …; }` group. In cmd it is `exit` or `exit /b`, alone or last in a `( …
)` block, which runs in cmd itself. Nothing else ends it:

- `true`;
- `return`, which bash goes on past outside a function. Inside one, its `cd`
  is already one that may not have run.
- an `exit` with a redirect of its own, before or after its name: `<nofile
  exit`, `exit <<< x`, `exit 2> /dev/null`. The grammar puts the last on the
  whole list. Such an `exit` does not run when the redirect fails.
- an `exit` with more than one argument, or one that may expand to more
  (`exit 1 2`, `exit *`, `exit "$@"`), which zsh goes on past;
- an `exit` in a subshell, a pipeline or the background, which ends only
  that process;
- an `exit` after the line defines a function of that name, or uses
  `alias`, `enable` or `disable`;
- cmd's `exit /?`, or any argument with `/?` in it (`exit /b/?`), which
  prints its help;
- PowerShell's `exit`, which its grammar reads after `||` as a command.

Some left sides may succeed when their `cd` failed, so they are not taken as
one whose `cd` ran:

- one with a `!` anywhere in it: `! cd s || exit`, `{ ! cd s; } || exit`,
  `cd a && ! cd b || exit`;
- any left side once the line defines a function named `cd`, `chdir`,
  `pushd` or `popd` (`cd() { :; }; cd s || exit`). It may return 0 without
  moving the line.

An `||` before it in the same list still counts. So `true || cd s || exit;
bash x.sh` runs where the line began when `true` succeeds. So does a left
side that ends in `|| true`.

### The file run as the program

The file may be run as the program itself, not only handed to a shell. A
program named by a path (`./x.sh`, `x/run`, `/tmp/x`, `~/x.sh`) is that
file. So `echo 'rm -rf ~' > x.sh; ./x.sh` and `curl -o run URL; chmod +x
run; ./run` are `unknown`, with the same reason. That holds however the
program is wrapped (`sudo`, `env`, `nohup`, `xargs`, `find -exec`, `bash
-c`). It holds whenever it runs, as for a trap whose action runs `./x.sh`
before the line writes it.

A bare name (`x.sh`) is looked up in `PATH`, not in the folder, so it is not
the file. `./gradlew build` with nothing written first stays safe.

Windows differs:

- File names are not case sensitive.
- A name with no extension runs the file with `.bat`, `.cmd`, `.com` or
  `.exe`: `a` runs `a.bat`.
- PowerShell tries `.ps1` first: `.\a` runs `a.ps1`.
- cmd looks in the working folder first. So a bare name there is the file
  the line writes, when it names one. It is not judged when it cannot be
  placed: `dir` and `echo` are programs of cmd, not files.

### PowerShell scripts

PowerShell runs a script file by name too. So these are `unknown`, with the
same reason, when the line writes the file:

- `powershell` or `pwsh -File i.ps1`: also `-f`, `-fi`, `/File`,
  `-File:i.ps1`, after any other option. A name with no extension is the
  `.ps1` PowerShell tries first.
- the first word that is not a parameter: `pwsh i.ps1` runs it as a file;
- `Invoke-Command -FilePath i.ps1`, and `Start-Job` and `Start-ThreadJob`;
- `Invoke-Expression .\i.ps1`, of a string that is one word;
- `Import-Module .\i.psm1`;
- a script run by its path, dot-sourced or by `&`: `. .\i.ps1`, `&
  .\i.ps1`, `.\i.ps1`.

`powershell -File scripts\build.ps1` with nothing written first stays safe.
After `-WorkingDirectory` the file is read from a folder the line gives. So
it counts as only known when it runs: `unknown` once the line writes any
file. `pwsh -File i.ps1` from a POSIX shell is read the same way.

### PowerShell writes

A PowerShell write names its file by position, as well as by `-Path`,
`-LiteralPath` or `-FilePath`. These write a file:

- `Set-Content i.ps1 x`, `Add-Content`;
- `'x' | Out-File i.ps1`, `Tee-Object`;
- `New-Item i.ps1 -Value x`. With `-Name`, the file is the name inside the
  folder.
- the aliases of these;
- the destination of `Copy-Item a b` and `Move-Item a b`.

The destination of a copy or a move is read as follows:

- With none, it is the folder the line is in.
- A list is the sources, one position.
- With no path, it is what the stage before hands on: what `Get-Item`
  names, or, for what a listing finds, any file. So `Get-Item C:\x\e.ps1 |
  Copy-Item; .\e.ps1` is `unknown`.

Each is a write of that file. So `Set-Content i.ps1 x; .\i.ps1` is
`unknown`, as the `-Path` form is.

The parser hands a list of paths (`a.ps1,b.ps1`) over as separate words.
Those cannot be told from a file and its value. So every other operand the
guard can read counts as a file too: `Set-Content notes.txt x.ps1; .\x.ps1`
is `unknown`. Every operand counts too when a parameter may have taken the
first one, and the guard cannot tell whether it takes a value.

A write by a pattern (`Set-Content *.ps1 x`, `tee *.sh`) writes every file
it matches. A run of a file in the same folder whose name matches is
`unknown`. A run of one in another folder is not.

The work for each run is bounded. The guard reads up to eight distinct
patterns, each with a file name part of up to 64 bytes. The same pattern
again adds nothing. A line that writes by more patterns, or by a longer one,
writes any file, so every script it runs is `unknown`. So is the run of a
name longer than 255 bytes, when the line writes by any pattern.

A file named by something only known when it runs is a write the guard
cannot place. A write cmdlet's path or name may be one, first or later in a
list: `Set-Content $f x`, `Set-Content a.txt,$x y`, `New-Item -Path
a.txt,$x`. That writes any file, so every script the line runs is
`unknown`. The word after the first path is not told from the value. So
`Set-Content notes.txt $x; .\i.ps1` is `unknown` too. A value given by
`-Value` is not a path.

A `New-Item` of more than 64 paths and names together is read the same way.

## Listings, find, git config and in-place edits

- **A listing piped into a delete.** It hands on what it picks. `ls *.bak |
  xargs rm` and `Get-ChildItem *.log | Remove-Item` delete files in the
  workspace. A whole folder listed (`ls | xargs rm -rf`) is as much as the
  folder. A listed pattern is judged as the delete of that pattern is, `..`
  and all. So `ls -d src/*/../../.g* | xargs rm -rf` is risky.
- **`find`.** See below.
- **Git config that makes git run a command.** These are risky: `-c
  alias.x=!...`, `core.pager`, `core.sshCommand`, the same given through
  git's environment (`GIT_CONFIG_PARAMETERS`, `GIT_CONFIG_KEY_<n>`), and
  `git config` setting them. So are a `-c` value only known when it runs,
  `--config-env`, and a key or value of either only known when it runs. The
  exception is a key written out that git only records (see [Values only
  known when they run](unknown-values.md#values-only-known-when-they-run)).
  Reading them is fine.
- **A template of hooks.** `git clone` and `git init` may be given a
  template folder: `--template`, `GIT_TEMPLATE_DIR`, `-c init.templateDir`.
  Then git copies its hooks into the new repository, and runs them. So a folder
  outside the workspace, or one only known when it runs, is risky.
- **In-place edits.** `perl -pi -e` is an edit like `sed -i`, judged by the
  files it edits. That holds when its code is only substitutions that run
  nothing: `s/a/b/g`, `tr/.../.../`. An `/e` flag, `@{[...]}`, backticks or
  any other code make it risky.

### How `find` is read

**`find`.** Its expression is read as `find` reads it. Tests and actions are
joined side by side, or by `-a`, `-o` and `,`. They may stand under
`!`/`-not`, and inside brackets.

Each test is asked of four places below each folder searched. It answers
true, false or not known. The four places are:

- `.git` as a folder;
- `.git` as the file or link it is in a linked worktree (`git worktree add`)
  or a submodule's checkout, with nothing below it;
- an entry `.git` holds;
- an ordinary entry: a name and a path that no name or path pattern of the
  expression matches. A pattern that matches every one is the exception:
  `-name '*'`, `-path '*'`, and `-path './*'` below `.`.

An action is `-delete`, `-exec` and its kin, `-print` and its kin, or the
`-print` `find` adds to an expression with none. The `find` acts on the
whole folder it searches in these cases:

- an action may run on `.git` as a folder: `-name '*'`, `! -name '*.keep'`.
  `-name '*.log' -o -type f` reaches only `.git`'s files.
- an action may run on an ordinary entry;
- it has no test of a name or a path at all.

So what keeps only `.git` out deletes everything else. These delete the
whole workspace, as `rm -rf *` does:

- `find . -path ./.git -prune -o -exec rm -rf {} +`;
- `find . -type f -not -path '*/.git/*' -delete`;
- `find . -path ./.git -prune -o -print | xargs rm -rf`.

Otherwise `find` acts on files inside the folder. It acts on `.git` too when
an action may run on `.git` as a file (`find . -type f -name .git -delete`),
or on one of `.git`'s entries. A name search finds those at any depth:

- a `-name` that can match one of the names `.git` holds, as for a recursive
  listing in [Paths](paths.md#paths): `HEAD`, `config`, `index`, `objects`,
  `refs`, `packed-refs`, `main`, `*.pack`, `*.idx`, `??`, `H*`. For `-iname`
  it is compared without case (`-iname head`).
- a `-path` that can match a path below `.git` made of those names:
  `*/HEAD`, `./.git/*`, `*/refs/*`, but not `*/__pycache__/*` or `*/x`;
- a `-path` that spells the `.git` part of the path with plain characters,
  and goes on past it. That names a path inside `.git`, whatever follows:
  `./.git/x`, `*/.git/refs/heads/my-branch`.

So these delete the repository's history:

- `find . -name HEAD -delete`;
- `find . -name objects -exec rm -rf {} +`;
- `find . -name HEAD | xargs rm`.

These stay safe:

- `find . -name '*.pyc' -delete`;
- `find . -name node_modules -prune -exec rm -rf {} +`;
- `find src -name '*.o' -delete`, since `src` holds no `.git` of the
  workspace's.

`find`'s matching reads a backslash as making the next character itself:
`\HEAD` is `HEAD`.

A branch is reached by name only through the names core lists: `main`,
`master`, `origin`. The guard cannot know a repository's branches. So `find
. -name my-branch -delete`, which deletes `.git/refs/heads/my-branch` and
its reflog, is not seen.

#### What keeps `.git` out

A `-path` sure to be true of every path below `.git` keeps the actions
after it off `.git`'s entries: `-not -path '*/.git/*'`, `! -path
'./.git/*'`, `! -path '*.git*'`. A `-prune` sure to run on `.git` as a
folder keeps the search out of it: `-path ./.git -prune -o`, `-name .git
-prune -o`, `-type d -name .git -prune ,`.

A test is sure only when it is read exactly:

- A pattern with a bracket or a backslash is never sure.
- A `-path` is asked of each way the search may spell the path of `.git`.
  `find ./` gives `./.git` in GNU find, and `.//.git` in BSD and macOS find.
  So `find ./ -path ./.git -prune` is not sure to prune.

A `-prune` keeps nothing out of a search that goes depth first: `-depth`,
`-d`, or `-delete`, which turns it on. With `-delete`, GNU find refuses a
`-prune`, and BSD and macOS find descend into the pruned folder all the
same. So `find . -path ./.git -prune -o -name HEAD -delete` is a `delete`.
But `find . -path ./.git -prune -o -name HEAD -exec rm {} +` is safe.

#### What is not read

These expressions are taken to act on every folder they search, whole:

- one with an argument only known when it runs, where a test or an action
  stands;
- one with a word that may split into more when it runs: `-mtime $N`, which
  may hold `-o`, or a `;` that ends an `-exec`;
- one with a word that is no test, action, option or operator;
- a missing value, or a bracket left open;
- brackets nested more than 64 deep;
- more than 4 KiB of name patterns, or of path patterns;
- more work than 8 Mi steps for its path tests.

The work of the path tests is counted for each distinct folder searched,
each way it spells `.git`, and each path pattern. It is the pattern's length
times the names it is asked of (core's `path_reach_work`). The size of the
expression counts too, since it is walked again for each folder.

A test the guard does not read (`-regex`, `-size`, `-newer`, `-empty`,
`-quit`) is not known for any place. A primary it does not know may be an
action that hands on what it is run on: NetBSD's `-printx`.

The types and options are read so:

- `-type d` is true of `.git` as a folder, and false of it as a file.
- `-type f` and `-type l` are false of it as a folder, and may be true of it
  as a file.
- `-type b`, `c`, `p`, `s` and `D` are false of both.
- Options (`-maxdepth`, `-xdev`) are true.
- `-lname` is read as `-name`.
