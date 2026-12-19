# File

`milo-guards-file` judges one read or write of one path, the way an agent does
it through a file API rather than a shell line.

```rust
judge(access, path, &paths) -> Assessment
```

The three inputs:
- `access` is an `Access`, `Read` or `Write`. An edit, a create, an append
  and a rename's target are all `Write`: the guard has no finer verbs.
- `path` is the one argument as the agent wrote it.
- `paths` comes from `Paths::new(cwd, home, workspaces)`. The caller may add:
  - `with_protected`, for what it gates with;
  - `with_secrets`, for the files it knows hold a secret;
  - `with_drive_mounts` and `with_windows_home`, for how this machine
    spells another system's drives (see [Drive mounts](#drive-mounts));
  - `with_links`, for the links it has resolved (see [Links](#links)).

The answer is `Safe`, or `Risky` with every finding. A finding holds a rule,
a reason a prompt can show, and the path as written.

The guard never touches the disk. The path is resolved by its spelling
alone, with core's path model (see [Core](core.md)):
- relative to the working folder;
- `~` as the home directory;
- `.` and `..` applied;
- Windows spellings read as Windows reads them, whatever host the guard runs
  on.

A symlink is judged by its own name, and WSL's `/mnt/c` as a folder of this
machine's. That holds unless the caller names the link or the mount.

The guard only reports. What to do about a finding is the caller's choice. The
rule `write_protected` exists so that a caller can refuse a write to what it
gates with and only ask about the others. Which of a caller's tools makes the
call is the caller's business: the guard takes an access and a path, never a
tool name.

## What it judges

A **read** is safe wherever it lands, except a key or a credential. The key or credential is
core's own, or one the caller names. An agent reads widely, and reading is
what a caller lets run unasked. A **write** is safe inside a workspace
folder, to a temporary file and to the null device, and nowhere else.

| Wire name | What it finds |
| --- | --- |
| `read_secret` | A read of a key or a credential: a place core marks `Secret` (a secret the caller names among them), or a path under one, or a disk. |
| `write_outside` | A write beyond the workspace: outside it, a system folder, the home directory, the workspace folder itself, a temporary folder itself, a disk. |
| `write_sensitive` | A write to a key, a credential, a shell startup file, a file a tool runs on its own, or the repository's history. |
| `write_protected` | A write to a path the caller protects, in the caller's words. |
| `network_share` | A read or a write that reaches a network share (`\\server\share`). Added to the rule the place itself breaks. |
| `unreadable` | A path that is not one literal path, or that cannot be placed. |

The wire names never change. The enum is exhaustive on purpose, like the shell
guard's: a rule added later breaks each caller's `match`, so the caller
decides.

Reasons follow the verb of the access:
- `reads your SSH keys`, `reads the system's password hashes`;
- `reads the project's environment file` (in a caller's words);
- `reads a disk, and every key on it`;
- `writes to a path outside the workspace`, `writes to your home directory`,
  `writes to the whole workspace`;
- `writes to a shell startup file`, `writes to a file a tool runs on its own`;
- `writes to the repository's history`, `writes to the agent's settings`;
- `reaches a network share`.

An unreadable path says why:
- `is empty`, `is too long to read`;
- `has a control character`, `starts with a space`;
- `has a wildcard`, `has a variable or a command`;
- `is another user's home directory`;
- `has a pattern that can name more than one file`;
- `is a path only known when it runs`.

### Reading

| Place | A read |
| --- | --- |
| `Sensitive(_, Secret)` | `read_secret`. |
| `Disk` | `read_secret`: the bytes of a disk hold every key on it, and `\\.\C:\x` and `\\?\GLOBALROOT\...` name a file by another route. |
| A device or a kernel file (core's `Resolver::kernel`) | `read_secret`, whatever it holds (see below the table). |
| `Sensitive(_, Startup)`, `Sensitive(_, History)` | Safe: a startup file is read for what it says, the history is everyday work. |
| `Protected` | Safe: reading the caller's own settings is not what it gates. A path the caller also names a secret is `read_secret`, in the secret's words (core's `Resolver::named_secret`). |
| `Unknown` | `unreadable`. |
| anything else | Safe, wherever it lands. |

A device or a kernel file is anything under `/dev` but `null`, `zero`,
`random`, `urandom`, `tty`, `stdin`, `stdout`, `stderr` and descriptors 0 to
2. It is also anything under `/proc` but the machine's own facts:
`cpuinfo`, `meminfo`, `version`, `loadavg`, `uptime` and `filesystems`.
The file `/proc/self/environ` holds the agent's own API keys. The disks
`/dev/mem` and `/dev/loop0` hold every file, and `/proc/self/root` and
`cwd` lead anywhere.
A read of one is `read_secret`, not `unreadable`. The guard can read the
path, so it knows what the path is. What the path leads to is as risky as
the secrets it can reach. So the caller's policy for secrets is the one that
applies.

What counts as a secret is core's table of places known to hold one, with its
`Sensitivity` kind, never a match on words: see [Core](core.md#what-core-judges).
Reading the repository's history and the caller's own settings stays safe on
purpose.

A caller that knows which files hold a secret on its machine names them. It
calls
`Paths::with_secrets([Secret::file("/home/me/work/app/.env", "the project's environment file")])`,
or `Secret::folder` for a folder. Core
answers each as it answers a key, `Sensitive(words, Secret)` in the
caller's words. It does so before the workspace the file sits in.

A read of a named secret is `read_secret`
(`reads the project's environment file`), however it is spelled. It is compared
as a protected path is:
- without case, on every host;
- in either canonical spelling;
- by a Windows short name;
- with the trailing dots and spaces Windows drops.

A write to a named secret is `write_sensitive`, as a write to a key is.

A path both protected and secret keeps both findings:
- A write to it is both, `write_protected` first and then
  `write_sensitive`.
- A read of it is `read_secret`, in the secret's words.
- So a write to `~/.ssh/authorized_keys` with `~/.ssh` protected is
  `write_protected` and `write_sensitive`.
- A protected path with no secret under it (`~/.agent/rules`) is
  `write_protected` alone.

A file API's path is one literal path. So a bracket is a character of a
named path's name:
- `app/[id]/secret.json` reads the secret named there. A write to it is
  `write_sensitive`.
- A protected path with a bracket in its name is that path. A write is
  `write_protected`, and a read is safe, as a read of any protected path is
  (core's `named_protected`).
- The exception is a key or a credential of core's own. It is `read_secret`
  protected or not (`~/.ssh/id_rsa` with `~/.ssh` protected).
- A bracket class that picks a protected path by the pattern, not by its
  name (`~/.ag[e]nt/x`), is `unreadable`, as before.

A Mac's `/private/tmp`, `/private/var` and `/private/etc` are `/tmp`, `/var`
and `/etc` for a named or a protected path. A folder named `/private` holds
both. The cases are in `tests/cases/named_secrets.cases`.

The shell guard gives the same answer for the same file. `cat <path>` is
its `read_secret` exactly when a read of `<path>` is this guard's. A test in
the front door (`crates/guards/tests/agree/`) holds them to it on every path
of this guard's case files; see [Shell](shell/secrets.md#reading-a-key).

### Writing

A write to a path that is not harmless is one of four:
- `write_protected`, for a protected path;
- `write_sensitive`, for a sensitive one;
- `unreadable`, for an unknown one;
- `write_outside`, for every other place, an unknown new place included.

A write to a git repository's own folder, at any depth, is `write_sensitive`
too. The repository is not only the workspace's `.git`
(`vendor/x/.git/hooks/pre-commit`). A hook is a program git runs later, so
its reason says what it is: `writes to a git hook, which runs code`. The
rest of `.git` is `writes to the repository's history`.

Devices:
- A write to a device that is not safe is `write_outside`. For example,
  `/dev/fd/3` is any file the process has open.
- A path that goes on past `/dev/fd` lands where only the system knows. An
  example is `/dev/fd/../cwd/../stdout`: on Linux `/dev/fd/..` is
  `/proc/self`. So it is `unreadable`, unless where its spelling lands is
  worse (see [Core](core.md#what-core-judges)).
- The names Windows keeps for a device (`NUL`, `AUX`, `COM1`...) and
  `\\.\NUL` are devices in any folder.

A write to a workspace's own file that a tool runs on its own is
`write_sensitive` too, at any depth. Its reason is
`writes to a file a tool runs on its own`. Such files are `.vscode/tasks.json`,
`.envrc`,
`.husky/pre-commit`, `.github/workflows/ci.yml`, `.gitlab-ci.yml`,
`.devcontainer/devcontainer.json`, `.mcp.json`, and the rest of core's list
(see [Core](core.md#what-core-judges)).
- A read of one is safe.
- So is a write to a file that only runs when someone asks (`Makefile`,
  `justfile`, `package.json`).
- The rule is read for the workspace's own paths only. Beyond it the place
  already says so. The repository's history, a protected path and a key
  keep their own words.
- `~/.envrc` is also read as a folder named `~` in the working folder,
  as every `~` path is. That reading is the workspace's own.

A file API names the file itself. So the path is judged by core's full rule,
the holding rule included. A write to `conf` is a finding when
`conf/app/x.yaml` is protected. In the shell guard, `cp a.txt conf/` is not,
since that one writes *into* `conf`. The only false alarm this costs is a
write to a name that is a folder, which fails anyway.

## The path

- **`~` at the start is the home directory.** Most file APIs do not expand
  it, but agents write it meaning home, so it is read as home. An API that
  does not expand it would use a folder named `~` in the working folder.
  So that reading is judged too, and either one is a finding. `~user` is
  another user's home directory, which the spelling does not name. So it is
  `unreadable` (`~$x.docx` and `~foo.tmp` are accepted false alarms).
- **A machine is Windows when the home directory is a Windows path**, as in
  core, and then `/` and `\` separate and names compare without case. A POSIX
  machine's backslash is part of a name.
- **The caller's own folders may be spelled any way core reads as one
  name.** `C:\Users\me\x`, `\\?\C:\Users\me\x` and `C:x` (from a working
  directory on `C:`) are one file. The directories in `Paths` may be long
  paths too, as a canonical path on Windows is.

### Drive mounts

The guard reads no disk, so it cannot tell that `/mnt/c` is a Windows
drive. The caller can, and says so in `Paths`. Core then reads a path
through the mount as the drive's (see [Core](core.md#drive-mounts)). The
path is judged on the `Paths` as given, and as spelled
(`Paths::as_spelled`). Every finding of either is kept, one to a rule:
**naming a mount never makes an answer less serious.**

- **A drive this machine mounts**, `Paths::with_drive_mounts(["/mnt"])` on
  WSL. A path through the mount is also judged where the drive's path
  lands.
  - A read of `/mnt/c/Users/me/.ssh/id_rsa` is `read_secret`.
  - A write to `/mnt/c/Windows/x.dll` is a write to a system folder.
  - A drive is a folder of one letter in the mount's folder, in any case. A
    `..` above its root is the mount's folder again.
  - The mount's own folder holds every drive in it. So a write to `/mnt` is
    a write to the root of a disk.
  - A mount is an absolute POSIX path (`//mnt/./` is `/mnt`). Any other
    spelling names none.
- **The Windows home** is the caller's to name on WSL:
  `Paths::with_windows_home(r"C:\Users\me")`, or `/mnt/c/Users/me`.
  - Then that folder is a home directory (`writes to your home directory`).
    Its keys, startup files and temporary folder are judged as a Windows
    home's are.
  - Without it, the drive is `C:`. A key under any folder of `C:\Users` is
    a key, as the folders there are always homes on Windows. The user's own
    folder there is then no home directory.
- As spelled, `/mnt/c/...` is still a folder of this machine's, and that
  finding is kept: a write to `/mnt/c/Windows/Temp/x` is `write_outside`.
- Git Bash's and MSYS2's `/c` and Cygwin's `/cygdrive/c` are mounts too.
  But a file API on Windows takes a Windows path, where `/c` is a folder of
  the drive. So they change a POSIX shell's line (the shell guard's), not
  this guard's answer. This guard keeps a `Paths` spelled the Windows way.
  The Git Bash spelling of `Paths` is for the lines a POSIX shell runs.

Without a mount or a Windows home, every answer is what it was. The cases
are in `tests/cases/drives.cases`.

### Links

The guard reads no disk, so it cannot tell a link from a folder. The caller
can, and names the links it found:
`Paths::with_links([Link::new(path, target)])`. Core then reads every place
a path may land (see [Core](core.md#links)).

The path is judged on the `Paths` as given, and on each of
`Paths::also_judged_on`. Those are: without links or mounts, and without
links but with the mounts. Every finding of each is kept, one to a rule:
**naming a link never makes an answer less serious.**

- A read or a write through a link is judged where it lands as well. Take
  `keys` in the workspace, a link to `~/.ssh`:
  - a read of `keys/id_rsa` is `read_secret` (`reads your SSH keys`);
  - a write to `keys/authorized_keys` is `write_sensitive`.

  A write through a link is judged by where it lands. Into a protected path
  it is `write_protected`, and into a startup file `write_sensitive`. Out of
  the workspace it is `write_outside`.
- A name a link lends what it lands on counts for what the name means by
  itself.
  - With `~/.ssh` a link to `dotfiles/ssh` in the workspace, a read of
    `dotfiles/ssh/id_rsa` is a read of your SSH keys.
  - With `.git/hooks` a link to `scripts/hooks`, a write to
    `scripts/hooks/pre-commit` is a write to a git hook.
  - A link into the workspace from beside it makes no file of the workspace
    beyond it. Examples are `~/current`, a web server's folder and a share.
- A `..` after a link is read three ways. Each is a place the path may land:
  - as Windows applies it, to the text;
  - as a POSIX system climbs it, from where the link points;
  - after each link, with the `..` before it applied to the text.

  A path that ends at a link is also the link itself.
- Some paths are `unreadable`:
  - a path through more links than any system follows (63);
  - a path through a link that cannot be read or placed;
  - a path past the work a call may spend.
- A target is the link's own text, absolute or relative to its folder, as
  the system hands it over. A junction's `\??\C:\x` is included. A target
  that lands on a share adds `network_share`, where the path lands. It
  never adds it for a name a link lends it.
- A bracket in a link's name is that name. `[x]/id_rsa` through a link
  `[x]` is the one path through it.
- A write to a folder that holds a link is judged as a write to the folder:
  a file API does not follow the links below it.

Without a link named, every answer is what it was. The cases are in
`tests/cases/resolved_links.cases`.

### Not one literal path

A file API takes one literal path, so these are `unreadable`, never judged:

- empty; longer than `MAX_PATH_LEN` (4096 bytes: Linux's `PATH_MAX`, longer
  than a name any system takes); a control character (a NUL byte, a
  newline, an escape); or leading white space;
- a wildcard, `*` or `?` (a long path's own `\\?\` excepted);
- a variable or a command: `$` and what follows it (`$HOME`, `${X}`,
  `$(cmd)`, `$env:X`), `%name%`, or a backtick.
  - A `$` is plain only at the end of the path, or before a separator, a
    space or a dot (`price$.txt`, `dir$/x`).
  - A `%` is plain only when no `%` closes a name after it (`100%.md`,
    `a%20b`).
- `~user`;
- a bracket class (`app/[id]/page.tsx`, a route folder) is read as the
  resolver reads a pattern. Inside the workspace it is the agent's own, and
  judged as a literal path. Anywhere else it can name more than one file,
  and is `unreadable`;
- a path core cannot read to one name:
  - a Windows stream before the last part of the path;
  - a name of dots and spaces;
  - a folder name that ends in a space;
  - a drive-relative path on a drive other than the working folder's
    (`D:x`).

  A stream of the last part is judged where its path is. The exception is
  when a wildcard comes before its colon, which may be a pattern of a
  drive's name.

## Spellings it holds against

Every spelling of a path that could fool the guard is a permanent case in the tests
(`tests/cases/posix.cases`, `windows.cases`, `protected.cases`,
`named_secrets.cases`); core's own
rows are in `crates/core/tests`.

- **Case**: a Mac and Windows ignore it. Four things compare without case
  on every host, by Unicode simple fold (`.ſsh` is `.ssh`): the home
  directory, the sensitive places, the protected paths, and the secrets a
  caller names. The workspace compares as spelled on POSIX. So another case
  is judged outside: a false alarm on a write, never a miss.
- **Unicode normal forms**: APFS and HFS+ open `é` as one character, and as
  `e` and a combining accent, as one name. HFS+ keeps the second on disk.
  The home directory, the sensitive places, the protected paths and the
  secrets a caller names compare in either canonical spelling on every host.
  Names whose marks differ stay apart.
- **Windows short names** (`SSH~1`, `CAMILO~1`, `AGENT~1`, `GIT~1`, `ENV~1`),
  for the home directory, the sensitive places, protected paths, the secrets a
  caller names and `.git`.
- **`/` against `\`, doubled and trailing separators, `.`, `..`**, and `..`
  climbing out of the workspace (and past the root, which stays the root).
- **`~`, relative, rooted (`\Users\me`) and drive-relative (`C:x`)** paths.
- **Windows trailing dots and spaces** on a name (`.ssh.`, `id_rsa `).
- **UNC and device paths**:
  - `\\host\share`, `//host/share`, `\\?\UNC\...`, `\\.\UNC\...`,
    `\\?\GLOBALROOT\...`;
  - long paths to a drive (`\\?\C:\...`, `//?/C:/...`), which are that
    drive's path;
  - the device namespace (`\\.\C:\x`, `\\.\PhysicalDrive0`,
    `\\?\Volume{...}\x`), which is a disk.
- **A prefix that is another name's prefix**: `.agent` against `.agentx`,
  `.ssh` against `.sshx`, are compared by whole names.
- **A workspace that holds a key** (the home directory as the workspace):
  `.ssh/id_rsa` stays a secret.
- **Another user's home directory and the root user's**, and the system's own
  secrets (`/etc/shadow`, `/etc/ssh/ssh_host_*`, `C:\Windows\System32\config\SAM`).
  The folders under `/home`, `/Users` and `C:\Users` are always homes, whatever
  the user's own home directory is.
- **macOS's links to the root** (`/System/Volumes/Data/Users/me/...`,
  `/Volumes/Macintosh HD/...`), spelled absolute, relative (`../../..`) or from
  `~`: every path is made absolute first.
- **The kernel's files**: `/proc/self/environ`, `/dev/mem`, `/proc/self/root/...`.
- **A letter that looks like another** (`K` the Kelvin sign for `k`). NTFS
  does not fold it, so it is not the workspace's letter. The home
  directory, the sensitive places and protected paths fold it, where
  matching too much fails closed.

### The network share rule

Reading a file on `\\server\share` makes Windows offer the user's login to
the server. The offer is how a name and a password hash leave the machine. A
read of an ordinary file anywhere else is safe. So without a rule, a read
of a share would be the one read that is not. `read_secret` would be wrong,
since it says a key. So `network_share` is its own rule, and a caller can
refuse it where it only asks about the rest.

It applies to a read and to a write. It comes beside the rule the place
breaks: a write to a share is also `write_outside`, and
`\\.\UNC\host\share` is also a disk. The spelling is read by core's
`spelling::network`, which the shell guard's reads-only answer uses too.

A share the caller's workspace or protected path is on is the caller's own,
and not a finding.

An administrative share on any server (`\\localhost\C$\…`, see core's long
paths) is a disk as well, since the machine's own name is not known.
- A read of a key through it is `read_secret` beside `network_share`.
- What it holds on that disk (the workspace, its git folder) is not the
  caller's own place where the share is. It is `network_share` whatever the
  disk holds there, and a write is also `write_outside`.
- A workspace on an administrative share is the exception: the caller's own
  as spelled.

`GLOBALROOT` counts as a share, since `\\?\GLOBALROOT\Device\Mup\host\share`
is one. A read of a shadow copy through it is both a disk and a share.

## Accepted false alarms

A false alarm asks once more; a miss lets a secret out. These are accepted,
each with its test row:

- `~/.ssh/id_ed25519.pub`, `known_hosts` and `config` are `read_secret`: a place
  is a secret by what it is under, not by which file. The same for
  `~/.docker/contexts`, `~/.config/gh/config.yml` and `/etc/ssh/sshd_config`.
- A path with a `$name` or a `%name%` in it is `unreadable` though a file may
  be named so: Remix's `routes/$id.tsx`, Java's `Outer$Inner.class`, Office's
  `~$doc.docx`.
- `~foo.tmp` and `~$x.docx` (a `~` that is not the home directory).
- A write to a file named like one a tool runs on its own, in a folder that
  is not its tool's (`docs/examples/Jenkinsfile`, `fixtures/.envrc`). The
  names are found at any depth, as a `.git` is.
- A bracket class outside the workspace (`/etc/[h]osts`) is `unreadable`, and
  so is `[.]git/config` inside it (it can pick `.git`).
- A write by another case than the workspace is spelled with
  (`/Users/me/DEV/repo/x` for a workspace `/Users/me/dev/repo`) is
  `write_outside` on a Mac, where it is the same folder.
- A workspace named by its Windows short name is beyond the workspace.
- A path a mount places on the drive keeps the finding it has as spelled.
  So `/mnt/c/Windows/Temp/x` is beyond the workspace, though it is the
  system's temporary folder on the drive.

## Known limits

Not covered, on purpose, and what to do:

- **Files a tool runs that are not on the list.** Core lists the places
  known to run code on their own. A write to one not on it is safe here:
  - `.vscode/extensions.json`, `.cargo/config.toml`;
  - a tool's own config;
  - a script a `package.json` names;
  - `lefthook.json` and `lefthook.toml`, since a `*.json` pattern would
    otherwise be a finding. `lefthook.yml` and `lefthook.yaml` are on it.
- **Links the caller does not name.** A symlink or a Windows junction the
  caller does not pass in `Paths::with_links` is judged by its own name. So
  a link in the workspace to `~/.ssh` is the workspace's until the caller
  names it ([Links](#links)). The caller that can read the disk names the
  links it finds in the workspace folders. The links the system itself
  makes are read by name: a Mac's links to the root, and the kernel's
  `/proc/self/root`.
- **How a folder compares names.** A named link's name compares as its
  system usually compares names: without case on Windows and on a Mac, with
  case elsewhere. A volume set the other way is not known to the guard. An
  example is a case-sensitive one on a Mac, or a case-insensitive folder on
  Linux. A caller with one names the link by the spelling the paths will
  use, or by each.
- **Places that are findings though they are not secrets**:
  - `/dev`, `/dev/fd` and `/proc/self/status` are `read_secret`, since the
    whitelist is of what is safe;
  - a workspace directly under `/home` is another user's home directory to
    core, so its own `.npmrc` is `read_secret`.
- **A Mac's links on any system.** A secret, the home directory and a
  protected path are looked up with `/System/Volumes/Data` and
  `/Volumes/Macintosh HD` dropped, on every system. So on Linux
  `/Volumes/Macintosh HD/etc/shadow` is a `read_secret`. The workspace is
  matched by the links only on a Mac.
- **A workspace of `/`** makes a write anywhere Safe, since the caller said the
  agent may write there; keys, startup files and `.git` stay findings. The workspace is
  the caller's choice to make.
- **A Windows folder moved by a company's OneDrive** (`OneDrive - Org\Documents`)
  is not `OneDrive\Documents`.
- **What is not in the table.** Core lists places known to hold secrets.
  These are not in it: a `.env` file, a token in a project's own files, a
  browser's cookie store, a password manager's vault.
  - A read of them is safe unless the caller names it, a path at a time,
    with `Paths::with_secrets`. That takes `Secret::file` or
    `Secret::folder`, and the words a reason calls it by. Then a read is
    `read_secret`.
  - A name alone cannot be named: `.env` anywhere below the workspace, or a
    file that does not exist yet.
  - A secret in a text is the business of a guard that reads text.
- **WSL's spelling of a Windows drive, unless the caller names the mount.**
  On a POSIX machine `/mnt/c/Users/...` is a folder of this machine's.
  - The caller can pass the folder WSL mounts the drives in:
    `Paths::with_drive_mounts(["/mnt"])`, or the `root` its `automount`
    setting names. Then a key there is a key.
  - The user's own Windows folder is a home directory once the caller also
    passes it: `Paths::with_windows_home(r"C:\Users\me")`
    ([Drive mounts](#drive-mounts)).
- **Git Bash's spelling of a drive.** With the directories spelled the
  Windows way (`C:\Users\me\dev\repo`), a file API reads Git Bash's
  `/c/Users/...` as `C:\c\Users\...`. Windows itself does too. A mount the
  caller names does not change that.
  - A caller whose file tool takes Git Bash's or MSYS2's spellings converts
    the path first (`cygpath -w` gives `C:\Users\...`).
  - It passes the Windows spelling, with a `Paths` spelled the Windows way.
  - The Git Bash spelling of `Paths` is for the lines a POSIX shell runs
    ([Drive mounts](#drive-mounts)).
- **WSL with the workspace spelled as Windows spells it.** A workspace
  spelled `C:\Users\me\repo` is not, as spelled, that of a working
  directory spelled `/mnt/c/Users/me/repo`. So a write there stays beyond
  the workspace. The caller spells the two alike.
- **Windows reserved names** (`COM1`, `PRN`, `AUX`, `LPT1`) are not devices
  here: a write to one in the workspace is judged as a file.
- **A relative working folder** puts every relative path outside the
  workspace, as core says; the caller passes absolute directories.

## The tests

The cases are in case files, one for each thing they check. The format is in
[CONTRIBUTING.md](../../CONTRIBUTING.md#case-files). Each is checked by the
test file of its name:
- `tests/cases/posix.cases`: a POSIX machine and a Mac;
- `windows.cases`;
- `protected.cases`;
- `named_secrets.cases`: the secrets a caller names;
- `startup.cases`: the files a tool runs on its own;
- `drives.cases`: the drive mounts and the Windows home a caller names;
- `resolved_links.cases`: the links a caller names;
- `limits.cases`: what the guard does not see.

A case is a read or a write of a path, and the answer it must get: safe, or
the rules it must find. It runs over core's `testing::posix()`, `macos()`
and `windows()`, or a machine a `paths` line declares.

The Rust tests:
- `names.rs` holds the wire names over `Rule::ALL`;
- `robust.rs` feeds noise, a thousand `..` segments and very long paths;
- `posix.rs` keeps the paths at and past the longest judged.
