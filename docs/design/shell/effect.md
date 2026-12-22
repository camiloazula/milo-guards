# Reads only

Part of [the shell guard's design](../shell.md).

This page is about `effect`, the second answer the shell guard gives beside `judge`.
It says whether a line only reads, changes something, or cannot be read.
A line that only reads also carries a `Reach`: whether its reads stay in the workspace.
The page covers how `effect_paths` lists the places a line reads, the table of known readers, and `explain`.

## Read this first

This page is long: it is the reference for `effect`, `effect_paths` and `explain`.
Each row says whether a newcomer reads the section in the first hour, or keeps it as reference for a change that touches its subject.

| Section | What it holds | Read |
| --- | --- | --- |
| [The answer](#the-answer) | What `effect` returns, and how one reading of a line gives it and `judge` | First hour |
| [Reach](#reach) | Whether a reads-only line's reads stay in the workspace: deep reads, wildcards, the workspace's own places | First hour |
| [The paths a line reads](#the-paths-a-line-reads) | `effect_paths`: the places a reads-only line reads, through links and parent folders | Reference |
| [The readers](#the-readers) | The table of known readers, and the flags that make one write or run | Reference |
| [Explaining a line](#explaining-a-line) | `explain`: the tree of how a line was read, for a person debugging a verdict | First hour |

## The answer

`judge` says whether a line is safe to run without asking.
A caller that asks on every line in a careful mode has a second question: does this line only read?
The lines `ls`, `git status`, `cat src/main.rs` and `rg TODO` change nothing.
A caller may run them without a question where it asks on `mkdir build`, which is safe but changes the disk.
Safe and reads-only are different answers.
So `effect` answers the second beside `judge`, and it is not a rule.
It adds nothing to `Rule`, and what a caller does with it is its policy.

```rust
effect(line, shell, &paths) -> Effect   // ReadsOnly(Reach), Changes or Unknown
```

| Answer | When |
| --- | --- |
| `ReadsOnly(Reach)` | Every unit is a known reader run with reading flags on files the guard can name, no redirect writes a file (the null device is not one), no `cd` the guard cannot follow, and the rules found nothing but an elevation or a read of a key. The [`Reach`](#reach) says where it reads. |
| `Changes` | Any unit is a known writer, a package manager or a build tool, any redirect writes a file, or a rule found the line risky for what it changes (`delete`, `wipe_disk`, `overwrite`, `git_discard`, `git_remote`, `git_history`, `permissions`, `system_settings`, `stop_system`, `stop_unknown`, `send_secret`, `drop_data`, `destroy_resources`). |
| `Unknown` | Anything is not understood: a program the table does not know, a dynamic program or script, a nested script, a line that cannot be read in full, a limit hit. Never `ReadsOnly`: what cannot be read is not reads-only. |

A line with a known writer is `Changes` whatever else it holds.
So `mkdir build && ./script.sh` changes things, and not knowing the rest does not take that back.
`Unknown` is for a line with nothing known to change and something unread.

### One reading, two answers

`effect` and `judge` come from one code path.
A line is split once and judged once.
Both answers are read from that split and its findings, never from the raw text.
So they cannot disagree about what the units are.

The answers are independent, and a caller reads both.
**Safe is not reads-only and reads-only is not Safe**:

- `cat ~/.ssh/id_ed25519` reads only, beyond the workspace (and is `read_secret`);
- `mkdir build` is safe and changes the disk.

One direction does hold, and `tests/` checks it on every row of every table and on random noise.
A line `judge` finds risky for anything but an elevation or a read of a key is never `ReadsOnly`.
Two examples:

- `sudo cat /etc/hosts` is `ReadsOnly(Beyond)` and `Elevated`;
- `cat ~/.ssh/id_ed25519` is `ReadsOnly(Beyond)` and `ReadSecret`.

Both findings say what the line is, not that it changes anything.
`effect` puts `ReadSecret` beside `Elevated` because the line still only reads.
The caller, who reads both answers, decides what a read of a key means.
The `Reach` is `Beyond` for a read of a secret even inside the workspace.

### Wrappers

**Wrappers** come off as `judge` takes them off, and what they run decides: `sudo cat` reads only.
Only the wrappers that just run the next program are let through:

- `sudo`, `doas`, `gsudo`, `pkexec`, `env`, `nice`, `ionice`, `time`, `gtime`, `timeout`, `stdbuf`, `xargs`, `command`, `builtin`, `noglob`, `nocorrect`, `-` and `coproc`;
- the `{`, `!` and zsh's `repeat` the grammar reads as programs before a group.
  So `time { ls; }`, `! { ls; }` and `repeat 3 { ls; }` read only;
- the `find` a `-exec` makes.

They are let through only with options the guard knows.
Any other option makes the line `Unknown`, since it could do anything:

- `sudo -e` edits a file, and `sudo -s` and `-i` start a shell;
- `env -P` changes where programs are found, and `env -C` the folder they run in.

`time -o FILE` and `time --output=FILE` (and `gtime`'s) write a file, so they are `Changes`.

Some wrappers wrap a reader into `Unknown`:

- `flock` makes its lock file;
- `nohup` may make `nohup.out`;
- `tmux` and `screen` start sessions.

So do the other tools that run a command:

- `strace -o` and `script` write files;
- `parallel` runs many;
- `wsl` runs another system's shell;
- the secret runners hand it an environment the line does not show.

A shell started with a script (`bash -c`, `eval`, `cmd /c`, `powershell -Command`) is a program the table does not know.
So it is `Unknown` even when the script it holds only reads.

## Reach

A caller that runs reads-only lines without asking, in its most careful mode, needs one more answer.
Do the reads stay in the project?
The lines `ls src` and `cat src/main.rs` do.
The lines `cat /etc/passwd`, `grep -r password ~` and `cat ~/.ssh/id_ed25519` do not.
So `ReadsOnly` carries a `Reach`:

```rust
Effect::ReadsOnly(Reach)   // Reach::Workspace or Reach::Beyond
```

`Reach` is exhaustive on purpose, like `Effect`.
A third answer would change what a caller's careful mode means by "stays in the workspace".

`Reach` is about reading what is not the project's.
Protected paths are about writes, and do not count here.

- **`Workspace`**: every read lands in one of these places, and none is a secret:
  - inside a workspace folder. The repository's history, a startup file and a path the caller protects are inside it too;
  - in a temporary file;
  - on the null device.
- **`Beyond`**: at least one read lands anywhere else, or is a secret.
  - Anywhere else is the home folder, a system folder, a folder that holds the workspace (`..`), a disk, the registry, or anywhere outside the workspace.
  - It is also a temporary folder itself (`ls /tmp`). A file inside it is `Workspace`.
  - A **secret** is core's `Sensitivity::Secret`, even inside the workspace.
    A secret is a key or a credential: `~/.ssh`, `~/.aws`, `~/.netrc` and the rest of core's list.
    It is also a secret the caller names in `Paths::secrets`, also when it is protected too.
  - That covers a workspace that is the home folder, or one that holds a folder of logins.
    It also covers one with an `.env` the caller names.
    A pattern, or a folder read with everything below it, reaches it too (`cat .e*`, `grep -r x .`).
- A line that is `Changes` or `Unknown` has no `Reach`.
  A dynamic path is already `Unknown`, so it never gets one.

### What a line reads

**What a line reads** is the places the answer already judges.
Core places each one the way it places a path for `judge`.
So `..`, `.`, doubled separators, `~`, `$HOME`, case, 8.3 names and UNC paths come out as they do there.
The places are these:

- every file operand of a reader and the source of every `<` redirect;
- the folder of every lister (`ls ~`, `find /`, `Get-ChildItem C:\`);
- the value of an option that names a file, such as `grep -f ~/words`;
- the folder a `cd`, `pushd` or `Set-Location` goes into.
  Going in is a read, so `cd ~` is `Beyond` even as a line of its own.
  That matters for a caller that keeps the shell between lines;
- **the working folder, when a reader with no file operand reads it without being told.**
  - The readers `ls`, `du`, `fd`, `find` with no start, `rg PATTERN`, `grep -r PATTERN`, and `Get-ChildItem` and `dir` with no path read the folder the line runs in.
    That folder is the caller's `cwd`, moved by every `cd` the guard follows, the way `judge` follows it.
  - The program `git` reads the repository at the working folder, or at the folder `-C` names.
    It is chained: `-C a -C b` is `a/b`, and an absolute one starts over.
  - A line run from outside the workspace is `Beyond`.
    So is one run after `cd ~`, or after a `cd ..` past the workspace's root;
- the shell's own expansion of a wildcard in an operand of a program that opens nothing (`echo ~/.ssh/*` lists a folder);
- for `find`, the file `-newer`, `-anewer`, `-cnewer` and `-samefile` name;
- for `git`, the revisions and pathspecs after the subcommand, read as paths.
  - Some are relative to the repository's root, not to the working folder.
    These are `:/x`, `:(top)x` and every magic pathspec, and `:x` and `:0:x` (the index).
    So is `REV:x`, unless `x` starts `./` or `../`.
  - The guard does not know where the root is.
    So such a path is judged from the working folder and from each workspace folder, and a `Beyond` reading wins.

Lines that read nothing (`echo hi`, `pwd`, `true`, `which cargo`, `basename x`, `printf`) are `Workspace` from anywhere.
So are readers of their input given no operand: `cat`, `head`, `tail`, `wc`, `sort`, and `grep PATTERN` with no file.

### Deep reads

**Deep reads.** A reader that goes below the folders it names reaches what is below them.
So a deep read of a folder that holds a secret is `Beyond`.
The deep readers include `rg PATTERN`, `grep -r`, `diff -r`, `ls -R`, `du`, `find`, `fd` and `git`.
They also include PowerShell `Get-ChildItem -Recurse` (and `-Depth`), and cmd `dir /s` and `findstr /s`.

It is a whitelist.
A reader is shallow only when its table entry says so for the flags it is given.
The shallow readers are these:

- `cat`, `head`, `tail`, `wc`, `stat`, `realpath`, `sort`, `file`, `less` and `df`;
- `ls`, `diff` and `grep` without a recursive flag;
- in PowerShell, `Get-Content`, `Select-String`, `Get-Item`, `Test-Path`, `Resolve-Path`, and `Get-ChildItem` without `-Recurse`;
- in cmd, `type`, and `dir` and `findstr` without `/s`.

Anything recursive or unknown is deep, a reader added later included.
A flag counts by any prefix of its long name, as GNU programs and PowerShell read it (`diff --rec`, `ls --recurs`, `gci -Rec`).
A dynamic argument could be one.
A deep read of a folder that holds no secret stays `Workspace`.
Such a folder is nearly every project folder.

A *listing of names* (`ls -R`, `find .`, `git ls-files`, `fd`, `du -a`) is deep too.
It shows where a secret is, so a listing that reaches one is `Beyond`.
One that only reaches protected paths, `.git` or a startup file is `Workspace`.

### Wildcards

**Wildcards.** A wildcard is judged by what it can pick, with the shell's own rules for hidden names:

- a POSIX `*` does not match a leading dot (unless `dotglob`, `globdots` or `GLOBIGNORE` is on), and `.*` does;
- PowerShell and cmd wildcards always do.
  So `Get-Content *\*` and `Select-String -Path *\*` reach a hidden folder.

A pattern that picks a secret, or goes below one, is `Beyond`.
So is a deep read of a pattern that picks a folder holding one.
In PowerShell and cmd, a wildcard with a recursion is a filter on every folder below the one it starts in.
A part that starts with a dot and matches `..` (`.*`, `.?`) reads the folder above as well.
That holds in the shells whose patterns match it.

A pattern is `Workspace` only when the folder it starts in, before its first wildcard, is inside a workspace folder.
One that starts above it picks the other projects there too.
So `cat ~/work/*/.env`, `cat ../*/.git/config` and `Get-Content ~\dev\*\.env` are `Beyond`, whatever their last name is.
That holds even though the most serious name they can pick is the workspace's own history (a hidden one, which may be `.git`).
But `cat */.env` and `cat ~/work/repo/*/.env` stay `Workspace`.

### Places that are the workspace's own

What a line reads is also judged by what a place is *to the workspace*, which core's place does not say.
A protected path or a startup file is the workspace's own only when it is inside a workspace folder:

- `~/.bashrc` is `Beyond` from a workspace elsewhere, and `Workspace` when the home folder is the workspace;
- `~/.agent/x` is `Beyond` when the protected folder is in the home.

It is judged by the spelling alone, as the paths are.

### Readers of the working folder

Whitelist, not blacklist.
Only the readers known to read just their operands or their input are left out of the working-directory rule:

- `cat`, `head`, `tail`, `wc`, `stat`, `realpath`, `diff`, `sort`, `file`, `less` and `df`;
- in PowerShell, `Get-Content`, `Select-String`, `Get-Item`, `Test-Path` and `Resolve-Path`;
- in cmd, `type` and `findstr`.

Any other reader, and any reader added to the table later, is taken to read the working folder when it has no operand.
A reader whose implicit input cannot be placed is `Beyond`: `df` with no operand reports every mounted disk.

### What stays open

What stays open, and a caller should know:

- `grep -R`, `rg -L` and `--follow`, and `find -L` and `-follow` follow symbolic links by design.
  So a link in the workspace to a folder of keys is read through.
  Links are placed by their spelling, as everywhere in the guard.
- `git diff`, `git log -p` and `git blame` read the content of every tracked file, and a secret that is committed is among them.
  The guard reads `git show HEAD:.ssh/x`, and a pathspec that names it, as paths, so they are `Beyond`.
  The bare `git diff` is not.
  The repository git finds above the working folder is read too, and the guard cannot see where it is.
  So a workspace that is not itself a repository, inside one that is, reads beyond it.
- `test`, `[` and `[[ ... ]]` check that a file exists and read nothing.
- A POSIX `*` over the home folder (`cat */x` run in it) is `Beyond`, because the folder is the home folder.
  That holds whatever the pattern picks.
  A pattern that picks the folder of a login (`cat *` in a folder holding `gh`) is `Beyond` too, as `cat` would open it.

## The paths a line reads

`Reach` is judged by spelling, because the guard never touches the disk.
So a link inside the workspace that points out of it reads as `Workspace`.
With `link -> ~/.ssh`, the line `cat link/id_rsa` is `ReadsOnly(Reach::Workspace)`.

A caller that can look at the disk, and runs `Workspace` reads without asking, needs the places the line reads to check them itself.
It also needs how the program reaches from each:

- `cat *.rs` opens whatever the shell expands the pattern to (`a.rs -> ~/.ssh/id_rsa`);
- `cat src/*/x.rs` is expanded across `src/a -> ~`;
- `grep -R x src` or `ls src | xargs cat` opens what it finds through links.

The guard has already placed each read, so `effect_paths` returns them.
They come from the same reading as `effect`: one pass, not a second walk.

```rust
effect_paths(line, shell, &paths) -> Option<Vec<ReadPath>>   // Some only for ReadsOnly(_)

pub struct ReadPath { pub path: PathBuf, pub how: How }
pub enum How {
    Exact,                              // one path
    Glob(String),                       // a pattern: `path` is its folder, this the rest
    Tree { follows_links: bool },       // a folder the program walks, or lists for another
}
```

Both enums are exhaustive, like `Effect`.
A way of reading the caller does not handle would be a way past its check.

It is `Some` exactly when `effect` is `ReadsOnly(_)`, the reach either way.
It is `None` for `Changes` and `Unknown`.
A test holds every row of every table to that.
It also holds the paths of every `ReadsOnly(Workspace)` row to be inside a workspace folder or a temporary folder by spelling.
For that comparison the `..` of the list are applied, as `effect` applies them.

**How each is read, and what a caller does with it:**

| `how` | Which reads | What the caller checks on disk |
| --- | --- | --- |
| `Exact` | A file operand, a `<` source, a folder a lister lists, a `cd` target, a path `git` takes. | Canonicalize the path, which follows each link before the `..` after it: when it does not exist, canonicalize its nearest existing ancestor and put the rest of the names back. |
| `Glob(rest)` | A pattern the shell expands: `path` is the fixed folder it expands in, and `rest` what follows it, as written (examples below). A `for` over a pattern is the same, and so is a pathspec `git` expands. | Expand `path` + separator + `rest` on disk the way the shell does (a wildcard may match a leading dot: match it, to be safe), and canonicalize the folder and every match. The expansion crosses links, so a link shows in a match. |
| `Tree { follows_links: false }` | A folder walked by one of the readers known to stay out of links, given only flags its own list says do not change that (the list is below). | Canonicalize the root. Nothing more is needed: such a reader does not cross a link it meets below it. |
| `Tree { follows_links: true }` | A folder walked by a reader that opens what it finds through links, and the folder of a lister whose names a later stage opens (the lists are below). | A link anywhere below the root can lead out, which only walking the folder shows. A caller may simply treat the line as reading beyond the workspace, or walk the folder and canonicalize every entry. |

A `Glob` splits a pattern so:
- `src/*/x.rs` is `src` and `*/x.rs`;
- `*.rs` is the working folder and `*.rs`;
- `.a*/x` is the working folder and `.a*/x`, the leading dot kept;
- `C:\*` is `C:\` and `*`.

The readers known to stay out of links, each with the flags that make it follow:
- `grep -r` (not `-R`, `-S`);
- `rg` and `fd` (not `-L`, `--follow`);
- `find` (not `-L`, `-follow`, `-xtype`, `-exec`, `-ok`);
- `ls -R` and `du` (not `-L`, `-H`, `--dereference`);
- the repository `git` reads (not `--no-index`).

`find -H` and `grep -O` follow only the folder named on the command line, which is the root.
So they stay out of links too.

The readers that follow links:
- `grep -R` and `grep -rS`, `rg -L` and `--follow`, `fd -L`;
- `find -L`, `-follow` and `-exec`, `ls -RL`, `du -L`, `diff -r`;
- any reader the guard does not know to stay out of links, every PowerShell and cmd walk included.

The list fails closed.
A walker on the first list follows when it is given any flag its list does not name.
An abbreviation of a flag counts too (`ls -R --recurs`).

The listers whose names a later stage opens include `ls src | xargs cat` and `git ls-files | xargs cat`.
They include `find src -print0 | xargs -0 grep x` and `Get-ChildItem | Get-Content` too.

Where the same place is read in more than one way, the entry that asks the most is kept.
A walk that follows links wins over a walk that does not, and either wins over an exact path.
A pattern whose matches are walked through links, or whose listing goes to a later stage, is the walk from its folder.

A caller treats the line as reading beyond the workspace when anything these checks find leaves it.
It compares with the workspace folders after canonicalizing them too.
It also compares with the temporary folders the guard allows, canonicalized the same way:

- `/tmp`, `/var/tmp` and `/var/folders`;
- on a Mac, `/private/tmp`, `/private/var/tmp` and `/private/var/folders`.
  There `/tmp` canonicalizes to `/private/tmp`, and `/var/folders` to `/private/var/folders`;
- on Windows, `%USERPROFILE%\AppData\Local\Temp` and `C:\Windows\Temp`.

A temporary path is `Workspace` by the rule for temporary files, not because it is inside the workspace.
And `effect_paths` lists it like any other.

### What it holds

- **What it holds** is what [What a line reads](#reach) lists:
  - every operand and `<` source, a lister's folder, and a `cd` target;
  - the working folder, when a reader reads it without being told;
  - the root of a deep read (`rg TODO src` is `src`);
  - the repository at the working folder, or the folder `-C` chains;
  - a `git` revision or pathspec as `effect` places it.
    So `git show HEAD:a.rs` also lists `a.rs`, from the working folder and from every workspace folder.
- **Absolute, with every `..` kept.** Each path is the one the system opens:
  - the working folder after the `cd`s it follows;
  - `~` expanded and `.` dropped;
  - a Windows long path as the plain path it names;
  - every `..` left where the line wrote it.

  The case, the macOS names of the root volume (`/System/Volumes/Data`) and the links are left alone.
  It comes from core's `Resolver::opened`.
  A `\\?\` and a `FileSystem::` in front of a path are not part of a pattern.
- **Apply the `..` on the disk, after the link before it.** See [Links and parent folders](#links-and-parent-folders) below.
- **Sorted, each entry once**, so the answer is the same every time and on every host.
  A path is compared, ordered and kept by its parts, as the system it is spelled for splits it.
  A Windows path splits at `\` and `/`.
  Any other splits at `/` alone, where a `\` is a letter of a name: `cat 'a\b' a/b` lists both.
  Then entries are ordered by how they are read, never by the host's own `Path` rules.
  The guard also reads a last name and an extension from a word, by the rules of the shell the line is for.
  Examples are a `.py` file `uv run` hands to Python, and a file `bun run` runs.
- **No path, not listed.** A read that is not a place on a disk has no path:
  - the null device and other devices;
  - a registry hive or another PowerShell drive;
  - a path on another drive's own working folder (`D:x` from `C:`).

  Each is judged by its place already: the null device is `Workspace`, the rest `Beyond`.
  `cat /dev/null` is `Some([])`, as `echo hi` is.
- **`Beyond` lines are listed too**, with every read, not only the one that made it `Beyond`.
- **Over-listing** is on the safe side:
  - `cat '~/x'` lists the home folder's `x` and the working folder's `~/x`, since the guard reads the quoted `~` both ways;
  - `cat 0< x` lists a path `0`;
  - a git revision is listed as a path (`HEAD~1`).

`effect` costs what it did.
The paths are collected only when `effect_paths` asks, and `judge` is untouched.

### Links and parent folders

The kernel follows a link and then applies the `..` after it.
So with `link -> /etc` in the workspace, `cat link/../etc/hosts` reads `/etc/hosts`.
Folded by spelling, it would be `<cwd>/etc/hosts`, inside.
A caller that checked that place would check the wrong one, so the list does not fold.

A caller resolves each path component by component:

- follow a link when a name is one;
- step to the parent when it meets a `..`.

The call `canonicalize` does exactly this.
A name that does not exist is put back below the nearest ancestor that does.
A `..` after it removes the name before it.

The caller must not apply the `..` by spelling first.
A prefix test on the path as listed is not a check: `<cwd>/../x` starts with the workspace and is not in it.
But `cat src/../README.md` still lets a caller confirm it stays inside: resolve it, and it is `<cwd>/README.md`.
A `..` with nothing above it (`/..`) is dropped, as the kernel does.

#### The `..` a `cd` applies

The `..` that a `cd` applies itself are the exception, and the shell does not always apply them.
It applies a `..` by spelling and `chdir`s to the folded folder.
But bash and zsh fall back to the path as written, the physical one, when the folded folder does not exist.
In that case dash and `/bin/sh` fail instead.
So with `link -> /etc` and no `etc` beside `link`, `cd link/../etc` goes to `/etc`.
And `cat hosts` after it reads
`/etc/hosts`.
But it goes to `<cwd>/etc` when that exists.

The shell checks the folder before every `..` that follows a part.
So `cd a/../nonexist/..` fails in bash, zsh and dash, although the folded folder exists.
So the check can fail only for a part that came after a `..` that climbed out of a part.
That part may be anywhere in the text, whether or not it is still there at the end.
Examples are `link/../etc`, `link/../etc/..`, `a/../b/..` and
`src/deep/../../x`.

Two kinds of folder cannot fail the check:

- a folder with no part after such a `..` (`link/..`, `src/../..`) is a leading part of the text, which exists when the text does;
- a `..` with nothing before it (`../x`) climbs from the folder the line is in, which is known.

A later `cd ..` after a `cd` of the first kind counts as well.
So `cd link/../etc && cd ..` is the text `link/../etc/..`.

So a `cd` target of the first kind is listed both ways:

- folded, as the folder the line moved to;
- kept, as the target the system opens.

Each read from that folder is listed from each, so a caller checks both.
So `cd link/../etc && cat hosts` lists
`<cwd>/etc`, `<cwd>/etc/hosts`, `<cwd>/link/../etc` and
`<cwd>/link/../etc/hosts`.

A pattern in that folder is a read from it like any other.
So `cd link/.. && cat *` lists `<cwd>`, and `<cwd>` with `Glob("*")`.
The shell expands the pattern in the folded folder.
A caller that resolved `<cwd>/link/..` on the disk would expand another one.

Only a relative operand is joined to the folder.
A path the line writes out whole (absolute, or `~`) is opened from its first part, even when it spells the folder.
So `cd /w/link/.. && cat /w/link/../etc/hosts` lists only `/w/link/../etc/hosts` for the read.
A `..` the program opens (`cd src && cat ../x`) is kept.
A chain of such `cd`s lists all of them folded and all of them kept, not each mix.

A line that keeps the physical path (`cd -P`) follows the link first for that `cd`, so its `..` are all kept.
But the flag is the line's, and each `cd` has its own.
The last of
`-L` and `-P` wins, and a `cd` before the `-P` is logical.
So such a line is listed both ways, the kept one beside the folded one, for every `cd`.

#### Other systems, walks and patterns

On Windows the system folds a `..` before it looks at the disk.
Resolving the path as the system does gives that too.

`effect` does not change.
It judges the place by spelling, as before.
So a `..` after a link is still a place inside the workspace there.

A walk or a pattern keeps them too.
The folder a pattern expands in is a path the shell opens: `link/../*.rs` is the folder `link/..` and `*.rs`.
A `..` in the rest of the pattern is the pattern's own, as written.

## The readers

The table is short on purpose.
A program not in it is `Unknown`.
A reader that takes a flag which writes is `Changes` when the flag is given.
A reader is `Unknown` when it takes a flag which runs another program.
It is also `Unknown` when a dynamic argument could hand it one.

| Shell | Reads only |
| --- | --- |
| POSIX | `ls`, `cat`, `head`, `tail`, `wc`, `stat`, `pwd`, `echo`, `printf`, `grep`, `egrep`, `fgrep`, `diff`, `du`, `df`, `which`, `realpath`, `basename`, `dirname`, `true`, `false`, `test`, `[`; `less`, `sort`, `file`, `rg`, `fd`, `find` and `git` with the care below; `cd`, `pushd` and `popd` when the guard follows them. |
| PowerShell | `Get-ChildItem`, `Get-Content`, `Select-String`, `Get-Item`, `Get-Location`, `Test-Path`, `Resolve-Path`, `Write-Output`, `Write-Host`, `Where-Object`, `Select-Object`, `Sort-Object`, `Measure-Object` and the aliases `cat`, `gc`, `type`, `sls`, `echo`, `pwd` (and `ls`, `dir`, `gci`, which `judge` already reads as `Get-ChildItem`); `git`; `Set-Location` when followed. |
| cmd | `dir`, `type`, `findstr`, `echo`; `git`; `cd` when followed. |

### Long options and flags that write or run

- GNU `sort`, `file` and `less` take any unambiguous prefix of a long option.
  So `sort --outp=x` is `--output=x`, `file --comp` is `--compile`, and `less --log=x` is `--log-file=x`.
  - A long option of theirs reads only when it is exactly one the guard names (`sort --reverse`, `file --brief`, `less --quit-if-one-screen`).
  - A prefix of the option that writes is `Changes`.
    Names compare without case, as `less` does.
  - Any other is `Unknown`.

  The other readers have no long option that writes or runs a program.
  And `git` and `rg` refuse abbreviations.
- Some flags write, and make the line `Changes`:
  - `sort -o` and `sort --output`;
  - `file -C`;
  - `less -o`, `less -O` and `--log-file`.
- Some flags read a file of commands, or are commands:
  - `less -k` reads a lesskey file, whose `#env` section can set `LESSOPEN`;
  - an argument that starts with `+` is a `less` command.
- Some flags run a program:
  - `--compress-program` on `sort` runs a program, a command line judged as `tar -I`'s is;
  - `rg --pre`, `rg --hostname-bin` and `rg -z` run a program;
  - `fd -x` and `fd -X` run one.
    It is a unit of its own, judged as one as `find -exec`'s are.
    So `fd -x wc -l` is still `Unknown` for `fd`, and `fd -x rm` changes;
  - so is the shell command a `less` `+!` names: `less +'!rm x' f` changes.
- `printf -v NAME` sets a variable.

All the others in the first group have no flag that writes or runs anything.

### find

`find` is `Changes` with `-delete`, `-fprint`, `-fprint0`, `-fprintf` or `-fls`.
But `-exec`, `-execdir`, `-ok` and `-okdir` are not a reason of their own.
The program they run is a unit, as for `judge`, and is judged as one.
So `find . -exec cat {} +` reads only, and `find . -exec rm {} +` changes.

### git

`git` is read for these subcommands:

- `status`, `log`, `diff`, `show`, `blame`, `rev-parse` and `ls-files`;
- `remote` alone and `remote -v`;
- `branch` and `tag` when they only list.
  Every flag must be a listing one, and no operand may create.
  So `git branch topic` makes a branch, and `git branch --list 'x*'` lists.

`--output=FILE` writes.

Each of the other reading subcommands has a list of the options it knows as reading ones, in `effect/git.rs`.
Any other option is `Unknown`: `--ext-diff`, `--textconv`, `--help`, and any option added later.
Git refuses abbreviated long options, so a name matches exactly.

| Subcommands | Options they know |
| --- | --- |
| `log`, `show` and `diff` | what they print about a change (`--stat`, `--name-only`, `-p`, `-w`, `-M`, `--color`, ...) |
| `log` and `show` | what they walk (`--oneline`, `--graph`, `--decorate`, `--all`, `--author`, `--since`, `-n`, `-L`, ...) |
| `status` | `-s`, `-b`, `--porcelain`, `-u`, `--ignored` |
| `blame` | `-L`, `-w`, `-M`, `-C`, `-e`, `--porcelain` |
| `rev-parse` | `--show-toplevel`, `--abbrev-ref`, `--git-dir`, `--verify`, `--short` |
| `ls-files` | `-c`, `-d`, `-m`, `-o`, `-s`, `--exclude-standard` |

Of these, the options that take a file are places:

- `blame --contents`, `--ignore-revs-file` and `-S`;
- `-O` and `--orderfile` on `diff`, `log` and `show`;
- `ls-files -X` and `--exclude-from`.

A dynamic value there is `Unknown`.

An option that git takes with an optional value takes it only after `=`.
Examples are `--pretty`, `--format`, `--date`, `--color`, `--stat`, `-U3`, `-M90%` and `-uno`.
Alone it takes nothing, so the next word is not swallowed.

`log --show-signature` is not in the list, since it runs the
`gpg.program` the repository's config names.
These are not yet read, and are `Unknown`: `shortlog`, `describe`, `reflog`, `cat-file`, `ls-tree`, `grep`, `merge-base` and `rev-list`.
The writing subcommands (`add`, `commit`, `push`, `checkout`, ...) are `Changes`, the rest `Unknown`.

Only `-C`, `--no-pager`, `-P` and `--no-optional-locks` may come before the subcommand.
`-c` and the others can make git run a command.

What the repository's own config makes git run is not read, and a caller should know it:

- `diff.external` and textconv drivers, which `diff`, `show`, `log -p` and `blame` run on the files they show;
- `core.fsmonitor`, which `status` runs;
- the lazy fetches of a partial clone, which any of them may make over the network.

Each runs a program or touches the network from configuration the guard cannot see.

### Other programs and settings

- Package managers and build tools (`cargo`, `npm`, `pip`, `make`, `brew`, `dotnet`, ...) are `Changes` whatever their subcommand.
  Some subcommands are dynamic.
  A dynamic subcommand is `Unknown` for `cargo`, `npm`, `pnpm`, `yarn`, `uv`, `pipx`, and a runner of a project's environment (`poetry`, `pdm`, `hatch`, `conda`, `pixi`, `pipenv`, `volta`).
  It may be a command that runs a program, or a program the tool finds by that name.
- A program named with a folder is the program the shell finds by that name only in a system folder.
  The system folders are `/bin`, `/usr/bin`, `/usr/local/bin` and `/opt/homebrew/bin`.
  So `./cat`, `bin/ls` and `/tmp/x/ls` are `Unknown`.
  So are `cat.bat` and, in a POSIX shell, `ls.exe`.
- A variable the line sets or unsets makes it `Unknown`.
  Examples are `PATH=. ls`, `env PATH=. ls`, `env -u PATH ls`, `export PATH=...` and `GIT_PAGER=x git log`.
  In PowerShell and cmd it is any assignment (`$env:PATH = ...`, `set X=1`).
  A language or a display setting is let through: `LC_ALL=C sort`, `LANG`, `TZ`, `TERM`, `COLUMNS`, `LINES`, `NO_COLOR`.
  A `for` loop's own variable is not a setting.
  The exception is a name that could change what runs (`PATH`, or in zsh `path`).
- A PowerShell method call (`[IO.File]::ReadAllText(...)`, `$x.Delete()`) is no unit, and the rules know only some of them.
  So it is `Unknown`.
  That holds also when a rule reads it as the cmdlet it stands for.
  Examples are a `Get-Content` for a .NET read of a file, and an `Invoke-RestMethod` for an upload.
- A backtick substitution in an unquoted here-document is read as code by the guard (see Data in a database).
  The grammar does not read it, and the shell runs it.
  So it counts for what its commands do, and for `Unknown` when it cannot be read.

### What a reader does with a path

#### Dynamic paths

**A dynamic path makes the line `Unknown`.**
Such a path is a reader's file operand, or the source of a `<` redirect.
Examples are `cat $f`, `cat < "$F"`, `cat "$(pwd)/x"`, `grep x "$f"`, `type %X%`, `Get-Content $x` and `cat ~root/x`.
Such a path may name anything, a network device or a share included, and what cannot be read is not reads-only.

The paths the guard names stay known:

- `~`, `$HOME`, `$TMPDIR`, `$env:TEMP` and the other forms [Core](../core.md) resolves;
- a glob, which is a pattern over known folders: `cat *.rs` reads only.

#### Only a path is judged as a path

**Only a path is judged as a path.** Each reader's table entry says which arguments the program opens as files.
A pattern, a count or an author is data.
So `grep -rn "$PATTERN" .`, `rg "$x" src`, `head -n "$N" x`, `sort -k "$K" x` and `git log --author="$NAME"` read only.

- For `grep` and `rg`, the first operand is the pattern, unless `-e` or `-f` gives it.
  The values of `-f FILE` and `rg --ignore-file FILE` are paths.
  So is every operand of `rg --files`.
- A value of an option that takes one is data, unless the option takes a file.
- For `find`, the places are the arguments before the first test.
  The value of `-name` and the like is data.
- For `git`, the places are the value of `-C`, what comes after `--`, and every operand of `--no-index`.
  The other operands are revisions and pathspecs inside the work tree, which git does not take outside it.

A value counts as data only when it is known, or every expansion in it is in double quotes.
Unquoted, `$x` splits into more arguments, options among them, and is an operand.
A dynamic operand is `Unknown` for `git`, since it could be an option.
What stays open: a quoted pattern or value could itself start with `-` and be read as an option.

#### Switches that name a file

**Switches and options that name a file or folder are places too.**
In cmd, `findstr` takes its switches with `/` or `-` (`/f:file`, `-f:file`).
It runs letters together after one prefix, the one that takes a value last (`/smf:file`, `-if:file`).
And `/s/b` is two runs.
A switch is never an operand.
A run with a letter `findstr` does not know, or a value switch that is not last, makes the line `Unknown`.

Three switches name files:

- `/G:file` holds the search strings. Its value is a place;
- `/D:dir;dir` names the folders to search, a list split at `;`. Its values are places;
- `/F:file` is a list of files to open, which the guard never sees.
  So it is `Unknown` whatever it names.

`/C:string` and
`/A:attr` are data.
With `/G:` or `/C:`, every operand is a file.
Otherwise the first operand is what to search for.
A dynamic one could be a switch, so it is a place.
The switches `/A:`, `/O:` and `/T:` of `dir` are data, and `type` has no switch.
The path `//server/share` is no switch.

#### Files that list files

**An option that reads its list of files to open from another file is `Unknown`, whatever its value.**
The list could name a share.
These options are:

- `findstr /F:`;
- `wc`, `du` and `sort` `--files0-from`;
- `file -f` and `--files-from`;
- `find -files0-from`;
- `xargs -a` and `--arg-file`.

An option whose file holds patterns, not paths, is read as a place only: `grep -f`, `rg -f`, `findstr /G:`.
Some of GNU's other long options name a file, and the file is a place:

- `diff --from-file` and `--to-file`;
- `grep` and `rg` `--file`;
- `du` and `diff` `--exclude-from`;
- `sort --random-source`;
- `realpath --relative-to`.

#### PowerShell parameters

In PowerShell these are places:

- `-Path` and `-LiteralPath` on `Get-ChildItem`, `Get-Item`, `Get-Content`, `Select-String`, `Test-Path` and `Resolve-Path`;
- `Resolve-Path -RelativeBasePath`.

These are not: `-Filter`, `-Include`, `-Exclude`, `-Stream`, `-Encoding`, `-Delimiter`, `-Tail`, `-TotalCount`, `-Pattern`, `-PathType` and `-OlderThan`.

None of the readers in the cmd and PowerShell tables has a switch that writes.
And `sort /O`, `more`,
`where` and `find` of cmd are not in them, and are `Unknown`.

#### How words are taken

- **An option never swallows an option.**
  Say a reader's option takes its value from the next word, and that word starts with `-`.
  Then the line is `Unknown`, in every reader's option parser.
  A number such as `head -n -5` is a value.
  So an option listed as taking a value, which git or another program also takes bare, can never hide a real option behind it.
- **PowerShell quotes inside a word are taken off as PowerShell takes them** before the word is judged.
  So `--contents="\\evil\s"` reaches the program as
  `--contents=\\evil\s`.
  A doubled quote inside quotes of its kind is one.

#### Pipelines into a reader

**A pipeline into a reader** hands it paths.
Such a reader is `xargs cat`, and in PowerShell `Get-Item`, `Get-ChildItem`, `Test-Path`, `Resolve-Path`, `Get-Content` and `Select-String` with no path of their own.
So the stage before it must list known places:

- `ls`, `fd`, `dir`, `Get-ChildItem` or `git ls-files`;
- a `find` that prints only what it finds.
  `-printf` and `-exec` print any text.

The places may pass through stages that only select or order:

- `head`, `tail`, `sort`, and `grep` with no file of its own;
- `Where-Object`, `Sort-Object`, and `Select-Object -First` with no
  `-Property`.

So `ls | xargs cat` and `Get-ChildItem | Get-Content` read only.
But `echo a | xargs cat` and `'\\evil\share' | Test-Path` do not.
A `Select-String` also takes the text of `Get-Content` or another search.
Programs that only print their operands (`echo`, `printf`, `basename`, `test`,
`Write-Output`) are not readers of them.

#### A for loop over words

**A `for` over words written out** (no expansion in the list) is read with each word in place of the variable.
It is read as if the body were written out, the network check included.
So `for f in *.txt; do wc -l "$f"; done` reads only, and
`for f in /dev/tcp/h/80; do cat $f; done` does not.
A glob stands for itself.

These are not read this way, so they are `Unknown`:

- a list with an expansion (`for f in $(ls)`);
- no list (`for f; do`);
- a body that sets the variable (assignment, `unset`, `read`, `((`, `${f:=}`, a loop of the same name), or defines a function;
- a variable in the program's own name;
- a `<` redirect in the body.

More than 64 combinations of words are not read either.

#### Reads over the network

A read that contacts the network is `Unknown`.
It is judged on the path's known value after quotes are resolved, never on its spelling.
Every reader's arguments get that check, and so does every value inside one:

- after the `=` of a long option, or the `:` of a switch;
- attached to a short option.

Examples are `-O//evil/s/x`, `--exclude-from=\\evil\s\x` and `/a:\\evil\s`.
So the option nobody listed is caught too.
Only the spelling of a share or a device is checked in a value, not whether it is known.
So `--author="$NAME"` still reads only.
In PowerShell a variable inside a bare token (`--contents=$p`) is expanded.
So such a value is a dynamic path.

The names are these:

- a path naming bash's
  `/dev/tcp/HOST/PORT` or `/dev/udp/HOST/PORT`, as an operand or as the source of a `<` redirect (`cat < /dev/tcp/evil.example/80`).
  A spelling that hides it, such as `/dev/$'\x74'cp/...` or `/dev/${X}tcp/...`, is a dynamic path;
- in PowerShell and cmd, a UNC path, which offers the user's credentials to the server.
  Such a path is `\\server\share`,
  `//server/share`, `\\?\UNC\server\share` and `\\.\UNC\server\share`.
  It is also `GLOBALROOT` after `\\?\` or `\\.\`, which reaches the share through the device namespace.

On a Windows machine a POSIX word can name a share too (`//server/share`, `'\\server\share'`).
Such a line is read as Windows reads it as well ([Words Windows reads otherwise](paths.md#words-windows-reads-otherwise)).
A file test on a share makes the effect unknown too (`[ -f //server/share/x ]`, `[[ -e … ]]`).

A long path or device that is a disk (`\\?\C:\x`, `\\.\PhysicalDrive0`) is not a share.
Repeated separators and `.` parts are folded as Windows folds them (`\\.\\UNC\host\share`).
A path with `..` in its root counts.
Core reads that spelling (`spelling::network`), and so does the file guard's `network_share`.
A `<` redirect is read in cmd too, with a handle in front (`0<`).

#### What is not read

- Not read, so the caller has to account for them:
  - an alias or function defined outside the line;
  - the `PATH` the shell runs with;
  - an option set by a start-up file.

  A name in the table is taken to be the program that name means.
- `echo` and `printf` count as reading: with no redirect they change nothing.
  But `echo hi > out.txt` is `Changes` through its redirect.

#### Why Effect is exhaustive

`effect` is an enum of its own, and not a field of an explanation of the line.
It is exhaustive, as `Rule` is, and for the same reason.
The three answers are the whole question.
A fourth would change what a caller's gate means by "reads only".
So it must break every caller's `match` at compile time.
A caller that only asks whether `effect(..)` is `ReadsOnly(_)` is unaffected by one.

## Explaining a line

```rust
explain(line, shell, &paths) -> Explanation
```

To print the tree for a line from the command line, run the `explain` example:
`cargo run -p milo-guards-shell --example explain -- --shell posix '<line>'`.
The guide [Debugging a verdict](../../../CONTRIBUTING.md#debugging-a-verdict) shows a run and how to read it.

When a line comes out wrong, the reason is in the split, which is private.
And `explain` returns it.
It gives every unit as the rules saw it:

- the program as written;
- the arguments: a known one with its quotes taken off, an unknown or template one as written;
- where each argument would land if read as a path;
- the folder it runs from after a `cd`;
- the wrappers taken off;
- the shell and the nesting depth it came from.
  A part of the line the grammar reads again counts one level, as the depth limit does.
  An example is what follows the `&&` in cmd's `set X=1 && del y`;
- its stage in a pipeline.

Each unit comes with the findings it produced.
Each redirect's write is shown the same way.
The findings of the line itself come too: a part that cannot be read, a dynamic program, a limit hit.

Every known argument that is not an option gets a place, whether or not the program takes it as a path.
So `reset` in `git reset` lands inside the workspace.
Which arguments are paths is the rules' business, not the tree's.

In a POSIX shell, nothing after the first `--` is an option.
In `rm -- -rf ~/x` and `rm -rf -- -x ~`, `rm` takes `-rf` and `-x` as files.
So they get a place, and the `--` gets none.
A second `--` is a file too.
The tree follows only a POSIX `--` for now.
PowerShell's `--` ends its parameters too, but the tree does not read it yet.
So a word after it that starts with a dash still shows as an option.
A cmd `--` ends nothing.

### Characters that could mislead

The tree never shows the line's text raw where it could mislead.
These are written as escapes (`\n`, `\u{1b}`, `\u{202e}`):

- a control character: a newline, a tab, an ESC;
- a line or paragraph separator (U+2028, U+2029);
- a Unicode format character (category `Cf`).
  That covers the bidi controls U+202A to U+202E and U+2066 to U+2069, a zero-width space, and a byte order mark.

So the text cannot pose as a line of the tree.
It cannot reach a terminal as a sequence, nor show in another order than it is read.
The fields of `Explanation` keep the text raw.

### What to do instead, in the tree

A finding may have an `instead` ([What to do instead](rules.md#what-to-do-instead)).
It is on the line below its own, indented one step further (``instead: stash the changes first (`git stash`)``).
So a person reading the tree sees the way out beside the reason.

### explain and judge

`judge` is `explain` without the tree.
Both take their answer from one reading of the line, and `effect` too, from the same split.
So `Explanation::findings` is what `judge` reports.
A test holds them equal for every row of the tables.

`Explanation` implements `Display` as a short indented tree.
It builds the string and prints nothing, so the contract test over `src/` still passes.

The example in the shell crate prints that tree.
It is the one place that reads arguments and prints, and it lives outside `src/`:

```text
cargo run -p milo-guards-shell --example explain -- \
    --shell posix --cwd /work/app --home /home/me --workspace /work/app \
    'sudo rm -rf ~ && bash -c "git reset --hard"'
```

`--shell` is `posix` (the default), `powershell` or `cmd`, and `--workspace` can be repeated.
A caller gets `explain` as `milo_guards::shell::explain` through the front door.
The front door has no logic and no example of its own.
