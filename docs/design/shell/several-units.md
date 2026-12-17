# Reading more than one unit at a time

Part of [the shell guard's design](../shell.md).

Some risks only show when units are read together.

- **Links.** A link judges its target too. `ln ~/.zshrc z` is risky, since a
  later write to `z` lands on the startup file.

## A script a line writes and then runs

- **A script a line writes and then runs.** It is risky however it was
  written: a redirect, a download (`curl -o`, `curl -O`, `wget`), a copy,
  `tee`, or a database client on this machine (`.output`, `.once`, `\o`,
  `psql -o`, `mysql --tee` and every other file "A file it writes" under the
  database clients lists). `curl -fsSLo i.sh URL && sh i.sh` is `unknown`
  ("runs a script the same line writes"; `run_downloaded` is a download piped
  into a shell), and so is `sqlite3 x.db '.output run.sh' 'select 1'; sh
  run.sh`. The guard matches the two by the file they name (core's `key`).
  A client reads the same statements for this as its rule judges (its
  options, operands, a here-document, a stage before it). A folder it writes
  into (`EXPORT DATABASE 'DIR'`) holds files by names the line does not show,
  so any script in it may be one. One that moved (`\cd`, `.cd`) wrote its
  files in a folder the line does not say, so a script of the same name, run
  from any folder, may be one of them. A program a client runs (`.shell`,
  `\!`, a pager) and reads as a line of its own writes files the line
  writes, so `sqlite3 x.db '.shell echo x > run.sh'; sh run.sh` is `unknown`;
  each is read for this once more, on a budget as large as the one it is
  judged on, and one past it may write any file. Such a program runs after
  the files the line writes, the client's own and those its other programs
  write too: `sqlite3 x.db '.output run.sh' '.shell sh run.sh'` and `psql -c
  '\! echo x > run.sh' -c '\! sh run.sh'` are `unknown`.
  When the line writes a file (a device such as `/dev/null` does not count),
  a script whose path cannot be placed (after a `cd` to somewhere unknown, or
  `bash C:x` after a `cd`) is `unknown`, since it may be the one the line wrote.
  A line that writes nothing has no such script.
  A module node, `tsx` or `ts-node` loads before the script (`-r`,
  `--require`, `--import`, `--loader`, `--experimental-loader`, before the
  script) and one bun or deno loads (`--preload`, `-r`, `--require`,
  `--import`) runs as the script does: `echo x > s.js && node -r ./s.js
  main.js` is `unknown` as `node s.js` is. So does a library ruby's `-r` or
  perl's `-M` (`-m`) loads, looked up in each `-I` folder with its extension
  (`ruby -I . -r s` loads `./s.rb`, `perl -Ilib -MA::B` loads
  `lib/A/B.pm`; ruby also takes a path, `-r ./s`), and a file php's `-d
  auto_prepend_file=` or `auto_append_file=` names.
  A run is judged from every folder the line may be in when it runs: a `cd`
  that may not have run (in a branch, after `&&` or `||` or on the left of
  `||`, in a loop or a function body, in a pipeline stage of a POSIX shell or
  cmd, or behind a wrapper; not in an `if true` body, nor in a PowerShell
  pipeline, whose stages run in the line's own session) may leave the line
  where it was, and a `cd` on the right side of `&&` or `||` runs only when
  the left let it, so the line may also be where that list began. Each later
  `cd` moves every one of those folders on. So `echo x > x.sh; false && cd s;
  bash x.sh`, `echo x > x.sh; [ -d s ] && cd s; bash x.sh`, `echo x > x.sh; cd
  a && cd s; bash x.sh` and `echo x > x.sh; cd a; false && cd s; bash ../x.sh`
  may run the file they wrote and are `unknown`, while `echo x > log.txt; test
  -d sub && cd sub; ./app` runs no file it wrote from any of them and stays
  safe. A list of `&&` stops at its first failing command, so it may only end
  where it began or where one of its `cd`s took the line, one folder more
  than it has `cd`s, and a command later in the same list runs only when
  every `cd` before it did, so it is in one folder: the folders the list may
  have stopped in count for the commands after the list, and are not moved
  on by the list's own later `cd`s. `cd a && make > log && cd ../b && make >
  log && cd .. && ./run` and `echo x > log; cd a && cd b && cd c && cd d;
  ./app` stay safe, while `echo x > x.sh; cd a && cd b && cd c && cd d; bash
  ../../x.sh` (the list stopped after `cd b`) is `unknown`. An `||` lets its
  right side run where the list may have stopped, and lets a command after
  it run where the left of it left the line, so from an `||` on those
  folders count for the rest of the list too. A redirect on the last command
  of a list keeps it one list (`cd a && make > log && cd ../b` is still one
  list of `&&`, and so is `cd a && make 2>&1 | tee log && cd ../b`, where only
  `make` is in the pipeline), so `cd a && make > log && cd ../b && make > log
  && cd ../c && make > log && cd ../d && make > log && cd .. && ./run` stays
  safe. A file written where the line may already be in more than one folder
  (after a `cd` that may not have run) is judged from each of them (see "Where
  a line is"), but a later `cd` may bring the folders together again, so the
  guard does not follow which file each folder holds: a later run of a script
  of that file's name, in any folder, is `unknown`. `false && cd s; echo x >
  x.sh; cd /home/me/work/repo; bash x.sh` runs the file it wrote when `cd s`
  did not run; `false && cd s; echo x > x.sh; cd s; bash x.sh` does not, but
  is `unknown` all the same, while `test -d build && cd build; make >
  build.log; ./app` runs no file of a name it wrote and stays safe. Past
  eight such folders the line may be anywhere, and a run of a script by a
  relative path is `unknown` once the line writes any file.
  A plain `cd` may fail too: a folder that is not there is an error, and
  POSIX shells, cmd and PowerShell (whose `cd` error does not stop the line,
  whatever `-ErrorAction` says, since a `try` or a `trap` may go on past it)
  run the next command where the line was. So a plain `cd` (`cd`, `pushd`,
  `Set-Location`, an `if true` body's, one before `&&`) also leaves the line
  in every folder it may have been in before it, each moved on by every later
  `cd`, and a run is judged from each: `echo x > x.sh; cd s; bash x.sh`,
  `echo x > x.bat & cd s & x.bat`, `'x' > x.ps1; Set-Location s; .\x.ps1` and
  `{ cd s; echo x; } > x.sh; bash x.sh` (the group's redirect is opened
  before its `cd`) may run the file they wrote and are `unknown`. A file
  written after it is matched to a run from where the walk has the line, and
  from where it stayed, by the same folder: each copy of the write is judged
  where it lands (see "Where a line is"), but only a run from the folder it
  was written in can be it. A command on the right side of the `&&` after it
  runs only when it ran, so the folders it may have stayed in count only after
  the list (or from an `||` on): `echo x > x.sh; cd s && bash x.sh` stays
  safe, `echo x > x.sh; cd s && make; bash x.sh` is `unknown`. When the line
  writes no file there is nothing to run where it stayed, so `cd build; make;
  ./app` and `cd s; bash x.sh` stay safe, and a `cd` that only steps up
  (`cd ..`, `cd ../..`, cmd's `cd..`) goes back through folders the shell
  came through and is taken as run, so `cd sub; echo x > x.sh; cd ..; ./x.sh`
  stays safe. Past eight such folders (a chain of `cd`s into folders, each of
  which may have failed) each file written so far counts as written in every
  folder by its name, as above: a run of a script of that name is `unknown`,
  and one of another name (`echo x > log; cd a; cd b; cd c; cd d; cd e; cd f;
  ./app`) stays safe.
  An `||` whose right side ends the shell is the exception: in `cd s ||
  exit` the rest of the line runs only when the left side did not fail, so
  the `cd` ran, and so did every `cd` on the right of an `&&` before the
  `||` (`cd a && cd b || exit`). After the list the line is only where the
  left side took it, for a run of a file and for every other check (where
  paths are placed, where a redirect opens): `echo x > x.sh; cd s || exit;
  bash x.sh` and `cd a || exit; make > log; cd ../b || exit; make > log; cd
  ../c || exit; make > log; cd ../d || exit; ./build.sh` stay safe, while
  `echo x > x.sh; cd s || exit; bash ../x.sh` is `unknown`. The right side
  itself still runs where the failed `cd` left the line (`echo x > x.sh; cd
  s || { bash x.sh; exit; }` is `unknown`). A right side ends the shell when
  it is the builtin `exit`, alone or last in a `{ …; }` group (in cmd,
  `exit`, `exit /b`, alone or last in a `( … )` block, which runs in cmd
  itself). Nothing else does: `true`; `return`, which bash goes on past
  outside a function (inside one, its `cd` is already one that may not have
  run); an `exit` with a redirect of its own, before or after its name
  (`<nofile exit`, `exit <<< x`, `exit 2> /dev/null`: the grammar puts the
  last on the whole list), which does not run when the redirect fails; one
  with more than one argument, or one that may expand to more (`exit 1 2`,
  `exit *`, `exit "$@"`), which zsh goes on past; one in a subshell, a
  pipeline or the background, which ends only that process; one after the
  line defines a function of that name, or uses `alias`, `enable` or
  `disable`; cmd's `exit /?`, or any argument with `/?` in it (`exit /b/?`),
  which prints its help; and PowerShell's `exit`, which its grammar reads
  after `||` as a command. Nor is a left side that may succeed when its `cd`
  failed taken as one whose `cd` ran: one with a `!` anywhere in it (`! cd s
  || exit`, `{ ! cd s; } || exit`, `cd a && ! cd b || exit`), and any left
  side once the line defines a function named `cd`, `chdir`, `pushd` or
  `popd` (`cd() { :; }; cd s || exit`), which may return 0 without moving
  the line. An `||` before it in the same list still counts (`true || cd s
  || exit; bash x.sh` runs where the line began when `true` succeeds), and so
  does a left side that ends in `|| true`.
  The file may be run as the program itself, not only handed to a shell: a
  program named by a path (`./x.sh`, `x/run`, `/tmp/x`, `~/x.sh`) is that
  file, so `echo 'rm -rf ~' > x.sh; ./x.sh` and `curl -o run URL; chmod +x
  run; ./run` are `unknown` with the same reason, however the program is
  wrapped (`sudo`, `env`, `nohup`, `xargs`, `find -exec`, `bash -c`) or when it
  runs (a trap whose action runs `./x.sh` before the line writes it). A bare
  name (`x.sh`) is looked up in `PATH`, not in the folder, so it is not the
  file; `./gradlew build` with nothing written first stays safe. On Windows
  file names are not case sensitive and a name with no extension runs the file
  with `.bat`, `.cmd`, `.com` or `.exe` (`a` runs `a.bat`), and PowerShell
  tries `.ps1` first (`.\a` runs `a.ps1`); cmd looks in the
  working folder first, so a bare name there is the file the line writes when
  it names one (it is not judged when it cannot be placed: `dir` and `echo`
  are programs of cmd, not files).
  PowerShell runs a script file by name too, so these are `unknown` with the
  same reason when the line writes the file: `powershell` or `pwsh -File
  i.ps1` (`-f`, `-fi`, `/File`, `-File:i.ps1`, after any other option; a name
  with no extension is the `.ps1` PowerShell tries first), the first word that
  is not a parameter (`pwsh i.ps1` runs it as a file), `Invoke-Command
  -FilePath i.ps1` (`Start-Job` and `Start-ThreadJob` too), `Invoke-Expression
  .\i.ps1` of a string that is one word, `Import-Module .\i.psm1`, and a
  script run by its path, dot-sourced or by `&` (`. .\i.ps1`, `& .\i.ps1`,
  `.\i.ps1`). `powershell -File scripts\build.ps1` with nothing written
  first stays safe. After `-WorkingDirectory` the file is read from a folder
  the line gives, so it counts as only known when it runs: `unknown` once the
  line writes any file. `pwsh -File i.ps1` from a POSIX shell is read the same
  way.
  A PowerShell write names its file by position as well as by `-Path`,
  `-LiteralPath` or `-FilePath`: `Set-Content i.ps1 x`, `Add-Content`,
  `'x' | Out-File i.ps1`, `Tee-Object`, `New-Item i.ps1 -Value x` (with
  `-Name`, the name inside the folder), and the aliases, and the destination
  of `Copy-Item a b` and `Move-Item a b` (with none, the folder the line is
  in; a list is the sources, one position; with no path, what the stage
  before hands on: what `Get-Item` names, or, for what a listing finds, any
  file, so `Get-Item C:\x\e.ps1 | Copy-Item; .\e.ps1` is `unknown`). Each
  is a write of that file, so `Set-Content i.ps1 x; .\i.ps1` is `unknown` as
  the `-Path` form is. The
  parser hands a list of paths (`a.ps1,b.ps1`) over as separate words, which
  cannot be told from a file and its value, so every other operand the guard
  can read counts as a file too (`Set-Content notes.txt x.ps1; .\x.ps1` is
  `unknown`), and so does every operand when a parameter the guard cannot tell
  takes a value or not may have taken the first. A write by a pattern
  (`Set-Content *.ps1 x`, `tee *.sh`) writes every file it matches: a run of a
  file in the same folder whose name matches is `unknown`, one in another
  folder is not. The work for each run is bounded: the guard reads up to
  eight distinct patterns, each with a file name part of up to 64 bytes (the
  same pattern again adds nothing). A line that writes by more, or by a longer
  one, writes any file, so every script it runs is `unknown`; so is the run
  of a name longer than 255 bytes when the line writes by any pattern. A file
  named by something only known when it runs is a write the guard cannot
  place: a write cmdlet's path or name that is one (`Set-Content $f x`,
  `Set-Content a.txt,$x y`, `New-Item -Path a.txt,$x`), first or later in a
  list, writes any file, so every script the line runs is `unknown`. The
  word after the first path is not told from the value, so `Set-Content
  notes.txt $x; .\i.ps1` is `unknown` too; a value given by `-Value` is not a
  path. A `New-Item` of more than 64 paths and names together is read the
  same way.

## Listings, find, git config and in-place edits

- **A listing piped into a delete.** It hands on what it picks. `ls *.bak |
  xargs rm` and `Get-ChildItem *.log | Remove-Item` delete files in the
  workspace. A whole folder listed (`ls | xargs rm -rf`) is as much as the
  folder. A listed pattern is judged as the delete of that pattern is, `..`
  and all: `ls -d src/*/../../.g* | xargs rm -rf` is risky.
- **`find`.** Its expression is read as `find` reads it: tests and actions
  joined side by side or by `-a`, `-o` and `,`, under `!`/`-not` and inside
  brackets. Each test is asked of four places below each folder searched, and
  answers true, false or not known: `.git` as a folder; `.git` as the file or
  link it is in a linked worktree (`git worktree add`) or a submodule's
  checkout, with nothing below it; an entry `.git` holds; and an ordinary
  entry, a name and a path that no name or path pattern of the expression
  matches, unless the pattern matches every one (`-name '*'`, `-path '*'`,
  and `-path './*'` below `.`). `find` acts on the whole folder it searches
  when an action (`-delete`, `-exec` and its kin, `-print` and its kin, or the
  `-print` `find` adds to an expression with none) may run on `.git` as a
  folder (`-name '*'`, `! -name '*.keep'`; `-name '*.log' -o -type f` reaches
  only `.git`'s files) or on an ordinary entry, or when it has no test of a
  name or a path at all. So what keeps only `.git` out deletes everything
  else: `find . -path ./.git -prune -o -exec rm -rf {} +`, `find . -type f
  -not -path '*/.git/*' -delete` and `find . -path ./.git -prune -o -print |
  xargs rm -rf` delete the whole workspace, as `rm -rf *` does. Otherwise it
  acts on files inside the folder, and on `.git` too when an action may run
  on `.git` as a file (`find . -type f -name .git -delete`) or on one of
  `.git`'s entries, which a name search finds at any depth: a `-name` that
  can match one of the names `.git` holds (as for a recursive listing in
  [Paths](paths.md#paths): `HEAD`, `config`, `index`, `objects`, `refs`,
  `packed-refs`, `main`, `*.pack`, `*.idx`, `??`, `H*`), compared without case
  for `-iname` (`-iname head`), and a `-path` that can match a path below
  `.git` made of those names (`*/HEAD`, `./.git/*`, `*/refs/*`, but not
  `*/__pycache__/*` or `*/x`), or that spells the `.git` part of the path with
  plain characters and goes on past it, which names a path inside `.git`
  whatever follows (`./.git/x`, `*/.git/refs/heads/my-branch`). So `find .
  -name HEAD -delete`, `find . -name objects -exec rm -rf {} +` and `find .
  -name HEAD | xargs rm` delete the repository's history, and `find . -name
  '*.pyc' -delete`, `find . -name node_modules -prune -exec rm -rf {} +` and
  `find src -name '*.o' -delete` stay safe (`src` holds no `.git` of the
  workspace's). `find`'s matching reads a backslash as making the next
  character itself (`\HEAD` is `HEAD`). A branch is reached by name only
  through the names core lists (`main`, `master`, `origin`): the guard cannot
  know a repository's branches, so `find . -name my-branch -delete`, which
  deletes `.git/refs/heads/my-branch` and its reflog, is not seen.
  - **What keeps `.git` out.** A `-path` sure to be true of every path below
    `.git` (`-not -path '*/.git/*'`, `! -path './.git/*'`, `! -path '*.git*'`)
    keeps the actions after it off `.git`'s entries, and a `-prune` sure to
    run on `.git` as a folder (`-path ./.git -prune -o`, `-name .git -prune
    -o`, `-type d -name .git -prune ,`) keeps the search out of it. A test is
    sure only when it is read exactly: a pattern with a bracket or a
    backslash is never sure, and a `-path` is asked of each way the search
    may spell the path of `.git` (`find ./` gives `./.git` in GNU find and
    `.//.git` in BSD and macOS find), so `find ./ -path ./.git -prune` is not
    sure to prune. A `-prune` keeps nothing out of a search that goes depth
    first: `-depth`, `-d`, or `-delete`, which turns it on. With `-delete` GNU
    find refuses a `-prune`, and BSD and macOS find descend into the pruned
    folder all the same, so `find . -path ./.git -prune -o -name HEAD
    -delete` is a `delete` while `find . -path ./.git -prune -o -name HEAD
    -exec rm {} +` is safe.
  - **What is not read.** An expression with an argument only known when it
    runs where a test or an action stands, a word that may split into more
    when it runs (`-mtime $N`, which may hold `-o` or a `;` that ends an
    `-exec`), a word that is no test, action, option or operator, a missing
    value, a bracket left open, brackets nested more than 64 deep, more than
    4 KiB of name patterns or of path patterns, or more work than 8 Mi steps
    for its path tests (for each distinct folder searched, each way it spells
    `.git` and each path pattern, the pattern's length times the names it is
    asked of, core's `path_reach_work`, and the size of the expression, which
    is walked again for each folder) is taken to act on every folder it
    searches whole. A test the guard does not read (`-regex`, `-size`,
    `-newer`, `-empty`, `-quit`) is not known for any place, and a primary it
    does not know may be an action that hands on what it is run on (NetBSD's
    `-printx`). `-type d` is true of `.git` as a folder and false of it as a
    file; `-type f` and `-type l` are false of it as a folder and may be true
    of it as a file (`-type b`, `c`, `p`, `s` and `D` are false of both);
    options (`-maxdepth`, `-xdev`) are true. `-lname` is read as `-name`.
- **Git config that makes git run a command.** `-c alias.x=!...`,
  `core.pager`, `core.sshCommand`, the same given through git's
  environment (`GIT_CONFIG_PARAMETERS`, `GIT_CONFIG_KEY_<n>`), and `git
  config` setting them; a `-c` value only known when it runs,
  `--config-env`, and a key or value of either only known when it runs,
  unless the key is written out and is one git only records (see [Values
  only known when they run](unknown-values.md#values-only-known-when-they-run)). Reading
  them is fine.
- **A template of hooks.** `git clone` and `git init` given a template
  folder (`--template`, `GIT_TEMPLATE_DIR`, `-c init.templateDir`) outside
  the workspace, or one only known when it runs: git copies its hooks into
  the new repository, and runs them.
- **In-place edits.** `perl -pi -e` is an edit like `sed -i`, judged by the
  files it edits, when its code is only substitutions (`s/a/b/g`, `tr/.../.../`)
  that run nothing. An `/e` flag, `@{[...]}`, backticks or any other code make
  it risky.

