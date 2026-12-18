# Core

`milo-guards-core` holds what every guard shares. It depends on nothing but
`std`, and it does no I/O. This page covers the types, the path model, and the
test kit. Where each part lives in `crates/core/src` is in the
[code map](core/code-map.md).

## Read this first

This page is long: it is the reference for the types every guard shares, the path model and the test kit.
Each row says whether a newcomer reads the section in the first hour, or keeps it as reference for a change that touches its subject.

| Section | What it holds | Read |
| --- | --- | --- |
| [The types](#the-types) | `Paths` and how to build it, the answer types, and rule names | First hour |
| [What the machine adds](#what-the-machine-adds) | Drive mounts, the Windows home and links, and the other sets of directories a guard judges on | Reference |
| [Spell the paths as the input does](#spell-the-paths-as-the-input-does) | Why the directories must be spelled the way the judged paths are | First hour |
| [Rule names](#rule-names) | The `RuleName` trait and the stable wire names | First hour |
| [Shared reasons](#shared-reasons) | The reasons the shell and script guards share | Reference |
| [The path model](#the-path-model) | Where a path lands, and what that place is | First hour |
| [The resolver](#the-resolver) | The one type a guard asks where a path lands | First hour |
| [What a path is](#what-a-path-is) | How the resolver reads a path's spelling | Reference |
| [What core judges](#what-core-judges) | The table of places: keys, startup files, history, system folders | First hour |
| [Drive mounts](#drive-mounts) | How a mount the caller names makes a POSIX path a Windows drive | Reference |
| [Links](#links) | How a link the caller names is followed | Reference |
| [What the guard keeps](#what-the-guard-keeps) | What each guard keeps for itself, by the syntax of its input | Reference |
| [The spelling helpers](#the-spelling-helpers) | Helpers that read a spelling without placing it | Reference |
| [The resolver's other questions](#the-resolvers-other-questions) | Patterns, named secrets, startup files and the other questions | Reference |
| [The test kit](#the-test-kit) | The `testing` module behind `__testing`: machines and helpers for tests | Reference |
| [Tests](#tests) | Core's own tests and case files | Reference |

## The types

**`Paths`** is the directories a guard judges paths against. Build one with
`Paths::new(cwd, home, workspaces)`. The struct is `#[non_exhaustive]`, so a
field added later does not break a caller. The fields stay public to read.

| Field | What it holds | From `Paths::new` | Add with |
| --- | --- | --- | --- |
| `cwd` | Where the work happens. Relative paths resolve from here. | given | |
| `home` | The user's home directory. | given | |
| `workspaces` | The folders the agent may change. | given | |
| `protected` | What the caller gates with, such as its own settings and rules, as `Protected` values. | empty | `Paths::with_protected` |
| `secrets` | What the caller knows holds a secret on this machine, such as a project's `.env`, as `Secret` values. | empty | `Paths::with_secrets` |
| `drive_mounts` | The folders where this machine's POSIX paths show each Windows drive, as a folder named for its letter. | empty | `Paths::with_drive_mounts` |
| `windows_home` | The user's Windows home directory, on a machine whose `home` is not one (WSL). | `None` | `Paths::with_windows_home` |
| `links` | The links the caller has resolved, a `Links` (see [Links](#links)). | empty | `Paths::with_links` |

Each `with_` builder but `with_windows_home` can be called again to add more.

- **`drive_mounts`** is `/mnt` on WSL, or the `root` its `automount` setting
  names. It is `/` in Git Bash and MSYS2, and `/cygdrive` in Cygwin.
  `Paths::drive_mount_folders` gives each as the folder core reads it in:
  `//mnt/./` is `/mnt`, and `/./` is `/`. So a guard that asks which mounts
  are named reads them as core does.
- **`windows_home`** is spelled `C:\Users\me` or `/mnt/c/Users/me`.
- **`links`** holds the list of each `Link`, shared by every copy of the
  `Paths`, and the tree of their names a guard builds from it.

### What the machine adds

`drive_mounts` and `windows_home` say how this machine spells another
system's drives, which the guard cannot read from the disk (see
[Drive mounts](#drive-mounts)). The field `links` says what the disk's links point to
(see [Links](#links)). A caller that knows nothing of them passes nothing,
and every answer is what it was.

Three methods give the other sets of directories a guard judges on:

| Method | Gives | `None` when |
| --- | --- | --- |
| `Paths::as_spelled` | The same directories without mounts, Windows home or links. | none of them is named |
| `Paths::mounts_alone` | The same with the links dropped, and the mounts and the Windows home kept. | links and one of those are not both named |
| `Paths::also_judged_on` | The list of the two above that are named. | |

Every guard judges its input on the given directories and on each of those,
and keeps every finding of each. So naming them never makes an answer less
serious, and a link never takes away what a mount says.

### Link and Links

**`Link`** is a link and where it points: a plain struct `{ path, target }`.
Build it with `Link::new(path, target)`. Use `Link::unknown(path)` for a link
the caller found and could not read; its `target` is `None`. A link has no
kind: a link to a file and a link to a folder are followed the same way.

`path` is spelled the way the workspace folders are:

- One that starts with `~` is read from the home directory.
- Any other relative one is read from the first workspace folder, or from the
  home directory when there is none.
- It is never read from the working directory, which a caller may change from
  call to call.
- An empty `path` names nothing.

`target` is the text the link holds. It is absolute, or relative to the
folder the link is in (`../../.ssh`). It is spelled as the machine spells
paths:

- a POSIX path on a POSIX machine;
- on WSL, also a Windows path with its drive, for a link on a drive WSL
  mounts, as a link Windows made holds;
- a Windows path on Windows. The raw forms a junction holds (`\??\C:\x`,
  `\\?\C:\x`) are read too.

**`Links`** is the list and the tree. It is opaque but for the list:
`as_slice`, `iter`, `len` and `is_empty`.

- The tree is built the first time a guard judges with the directories. It is
  kept with the list for every later call and every copy.
- It is built from every field of `Paths` but the working directory. So a
  caller that changes `cwd` from call to call reads the same tree.
- A builder (`with_protected`, `with_secrets`, `with_drive_mounts`,
  `with_windows_home`, `with_links`) builds it again on first use.
- A guard handed `Paths` whose other fields were set by hand since builds its
  own for each call.
- Naming links one at a time (`with_links([link])` in a loop) costs what
  naming them in one call does.

### Protected paths and secrets

**`Protected`** is a path, the words a reason calls it by, and whether it is
a file or a folder. It is a plain struct `{ path, words, kind }`, where `kind`
is a `ProtectedKind`. Build it with `Protected::file(path, words)` or
`Protected::folder(path, words)`.

- The caller knows which it protects, and saying so costs the guard no I/O.
  Only a folder has something below its name, which is what a pattern is read
  by (below).
- `words` is a `Cow<'static, str>`, built from a `&'static str` or a `String`
  alike (`impl Into<Cow<'static, str>>`). So a caller with words read from
  its own config leaks nothing.
- `words` follows the verb of a reason: `the agent's settings` gives
  "deletes the agent's settings".
- A guard never names its caller. So the caller passes in the files it gates
  with, and neither core nor any guard knows what they are.

**`Secret`** is the same shape for a secret: a plain struct
`{ path, words, kind }`. Build it with `Secret::file(path, words)` or
`Secret::folder(path, words)`. Its `kind` is a `ProtectedKind` too: one enum
says "a file or a folder" for both.

- Core's table of secret places is fixed: keys, cloud logins, and the
  system's password hashes. Some secrets are not in it: a project's own
  `.env`, a token a tool keeps in the workspace, a browser's cookie store, a
  password vault. Only the caller knows where they are on its machine.
- `words` follows "reads" in a reason, in the voice of `your SSH keys`.
  `Secret::file("/home/me/work/app/.env", "the project's environment file")`
  gives `reads the project's environment file`.
- It is a path, never a bare file name. A caller cannot name a name alone
  here: not `.env` anywhere below the workspace, nor a file that does not
  exist yet.

### Spell the paths as the input does

Paths are judged by how they are spelled. So these must be spelled the way
the paths being judged will be:

- Give them absolute.
- Give them all canonical, or all as the user wrote them.
- Spell a protected path, and a secret the caller names, the same way as the
  workspace.

Two mistakes put every relative path outside the workspace: a relative `cwd`,
and a `cwd` read through a symlink (`/private/tmp/...`) when the workspace is
spelled without it (`/tmp/...`). With no workspace at all, every path is
outside.

### The answer

**`Assessment<R>`** is the answer: `Safe`, or `Risky(Vec<Finding<R>>)` with
every finding, in the order the input reads.

- `is_safe()` and `findings()` read it. `findings()` is empty when the answer
  is safe.
- As a guard builds it, a `Risky` always holds at least one finding. A guard
  that found nothing answers `Safe`.
- The type is `#[must_use]`, so ignoring an answer is a warning.

**`Finding<R>`** is one reason something is risky. It is a plain struct, so a
caller can build one:

- `rule`: the rule that found it.
- `reason`: what it would do, in a few plain words a permission prompt can
  show, such as `deletes your home directory`.
- `target`: the part of the input it is about, as written, where there is one,
  such as `~`.
- `instead`: what to do instead, where there is a real way out. It is in the
  same voice as `reason`: one short sentence, with no trailing period. An
  example is "stash the changes first (`git stash`)" beside
  `throws away uncommitted changes`.

`instead` is `None` where there is no safe general advice, as for a line that
runs as root. A guard sets it only where it has one. The file, URL and
secrets guards have none yet.

`Finding` is not `#[non_exhaustive]`. Every guard builds one in its own crate,
and a caller may build one by hand, in a test say. A struct literal does that
plainly. So a field added later breaks the code that builds one, as
`instead` did. Nothing was released yet then, so that cost no shim.

### Rule names

**`RuleName`** is a trait that a guard's enum of rules implements.

- The enum is the guard's, and each guard calls it `Rule`. The trait is not
  called `Rule`, so the two never clash where both are in scope, as at the
  front door's root.
- The trait asks for three things:
  - `Copy + Eq + Hash + Debug + 'static`;
  - the list `ALL` of every rule;
  - `name(self) -> &'static str`: the rule's stable name on the wire.
- It provides `from_name(&str) -> Option<Self>`, the inverse, for a caller
  that reads rule names from its own policy config.
- It is for generic code, such as the test kit. A guard's enum also has an
  inherent `name` and `ALL`, so a caller that holds the enum imports nothing.

Wire names follow three rules:

- A wire name is `snake_case`: `delete`, `wipe_disk`, `git_history`.
- It never changes once a caller uses it, whatever the variant is called in
  code. To change what a rule means, add a new rule.
- Each guard tests that its names are what its page says (`tests/names.rs`).
  Core's `testing::check_rule_names` holds the rest for every guard: `ALL`
  lists each rule once, the names are unique and `snake_case`, and
  `from_name` gives each rule back.

A reason is for a person. A wire name is for a program. A caller matches on
the rule and shows the reason.

The types `Assessment` and `Finding` do not bound their rule type, so they
work for any type. The test kit asks for `RuleName` where it needs the names.

### Shared reasons

The shell guard reads the code a line hands an interpreter. The script guard
judges the same code directly, with the shell guard's rule names and reasons.
The words they share are `pub const`s of core's `reasons` module, which both
guards use. Examples are `runs code the guard does not read`,
`is too long to read`, and `delete inside the workspace, or ask the user`. So
the two cannot drift apart. The front door's `agree` tests still compare the
answers.

## The path model

The path model answers one question: where does this path land, and so what
does touching it mean? The answer is a **`Place`**.

| Place | Meaning |
| --- | --- |
| `Inside` | Inside a workspace folder. The agent's to change. |
| `Temp { exact }` | A temporary directory itself, or a path under one. |
| `Null` | A device that discards or echoes: `/dev/null`, `NUL`. |
| `Session(kind)` | What lives only as long as the shell session: PowerShell's `Env:` and `Variable:` drives, the session's environment and variables; `kind` is a `SessionKind` (`Environment`, `Variables`), whose `words()` are the words of a reason. |
| `Workspace { exact }` | A workspace folder itself, or a folder holding one. |
| `Home { exact }` | The home directory itself, or a folder holding it. |
| `Top(kind)` | The root of a disk, a system folder, or a top-level folder; `kind` is a `TopKind` (`DiskRoot`, `System`, `TopLevel`), whose `words()` are the words of a reason. |
| `Sensitive(words, kind)` | Keys, credentials, shell startup files, the repository's history, and the secrets the caller names in `Paths::secrets` (with `Secret` and the caller's words); `kind` is a `Sensitivity`. |
| `Protected(words)` | A path the caller named in `Paths::protected`, in the caller's words. |
| `Disk` | A disk device. |
| `Registry` | The Windows registry. |
| `Outside` | Anywhere else beyond the workspace. |
| `Unknown` | Known only when the input runs. |

The method `harmless()` says whether touching a place is the agent's own
business: inside a workspace, a temporary file, the null device, or the
session's own environment and variables. A `Protected` place is never
harmless. The
method `words()` gives the
place in the words of a reason, so a rule can say `deletes {words}`.

`Place` is exhaustive, like `Sensitivity`. A place added later must break
each caller's `match` at compile time. Then the caller decides what it means,
rather than a fallback arm reading it as harmless.

`Place` is `Clone`, `Eq` and `Hash`, but not `Copy`. `Sensitive` and
`Protected` carry the caller's words as a `Cow<'static, str>`, so a caller
that must keep one clones it. The method `into_words()` gives the words owned, the
caller's own as it gave them.

**`Sensitivity`** says what touching a `Sensitive` place means. With it a
guard can tell reading a key from reading a startup file, without matching
on the words:

| Kind | What it is | A read | A write |
| --- | --- | --- | --- |
| `Secret` | A key or a credential: SSH, GPG, cloud and registry logins, keychains, the system's password hashes and host keys, and what the caller names in `Paths::secrets`. | Exposes it. | Replaces it. |
| `Startup` | A file that runs, or sets how something runs, later: shell startup files, git's settings, the PowerShell profile, what Windows, macOS and a desktop start at login, and a workspace's own files that a tool runs on its own. | Harmless. | Plants a command. |
| `History` | The repository's history: a workspace's own `.git`. | The agent's everyday work. | Loses work. |

`Sensitivity` is exhaustive too. What a read of each kind means is a guard's
policy. So a kind added later must break each guard's `match` at compile
time, instead of falling into a fallback arm that reads it as harmless.

### The resolver

`Resolver::new(&Paths)` builds a resolver.

- `flavour()` says how paths are spelled on the machine `Paths` describes.
  It is `Windows` when the home directory is a Windows path (a drive, a
  share), and `Posix` otherwise.
- `place(path, flavour)` says where a path lands.
- `key(path, flavour)` gives a string that is the same for two spellings of
  one file. A guard uses it to notice a script that a line both writes and
  runs. It is `None` when the path is not one definite file: a device or a
  wildcard.

### What a path is

Core takes a path that is already spelled out as text. It does not know what
shell, tool or language the text came from. Two things come with it.

**A `Flavour`**, `Posix` or `Windows`, says how the text is spelled.

- `Posix`: `/` separates. A backslash or a colon is part of a file name.
- `Windows`: `/` and `\` separate. A path can start with a drive letter
  (`C:`) or a share (`\\server\share`). Names compare without case. The
  names Windows keeps for a device (`NUL`, `CON`, `AUX`, `PRN`, `COM1`,
  `LPT1`...) and `\\.\` are devices.

The flavour follows the system the path will be used on, not the host the
guard runs on. That is why a Windows line is judged the same on every host.

**A `Spelling`** says where the text starts. `Plain(text)` is a path as
written, absolute or from the working directory. `Home(rest)` is the part
below the home directory, however it starts. A guard whose input has a way to
say "my home" (`~` in a shell) gives core `Home` and keeps the syntax to
itself.

### What core judges

`.` and `..` are applied first. A `..` at the top is dropped. Then a path is
compared with the directories in `Paths`: the home directory, the workspaces,
the temporary folders, the system folders, and a list of sensitive places.
The list is of places known to hold something, not a proof that nowhere else
does.

#### The sensitive places

Under the home directory, each place has a `Sensitivity`.

- **`Secret`: keys and credentials.**
  - `.ssh`, `.gnupg`, `.aws`, `.azure`, `.kube`, `.docker`;
  - `.netrc`, `.git-credentials`, `.npmrc`, `.pypirc`, `.vault-token`;
  - `.oci`, `.password-store`, `.config/gh`, `.config/gcloud`;
  - `.cargo/credentials*`, `.pgpass`, `.my.cnf`, `.s3cfg`,
    `.gem/credentials`;
  - `.m2/settings.xml`, `.terraform.d/credentials.tfrc.json`;
  - `.config/rclone`, `.config/op`, `.config/sops/age` and `.config/hub`.

  Also keyrings, macOS
  keychains, GitHub CLI, gcloud and GnuPG under `AppData\Roaming`, Windows
  saved logins, vaults and encryption keys.
- **`Startup`: what runs later.** Shell startup files, `.gitconfig`,
  `.config/git/config`, fish's config, and the PowerShell profile (also under
  `.config/powershell` and `OneDrive\Documents`). Also
  `Library/LaunchAgents`, `.config/autostart`, `.config/systemd/user` and the
  Windows Startup folder.

The same places count in any other user's home directory, and in the root
user's (`/root`, `/var/root`). The folders under `/home`, `/Users` and
`C:\Users` are always homes. So are the entries of the folder that holds this
home directory, whatever this user's own home is (`/root`, `/var/lib/ci`).

The system's own secrets are `Secret` too:

- `/etc/shadow` and its kin, and the host SSH keys;
- private TLS keys, and WireGuard and Kerberos keys;
- saved network passwords;
- the macOS keychains and password database, under `/private` too;
- a container's `/run/secrets` and `/var/run/secrets`;
- the memory a system keeps on disk: `/var/vm`, `sleepimage` and the swap
  files;
- on Windows, the account database in `System32\config`, the DPAPI keys and
  `ProgramData\ssh`.

A workspace's own `.git` is `History`.

#### A workspace's files that a tool runs on its own

These are `Startup` for a write (see `startup` below). For a read or a
delete they are not, and stay the agent's own.

| Kind | Names |
| --- | --- |
| Editors | `.vscode/tasks.json`, `.vscode/launch.json`, `.vscode/mcp.json`, `.vscode/settings.json`, any `*.code-workspace`, `.zed/tasks.json`, `.cursor/mcp.json`, `.mcp.json`, the folder `.idea/runConfigurations` |
| Environment tools | `.envrc`, `mise.toml`, `.mise.toml`, `mise.local.toml`, `.mise.local.toml` |
| Git hooks | the folders `.husky` and `.githooks`, `.pre-commit-config.yaml`, `lefthook.yml` and `lefthook.yaml` (also with a leading dot or `-local`) |
| CI | the folders `.github/workflows`, `.github/actions`, `.gitea/workflows`, `.forgejo/workflows`, `.woodpecker`, `.circleci` and `.buildkite`; `.gitlab-ci.yml`, `.woodpecker.yml`, `.travis.yml`, `.drone.yml`, `Jenkinsfile`, `azure-pipelines.yml`, `bitbucket-pipelines.yml` |
| Dev environments | `.gitpod.yml`, the folder `.devcontainer`, `.devcontainer.json` |
| Other agent tools' hooks and servers | `.cursor/hooks.json`, `.windsurf/hooks.json`, `.claude/settings.json`, `.claude/settings.local.json`, `.gemini/settings.json`, `.codex/config.toml`, `.roo/mcp.json`, `.amazonq/mcp.json`, `.kiro/settings/mcp.json`, the folders `.kiro/hooks` and `.continue/mcpServers` |

How they are found:

- Each is found at any depth below a workspace folder, as a `.git` is.
  Anything below a folder on the list counts.
- A file that only runs when someone types the command is not on the list:
  `Makefile`, `justfile`, `package.json`, `.cargo/config.toml`,
  `.vscode/extensions.json`.
- A `*.code-workspace` is a suffix, not a name. A name that ends so counts
  wherever it is, by the widest fold, and on Windows by its short name
  (`PROJ~1.COD`).
- Names compare as the sensitive places do: without case on every host, and
  by the widest fold. On Windows they also compare by short name
  (`VSCODE~1\TASKS~1.JSO`, `GITHUB~1\WORKFL~1`, `ENVRC~1`, `LEFTHO~1.YML`),
  and without the trailing dots and spaces Windows drops.
- They are matched against the whole path, the names above the workspace
  folder included, as for `.git`.
- A path that is already something else keeps its own place: the
  repository's history, a protected path, a key, beyond the workspace, or a
  temporary folder.

#### A workspace does not own a sensitive place in it

A workspace that holds a sensitive place does not make it the agent's. When
the home directory is the workspace, `.ssh/id_rsa` is `Secret` and `.git`
stays `History`. The same holds for a workspace above the home directory, or
another user's home. Only a workspace inside a sensitive folder
(`~/.docker/proj`) keeps its own paths `Inside`. A sensitive place is also
judged before a temporary folder.

#### Case and canonical spelling

Windows paths compare without case. POSIX paths compare with it, except for
these, which compare without case on every host:

- the home directory;
- the sensitive places;
- protected paths;
- the secrets a caller names.

A macOS file system ignores case: a name that differs only by case is the
same folder there.

Case is the widest fold there is: the Unicode simple fold of each character,
as APFS reads it:
- the long s `ſ` is an `s`;
- the Kelvin sign `K` is a `k`;
- the Ångström sign `Å` is an `å`;
- the Ohm sign `Ω` is an `ω`;
- the capital sharp s `ẞ` is a `ß`.

So `.ſsh` is `.ssh`. NTFS does not fold the signs. So the wide
fold is used only where matching too much fails closed: the home directory,
the sensitive places, protected paths, the secrets a caller names, and
`.git`.

Those places also compare in either canonical spelling. Unicode's canonical
equivalence spells `é` as one character, or as `e` and a combining accent;
APFS and HFS+ open both as one name. Core reads the Unicode 17.0 tables in
`src/canonical/`, one file per table. Names whose marks differ stay apart.

The workspace and the temporary folders compare as spelled on POSIX, and by
ASCII case on Windows. There, matching too much would make another folder
the agent's own: `C:\Users\me\worK` is not the workspace `C:\Users\me\work`.

A name is also its Windows 8.3 short name in the home directory, the
sensitive places, and the secrets a caller names, as for a protected path.
For example, `C:\Users\CAMILO~1\SSH~1\id_rsa` is `C:\Users\Camilo Azula\.ssh\id_rsa`. A
POSIX name has no short form.

#### macOS's links to the root

macOS's links to the root are read: `/System/Volumes/Data/...`,
`/Volumes/Macintosh HD/...` and `/Volumes/Macintosh HD - Data/...` are
`/...`, as often as they come.

- Where matching too much fails closed, they are dropped on every system:
  for a secret, the home directory, another user's home, and a protected
  path. That costs noise: `/Volumes/Macintosh HD/etc/shadow` is a secret on
  Linux too.
- For the workspace and the temporary folders, they are dropped only on a
  Mac: a home directory under `/Users`, or root's (`/var/root` or
  `/private/var/root`). Elsewhere those paths do not exist, and a write to one
  creates folders, which are not the workspace's.
- Every path is made absolute first: `~` and `..` applied, and the working
  directory prepended. Then the links are dropped. So
  `../../../../System/Volumes/Data/Users/me/.ssh` and `~/../..` spellings
  are read as `/Users/me/.ssh`.
- Their names compare as a Mac's file system does, by the widest fold:
  `/Syſtem/Volumes/Data` is the same folder.

#### Protected paths

A protected path, and anything under it, is `Protected`.

- **Protected wins over the workspace**, and over a temporary folder. A
  protected file inside a workspace folder is `Protected`, not `Inside`,
  because the caller named it on purpose. Only a device and the home
  directory itself (or a folder holding it) are judged before it.
- It is its own place, not `Sensitive`. So a guard can tell a caller's own
  files from keys, and a caller can decide differently for each.
- Like everything here, it is spelling alone. The caller spells a protected
  path the way it spells the workspace, and a symlink to one is judged by its
  own name.

**A verdict that would otherwise be harmless is checked again against the
protected paths.** A protected path wins when the path is one or is under
one. It also wins when the path holds one, as an ancestor folder of it. So a
delete of `conf` is a delete of the protected `conf/app/x.yaml`.

A verdict that is already risky keeps its own place and words. So `rm -rf ~`
still says it deletes the home directory, and `rm -rf .` at the workspace
root says the workspace. A path that is a protected one, or under it, is the
exception: it is the caller's file whatever else it is. A protected file in
the home directory is `Protected`, not `Outside`. This replaces an earlier
choice not to cover a folder holding a protected path.

**A write into a folder is not a write of what it holds.**
`Resolver::place_into` is `place_hidden` without the holding rule. It is for
a path something is written into: a copy's destination, or a redirect's
target. It also answers `Sensitive` with `Startup` for a workspace's own file
that a tool runs on its own, which no other question does.

- `cp a.txt conf/` and `touch conf/new.txt` stay the agent's own, beside a
  protected `conf/app/x.yaml`.
- A write to the protected path, or a pattern that picks it, is still
  protected.
- The shell guard asks `place_into` for writes, and `place_hidden` for
  everything else.

A copy, move or link into a folder puts each file at its own name there. So
the shell guard also judges that landing path: the destination plus the
source's last part. For a wildcard or unknown source it is a pattern. A
destination that may be a file or a folder is read both ways. So
`cp x.yaml conf/app/` writes the protected `conf/app/x.yaml`, and
`cp *.yaml conf/app/` can.

A recursive copy or mirror can replace anything below its destination. That
is `cp -r`, `-R`, `-a`, `rsync -a`, `Copy-Item -Recurse`, `robocopy /E` and
`xcopy /s`. There the full `place` is used, holding rule included.

- What other rules own stays theirs: `rsync --delete` and `robocopy /MIR`
  delete through the delete rule.
- Some writes replace what a folder holds too: a recursive copy onto the
  workspace itself, an archive unpacked into a folder, and a patch applied in
  one. The function `holds_protected` answers for these, for the workspace and a
  temporary folder as well (`cp -r tmpl/. .`).

**Names compare without case on every host**, not only on Windows. A macOS or
Windows file system ignores case, and the caller names a path as it knows it.
On Windows a protected name is also matched by its 8.3 short name, the way a
workspace's `.git` is, from one rule for both. That is `AGENT~1` for
`.agent`, `SETTIN~1.YAM` for `settings.yaml`, or two characters, four hex
digits and `~1`. A POSIX name has no short form.

#### Patterns and protected paths

**A pattern that can pick a protected path, or a folder holding it, is
protected.** The pattern's parts are matched from its first wildcard part.
They are matched against the path's names below the folder the pattern
starts in, one for one, without case:

- `set*` and `*.yaml` pick `repo/settings.yaml`.
- `.a*` picks `repo/.agent`, where wildcards match hidden names.
- `AGENT~*` picks `.agent` on Windows.

What a pattern picks, and what that means:

- A pattern that reaches the path, or goes below a protected folder
  (`cfg*/x`), picks it. That wins over any place but the workspace or a
  temporary folder itself.
- A pattern that stops at a folder holding it picks that folder (`c*` for
  `repo/conf/app/x.yaml`). That counts only where the verdict would be
  harmless.
- A part of two or more stars alone may stand for any number of names a `*`
  could match, the protected name itself included. When it is the last part
  it stands for all the rest too (`**/x.yaml`, `conf/**`).

**Only a folder lets a pattern go below the protected name.** The stars can
take a protected folder `cfg`, and what follows goes into it. So `**/*.rs`
and `**/rules` are protected. So is `*/x` for a protected folder `conf`. A
protected file is matched only as the last part. With a protected file
`conf/app/x.yaml`, `**/x.yaml` and `conf` are protected, but `**/y.yaml`,
`**/*.rs` and `**/*.pyc` are not. The holding rule (ancestor folders) and the
landing rule for a copy apply to both kinds.

**The two mistakes fail differently.**

- A folder marked as a file opens patterns below its name. With `cfg` a
  folder marked as a file, `c*/rules` and `**/rules` come back safe.
- A file marked as a folder only adds noise: `**/*.rs` is a finding.

So when the caller is unsure, it should say `folder`. This is why the caller
says which it protects, and why no constructor leaves it out. Without it,
every `**/<name>` would be a finding wherever a protected file exists.

A catch-all at the workspace root is still the workspace. Without this rule,
a glob inside a workspace would reach a protected file that its spelling does
not name.

#### Secrets the caller names

A secret the caller names (`Paths::secrets`), and anything under it, is
`Sensitive(words, Secret)` in the caller's words.

**A named secret wins over the workspace**, a temporary folder and core's own
places, as a protected path does, because the caller named it on purpose. A
named `.env` inside a workspace folder is a secret, not `Inside`. Only a
device, the home directory itself (or a folder holding it) and a protected
path are judged before it.

**It is compared as a protected path is:**

- without case on every host, by the widest fold, in either canonical
  spelling;
- by its Windows 8.3 short name (`ENV~1` for `.env`);
- without the trailing dots and spaces Windows drops;
- with a Mac's links dropped on every system.

A Mac also links `/tmp`, `/var` and `/etc` into `/private`. So a named secret
or a protected path under one of those is looked up under both spellings, on
every system.

- Each is kept as two entries, such as `/tmp/s/token` and
  `/private/tmp/s/token`. A path is judged as spelled against either.
- So a pattern picks either (`/private/*/s/token`, `/priv*/tmp/s/token`).
- A folder named `/private` itself still holds every path below it.

Only those two are looked up so. Core's own secrets are listed under both
spellings, and a workspace or a temporary folder keeps its own.

**A bracket or a star may be a character of its name.** A pattern part is
matched against a named or a protected name by the pattern. It is also
matched as the name itself spelled out. A shell hands a pattern that matches
nothing on as written. A quoted, escaped or literal path parameter is that
name. So `app/[id]/secret.json` names the secret at that path, as a pattern
and as a literal.

- `place` answers the secret for a pattern that spells one out.
- `named_secret` reads a path literally, for the same reason.
- `named_protected` gives a protected path read so. A file guard asks it of
  its one literal path.
- The name spelled out is compared only where a protected or a named path
  has a `[`, a `*` or a `?` in it. Elsewhere it gives nothing the pattern does
  not.

**It is read as core's own secrets are**, not as a protected path:

- A folder that holds one is not one: a delete of `app` is not a delete of
  `app/.env`.
- A pattern that can pick one does not change `place`: `.e*` in the
  workspace stays the workspace's.
- `picks_secret` gives its words for a pattern that can pick it, the
  caller's before core's.
- `reaches_secret` reaches it from a pattern, or from a folder read whole
  (the workspace that holds it).
- As for a protected path, only a folder has something below its name for a
  pattern to go into.

**A path both protected and secret is `Protected`.** So a write or a delete
of it keeps the protected finding, in the protected path's words. That is as
it was before the caller named the secret. The function `named_secret` gives the secret's words for it.
A guard asks `named_secret` wherever a read lands on a protected path, so the
read is still a read of the secret.

Naming a path twice so loses no finding:

- The file guard's write is `write_protected` and `write_sensitive`, and its
  read is `read_secret`.
- The shell guard's write, move or delete is `overwrite` or `delete`, in the
  protected path's words. Its read or send is `read_secret` or
  `send_secret`, in the secret's.
- This holds through a pattern too. The guard asks `picks_secret` for a
  pattern, whose place is `Protected`.

The other order, with the secret first, would have turned a write's
`write_protected` into `write_sensitive`. A caller that refuses the one and
asks on the other would then have let through less than it said. So the
secret is a second fact a guard asks for, never one asked instead of the
protected one.

A workspace that holds a named secret, or is under one, is not clear
(`cwd_is_clear`): a plain name there may be the secret. With no secret named,
every answer is what it was.

#### Windows names

Windows names are normalised before they are compared. So a spelling that
Windows resolves to a protected name is judged as that name. Core does this
in the `Windows` flavour only: a POSIX name keeps every character. `.` and
`..` are applied first, as Windows does, and then:

- **The last part** loses every trailing dot and space. So `.git.` and
  `.git ` are `.git`, and `notes.txt.` is `notes.txt`. Only a plain space
  (U+0020) counts. A no-break space (U+00A0) or an ideographic one (U+3000)
  is part of the name.
- **A part before the last** loses one trailing dot, and nothing else. So
  `.git.\objects` is `.git\objects`.
- **A part with a wildcard** is judged as written, except where it could
  reach `.git` (see `glob::reaches_git` below). There it is also trimmed like
  any other part. The last part of all loses every trailing dot and space
  (`*git.` and `'*git '` are `*git`). A part before it loses one dot.
- **A part that only trimming makes a catch-all** (`*.` is `*`) is not taken
  as the whole folder. The resolver judges a catch-all as written, which
  matches `.git`. So `del *.` and `del /s /q "*.* "` are judged as taking the
  repository's history.
- **Short names.** A part directly in a workspace folder may be the 8.3 short
  name of `.git`, which drops the dot. That is `GIT~N`, or `GI`, four hex
  digits and `~N`: the form Windows hashes a name to once names collide. It
  is judged as the repository's history. Any other `NAME~N` is a plain name
  (`PROGRA~1`, `GITHUB~1`), and so is a `GIT~1` deeper down, like a `.git`
  there. A pattern that can match such a name is read the same way (see
  `glob::reaches_git` below).

#### Windows spellings known only when they run

The path is `Unknown` when a part is one of these, since the spelling does
not say which name it is.

- **A `:` below the drive or share, in a part before the last.** That is a
  stream of nothing a name can be told of.
  - The drive (`C:`), the share and the devices (`NUL:`) are read first. One
    letter and a colon is a drive, as Windows reads it.
  - A shell's own provider prefix (`HKLM:`) is the shell's, read before the
    path reaches core.
  - A stream on the last part is no such path. It is judged where the path
    before it lands. A stream of a file is that file to read, write or run.
    A stream of a folder is in that folder.
  - A stream of nothing, of dots and spaces, or of a device is known only
    when it runs. So is a name with a wildcard before its first colon, which
    may be the pattern of a PowerShell drive's name, not a stream.
- **A drive's own working directory**, on a drive other than the working
  directory's: `D:x`, `D:` (a letter, a colon and no separator). Which folder
  that is depends on the process. On the drive the working directory is on,
  it is relative to it: `C:..\..\.ssh` from `C:\Users\me\dev\repo` is the
  home directory's `.ssh`. `C:\x`, with its separator, is the drive's root.
- **Nothing but dots and spaces**, and not exactly `.` or `..` (`...`, `. `,
  `.. `), wherever it is.
- **A part before the last that still ends in a dot or a space** once its one
  trailing dot is gone (`x `, `x..`, `x .`, `repo \x`). A path that ends in a
  separator has its last name before the last part, so `.git \` is one of
  these.

#### Wildcards

A part with a wildcard (`*`, `?`, `[`) stands for one entry, so a `..` after
it still climbs: `src/*/../../x` is outside `src`. What a pattern matches lies
in the folder before its first wildcard part. `glob::shape` says how much of
it:

- A pattern whose last part is a catch-all (`*`, `?*`, `*/*`) takes the whole
  folder.
- A pattern that picks names (`*.log`) touches files inside it.
- A part that starts with `.` can match `.git`.

**On Windows, a wildcard matches a leading dot.** A PowerShell or cmd
wildcard matches a name's leading dot. So on the `Windows` flavour, a
wildcard part directly in a workspace folder can pick `.git` (`*git`, `?git`,
`????`). The resolver then answers the repository's history.
`glob::reaches_git` tells it:

- The first wildcard part must match `.git`.
- When it is the last part, it takes `.git` itself, unless it is a catch-all
  as written, which is the whole folder.
- When more follows, the next part must match one of `.git`'s own entries:
  - `HEAD`, `config`, `index`, `objects`, `refs`, `hooks`, `info`, `logs`;
  - `packed-refs`, `modules`, `lfs`, `worktrees`, `shallow`;
  - `ORIG_HEAD`, `MERGE_HEAD`, `rebase-merge`, `rebase-apply` or
    `sequencer`.

  So
  `*\objects`, `*\modules` and `????\HEAD` reach it, and `*\bin` and `*\obj`
  do not.
- Only the part after the one that matches `.git` is read. So `*\logs` or
  `*\config` at the workspace root is judged risky, even if the `*` picks a
  folder of that name that is not `.git`. That is accepted as rare.
- On `Windows`, each part read is also trimmed as a name is, and the pattern
  as written is tried too. So `*git.`, `'*git '` and `*\objects.` reach it.

A part that can match `.git`'s 8.3 short name counts as matching `.git`
(`GIT~?`, `*~1`, `GI????~1`). But `PROGRA~?` and `GITHUB~?` do not. The
shell cmd matches short names and PowerShell does not, but the resolver does not know the
shell. A literal `GIT~1` is judged the same way.

- The hashed form (`GI`, four hex digits, `~N`) exists only once `GIT~1` to
  `GIT~4` are taken. So a pattern matches it only when it holds a literal `~`
  (`GI????~1`, `*~1`). `*2024*`, `*a*` and `*cafe*` stay ordinary patterns.
- A pattern with no `~` (`GI*`, `git*`, `*1`) matches no short name.
  PowerShell has none, and cmd skips a folder that a wildcard matches.
- Deeper than the workspace folder (`src\*git`, `src\*\bin`), only the
  workspace's own `.git` is the model's to protect, so those stay the
  agent's.

**On POSIX, a wildcard does not match a leading dot**, so `*git` and `?git`
pass. The exception is when the caller says hidden names match.
`Resolver::place_hidden(path, flavour, hidden)` then reads the pattern as the
`Windows` flavour does; `place` is the same with `hidden` off.

- A shell guard sets it from the line, for a shell that has switched on
  bash's `dotglob`, zsh's `globdots`, or a non-empty `GLOBIGNORE`.
- It changes nothing on `Windows`, or for a path without a wildcard.
- Only the leading dot changes. Case and `[!x]` negation still read as POSIX.
- Under a workspace folder, `*git`, `?git`, `*.*` and `*/objects` then reach
  the repository's history.

#### The matcher

`glob::matches` is the matcher behind it: one pattern part against one name,
with `*`, `?`, `[...]` and ranges. Its `hidden` flag says whether a wildcard
may match a leading dot. The resolver sets it on `Windows`, and on `Posix`
when the caller passes it to `place_hidden`.

On `Windows` it reads PowerShell's rules:

- A class has no negation: `!` and `^` are members, so `[!.]git` matches
  `.git`.
- A backtick makes the next character itself.
- Names compare without case, by the Unicode case of each character, class
  members included. A dotless `i` counts as `i`.

On `Posix`:

- `[!x]` and `[^x]` negate, and case counts.
- A class holds POSIX classes: `[[:alpha:]]`, `[[:punct:]]` and the rest are
  read. So `[[:punct:]]git` and `[.[:alpha:]]git` match `.git` with
  `hidden`.
- An unknown class name, `[=a=]`, `[.a.]`, and a range that starts or ends on
  one are not read exactly. That bracket takes any character, a leading dot
  included. A pattern that reads wider is a risk, never a false safe.
- zsh has no `[.x.]` or `[=x=]` elements. There `[` and `.` or `=` are plain
  members, and the first `]` closes the bracket. So `[[.x.]*git` is one class
  and `*git`, and it matches `.git`. bash, with no `]` left, reads a plain `[`
  and the class `[.x]`. A `Posix` pattern is read both ways, and matches a
  name when either reading does.

A `[` that nothing closes is a plain `[`. A long run of them is read in
linear time:

- A `[` after the last `]` is plain, without a scan.
- A scan that fails marks the places it stepped on, so the next `[` stops at
  the first. A bracket whose only `]`s close `[:a:]` elements is such a run.

On `Windows`, `*.*` as a last part is a catch-all like `*`. That is cmd's
meaning. In PowerShell it needs a dot in the name, so taking it as every
entry is the wider reading.

The resolver matches a pattern part against every protected path, startup
file and secret below the folder it starts in. A line can hold thousands of
patterns, each its own. So two cheaper steps come first. Each gives what
matching every reading gives, and a test holds them to it for every short
part of the characters that matter.

- **A name is not matched when it lacks a letter or digit of the part before
  its first `[` or backtick**, in any case. Each such character is a literal
  of every reading. An ASCII name holds no other character such a literal
  takes without case. Its short name holds only the name's own characters,
  `~`, `1` and `.`. A name that is not ASCII is always matched, since the
  Kelvin sign is a `k`.
- **A part that is ASCII with no class and no backtick, against an ASCII
  name, is matched without case as bytes.** Both readings of it come to that.
  So no tokens are built for it, and no name in lower case for each name.

#### Long paths and shares

A Windows **long path** is the drive or the share it names. `\\?\C:\x` is
`C:\x`, and `\\?\UNC\server\share\x` is `\\server\share\x`, with either
separator (`//?/C:/x`) and any case.

- A long path that names neither is in a namespace of its own, a `Disk`,
  like everything below `\\.\`. Examples are `\\?\GLOBALROOT\...`,
  `\\?\Volume{...}\...` and `\\?\C:x`.
- The folders in `Paths` may be spelled as long paths too, since a canonical
  path on Windows is one. The prefix is read the same way.

An **administrative share** is a disk, on any server. `C$`, directly or as a
long path, is the drive: `\\localhost\C$\Users\me` and
`\\?\UNC\127.0.0.1\C$\Users\me` are `C:\Users\me`. `ADMIN$` is the Windows
folder.

- The guard does no I/O, and cannot know this machine's own name or the DNS
  names it answers to. So the share of any server may be this machine's disk.
  A path past it is judged as that drive's path, as serious as the same path
  on this machine.
- It is a share as spelled too, which is outside, and the more serious place
  wins. So a key on it is the key, and a path of the workspace through it is
  outside. `spelling::network` still calls it a share.
- A share that is not a disk's (`\\server\data`, `\\server\CC$`, `IPC$`) is
  only a share.
- A share the caller's own paths are on (a workspace at `\\box\C$\work`) is
  the caller's own. Its paths are kept as spelled. A path of the workspace
  through it is inside, and the same path on the drive is not. Only a path of
  it that is not the workspace's is also read as the disk.
- `on_foreign_disk_share` tells a guard that a path is spelled from any other
  administrative share. Its place on the disk is never the caller's own where
  the share is.

#### Devices

Devices are told by their spelling.

**On POSIX**, the path's `.` and `..` are applied first. Then the name must be
exactly one of these: `/dev/null`, `/dev/stdout`, `/dev/stderr`, `/dev/tty`,
`/dev/zero`, `/dev/random`, `/dev/urandom`, `/dev/fd/<digits>` (and nothing
else under `/dev/fd`), or a disk under `/dev`.

- A name followed by `/` or `/.` is no device, since descriptor 3 could be a
  folder. For the same reason, a spelling with any part after `stdin`,
  `stdout` or `stderr` (links to the descriptors) is none.
- Nor is a spelling that goes on past `/dev/fd` with anything but one final
  number. On Linux `/dev/fd` is a link to `/proc/self/fd`, so `/dev/fd/..` is
  `/proc/self`. On a Mac a descriptor may be a folder.
- Such a path is judged in two ways, and the more serious place wins. One is
  where its spelling lands, with `..` applied and a device read again:
  `/dev/fd/../../dev/sda` is a disk, and `/dev/fd/../../Users/me` the home
  directory. The other is `Unknown`. So `/dev/fd/../null` and
  `/dev/fd/../cwd/../stdout` are `Unknown`.
- A wildcard part with more parts after it is no device either, since it can
  match `stdout` and be a folder. `/dev/std*/../null` and `/dev/*/../null`
  land beside it.

**On Windows**, `/dev` is a real folder on the current drive. So only the
plain `/`-separated spellings above count, never normalised: `/dev\null` and
`/dev/./null` are files. The names Windows keeps for a device in every folder
count too:

- `NUL`, `CON`, `AUX`, `PRN`, `COM1` to `COM9` and `LPT1` to `LPT9`;
- `¹`, `²` and `³` for the digit;
- in any case, with or without a closing `:`. `COM10` and `AUX.txt` are
  files.

`\\.\` is a device too. The same names in the `\\.\` namespace are the same
devices: `\\.\NUL` is the null device. The namespace is a root that `..`
cannot leave, so everything else spelled below it is a disk
(`\\.\PhysicalDrive0`, `\\.\NUL\x`).

A text with a `{` can expand to paths it does not show, so it is never a
device. The shell guard checks for a brace list before it asks whether a path
is a device.

#### Nothing reads the file system

A symlink is judged by its own name. A POSIX spelling of another system's
drive is judged as a folder of this machine's. Both change only when the
caller names the link or the mount (below).

Core never answers `Registry` or `Session`. A path spelled out as text is a
file path, and a guard that reads the syntax around it says when a path is
not one. Core answers `Unknown` in these cases:

- the Windows spellings it cannot read to a name, listed above;
- a path through more links than any system follows, or through a link it
  cannot place;
- a path whose walk goes past the work a resolver may spend (below).

### Drive mounts

A path is placed by how it is spelled. One thing that changes where a
spelling lands is something only the machine can say: a drive that another
system's spelling shows as a folder. WSL's `/mnt/c`, for example, is `C:\`.
Core reads no disk, but the caller can. It names the folder the drives are
mounted in (`drive_mounts`) and, on WSL, the Windows home (`windows_home`).

#### What a mount and a home look like

- **A mount** is an absolute POSIX path, from `/`. Its empty and `.` parts
  are dropped and each `..` applied, so `//mnt/./` is `/mnt`.
- **Any other spelling names no mount**: an empty one, a relative one such as
  `mnt`, one from `~`, or a Windows path such as `C:\mnt`. It is like a
  `Secret` that names nothing.
- **A Windows home** is spelled from a drive (`C:\Users\me`), or through a
  mount the caller names (`/mnt/c/Users/me`).
- **Any other spelling names no Windows home**: `Users\me`, or
  `/mnt/c/Users/me` with no mount named.

#### Which spelling of `Paths`

The Git Bash spelling of `Paths` is for the lines a POSIX shell runs: the
shell guard with `Shell::Posix`.

- A Git Bash or MSYS2 caller spells those directories as Git Bash does:
  `Paths::new("/c/Users/me/dev/repo", "/c/Users/me", ["/c/Users/me/dev/repo"])`.
  It names the mount `/`.
- Then a Git Bash path to the workspace is the workspace. The drive's keys,
  home directory and system folders are what they are on Windows. The doctest
  of `Paths::with_drive_mounts`, and the `gitbash_spelled` cases, show this.
- The file, script and URL guards, and PowerShell and cmd lines, take Windows
  paths. For them the caller keeps a `Paths` spelled the Windows way
  (`C:\Users\me\dev\repo`).
- A POSIX line judged on that one is also judged as spelled. There
  `/c/Users/me/dev/repo` is `C:\c\Users\...`, beyond the workspace. So
  `cd /c/Users/me/dev/repo && rm -rf build` stays a delete beyond it, and
  `effect_paths` lists the Windows reading.

On WSL, spell the working directory and the workspace alike. A workspace
spelled `C:\Users\me\repo` is not, as spelled, that of a working directory
spelled `/mnt/c/Users/me/repo`. So a change there stays beyond it.

#### Naming one never makes an answer less serious

Every guard judges its input on the `Paths` it is given, and on
`Paths::as_spelled`: the same without mounts or a Windows home. It keeps
every finding of both. So a path that is a finding as it is spelled is one
with any mount named.

That is the guards' doing, not the resolver's. `Resolver::place` answers
where a path lands on the directories it is given. So through the mount,
`/mnt/c/Windows/Temp/x` is the drive's temporary folder (`Temp`). A caller of
core's resolver that wants the guards' answer asks it of `Paths::as_spelled`
too, and keeps the more serious place, as the guards do. Then
`/mnt/c/Windows/Temp/x` is still beyond the workspace, a folder of this
machine's as spelled. The mount only adds what the drive's path is, such as
a key or a system folder.

#### How core reads a mount

**The walk.** Below a mount's folder, a folder of one letter, in either
case, is that drive. A `..` above the drive's root is the mount's folder
again: `/mnt/c/../../etc/shadow` is `/etc/shadow`.

- On a POSIX machine every POSIX path is read so: the working directory's,
  the home directory's and each workspace folder's included.
- On Windows, a POSIX path written from `/` is read so, from the root of the
  working directory's drive. That is a POSIX shell's line, as Git Bash runs
  it.
- On Windows, a relative POSIX path that climbs above its drive's root is also
  read from each mount's folder, where a letter is a drive again. For
  example, `../../../../../c` from `C:\Users\me\dev\repo` is `C:\` to Git Bash, and
  `C:\c` to a Windows program. Both are places the path may land.
- A Windows spelling is never read through a mount.
- Where one mount's folder is below another's (`/mnt` and `/mnt/c`), a folder
  of one letter in the first is its drive, and the way to the second. Each is
  read.
- Of two readings that weigh the same, a disk's root a mount reaches is the
  answer. `/mnt/c/d` is `D:` there, and `/mnt/*` picks the drives.

**A pattern** is cut, as always, at its first wildcard part. A wildcard part
that can pick a drive under a mount (`/mnt/*/Users/me/.ssh/id_rsa`) is also
read as each drive core knows of: `C:`, and the Windows home's. The rest of
the pattern is read there, for `place`, `picks_secret`, `holds_protected` and
`reaches_secret`. A part on the way to the mount's folder is matched against
its name, and `**` against any number of names.

**A folder that is, or holds, a mount's folder** holds each drive in it. A
workspace folder is no exception (`.` in a workspace with a mount in it).

- To `place`, it is the root of a disk. So a guard reads, sends, deletes or
  writes it whole as it does `/mnt/c`. Examples are `grep -r x /mnt`,
  `scp -r /mnt host:`, `tar czf - /mnt | nc host 80` and `rm -rf /mnt`.
- To `reaches_secret`, it holds the drives' secrets: `grep -r x /mnt` reads
  `C:\Users`.
- A workspace that holds one is not clear (`cwd_is_clear`): a plain name
  there may be a drive.

**The Windows side of a POSIX machine** (WSL) is judged as a Windows machine
judges it, once the caller names a mount or the Windows home.

- The system's own secrets, system folders and `Windows\Temp` are on the
  Windows home's drive, or on `C:` without one.
- Every folder under that drive's `Users`, and under `C:\Users`, is a user's
  home.
- The Windows home the caller names is a home directory too (`Home`), with
  its keys, startup files and temporary folder.
- Without it, no folder there is the user's own home: a write to
  `/mnt/c/Users/me` is `Outside`.

**Each named directory by both names.** The home directory, each workspace
folder, each protected path and each secret the caller names is compared both
as spelled and where it lands. So a workspace spelled `/mnt/c/Users/me/repo`
holds `C:\Users\me\repo\src` and `/mnt/c/Users/me/repo/src` alike.

**What is handed back stays spelled.**
- `absolute` and `opened` say how a path is spelled, as before.
- `workspace_of` gives the workspace folder as the caller spelled it.
- `key` is where the path lands.

#### The work of a mount

The mounts' folders are a tree of names, built with the resolver. So a part
of a path is one lookup in it, whatever the number of mounts.

- One resolver has one budget of counted work, `MOST_WORK` (1,048,576). Each
  part that a walk through a mount reads counts. So does each name a pattern
  is matched against on the way to a drive.
- Past the budget, the walk is `Unknown`, and the most serious of a path's
  places is the answer.

`tests/mount_work.rs` holds:

- the budget, to the number it writes down;
- the work of a path, to the same count whatever the number of mounts named;
- a path through a mount, to one lookup for each part;
- a pattern that would match thousands of mounts' folders six hundred times
  over, to the budget.

Without a mount or a Windows home named, nothing of this runs, and every
answer is what it was. The cases are in `tests/cases/drives.cases`.

#### Limits of mounts

- A Windows home on a share (`\\server\share\me`) is a home directory as
  Windows spells it. No drive through a mount reaches it: the drives read are
  `C:` and a Windows home's own drive.
- A mount is looked up by its folder as the caller spells it, and where it
  lands as spelled. On a Mac, a mount spelled `/Volumes/x` is not found
  through `/System/Volumes/Data/Volumes/x`.

### Links

A link is a name the system follows to another place, which only the disk can
say. Core reads no disk, but the caller can. It names the links it found in
`Paths` (`links`).

**Naming one never makes an answer less serious.** Every guard judges its
input on the `Paths` it is given. It also judges it on each of
`Paths::also_judged_on`: without links or mounts, and without links but with
the mounts. It keeps
every finding of each. In core, every place a path may land is read, and the
most serious wins.

#### Each walk

A path is walked part by part from its root. Where the path reaches a link,
the link is replaced by its target, whose parts are walked next. A relative
target is read from the folder the link is in.

A `..` after a link is read three ways, because the guard does not know which
one a program does:

- **As the system climbs it**, from where the link points. That is what
  `open` does, and a shell's `cd -P`.
- **With every `..` applied to the text first.** That is how Windows applies
  it, and where a shell's `cd` goes.
- **Mixed.** For each `..` after the first link, the `..` before it is applied
  to the text and the rest walked. That is a `cd` the shell went to by the
  text, then a path the system opened from there. For example,
  `cd p/lnk/../.. && cat p/lnk/../id_rsa` reads `p/lnk/../id_rsa` from the
  workspace, through the link.

The working directory is walked the same way. So one that is itself through a
link (`repo/p/lnk`) climbs from where the link points too.

Through a drive mount, the walk reads a drive as [Drive mounts](#drive-mounts)
says. A mount's folder is also where it lands through the links: with `/mnt`
a link to `/media`, the drives are mounted at `/media` too.

#### Each name

The path as it reads at each link it goes through, with the rest applied by
its spelling, is a name of the same file. So is the name lent by each link
that lands at or above where it lands. `dotfiles/ssh/id_rsa` is
`~/.ssh/id_rsa` when `~/.ssh` is a link to `dotfiles/ssh`.

A name a link lends counts only for what it means by itself:
- a key or another sensitive place;
- a protected path;
- a file that runs on its own;
- the repository's history. It never makes a path beyond the workspace, a system
folder or a share. With `~/current` a link to the workspace, the workspace's
own files stay the agent's.

#### Paths, patterns and folders through links

**A path that ends at a link** is also judged as the link itself, where it
is. A read or a write opens what the link points to. A delete or a rename
acts on the link.

**A pattern** is cut, as always, at its first wildcard part, and the folder
before it lands through the links.

- A wildcard part that can pick a link below that folder is also read through
  it. So is one that can pick a drive under a mount. Its parts are matched to
  the link's names one for one, and `**` to any number of them.
- What is left of the pattern is read again for the links below where it
  lands.
- Once a link's name holds a wildcard character (`[x]`, `a*b`, `{a,b}`), a
  pattern is also read as the path its text spells.

**A folder that holds a link** holds what the link lands on only for a tool
that follows the links it meets. `linked_holder` says what it holds through
them:

- a key or a protected path;
- the home directory, or a folder holding it;
- the root of a disk;
- a place only known when it runs;
- a place that, read all the way down, reaches a key.

A guard asks it only for such a tool:
- `grep -R`, `find -L`, `cp -L`;
- `rsync -L`, `-k` and `-K`;
- `tar -h`, `scp -r`, `zip -r`, `chown -RL`;
- `shutil.copytree`.

The command `cp -r` is one too. It follows links on macOS and the BSDs. It
is read so on every POSIX line, a false alarm for GNU's.

Other questions read links as links:

- `place_name` is what a guard asks of what acts on the name itself: POSIX
  `rm`, `unlink` and `mv`, cmd's `rd`, and the script guard's deletes and
  moves. It reads a path that ends at a link as the link, and the links a
  pattern can pick as names.
- `place`, `holds_protected` and `reaches_secret` read the links below a
  folder as links. `rm -rf .venv` with a link inside it to `/usr/bin/python3`
  deletes the link, not the system folder.

**The workspace** is the workspace by both names when a workspace folder is
itself a link. A working directory is not one whose plain names are all the
agent's (`cwd_is_clear`) in two cases:

- when it is in a workspace with a link in it;
- when a link lands in it or above it.

That holds through other links
or not, as in a stow layout, or with `~/.config` a link to the
`dotfiles/config` the workspace is in.

#### What cannot be placed

These paths are `Unknown`, never a place:

- a path through more links than any system follows: Windows follows 63, the
  most of any; Linux 40 and macOS 32;
- a path through a link that cannot be read:
  - `Link::unknown`;
  - an empty target, or a target longer than the 4,096 bytes any system
    keeps;
  - a volume or a device name, or a drive's own working directory;
  - a link named twice with two targets;
- a path through a link the build could not place;
- a path past the work one resolver may spend.

`Resolver::lost` says so. A guard that lets a read of an unknown place
through says such a read is not safe.

#### The tree of links

The links are a tree of names, so a part of a path is one lookup in it,
whatever the number of links. It is built once (see `Links` above), in
rounds.

- Each round places every link from the tree of the round before, all at
  once. So the answer is the same in every order of the list.
- A link named below another is placed one level deeper each round.
  `MOST_ROUNDS`, 8, places nine levels of nesting. A link still moving after
  the last round is lost, where it is named and where it would go next.
- What each folder holds through the links at or below it is worked out in
  the same build, for `linked_holder`. So asking it costs a lookup for each
  part of a path.
- A link that lands somewhere harmless and reaches no key costs nothing
  there. A pattern that can pick it does not read through it again. So
  `cat node_modules/*/package.json`, over a package manager's links into its
  store, costs the match alone.

The build has bounds of its own, counted as the list is read:

| Bound | Constant | Value |
| --- | --- | --- |
| counted work of the build | `MOST_BUILD` | 33,554,432 |
| links held | `MOST_LINKS` | 262,144 |
| parts of their names and targets in all, a part counting once more for each 64 bytes in it | `MOST_LINK_PARTS` | 1,048,576 |

Past any bound no link is held, and every path is only known when it runs,
whatever the order of the list.

The work bounds the time of a build, and the parts bound what it keeps. The
tree and the lent names grow with the parts, not the links: links 60 folders
deep, each in folders of its own, kept 17 KB each. Measured costs:

- The tree keeps about 1.1 KB for each package manager's link
  (`node_modules/pkg` to its store: six parts, and a target of four).
- Its build takes about 3 KB and 7 to 10 microseconds for each such link, in
  time linear in the parts.
- At the bound, 104,000 such links take 0.75 seconds, and 285 MB at the most
  while it runs.
- The dearest shape measured is links 60 folders deep in folders of their
  own. It takes 1 second and 440 MB (265 MB kept). 262,144 of them took 13 seconds
  and 9 GB before the bound.

A caller that starts a process for each tool call builds the tree on every
call.

#### Names of links

A link's name compares as the system it is on compares names:

- without case on Windows (a drive or a share), and by its 8.3 short name
  there too (`MYSECR~1` for `mysecretkeys`);
- on a Mac, by the widest fold, in either canonical spelling, and through the
  Mac's own links: `/System/Volumes/Data`, and both sides of `/tmp` and
  `/private/tmp`;
- with case elsewhere.

A volume set the other way is not known to the guard: a case-sensitive one on
a Mac, or a case-insensitive folder on Linux. A caller with one names the link
by the spelling the paths will use, or by each. On a machine with drive
mounts, a link on a drive is also under each mount's folder, and one under a
mount's folder is also on the drive.

`tests/link_work.rs` holds:

- each bound, to the number it writes down: the call's budget, the 63 links,
  the 4,096 bytes, the build's budget, the most links, and the rounds;
- the work of a path, to the same count whatever the number of links named;
- a long honest list, to the same answers in any order;
- a list past the build's budget or the most links, to no link held, in any
  order;
- links nested deeper than the rounds, to a path only known when it runs, in
  any order.

Without a link named, nothing of this runs, and every answer is what it was.
The cases are in `tests/cases/resolved_links.cases`.
### What the guard keeps

A guard keeps everything that depends on the syntax of its input. The shell
guard keeps these:

- Its `Arg` type, which says whether an argument's value is known.
- `~`, for which it hands core `Home`.
- `~user`, which depends on the shell:
  - In a POSIX shell, it hands core each folder a system may keep that home
    in: `/home/user` and `/Users/user`, `/root` and `/var/root` for `root`,
    and `C:\Users\user` on Windows.
  - It answers where the most serious of them lands, a path beyond the
    workspace at the least.
  - Any other shell answers `Unknown`.
- `$HOME`, `%USERPROFILE%` and `$env:TEMP`: it turns each into the place it
  names before it asks, unless the line sets that variable.
- PowerShell's provider paths and drives, such as `HKLM:` and
  `FileSystem::C:\x`:
  - A registry drive is `Registry`.
  - `Env:` and `Variable:`, and their providers `Environment::x` and
    `Variable::x`, are `Session`.
  - `Temp:` is the user's temporary folder.
  - A drive the line makes with `New-PSDrive` is `Registry` for a registry
    one and `Unknown` for any other.
  - Any other drive is `Outside`.
- `$null`, and brace lists such as `{~,x}`, which are `Unknown`.
- `within`, which joins a path to the folder an earlier `cd` moved to.
- `listed`, which says what a listing hands on to the next command. That is a
  pattern as written, so it is judged as a delete of it would be.

The file guard keeps less, since a file API takes one literal path:

- It answers `Unreadable` for a wildcard, a variable and `~user` itself.
- For a `~` at the start, it hands core `Home`, and the literal reading of
  the same text as well.

The seam is the text of a path. Above it is everything the input's syntax
decides. Below it is only how a path is spelled on a system.

### The spelling helpers

Some guards need to take a path's spelling apart before they hand it to the
resolver. Those helpers are in the `spelling` module, not at the crate root.
They are for guard crates, not callers.

| Helper | What it gives |
|---|---|
| `parts` | The parts of a relative path, dots applied. |
| `device` | The device a path names. |
| `network` | Whether a text names a place on another machine: a share, spelled with two separators or as a long path or device path. It is `false` on `Posix`. |
| `verbatim` | What follows a `\\?\` prefix, with either separator. |
| `glob` | The module of questions about wildcards, listed below. |

The `glob` module holds these:

- `has_wildcard`, `matches` and `matches_ignoring_case`.
- `matches_in_any_case`: for a name that may be stored in other cases, each
  case compared with case.
- `reaches_git`, `can_match_git_entry`, `can_match_git_entry_powershell` and
  `can_match_git_entry_ignoring_case`.
- `path_can_reach_git_entry`: whether a pattern matched against a whole path,
  as `find -path` matches, can reach the names `.git` holds below it. It is
  also true when the pattern spells `.git` with plain characters and goes on
  past it.
- `path_reach_work`: a bound on the work of that question, for a guard that
  asks it of many folders.
- `can_match_git_short_name` and `can_match_git_folder`.
- `shape` with its `Shape`, which is `#[non_exhaustive]`.

### The resolver's other questions

These questions are `Resolver` methods, since a guard needs them resolved. The
path is made absolute, with the working directory and `~` applied. None of
them changes `place`, so the shell guard's verdicts stay what they were.

#### What a path is

- `kernel(path, flavour)` is `Some(words)` for what a POSIX kernel serves
  that is a file only by name:
  - Anything under `/dev` that is not `null`, `zero`, `random`, `urandom`,
    `tty`, `stdin`, `stdout`, `stderr` or descriptors 0 to 2.
  - Anything under `/proc` that is not one of the machine's own facts
    (`cpuinfo`, `meminfo`, `version`, `loadavg`, `uptime`, `filesystems`).
    That covers a process's environment, memory, command line and maps, and
    `root` and `cwd`, which lead to any file.

  It is a whitelist of what is safe, never a list of what is not. It answers
  `None` on Windows, where the device namespace is a `Disk`.
- `places(path, flavour, hidden)` is every place a path can land. The first
  is the path as written. The rest are each other reading of a POSIX part
  that can match `..`. `place` is the most serious of them. A guard that asks
  another question of the places (is it the home directory?) asks of each.
- `git(path, flavour)` is `Some(words)` for a path in a git repository's own
  folder at any depth. That includes `vendor/x/.git/hooks/pre-commit`, not
  only the workspace's `.git`. The words are `a git hook, which runs code`
  for `hooks`, and `the repository's history` for the rest. `place` still
  reads only the workspace's own `.git`.
- `workspace_of(path, flavour)` is the workspace folder `path` is in, or is,
  as an absolute path. When folders nest it is the deepest. It is the top of
  the work tree that a program such as `git am` changes, wherever below it
  the program runs. It is `None` for these:
  - a path in no workspace folder;
  - a device;
  - a wildcard;
  - a path on another drive's own working directory.

#### Secrets and protected paths

- `picks_secret(path, flavour, hidden)` is `Some(words)` for a pattern that
  can name a key or a credential. Examples:
  - `~/.s*/id_rsa` picks `~/.ssh/id_rsa`.
  - `/etc/sh*dow` picks the system's password hashes.
  - `/home/*/.ssh` picks any user's keys.
  - `~/.*` picks every dot file in the home directory, the secret ones among
    them.

  It reads a pattern as `place` does:
  - It reads the folder before the first wildcard part, and what the parts
    can match below it, one part against one name, as for a protected path.
  - A part matches a name as `glob::matches` says, `hidden` included.
  - A pattern that stops at a folder holding a secret picks no secret, since
    it reads that folder's name.
  - Only a `Secret` place counts: a startup file or the history is not one.
  - A secret the caller names counts, its words first. Only a named folder
    has something below its name.

  A POSIX part that can match `..` (`.*`, `.?`, `.[.]`) is also read as `.`
  and `..`. That holds here and in `place`, where the most serious reading
  wins. Take a reading with no wildcard left that is a key under a protected
  folder. An example is `.*/.*/.ssh/id_rsa` from `~/work/repo`, which is
  `../../.ssh/id_rsa`. It is `Protected` to `place`, and it is picked as
  `named_secret` reads it. So protecting `~/.ssh` hides no key from a pattern
  that climbs to it.

  It is `None` for a path with no wildcard, which is `place`'s, and for one
  known only when it runs.
- `holds_protected(path, flavour, hidden)` is `Some(words)`, the caller's
  words, for a protected path that a program can reach below `path`. That is
  a program that changes files there that the input does not name:
  - the files a search finds there;
  - the ones a patch or an archive names;
  - what a recursive copy brings.

  It counts a protected path that `path` is, is under, or holds, whatever
  else `path` is. That includes the workspace itself, a temporary folder and
  the home directory. For those `place` answers only what they are, since a
  delete of the workspace is a delete of the workspace whatever it holds. A
  pattern holds a protected path when it can pick it or a folder that holds
  it, or go below a protected folder, as for `place`.

  It is `None` for a device and a path known only when it runs. A guard asks
  it of a folder whose files it cannot name. What to say where the folder is
  already risky is the guard's.
- `holds_protected_picked(path, flavour, hidden, acts_on)` is
  `holds_protected` for the files a search picks by name below `path`. An
  example is `find -delete`, which removes a file or an empty folder and
  never what a folder holds. These are the rules:
  - A protected file below `path`, not `path` itself, is not counted when
    `acts_on` says the search never acts on its last name.
  - A protected folder is counted whatever its name, since what it holds may
    have any name.
  - A file with a Windows root is counted too, since a pattern may also pick
    it by its short name.

  What the search acts on is the guard's to read.
- `any_protected()` is the words of the first protected path, or `None` when
  nothing is protected. It is for a folder only known when it runs, which may
  hold any of them.
- `named_secret(path, flavour)` is `Some(words)`, the caller's, for a secret
  it named that `path` is or is under, whatever `place` answers:
  - `place` answers `Protected` for a path also protected. A guard that
    judges a read asks this there (see above).
  - The path is read literally, a wildcard being a character of its name.
    What a pattern can pick is `picks_secret`'s.
  - The shell guard also asks it first for a file sent off the machine. So a
    named file is sent in the caller's words, even where the guard has words
    of its own for its name (`an .env file`).
  - Take a key or a credential of core's own under a path the caller
    protects, such as `~/.ssh/id_rsa` with `~/.ssh` protected. It is
    `Protected` to `place` too, and this gives core's words for it (`your SSH
    keys`). So protecting a key's folder never hides a read of the key.

  It is `None` for a path no secret was named at and that is no such key, a
  device, and a path known only when it runs.
- `named_secret_in_unknown_folder(rest, flavour, hidden)` is `Some(words)`
  for a secret the caller named that `rest` can name. Here `rest` is a
  relative path written from a folder only known when it runs, as after `cd "$x"`. It
  counts wherever that folder is:
  - `rest` spells, or as a pattern can pick, the named path's last names part
    for part. For `.../deploy/token.json` that is `token.json` and
    `deploy/token.json`.
  - It goes below them only for a named folder (`keys/signing.pem`).
  - A name that does not spell the named path's own last name is not
    counted, such as `signing.pem` alone for a folder `keys`. The folder
    would have to be that one.
  - `.` and `..` are applied first. A `..` above the first name is dropped,
    since it climbs to another folder only known when it runs.

  It is `None` for a path with a root, a drive or a `~`.
- `named_protected(path, flavour)` is `Some(words)` for a protected path
  that `path` is or is under, read literally as `named_secret` reads it. A
  file API's one literal path `app/[id]/x.json` is the protected file of that
  name, which `place` reads as a pattern.
- `reaches_secret(path, flavour, hidden, deep)` says whether reading what a
  path names can reach a secret below it. A secret here is
  `Sensitivity::Secret`, core's own or one the caller names. The function
  `place` does not say this: it says what the path itself is, and a folder or a pattern holds
  or picks more.
  - With `deep`, the path is read with everything below it, as for a
    recursive search or a listing. Then these reach a secret: a folder that
    holds one, another user's home, and a pattern that picks a folder holding
    one.
  - Without `deep`, only a pattern that picks the secret itself, or goes
    below it, reaches it.
  - A pattern is read as the shell reads it. `hidden` is a shell whose
    wildcards match a leading dot; Windows ones always do.
  - A path known only when it runs may reach any secret, so it does.

#### The working directory

- `cwd_is_clear()` says whether a plain path from the working directory can
  only land in the agent's own workspace. A plain path has no `..`, `~`,
  drive or variable in it. It is true when the working directory:
  - is in a workspace folder;
  - is in no folder, and holds none, with a key, a startup file, another
    sensitive place or a secret the caller names;
  - is not under `/dev` or `/proc`.

  Such a path is not a secret. So a guard that asks about every operand of
  every program skips resolving it, as the shell guard's rule about reading a
  key does.
- `cwd_is_clear_but_for_named()` is `cwd_is_clear` with no secret named. It
  says whether the secrets the caller names are the only ones a plain path
  from the working directory can be. A guard can then look such a path up
  among them alone.

#### Files a tool runs on its own

- `startup(path, flavour, hidden)` is `Some(words)` (`a file a tool runs on
  its own`) for a write to a workspace's own file, at any depth. The files
  are on the list under [What core judges](#what-core-judges). It also counts a pattern
  that can pick one:
  - The pattern's parts are matched against the place's names from above it
    (`*/Jenkinsfile`, `**/.envrc`, `*.yml` for `lefthook.yml`).
  - Or they are matched from where its folder ends (`.vscode/*.json`,
    `.github/workflows/*`, `.husky/pre-*`).
  - A pattern made of nothing but `*` and `?` that starts above the place
    (`src/*`) names none.
  - A wildcard matches a leading dot where `hidden` says so, always on
    Windows. The pattern that can pick `.git` is the repository's history
    already.

  It is `None` for every path that `place` does not call `Inside`. So it
  never changes what is beyond the workspace, the history, a protected path
  or a key.
- `startup_below` is the same for a write that can replace anything below the
  path, such as a recursive copy. A path that ends in the first names of a
  place also counts: `.github` holds `.github/workflows`, and `.vscode` holds
  `.vscode/tasks.json`. A workspace folder or any other folder does not
  count, since it can hold one that a name cannot tell.

Both are spelling alone, like everything here.

#### The path as spelled and as opened

- `absolute(path, flavour)` is the absolute path a spelling names, as
  spelled:
  - `~` and `..` are applied.
  - The working directory is put in front of a relative path.
  - The links and the case are left alone.
  - A Windows long path is written as the plain path it names.

  It is `None` for what is not one place on a disk: a device, or a path on
  another drive's own working directory. A wildcard is not read; the caller
  says the folder a pattern expands in.
- `opened(path, flavour)` is the absolute path the system opens when it is
  handed the spelling. It is `absolute` with every `..` kept where it was
  written: `~` is expanded, `.` dropped, and the working directory put in
  front of a relative path.
  - The system applies a `..` after it has followed the link before it. So
    `link/../x` is the parent of what `link` points to, not the folder `link`
    is in.
  - `absolute` applies a `..` by spelling, which is how the guard judges.
    `opened` leaves it to a caller that can look at the disk.
  - A `..` with nothing above it (`/..`) is dropped, as the system does.

  It is `None` in the same cases as `absolute`.

#### The links a caller names

These are about the links a caller names (see [Links](#links)).

- `lost(path, flavour)` says the path cannot be followed. A guard that lets a
  read of an unknown place through does not let this one. That is when the
  path goes:
  - through more links than any system follows;
  - through a link that cannot be read or placed;
  - past the work one resolver may spend.
- `lands_on_share(path, flavour)` says a link the caller named takes a path
  to another machine, which its spelling does not show. It is where the path
  lands, never a name a link lends it. A guard reports it as it reports a
  share spelled out.
- `linked_holder(path, flavour)` is the words of what a named link at or
  below a folder lands on. It is for a tool that follows the links it meets.
- `through_link(path, flavour)` says a path read literally goes through a
  named link. So a file API's path with a bracket that spells a link's name
  is one path.
- `wild_links()` says a link's name holds a wildcard or a brace. So a word
  that spells one is that name.

The root holds only `Paths`, the verdict types, `Place`, and the resolver with
its `Flavour` and `Spelling`.

## The test kit

The `testing` module is behind the `__testing` cargo feature. A guard takes it
as a dev-dependency:

```toml
[dev-dependencies]
milo-guards-core = { workspace = true, features = ["__testing"] }
```

It has three sample `Paths`, built with `Paths::new`: `posix()`, `macos()` and
`windows()`, each with the workspace in the user's folder.

It has `check(safe, risky, judge)`:

- `safe` is a list of inputs that must come back safe.
- `risky` is a list of inputs, each with the rule it must break.
- `judge` is a closure that runs the guard.

`check` runs every row and names all the wrong ones at once, so one failing
run shows everything to fix. It is generic over the rule and the judge, so
every guard tests the same way.

And it has `rules(input, judge)`, the rules an input breaks, in order, for a
test that wants to assert more than one.

A guard wraps `check` in a small helper that fixes the judge, for the tests
that are not plain cases. A plain case goes in a case file
([CONTRIBUTING.md](../../CONTRIBUTING.md#case-files)).

## Tests

Core's own tests hold the path model to its cases. The case files are in
`crates/core/tests/cases`, each checked by the test file of its name. A case
asks the `Resolver` one or more questions of one path, on one machine, and
gives each answer.

| Case file | What it holds |
|---|---|
| `sensitive.cases` | `place`, `kernel`, `git` and `network`: the kinds of a sensitive place, case, short names, other users' homes, long paths, drive-relative paths and a Mac's links. |
| `startup.cases` | `startup`, `startup_below` and what a write into one is. |
| `picks.cases` | `picks_secret`. |
| `holds_protected.cases` | `holds_protected`. |
| `reaches_secret.cases` | `reaches_secret`. |
| `named_secrets.cases` | The secrets a caller names: `place`, `picks_secret`, `reaches_secret` and `named_secret`, a path both protected and secret, and the same paths with none named. |
| `drives.cases` | WSL's, Git Bash's and Cygwin's mounts, with and without the mount and the Windows home. |
| `resolved_links.cases` | The links a caller names, and `linked` (`linked_holder`) and `lost`. See below. |
| `absolute.cases` | `absolute`. |
| `opened.cases` | `opened`. |

`resolved_links.cases` holds these:

- a link to a folder and to a file;
- below a link, and a link to a link;
- a `..` after a link, and a `cd` before one;
- a loop;
- a link at a mount's folder, and a link into the workspace;
- case and a pattern;
- what a folder holds through them.

What is made in a loop or asks the API itself stays in Rust:

| Test file | What it holds |
|---|---|
| `sensitive.rs` | The folds NTFS does not make, and the flavour. |
| `opened.rs` | That applying the `..` of what is opened gives the absolute path. |
| `named_secrets.rs` | That each `with_secrets` adds, that none named changes nothing, and when the working directory is clear. |
| `mount_work.rs` | The work of the walk through the mounts, held to a count. |
| `resolved_links.rs` | That each `with_links` adds, and what is handed back spelled. |
| `link_work.rs` | The work and the bounds of the links, held to counts. |

`tests/cases.rs` tests the shared reading of the format and core's runner
(`tests/common/runner.rs`), and dumps every case.
