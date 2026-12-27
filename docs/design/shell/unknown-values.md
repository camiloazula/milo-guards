# Dynamic values

Part of [the shell guard's design](../shell.md).

This page covers values the line does not show: a `$VAR`, a `$(…)`, a
`%X%`. Such a value can hide an operand or an option, so a rule takes the
worst it may be. The page also lists what the guard cannot read at all,
which comes back risky.

## Read this first

This page is long: it is the reference for dynamic values.
Each row says whether a newcomer reads the section in the first hour, or keeps it as reference for a change that touches its subject.

| Section | What it holds | Read |
| --- | --- | --- |
| [What a value may hide](#what-a-value-may-hide) | How a rule takes the worst a value may be: the words and options it may make | First hour |
| [Values in git commands](#values-in-git-commands) | A dynamic git subcommand or setting | Reference |
| [Input the line shows](#input-the-line-shows) | The text a shell reads from the line, which is judged | Reference |
| [What the finding says](#what-the-finding-says) | The words of a finding that only such a value turns on | First hour |
| [What cannot be read is risky](#what-cannot-be-read-is-risky) | The characters, programs, scripts and PowerShell code the guard cannot read | Reference |

## What a value may hide

A dynamic value can hide an operand or an option the line
does not show. A rule takes the worst it may be:

### An output of `dd`

**An output of `dd`.** Each of these may name a disk:

- an `of=` whose value is dynamic: `of=$DISK`,
  `of="$DISK"`, `of=$(…)`, PowerShell's `of=$d`;
- an operand that is wholly dynamic: `dd if=a "$OUT"`;
- one that may split into words: `bs=$B`.

So each is `wipe_disk`, "writes over a disk or file only known when it
runs", as an unknown output of `cp` is `overwrite`. So are these:

- a known `of=` after a `cd` the guard cannot follow;
- one in another user's home directory (`of=~user/x`), which a system may
  keep anywhere.

An `of=` below a dynamic folder is read as a read of a key
is: `of=$X/.bashrc`, PowerShell's `of=$X\.bashrc`, cmd's `of=%X%\.bashrc`.
The folder may be the home directory, or one that holds it or sits below it.
So a key or a startup file that name picks there is `overwrite`, in the words
of that place, not `wipe_disk`. `dd of=$X/.ssh/authorized_keys`
`writes to your SSH keys`. When the caller protects `~/.ssh`, the words are the
caller's. Any other name below such a folder (`of=$X/out`) stays
`wipe_disk`, as does the folder alone (`of=$X`).

Every other write is read so too (`Checker::judge_if_write_in_home`). A redirect,
`tee`, `cp`, `sed -i`, and the cmdlets and cmd writers, name the key or
startup file they may write below such a folder:

- `echo key >> $X/.ssh/authorized_keys` `writes to your SSH keys`;
- `tee -a "$X/.bashrc"` `writes to a shell startup file`.

Any other name stays `writes to a file only known when it runs`.

`dd` is read in PowerShell and cmd for what it writes, as `tee` and `sed -i`
are. What it reads (`if=`) is read in a POSIX shell only, as `grep`, `head`
and `sed` are. Those shells' readers are their own programs (see [The
readers](effect.md#the-readers)).

`dd if=a of=out.bin`, `dd if=a of=/dev/null` and `dd bs="$B" if=a of=out.bin`
stay safe.

### Words a value splits into

**Words a value splits into.** A value may split into several words when it
runs (`may_split` in `arg/readers.rs`). These may split:

- in a POSIX shell, an expansion outside quotes (`$a`, `x$a`, `$(…)`, a
  backtick), and a quoted list (`"$@"`, `"${a[@]}"`, `"${!p@}"`);
- in PowerShell, a variable but `$env:`, a splat (`@a`), or a
  subexpression. These hand a program each item of an array as its own
  argument.
- in cmd, a `%X%` or `!X!`, quoted or not;
- what a pipeline hands a program: `xargs`.

cmd puts a variable in as text, before the program splits its own command
line with the C runtime's rules (see [Splitting](splitting.md#splitting)).
So a value that holds a `"` ends the quotes around it. With `F=x" --force "y`,
`git push "%F%" origin main` hands git `--force`.

A quoted expansion in a POSIX shell or PowerShell (`"$a"`, `"$(…)"`) and a
known value are one word.

Some commands remove what they handle: a delete, a move, or an archive that
removes what it packs. Among their operands, the value of an option that
splits is an operand too, a dynamic path:

- `tar -cf $A src --remove-files`, and
  `A='x.tar /etc'; tar -cf $A --remove-files`;
- `tar --exclude $E …`;
- `zip -b $T …`;
- `shred -n $N f`;
- `mv -S $X a b` and `mv -t $T a`.

`tar -cf "$A" src` stays safe.

### A word that starts as an option

One dynamic word is an option, whatever it holds, when the
text it is sure to start with is one. The function is `option_start` in
`arg/readers.rs`. That text may be:

- a `-` written before the expansion: `"-$F"`, `-"$F"`, `"--remove-$X"`. In
  cmd a `/` counts too.
- the value a default or an alternate writes out, which is the word when the
  variable is unset or empty: `"${X:---force}"`, `"${X:+--force}"`,
  `"--${M:-hard}"`;
- an ANSI-C or locale quote: `$'--force'`, `$"-f"`. The reader keeps it as dynamic. It is read here to its text, or to any option
  when an escape starts it.

Some commands read a word by where it stands:

- In find's expression, after the places it searches, every word is a test
  or an action, unless it is a test's value. So `find ~ -name x "$A"` may be
  `-delete`, while `find . -name "$p"` stays a search.
- A `git push` refspec that starts with `+` or `:` forces or deletes the
  branch, whatever follows: `git push origin "+$B"`, `":$B"`. It forces as
  `+main` does.
- A word that starts as an option is no member of an archive.
- `cp`, `install`, `mv` and `ln` read `--target-directory=$T`,
  `--target-directory="$T"`, and `-t` in a bundle (`-rt"$T"`), as a dynamic folder, as `-t $T` is.

### An option that destroys

**An option that destroys.** A rule may look for an option that destroys.
There an argument before `--` may be that option, and is taken as given
(`may_be_option` and `flagged` in `arg/readers.rs`). That holds for an
argument that may split into words, or that starts as that option
(`could_be` in `arg/readers.rs`). A short option is matched by `-` and a
bundle, and a long one by `--` and a prefix.

These are `git_remote`: `git push $F origin main` and `git push origin $BRANCH`.

These are `git_discard`:

- `git reset $X`, `git checkout $B`, `git clean $F`;
- `git switch $B`, `git branch $B`, `git tag $T`;
- the others git reads by their force or delete option.

`git gc $X` is `git_history`.

These are `destroy_resources`, with the option each may be:

| Command | Option it may be |
| --- | --- |
| `docker image prune $FLAGS` | `-a` |
| `docker swarm leave $F` | |
| `kube play $F` | `--down` |
| `docker compose down $F` | `-v` |
| `kubectl replace $F` and `apply $F` | `--force`, `--prune` |
| `oc adm prune $F` | `--confirm` |
| `terraform apply $TF_ARGS` | `-destroy`, also under terragrunt |
| `aws s3 sync … $F` | `--delete` |
| `gcloud storage rsync $SRC …` | |
| `gsutil rsync $F` | `-d` |
| `nomad job stop $F` | `-purge` |

These are `delete`: `rsync -a $F a/ ../b/` (`--delete`), `find ~ $F`
(`-delete`) and `robocopy a ..\b %F%` (`/MIR`).

`sed $F … ~/.bashrc` (`-i`) is an `overwrite` of `~/.bashrc`.

`tar`, `zip` and `7z` take one as `--remove-files`, `-m` and `-sdel`.
`7z a -p"$PASS" …` stays safe, since `-p` cannot be `-sdel`.

An option that keeps work (`--dry-run`, `git restore --staged`) is taken
only as written. `git branch` and `git tag` refuse a delete beside a
listing. So `git tag -l $P` and `git branch --list $P` stay safe.

`git push origin "$BRANCH"` and `terraform apply "$PLAN"` are one word each,
a value, and are judged as usual.

## Values in git commands

### A git subcommand

**A git subcommand.** git's first word after its own options names what it
does. So a dynamic one may be any subcommand, those that throw
work away among them: `clean -fdx`, `reset --hard`, `push --force`. These
are `unknown`, "runs a git command only known when it runs":

- `git $CMD`, `git "$CMD"`, `git -C repo $CMD`;
- `git "$@"`, `git $(cat cmd.txt)`;
- PowerShell's `git $cmd`, and cmd's `git %CMD%`.

`git status` stays safe. So does PowerShell's `git "$null" status`, whose
empty string git refuses as a subcommand.

A long option of git's own with its value joined to it is one of its
options, whatever the value holds. The subcommand comes after it. So
`git --git-dir="$D" status` and `git --work-tree="$W" status` stay safe, and
`git --git-dir="$D" clean -fdx` is a `git_discard`. An option whose name is
dynamic (`git --$o status`) may take the next word as its value.
So what comes after it is `unknown`.

### git config on the line

**git config.** Some settings give git a key whose value git runs:
`core.pager=!cmd`, `alias.status=!cmd`, `core.fsmonitor=…`. These may set
such a key:

- a dynamic `-c` value;
- any `--config-env` (`git --config-env core.pager=PAGER log`), whose value
  git takes from the environment.

So `git -c "$cfg" status`, `git -c "core.pager=$p" log` and
`git -c "pager.status=$p" status` are `unknown`, "gives git config only known
when
it runs".

It stays safe only where two things hold. The setting is one word when it
runs. And what is written of it names, before the `=`, a key whose value git
only records or shows:

- `user.name`, `user.email`;
- the `author.` and `committer.` name and email;
- any key of `color.` and `advice.`.

So `git -c "user.name=$NAME" commit` and
`git --config-env user.email=EMAIL commit` are safe.

A word that splits when it runs (`-c user.name=$NAME`, cmd's `%NAME%`) may
hand git more of its own options: `-c alias.st=!cmd st`. So it is `unknown`,
whatever key it starts with.

A PowerShell variable is read as one word, as PowerShell 7.3 and later hand
it to a native program. Windows PowerShell 5.1 passes arguments the legacy
way. There a value that holds a quote and a space can hand git more words.
The guard does not model that, here as everywhere.

git runs some of these values through a shell. Where the line shows one, it
is judged as a line of its own, and the finding that says `unknown` stays:

- an alias body, after its `!`;
- `core.pager`, `core.editor`, `core.fsmonitor` and `core.sshCommand`;
- `sequence.editor`, `diff.external` and `uploadpack.packObjectsHook`;
- a `credential.helper` that starts with `!`, or is an absolute path.

So `git -c core.pager='rm -rf ~' log` is `unknown` and `delete`.
The other keys name a program or a folder, not a command line: `core.askPass`,
`gpg.program` and `core.hooksPath`.
It is judged so for `git clone -c` too.

git appends its arguments to the alias it runs, so they are judged with it.
So `git -c alias.x='!rm -rf' x ~` deletes your home directory.

The command is judged from the folder the line is in.
When git is moved, that folder is not known: by `-C`, `--git-dir`, `--work-tree`,
`GIT_DIR` or `GIT_WORK_TREE`. So `git -C /tmp/r -c core.pager='rm -rf .' log`
deletes a path only known when it runs.

### git config from the environment

The same holds for config git takes from its environment. The line may set
it in front of git, with `env`, or for the rest of the line (`export`,
`$env:`, cmd's `set`). The variables are:

- `GIT_CONFIG_PARAMETERS`, the variable git hands its `-c` settings to the
  git it starts;
- the `GIT_CONFIG_KEY_<n>` and `GIT_CONFIG_VALUE_<n>` pairs below
  `GIT_CONFIG_COUNT`.

A known value is read as `-c` is. So
`GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=core.pager GIT_CONFIG_VALUE_0='rm -rf ~' git log`
is
`unknown`, "runs a command through git config". So is
`GIT_CONFIG_PARAMETERS="'core.pager=x'"`, read as git quotes it.

These are `unknown`, "gives git config only known when it runs":

- a `GIT_CONFIG_PARAMETERS` or a dynamic count:
  `GIT_CONFIG_PARAMETERS="$x" git status`;
- one git would not read;
- a dynamic key;
- a pair the line gives no key, since the environment may;
- a dynamic value, of a key not in the list above.

A count the line sets reads the pairs below it alone. With none, every pair
the line sets is read, since the count may be in the environment.

Each of these variables holds any value the line may have given it, back to
the newest it surely gives. A value in a branch, a subshell, after `||`, or
a command's own, does not hide the one before it, as for `GIT_SSH_COMMAND`.
Every count it may hold reads the pairs below it. Each pair is every key with
every value its two variables may hold. So this is `unknown`, as it is
without the branch:

```sh
export GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=core.pager GIT_CONFIG_VALUE_0='rm -rf ~'; if c; then GIT_CONFIG_COUNT=0; fi; git log
```

At most 64 values of a variable, and 64 pairs, are read one by one. More is dynamic config. A value the line surely gives hides those
before it. A harmless key stays so in every branch.

### Files of config git reads

The files of config git reads, and the folders it looks for them in, are
settings git takes from where the line points it. What is in them runs as
`-c` does: `core.fsmonitor`, `core.pager`, an alias that starts with `!`,
`core.hooksPath`. These variables point git there:

- `GIT_CONFIG_GLOBAL`, `GIT_CONFIG_SYSTEM`, `GIT_CONFIG`;
- `XDG_CONFIG_HOME`, `HOME`;
- on a Windows machine, `USERPROFILE`.

They count when set in front of git, with `env`, or for the rest of the
line, as the variables above are.

A value outside the workspace, or a dynamic one, makes the line
`unknown`, "takes git config from a file the guard does not read". Examples
are `GIT_CONFIG_GLOBAL=/tmp/x git status`, `HOME=/tmp/x git status` and
`HOME=$(mktemp -d) git init`. The same holds for `HOME=/tmp/x curl` for curl's
options file (see [What reads](secrets.md#what-reads)).

These values are the project's own, or the user's own config, and stay as
usual:

- an absolute value in the workspace, as a script there is;
- a value that is empty, or the null device:
  `GIT_CONFIG_GLOBAL=/dev/null git status` reads no config;
- the place git reads the user's own config from when it is not told
  (#483). The place is a `HOME` (`USERPROFILE`) set to the home directory itself:
  `HOME=~`, `HOME=$HOME`, `$env:HOME="$env:USERPROFILE"`, cmd's
  `set HOME=%USERPROFILE%`. It is also an `XDG_CONFIG_HOME` of `~/.config`, and
  a
  `GIT_CONFIG_GLOBAL` of `~/.gitconfig` or `~/.config/git/config`, by the
  path each lands on.
- the working folder when that is in the workspace, written in an assignment
  right in front of git or a `git-` program: `HOME=$PWD`,
  `GIT_CONFIG_GLOBAL=$PWD/gitconfig`, `HOME=$(pwd)`.

A `~` the shell leaves as it is is a folder of that name where git runs,
`./~`. Such a folder is relative, so it is `unknown`. Such a `~` is quoted or escaped
in a POSIX shell (`GIT_CONFIG_GLOBAL='~/.gitconfig'`). It is any `~` in cmd
and in a PowerShell string. It is one the walk does not see expanded, as in
a word `env` is given.

### `$PWD` in front of git

The shell that starts git expands `$PWD` to the folder the command runs in,
before git moves anywhere. So `HOME=$PWD git -C /tmp/x status` is the
workspace's. `$(pwd)` counts the same, with two conditions. The line defines
no function or alias named `pwd`, which may print any folder. And it defines
no function named `git`.

The `pwd` is asked where the value is judged, after the whole line. So one
defined after the assignment, run later by a function, a loop or a trap,
counts. So `f() { HOME=$(pwd) git status; }; pwd() { echo /tmp; }; f` is
`unknown`.

The walk keeps such a value as a template of the path, and what it was
written from (`unit::from_pwd`). The path is relative to the command's own
folder.

A `$PWD` written any other way is a relative value like any other, and dynamic. That covers three cases:

- one handed by `env`, `command` or `sudo`;
- one set for the commands after it (`export HOME=$PWD`, cmd's `set HOME=%CD%`);
- one in an inline `sh -c` or in PowerShell.

The folder it names is the one
where the word is expanded, not the one where git ends up. The line does not
show the folders in between:

- `cd /tmp; env -C /work/app HOME=$PWD git status`;
- `cd /tmp; HOME=$PWD bash -c 'cd /work/app && git status'`.

Such a value is `unknown`. Such an answer is a cautious answer where the folder is the
workspace's: `export HOME=$PWD; git status`.

Such a value is one more the variable may hold. A value the line gives after
it is another, not the same again. A dynamic value is not
added after another of the name, as the readers count every value. A
template of a folder is not one of those. So
`HOME=$PWD HOME=$(mktemp -d) git status` is `unknown`.

### Empty and relative values

An empty value is no file of config for `GIT_CONFIG_GLOBAL`,
`GIT_CONFIG_SYSTEM`, `GIT_CONFIG` and `XDG_CONFIG_HOME`. An empty
`XDG_CONFIG_HOME` falls back to `HOME`, which is judged by itself. But an
empty `HOME` is the root, where git reads `/.gitconfig`. So `HOME= git status`
is `unknown`. PowerShell and cmd remove a variable they set to
nothing, so there it is as it was.

A relative value is never a place of the workspace's. git moves before it
reads config, and reads the relative path from where it moved. The line
does not place that. git moves to one of these:

- the repository `-C`, `--git-dir`, `GIT_DIR` or `--work-tree` name;
- a repository an operand names: `git-upload-pack /tmp/evil`,
  `git fetch /tmp/evil`, `git clone file:///tmp/evil x`;
- the top folder of the work tree.

So `GIT_CONFIG_GLOBAL=gitconfig git -C sub status`, `HOME=. git status` and
`GIT_CONFIG_GLOBAL=gitconfig git upload-pack /tmp/evil` are `unknown`, as
`git -C ~/evil status` is. An absolute value is the same from anywhere.

The programs git is run as by a dashed name read the same config, and are
judged the same way: `git-upload-pack`, `git-receive-pack`,
`git-upload-archive`, any `git-*`.

Each program is judged against the values of those variables only. They are
found by a chain of them kept with the values, as the loaders Ruby reads and
the libraries a program loads are. So a line that sets one at every `git`
costs the same at each. No more than sixteen of them, the last given, are
judged. Past that, where the config is read from is dynamic, `unknown`.

A descriptor is not the null device:
`GIT_CONFIG_GLOBAL=/dev/fd/3 git status 3< ~/x`, `/dev/stdin`, `/dev/stderr`. It
holds what the line opened on it,
so it is `unknown`.

`HOME=/tmp/x npm test` keeps its usual answer. Only the programs that read
the variable for their own files are judged: git, curl, wget, aria2c and
cargo.

### Included config, repositories and git's own programs

Git may read code from three more places. Each is code the guard does not
read, when it is outside the workspace or dynamic.

- **Included config.** A `-c` setting of `include.path` or
  `includeIf.<condition>.path` makes git read the config of that file, as
  `GIT_CONFIG_GLOBAL` does. The section and the key are read in any case. It
  counts also through `GIT_CONFIG_PARAMETERS`, and through
  `GIT_CONFIG_COUNT` with its `GIT_CONFIG_KEY_<n>` and
  `GIT_CONFIG_VALUE_<n>`. It is judged as `GIT_CONFIG_GLOBAL` is, "takes git
  config from a file the guard does not read":
  `git -c include.path=/tmp/x status`. A path in the workspace is the project's
  own. A relative path is
  never the workspace's, and an empty one is none. A dynamic value is "gives git config only known when it runs", as for any key that is
  not harmless. `--config-env` is that for every key.
- **The repository git works in.** It is `unknown`, "takes git config from a
  repository the guard does not read", when outside the workspace or dynamic. It is named by these:
  - where the `-C` options move git to, each read from the one before. An
    empty one moves nothing.
  - the places `--git-dir`, `--work-tree`, `GIT_DIR` and `GIT_WORK_TREE`
    name. A relative one is read from where `-C` moved, as git reads it.

  Examples are `git -C /tmp/x status`, `GIT_DIR=/tmp/x/.git git status` and
  `git --work-tree=/tmp/x status`. `GIT_DIR=.git`, `git -C sub status`, and
  the value `$PWD` stands for, are the workspace's.
- **git's own programs.** `GIT_EXEC_PATH`, or `git --exec-path=DIR`, names
  the folder git runs its programs from. The value must be joined to the
  option: a bare `--exec-path` only prints it. Outside the workspace, or dynamic, it is `unknown`. The reason is "runs git programs from
  a folder the guard does not read", as for `GIT_EXEC_PATH=/tmp/x git fetch`. `fetch` starts
  `git-remote-https` and `git-upload-pack` from there. A relative path is
  never the workspace's, as for config. An empty one is git's own folder.

The folder `-C` moves to may also be next to the workspace folder the line
runs in, in the folder that holds it: `git -C ../other status` from
`/work/app`. Those are the repositories one works on beside each other,
which are the user's own. The place of that folder must be neither a
temporary folder, a home directory, nor a system folder. The folder that
holds them (`git -C .. status`) is not the user's own. Where the line is,
with none of these given, is not judged here.

The programs git is run as by a dashed name are judged against the
variables of these too.

### git config set on the line

`git config KEY VALUE` (and `git config set`) keeps a dynamic argument in its place.

- A dynamic key may be any key: `git config "$k" '!rm -rf ~'` is `unknown`,
  "sets git config only known when it runs". Alone it is
  read, unless it splits.
- A dynamic value is judged by its key. A key whose value git
  runs is `system_settings`, as its known form is: `git config core.pager "$p"`.
- An alias is `unknown`, unless its body is sure to start with a git
  command. So `git config alias.st "status $x"` stays safe.
- Any other key is read as `-c` is.

## Input the line shows

A shell may read its commands from its input, and the line may show them.
Examples are `echo 'rm -rf ~' | sh`, `sh <<< 'rm -rf ~'` and `bash <<EOF`.
The line has `run_input`, as for any input a shell runs.
The shown text is also judged as lines of its own, as the text of `sh -c` is.
So `echo 'rm -rf ~' | sh` is `run_input` and `delete`.
This only adds findings: nothing that is shown takes `run_input` away.

The shown text is what a here-document or here-string holds.
It is also what `echo` and `printf` pipe in, through a `cat` or a `tee`.
It is judged from the folder the line is in, after a `cd` too.
A dynamic part of it stays dynamic (`echo "rm -rf $d" | sh`).

Some text is not judged, and the line has `run_input` alone:

- it is read by cmd or PowerShell (`… | pwsh -Command -`), or it stands in a cmd or PowerShell line;
- it is piped from an `echo` or `printf` the line defines, or runs by another path (`./echo`);
- it runs in a container or on another machine that a database client runs in, but for [what `ssh` deletes there](databases.md#a-delete-ssh-runs-on-another-machine);
- it is past what is read of one line.

A download piped into a shell stays `run_downloaded`.

## What the finding says

A finding that only such an option turns on says what the program may do,
not that it does it:

- `git tag $TAG` is `git_discard`, "may delete a tag with an option only
  known when it runs".
- `terraform apply $PLAN` "may destroy the infrastructure a configuration
  manages with an option only known when it runs".

Where the option is written out, the reason is the usual one.
`docker system prune $F` says what it does without `--volumes`, which it
surely does.

For `effect`, such a finding is not a change but a line not understood.
So `find $dir -name '*.rs'` and `git tag $TAG` are `Unknown`, as a line the
guard cannot read is.

For an option that may change a machine setting, see [Machine settings on macOS and
Linux](machine-settings.md#machine-settings-on-macos-and-linux).

A value the reader cannot place as a word at all is still judged where it
stands. `rm $n` deletes a dynamic path. And `cp a $n` and
`tee $n` write one.

PowerShell puts a variable's value in a bare word in argument mode, as in a
double-quoted string. So the reader takes a bare word that holds `$name`,
`${…}` or `$(…)` as dynamic. The word is not dynamic after a backtick,
nor inside single quotes. So `dd if=/dev/zero of=$d` is `wipe_disk`, `rm -r x$d`
a `delete`, and `cp a x$d` an `overwrite`.

A bare word that starts with a variable and goes on with a path
(`$HOME\notes.txt`) is read as the double-quoted string it is. Where it is an
argument, it is no finding of its own (see the paths below). The other bare
word it spells out is an option whose attached value is a variable and a
path: `--post-file=$HOME\.ssh\id_rsa` (see the paths below).

PowerShell ends a bare word at a comma that is not quoted, escaped or inside
an expansion. It hands each item to a native program as an argument of its
own. The grammar splits such a word itself (`.env,x`). But it keeps a
parameter word whole (`--post-file=.env,x`), so the reader splits it, and
reads each item as a bare word. So `wget.exe --post-file=.env,x` posts
`.env`.

## What cannot be read is risky

A line is never safe because the guard gave up on it.
The cases below come back risky.

### Characters and POSIX text that cannot be read

#### A NUL character

A line that holds a NUL (U+0000) is `unreadable` in every shell.
The reason is "holds a NUL character".
No program can be handed a NUL in an argument.
A shell fed the line by its input drops it, so the line runs as no reading of it says.

A grammar's scanner reads a NUL as the end of its input.
So the grammar is handed a space in its place where the NUL stands next to a space or an operator.
Inside a word it is handed a `,`.
What the line does past the NUL is still found, as the shell finds it with the NUL dropped.

#### Spaces and letters past ASCII

This rule covers POSIX text: the line, a script it runs, and the string a shell's `-c` is given.
Such text is `unknown` in two cases:

- it holds a space or a blank that some C library reads as one, where a grammar's scanner may ask;
- it holds a character past ASCII in the name of an assignment.

The reason is "holds a character that some systems read as a space or a letter".

Why: the bash grammar's scanner asks `iswspace`, `iswalpha`, `iswalnum` and `iswdigit`.
The C libraries disagree past ASCII:

| Library | Classes past ASCII |
| --- | --- |
| glibc's and Apple's C locale | no other character |
| musl's | Unicode's, by its own table |
| Microsoft's | Unicode's, by its own table, and a character past U+FFFF by its low 16 bits |

So the same line could be read one way on one host and another way on the next.

So the grammar is handed none of these characters.
Each character past ASCII is written as `_` once for each byte it has.
The `_` is a name's character to every scanner, the way the grammar's own lexer reads it in a word.
There is one exception: right after the letters, digits and `_` of a `$NAME`.
There a shell ends the name at a character past ASCII.
So the grammar is handed a character of the same length that is no name's character.
The character is U+00A1, U+2020 or U+1F600, which no library classes as a space, a letter or a digit.
The words are still read from the text as written, so a target never shows what the grammar was handed.
A letter, a file name, a word of another script or an emoji is therefore read as its ASCII twin is.
The line gets its answer.

What is `unknown` is a fixed table of Unicode's properties, which are the same on every host:

- Unicode's white space past ASCII: U+0085, U+00A0, U+1680, U+2000 to U+200A, U+2028, U+2029, U+202F, U+205F, U+3000;
- U+180E, U+200B to U+200D, U+2060 and U+FEFF;
- a character past U+FFFF whose low 16 bits are one of them or an ASCII white space (U+10009 to U+1000D, U+1001C to U+1001F, U+10020);
- the ASCII controls U+001C to U+001F themselves.

These count only where a scanner may ask:

- outside quotes, comments and escapes;
- inside `$( … )`, a backtick, `$(( … ))` and `${ … }`, wherever they stand, in double quotes and an unquoted here-document's body too;
- in the text of double quotes and of such a body right after a bare `$`. The grammar reads a space there as the end of the `$`, and the word after it as its name;
- where a line of any here-document's body starts, after its white space.

They do not count in a run of text: where it starts, goes on (after the quote, an escape or a line break) or follows an expansion.
There the character is text in every shell.
The grammar is handed `_` there, or a character that is no name's where a name ends.
So its reading is the shell's on every host ([#400](https://github.com/camiloazula/milo-guards/issues/400)).
They do not count inside single quotes, a `$'…'`, a comment or a run of text in double quotes either.

#### Letters past ASCII where a command's name may stand

Any character past ASCII in a word before its first `=` counts too.
That holds where a command's name or a prefix assignment may stand:

- at the start of the text;
- after `;`, `&`, `|`, `(` or a line break;
- after a substitution or a prefix assignment;
- after a keyword such as `if`, `then` and `do`.

The reason: zsh reads such a word as an assignment where bash runs it as a command.

#### Here-document delimiters past ASCII

A here-document whose delimiter holds a character past ASCII, quoted or not, is `unreadable`.
The reason is "cannot be read in full".
The grammar is handed the same word for every character of a length.
So two delimiters that differ only there would end each other's body.
A command after the first would then be read as text.

The line is still read, with a blank written as a space.
The space is where a library that reads it so ends the delimiter at it.
What the line does beside such a here-document is found with that finding, never alone.

#### Shifts that look like here-documents

A `<<` is a shift, and starts no here-document, in these places:

- inside `$(( … ))` or `(( … ))`;
- inside a subscript (`a[1<<2]`, `${a[1<<2]}`, `$[1<<2]`);
- inside a group in one of these.

The lines after it are code.

The text is read once for this, with a stack and no recursion.
So its cost grows with its length however its quotes, substitutions and here-documents nest.
A script in it is read the same way at its own level.
What the line does beside it is found.

#### PowerShell, cmd and Python

PowerShell's own reading writes the other spaces as an ASCII one before the grammar sees them.
Its scanner asks only whether a character is a space.
So there only a character past U+FFFF whose low 16 bits Microsoft's table classes as a space counts.
It is handed to the grammar as U+20041, which no library classes as a space.
It is read as PowerShell reads it, a letter.

The cmd and Python grammars ask the library nothing.
The code reader does not read JavaScript that holds such a character where its scanner may ask (see [Code](../code.md#the-budget)).

The test `tests/host_classes.rs` holds every character of a class to one answer.

#### Control characters a terminal acts on

A POSIX line that holds a control character a terminal acts on is `unreadable`.
The reason is "holds a control character a terminal acts on".
These characters count:

- every C0 control character (U+0001 to U+001F) but a tab and a line feed;
- a carriage return, unless a line feed follows it;
- DEL (U+007F).

They count anywhere in the line, quoted or not, since a terminal reads the line before the shell does.
Typed into a terminal, they act like this:

| Character | What a terminal does |
| --- | --- |
| `\x15` | drops what came before it on the line |
| `\x08` and DEL | erase |
| `\x17` | erases a word |
| `\x03` and `\x1a` | stop the command |
| `\x04` | ends the input |
| `\x16` | quotes the next character |
| a lone `\r` | ends the line |
| `\x1b` | starts the keys an editing shell reads |

Only the caller's line is read so.
A script the line hands a shell is not typed.
PowerShell and cmd lines are read as they are; a lone `\r` there is already unreadable.

### Dynamic programs and scripts

- A dynamic program or script: `$CMD`, `eval "$x"`, `trap "$x" EXIT`, `iex $s`, `-EncodedCommand`.
  A substitution that only prints the program's name is judged as that program too.
  So `$(echo rm) -rf ~` and `"$(echo rm)" -rf ~` are `unknown` and `delete`.
  The substitution is the whole program word, with one `echo` or `printf` of known words.
- Code handed to an interpreter that is not read:
  - PHP and Lua. Ruby and Perl are read, but not after an option that loads other code (see [Inline code](inline-code.md#inline-code)).
  - The templates of `erb`.
  - Code for xonsh, a shell whose language is Python and its own (`xonsh -c 'rm -rf ~'`, `echo … | xonsh`). See the xonsh notes below.
  - Any code piped into an interpreter, or read from a file it is redirected from.
  - Code from a here-document after an option that took the next word (`perl -I lib <<'PL'`).
- A dynamic script (`python3 $F`, `node <(…)`).
- A module that runs what it is given (`python3 -m timeit CODE`).
- `NODE_OPTIONS` that load a module in front of a program (see [Inline code](inline-code.md#inline-code)).

Some of these are `run_downloaded` instead: a process substitution that downloads, run as a script, and a script deno fetches from the network.

Notes on xonsh:

- A script file xonsh is given (`xonsh build.xsh`) is the workspace's own, as `python3 x.py` is.
- Its `-D`, `--shell-type` and `-st` take a value.
- Its `--rc` takes every word after it that is not an option.
- It reads options as Python's `argparse` does, by a shorter start of their names too.
- So `xonsh --rc a.xsh build.xsh` has no script and reads its input.
- `xonsh -V` prints.

Python, JavaScript, Ruby and Perl given inline are read, and what they do is judged.
The interpreters are given code by `python3 -c`, `node -e`, `bun -e`, `deno eval`, `ruby -e` and `perl -e`.
But a line is safe only for code read whole:

- written whole on the line;
- with no option or environment around the interpreter;
- made of plain statements and calls on a short list.

Any other code is `unknown`, `runs code the guard does not read fully`.
It is worse only if it is found to do something worse (see [Inline code](inline-code.md#inline-code)).

### PowerShell code that cannot be read

#### .NET calls

A .NET call that deletes, writes or starts a program is risky.

#### Command names set at run time

A PowerShell command is risky when the line sets its name to something dynamic:

- an alias to a command not written out (`Set-Alias x $t; x`);
- a function whose body is not a block written out (`$function:f = $b; f`);
- an alias whose name is not written out (`Set-Alias $n Remove-Item`);
- a name that a script the line runs sets after a command of that name was judged (see [Aliases and functions a PowerShell line sets](run-later.md#aliases-and-functions-a-powershell-line-sets)).

#### Dynamic code

Dynamic PowerShell code is risky.
The first case is a script block not written out where a cmdlet takes it:

- `Invoke-Command $b` and `-ScriptBlock $b`;
- `Start-Job`, `Start-ThreadJob` and `Register-ScheduledJob`;
- `Set-PSBreakpoint -Action`;
- `-Process`/`-Begin`/`-End`/`-RemainingScripts` and the first block of `ForEach-Object`;
- `Where-Object -FilterScript`;
- `New-Module` (also `nmo`);
- `Measure-Command`;
- `Trace-Command -Expression`.

The second case is a hook set on `$ExecutionContext.InvokeCommand`.
That holds by assignment or by its `set_` method, `LocationChangedAction` among them.

The third case is code built from text.
Such code is built by `[scriptblock]::Create(…)`, `NewScriptBlock`, `InvokeScript` and `ExpandString`, whose `$( )` subexpressions run.

A block written out is read where it stands.
So is a string written out as the text of the code.
A method name quoted (`.'InvokeScript'(…)`) is the same method.

#### Methods and members named at run time

A method called by a dynamic name may be any method.
Examples are `.$m('…')`, `.($m)('…')` and `."Invoke$x"('…')`.
It may be `InvokeScript` or `Delete`, so it is risky.
A property read (`$row.$col`) has no call, and is not risky.

Some members of the session may be a hook or a method that runs code:

- a member named only when it runs;
- a member reached by a way the guard cannot name. Such a way is its `psobject`, `psbase`, `psadapted` or `psextended`, an item by index, or the result of a call.

A call of such a member, or an assignment to one, is `unknown` in two cases.
The first is when it comes after a member that leads to the session (`InvokeCommand`, `SessionState`, `SessionStateProxy`).
That holds whatever the chain starts at:

- `$Host.Runspace.SessionStateProxy.InvokeCommand.$h = $b`;
- `$PSCmdlet.SessionState.InvokeCommand.$h = $b`;
- `$ExecutionContext.InvokeCommand.psobject.Properties['CommandNotFoundAction'].Value = $b`.

The second is anywhere in a chain that starts at one of these:

- `$ExecutionContext`;
- `(Get-Variable ExecutionContext)`;
- a variable the line sets to something that may reach the session. Examples are `$ec = (Get-Variable ExecutionContext).Value; $ec.$m.$h = $b` and `$ic = $ExecutionContext.InvokeCommand; $ic.$h = $b`. A variable set from such a variable counts too (`$a = $ic`).

A value may reach the session when it names `$ExecutionContext`, one of those members, or `Get-Variable`.
Each variable a value names is followed to the ones set from it once.

#### Hooks named as text

A hook can be named as text, as an item or an argument of a call in a chain.
Examples:

- `$x.psobject.Properties['CommandNotFoundAction'].Value = $b`;
- `$x.GetType().GetProperty('PreCommandLookupAction').SetValue($x, $b)`.

The member is the hook on any object.
It is `unknown` unless its block is written out, which then runs later.

#### Create, Invoke and downloads

A `::Create` on a dynamic type may be `[scriptblock]::Create`, and is read as it is.
Examples are `$t::Create(…)` and `([type]'scriptblock')::Create(…)`.

Code built or run from text with a download in its arguments is also `run_downloaded`.
Examples are `[scriptblock]::Create((iwr …))` and `InvokeScript((irm …))`.

`BeginInvoke` and `InvokeAsync`, like `Invoke`, run what a `[powershell]` instance's `AddScript` or `AddCommand` gave it, or a delegate.
So they are `unknown` on any object.

#### Where-Object and Trace-Command

`Where-Object Name -eq x` takes a word first as the property of the comparison.
So only another first argument that is not a block written out is risky (`? $b`, `Where-Object $prop -eq 1`).
The same holds for the second argument of `Trace-Command` (`Trace-Command Name $b`) and its `-Command`.

#### ForEach-Object with a member name

`ForEach-Object Name` takes a member name, not a block.
What follows it is the member's arguments, so `$list | % Add $item` is safe.
But a member name is judged as the call written out is.
These are risky:

- a method that is risky as `.Invoke()` and `.Delete()` are (`% Invoke`, `-MemberName Delete`);
- `InvokeScript`, `NewScriptBlock` and `ExpandString`. Their text is read when written out, by position or after `-ArgumentList`;
- a hook set by `set_`, or by its property given an argument.

#### Start-Job and splats

`Start-Job` takes `-InitializationScript` by position after the block.
So `Start-Job { … } $init` is risky.
A named `-InitializationScript` on `Start-ThreadJob` or `Register-ScheduledJob` does not make a block given by position safe.

A splat (`@p`) on these cmdlets may hold a block.
So it is risky, unless the cmdlet runs one block only and one is written out.

Some arguments stay with the parameter before them:

- a comma list (`-ArgumentList $x, $y`);
- the argument after a parameter written with a colon (`-Confirm:$false`);
- the argument after a common parameter (`-ErrorAction Stop`) or `-Args`.

#### More cmdlets that take blocks

The same rules hold for these:

- `Register-ArgumentCompleter -ScriptBlock`;
- `Set-PSReadLineKeyHandler -ScriptBlock`, also the second argument by position, after the key;
- `Use-Transaction -TransactedScript`, also by position;
- `.Where(…)` and `.ForEach(…)`, whose argument may be a block.

A dynamic script file is `unknown` too.
Such a file is `-FilePath $f`, and also `-LiteralPath` on `Start-Job`.
It counts when given to `Invoke-Command`, `Start-Job`, `Start-ThreadJob` or `Register-ScheduledJob`.

#### Cmdlets given no block

One of these cmdlets may be given nothing in a block's place:

- no block;
- no argument by position;
- no splat;
- nothing that stands in for a block. The thing that stands in is `-FilePath`, `-DefinitionName` and `-DefinitionPath` on `Start-Job`, `-MemberName`, `Where-Object -Property`, and `Set-PSReadLineKeyHandler -Function`.

Then it takes its block from `$PSDefaultParameterValues`, set anywhere in the session, or fails.
So `Invoke-Command`, `Start-Job -Name x` and `Get-ChildItem | Where-Object` are `unknown`.
So a block set as a default on an earlier line is not run unseen.
That holds for a later `Set-Location ~; Invoke-Command` too.
`Set-PSBreakpoint` runs without an action, so it is not `unknown`.

### PowerShell properties, members and defaults

#### Properties that may be script blocks

A PowerShell property may be a dynamic script block.
These cmdlets take a property that may be a block:

- `Sort-Object`, `Group-Object`, `Select-Object`, `Measure-Object`, `ConvertTo-Html`, `Join-String` and the `Format-` cmdlets. They take it as `-Property` and first by position. The `Format-` cmdlets also take `-GroupBy`;
- `Compare-Object` (also `compare` and `diff`), by name only.

The property may be a block or a calculated property.
A calculated property is a table with a block (`@{n='x';e={ … }}`).
The cmdlets run it on each item.

An argument by position after the first and its list is another parameter's value, never a block.
Examples are the separator of `Join-String` and the head of `ConvertTo-Html`.
A word the grammar reads with its comma (`Name, @{e=$b}`) is a list with what follows it.

These values are read:

- a name, text or a number;
- a block written out;
- a list or table of them;
- `$true`, `$false` and `$null`.

Examples are `Sort-Object Length` and `Select-Object Name, @{e={ $_.Length }}`.
Any other value is `unknown`, and so is a splat.
Examples are `Sort-Object $b`, `Select-Object @{n='x';e=$b}` and `(Get-Prop)`.
A table is read at most 16 deep.

#### Script members

A PowerShell script member may be dynamic.
`Add-Member` and `Update-TypeData` add a member.
For a `ScriptMethod` or a `ScriptProperty`, its value runs as a block whenever the member is used.

The value is a `-Value` or `-SecondValue`.
For `Add-Member` it can also come by position, after the type and the name.
A value that is not a block written out is `unknown`, with two exceptions.

The first is a member type written out as one that runs no script:

- `NoteProperty`, `AliasProperty`, `CodeProperty`, `CodeMethod`;
- `PropertySet`, `MemberSet`, `Property`, `Method`.

The second is `Add-Member` given `-NotePropertyName`, `-NotePropertyValue` or `-NotePropertyMembers`.

These are `unknown` as well, since they may hold script members:

- a dynamic type;
- a splat;
- `Update-TypeData -TypeData`.

#### Type and format files

`Update-TypeData` and `Update-FormatData` may be given a type or format file.
They load its script members and blocks.
Those run whenever an object of the type is used or formatted.

A file can be given in these ways:

- `-AppendPath` or `-PrependPath`, by any prefix;
- `-Path` and `-PSPath`, the aliases of `-AppendPath`, whole;
- first by position, also after a switch such as `-Force`;
- a default parameter value that gives one (below).

The guard does not read the file, so the cmdlet is `unknown`.
The reason is `loads a type or format file whose scripts run later`.
A splat, which may give a file, is `unknown` too.

Without a file, these cmdlets load again the files the session already has (`Update-TypeData` alone).
Or they add the members the line writes out (above).
They stay as those are judged.

#### Replacements and split delimiters

A PowerShell replacement may be a script block.
Since PowerShell 6, `-replace` (also `-ireplace` and `-creplace`) runs a block given as the replacement for each match.
These are `unknown`:

- a replacement that is not text, a number or a block written out (`'a' -replace 'a', $b`);
- a right side that is not a list written out (`-replace $pair`), which may hold a pattern and a block.

`-split` (also `-isplit` and `-csplit`) takes a block as its delimiter, first in its list.
It runs the block for each character.
A delimiter or another value of the list that is not text, a number or a block written out is `unknown`.
Examples are `'a' -split $b` and `'a,b' -split $b, 2`.
`$env:PATH -split ';'` is safe.

#### Default values that may be blocks

A PowerShell default parameter value may be a dynamic script block.
An entry of `$PSDefaultParameterValues` set to one is `unknown`, as the cmdlet it names runs it.
These set one:

- `$PSDefaultParameterValues['Invoke-Command:ScriptBlock'] = $b`;
- the whole table set to a table with one;
- `.Add(key, $b)` and `.set_Item(key, $b)`.

The exception is a key written out that names, with no wildcard, a parameter that never takes a block.
Examples are `'*:Encoding'`, `'Out-File:Width'`, a common parameter, and a few more that `powershell/blocks.rs` lists.

#### Default values of any kind

A PowerShell default parameter value of any kind is a parameter of each cmdlet its key matches.
`powershell/defaults.rs` reads them once for the whole line.
That holds wherever on the line the value is set, since a command before it may run after it.

A key written out is `Cmdlet:Parameter`.
It gives each cmdlet whose name its cmdlet part matches the parameter by name.
An alias is read as its cmdlet.
The match uses PowerShell's wildcards, in any case.
The value comes after the command's own arguments (`-Path:` and `~`), as if the line wrote it.
That holds unless the command names that parameter itself.
It happens before any rule reads the command, the rules for script blocks and type files among them.
Examples:

| Line | What it does |
| --- | --- |
| `$PSDefaultParameterValues['Remove-Item:Path'] = '~'; Remove-Item -Recurse` | deletes the home directory |
| `'Remove-Item:Path' = $p` | deletes a dynamic path |
| `'Update-TypeData:AppendPath' = 'x.ps1xml'` | loads a type file |
| `$PSDefaultParameterValues['Get-ChildItem:Force'] = $true; Get-ChildItem` | stays safe |

A value written out as text is that text.
A block written out is a block, read where it is set.
Any other value is dynamic.
That covers a variable, `$true` and an expression, whose result PowerShell takes as the value.
A dynamic key, or one whose parameter part holds a wildcard, gives the value by position instead.

The defaults are the session's:

- Text that `Invoke-Expression` runs takes the ones set before it, and may set more for what follows. So `$PSDefaultParameterValues['Remove-Item:Path'] = '~'; iex 'Remove-Item -Recurse'` deletes the home directory.
- The text a new process runs (`powershell -c '…'`) starts with none.
- A block written out, a job's among them, is read where it stands, with the line's.

#### Defaults the guard does not read

A line may set defaults the guard does not read.
Then every cmdlet gets a dynamic argument, so its paths are dynamic.
These set defaults the guard does not read:

- the whole table set to a dynamic value;
- a dynamic method;
- the variable reached any other way (`$d = $PSDefaultParameterValues`);
- more than 16 entries;
- the variable got, set or made by its name.

The variable is got, set or made by its name in these ways:

- `Get-Variable`, `Set-Variable` and `New-Variable` (by name or alias) given its name;
- the same given a wildcard that matches it (`Get-Variable PSDefaultP* -ValueOnly`);
- the same given a dynamic name (`Set-Variable -Name ('PSDefault' + 'ParameterValues')`, `-Name $n`);
- `Get-Variable` given no name, which gets every variable;
- any cmdlet given a path on the `Variable:` drive that may name it, the drive itself among them (`Get-Item Variable:PSDefaultP*`, `New-Item -Path Variable: -Name …`);
- a plain name that may name it after the line went to the drive (`cd Variable:`);
- `-OutVariable` and `-PipelineVariable` naming it;
- a method given its name as text (`$ExecutionContext.SessionState.PSVariable.Set('PSDefaultParameterValues', …)`).

Some uses set nothing:

- A cmdlet that only gets, alone as a statement of the line, prints what it gets. Examples are `Get-Variable PSDefaultParameterValues` and `Get-ChildItem Variable:`.
- Text that only says the name (`Write-Host 'PSDefaultParameterValues'`) is no use of it.
- A key with no parameter part (`Disabled`), `.Remove` and `.Clear` set no default.
- A program that is no cmdlet takes no default.

#### The limit on default values

Default values give the cmdlets of a line at most 1024 arguments.
That counts the text the line runs in the same session too.
The limit exists because a line does not pay in length for these arguments.
Past it, the line is `unknown`, and nothing more is given.
The reason is `gives default parameter values to more commands than the guard reads`.

A parameter the command gives by position is not matched against the default.
PowerShell then leaves the default unused.
The guard still applies it: an accepted false alarm.

### PowerShell variables and redirects

#### Variables the guard reads

A PowerShell variable is dynamic, unless the line shows what it holds for certain.
`powershell/variables.rs` reads the line once for this, before its commands are judged.

A variable holds a known value where the line uses it after the assignment, when all of these hold:

- the line sets it once;
- by a plain `=`;
- in a statement of its own at the top of the line. Not in a branch, a loop, a block, a function or a chain, which may not run it;
- to a block written out, or to text, a number, or a list or table of them.

A list or a table is held only when nothing on the line may change it in place without an assignment:

- no member, item or method of the variable is reached;
- the line calls no method;
- the line sets no member or item of anything. That may be the same table under another name (`$t = $h; $t.e = $b`), or `$_`;
- the line runs no `ForEach-Object` without a block (`$h | % Add e $b`).

So `$sb = { Get-ChildItem }; Invoke-Command $sb` and `$p = 'Name', 'Length'; Select-Object $p` are read as written out.
The block is read where it is written, as an action that runs later.
So a `cd` after it makes its relative paths dynamic.
For example, `$sb = { Remove-Item -Recurse -Force .\build }; cd ~; Invoke-Command $sb` is a `delete`.

#### Variables the guard does not read

These variables are not read:

- a variable set more than once anywhere on the line: in a block, a function, a `foreach`, a parameter, or as `$global:sb`;
- a variable used before the assignment;
- a variable used with a scope (`$global:sb`, `$using:sb`);
- a variable PowerShell sets itself: `$args`, `$input`, `$_` and the other automatic variables.

No variable is read on a line that may set one the guard does not see.
These may set one:

- `Set-Variable` (also `set`, `sv`), `New-Variable`, `Clear-Variable`, `Remove-Variable` and `Get-Variable`;
- `Invoke-Expression`;
- `Tee-Object -Variable` (also `tee`);
- `Import-LocalizedData -BindingVariable`;
- `Update-List`;
- an alias the line sets;
- `New-PSDrive`;
- a command whose name is dynamic (`& $c`, `& ('Set-' + 'Variable')`);
- `Set-Item`, `New-Item`, `Rename-Item`, `Copy-Item`, `Move-Item`, `Set-Content` or `Add-Content`, with a path not written out or piped to it;
- a splat, but not one of a table the line holds (below);
- a `-OutVariable` or another common parameter that stores into a variable;
- a path on the `Variable:` or `Alias:` drive;
- `[ref]`;
- a `data` section;
- a `trap`, which may run before an assignment ahead of it;
- a dynamic member name;
- a member set named `Value`;
- the members `PSVariable`, `GetFrameVariables`, `SetVariable`, `set_Value` and `SetValue`. That holds however their names are quoted, and also as a member name `ForEach-Object` is given.

A variable the session made constant before the line keeps its value, though the line assigns it.
The guard reads the line, not the session, and does not see that.

#### Words that may be redirects

A PowerShell word may be a redirect that the guard cannot tell apart.
These words are:

- a `>` with no file after it (`echo x 1>`);
- two `>` in one word (`a>b>c`);
- a `>` in a word that also holds a quote or an escape (`1>"..\x.txt"`, `` 1>x`.txt ``);
- a `>` in the name of the command (`echo>f`, `& echo>f`).

Such a word is `unknown`, `has a word that may be a redirect the guard cannot read`.
A `>` inside a closed quote of a word is read as text (`--format="%an <%ae>"`).
The exception is a double-quoted span that holds `$(` or a backtick (`--format="$(echo a>f)"`).

#### A `<` in PowerShell

PowerShell reserves the `<` operator.
It refuses a line that holds one before any of the line runs, in an argument as in an expression.
Examples are `sort < x.txt`, `sort <x`, `python 0<&3`, `ssh-keygen -C <comment>`, `1 < 2` and `echo <<EOF`.

These places do not count:

- a string;
- a comment;
- a braced variable's name (`${a<b}`);
- a backtick's escape (`` a`<b ``);
- what `--%` passes on as it is.

The grammar reads a `<` as an input redirect, a word, or part of one (`0<`, then `&3` as a job).
So the guard looks for it in the tree.
It reads the text of each node that none of its children covers.
It skips quotes opened there (`--author="Me <m>"` is text).
It leaves out the text of a string, but reads a `$( … )` in it, so `"a$(1 < 2)b"` is refused too.

Such a line is `unreadable`, `holds a <, which PowerShell refuses to run`.
A merge (`2>&1`) is no `<`.
In cmd, `<` is the program's input (`sort < x.txt`, `python 0<&3`).

### Other values and lines that cannot be read

- A dynamic database statement: `psql -c "$Q"`.
- A dynamic value that may hide one of these (see [Dynamic values](#dynamic-values)):
  - an output of `dd`;
  - an operand of a delete;
  - an option that destroys or changes a machine setting.
- A path built at run time or by a brace list.
- A dynamic value where bash reads a value again as code: arithmetic, `${!x}` and `${x@P}` (see [Values read again as code](run-later.md#values-read-again-as-code)).
- A program named by a brace list or a wildcard (`r{m,x} -rf ~`, `./* -rf /`).
- Words the grammar cuts up:
  - a loop, a conditional or a `{` stuck to a word after `time`, `!`, `coproc` or zsh's `repeat` (`time for …; do …; done`, `! {rm -rf ~;}`);
  - words after the file of a redirect on a group, a loop or a subshell (`{ ls; } > out rm -rf ~`).
- A zsh `repeat N` with no statement after it.
- A line the grammar cannot parse.
- Shells nested past a limit, a parse tree nested too deep, or a line longer than the limit.
- A line the grammar would read over and over past its budget (see the limits under [Splitting](splitting.md#splitting)).

`unknown` is for a program or a script. `unreadable` is for a line the guard
could not read.
