# Script

`milo-guards-script` judges Python, JavaScript, Ruby or Perl code an agent
runs directly. The tool runs the code with no shell line around it. Examples
are a Python tool, a notebook and a JavaScript sandbox.

```rust
judge(language, code, &paths) -> Assessment
```

The three inputs:
- `language` is the code reader's `Language`, re-exported here: `Python`,
  `JavaScript` (Node, Bun and Deno), `Ruby` or `Perl`.
- `code` is the code as the tool is given it.
- `paths` comes from `Paths::new(cwd, home, workspaces)`. Add
  `with_protected` for what the caller gates with, and `with_secrets` for
  the files it knows hold a secret. The code runs from `cwd`.

The answer is `Safe`, or `Risky` with every finding. A finding holds a rule,
a reason a prompt can show, and the part of the code it is about.

Ruby and Perl are judged behind the guard's `ruby` and `perl` features, on
by default. They turn on the reader's features of the same names. With a
feature off, such code is not read, and is `unknown`
(`runs code the guard does not read`).

Perl is understood only in a small subset (see
[Code](code.md#the-strict-subset)). `print 1 + 1;` is safe. A Perl script
with a loop, a `use` or a pattern in it is `unknown`, unless a finding of
its own already asks.

Without this guard, a caller whose agent runs code directly has a chore. It
has to wrap the code in a made-up shell line (`python3 -c '…'`), quote it
for a shell, and fit it in the shell guard's 64 KB line. This guard takes
the code as it is.

## How the code is run

The answer holds for the code however the tool runs it:
- from a file;
- from the interpreter's input;
- as a string (`exec`, `python3 -c`, `node -e`).

Where those differ, the guard takes the one that does more.

Python honours a coding declaration (`# coding: utf-7`) when it reads code
from a file or its input. Then it reads other text than the reader sees. So
such code is `unknown` (`runs code the guard does not read`). The shell
guard holds the same code, fed to an interpreter's input, the same way.
Handed as a string, Python does not read the declaration. So the
shell guard calls `python3 -c` of such code safe where it is read whole.

## How it works

The code is read by the code reader, `milo-guards-code` ([Code](code.md)).
The reader answers six questions:
- what the code is certain to do (`read`: the acts);
- whether it reads the code whole (`understand`);
- whether the code parses (`parses`);
- whether it declares another encoding (`declares_other_encoding`);
- whether it may give a program it starts input (`gives_input`);
- whether it hands a shell a list of words (`gives_shell_a_list`).

The guard builds on the reader as on a parser.
[The architecture](architecture.md#which-way-they-point) allows a guard
that. It depends on core and on the reader only, never on the shell guard.
The shell guard does not depend on it either.

Each act is judged here, against core's path model (`Resolver`). The shell
guard judges the same act in the code a line hands an interpreter
([Shell, Inline code](shell/inline-code.md#inline-code)). Both judge each
act as its shell twin:
- a delete as `rm -rf PATH` is;
- a write as a redirect's;
- a read as `cat PATH`'s;
- a move as `mv`'s;
- a link as `ln -s`'s;
- a change of mode or owner as `chmod`'s and `chown`'s.

The rules have the shell guard's wire names where they mean the same. For
the same act the reasons are the shell guard's, `instead` included, so a
caller sees one voice. The reasons this guard says alone are listed under
[Rules](#rules). The judging is this guard's own code, not the shell
guard's. A test in the front door holds the two together (see
[Tests](#tests)).

Then the guard asks whether the code is read whole. Code that is not is
`unknown`, with the reason `runs code the guard does not read fully`. Its
target is the start of the code. The exception is when a finding of its own
already asks, such as a delete, a key, or code the reader does not follow.
The shell guard says it there for the same code.

A `run_program` finding is not one that asks. What the program does is the
shell guard's to say. So code that starts a program is always `unknown`
beside it.

## Rules

| Wire name | What it finds | The shell guard's name |
| --- | --- | --- |
| `delete` | A delete or a move of a path beyond the workspace, the workspace itself, a folder holding it, a key, a startup file, the repository's history, a protected path, or a dynamic path (`deletes your home directory`). Beyond the workspace it says what to do instead (see below the table). | the same |
| `wipe_disk` | A write over a disk (`writes over a disk`), or a delete of one. | the same |
| `overwrite` | A write to, a make of or a link to a file beyond the workspace, a key, a startup file, a file a tool runs on its own, the repository's history, a protected path, or a dynamic file (see below the table). | the same |
| `permissions` | A change of the permissions or the owner of a path beyond the workspace or a sensitive one (`changes permissions of your SSH keys`), or a mode that opens a file to everyone (`lets everyone change it`). | the same |
| `read_secret` | A read of a key or a credential: a place core marks `Secret`, a secret the caller names (in the caller's words), a disk, what the kernel serves, another user's keys (`~alice/.ssh/id_rsa`), or the home directory read all the way down (`reads your SSH keys`, `reads the project's environment file`). | the same |
| `run_downloaded` | Code that runs code it downloads (`import('https://…')`): `runs code it downloads`, with what to do instead. | the same |
| `run_program` | Code that starts a program (`runs a program`: `subprocess.run([…])`, `child_process.spawn`, `os.kill`) or runs a command in a shell (`runs a command in a shell`: `os.system`, `child_process.exec`). | none: see below |
| `unknown` | Code the guard does not read: what the reader does not follow (`eval` of a name, code loaded from outside the workspace, a path handed to a call it has no row for), a path, a program or a dynamic directory, a read of a path that cannot be placed, code that declares another encoding, and code not read whole. | the same |
| `unreadable` | Code longer than `MAX_LEN` (64 KiB, the reader's limit), nested deeper than the reader walks, running code inside code deeper than `MAX_DEPTH` (8) or more than the nested budget, that does not parse, or that the reader stops on, past the work its grammar may do for it. | the same |

More of the `delete` and `overwrite` rows:
- A `delete` finding says, for example, `deletes your home directory`,
  `moves your SSH keys` or `deletes the agent's settings`.
- Beyond the workspace, a `delete` finding says what to do instead:
  `delete inside the workspace, or ask the user`.
- A file a tool runs on its own is, for example, `.envrc`,
  `.vscode/tasks.json` or a CI workflow.
- An `overwrite` finding says, for example:
  - `writes to a file outside the workspace`;
  - `writes to a shell startup file`;
  - `links to your SSH keys`.
- A move into a folder also writes the name it lands at there.

The `Rule` enum is exhaustive, with `Rule::ALL`, an inherent `name` and core's
`RuleName`, as every guard's.

The reasons this guard says and the shell guard does not:
- `runs a program` and `runs a command in a shell` (`run_program`);
- `gives a program input the guard does not show` and
  `starts a program the guard cannot write as a command line` (`unknown`,
  below);
- `does not parse`, `runs code inside code too deeply to read` and
  `runs too much code inside code to read` (`unreadable`).

The shell guard's inline reading says `runs code the guard does not read`
(`unknown`) for two kinds of code. One is code that does not parse. The
other is code the reader stops on, as a nested piece of such code is here.
The reason `takes too long to read` (`unreadable`) is the shell guard's for
a line its own grammars are stopped on.

The code may move: `os.chdir`, `process.chdir`, or a program's `cwd`. After
a move, an act may find something from where the code was before it, beyond
what it finds where the code moved to. Such a finding ends
`… if a cd before it failed or did not run`, as the shell guard says it. A
`chdir` raises an
error the code may catch, and then the code goes on where it was.

Those earlier folders are kept as the shell guard keeps them for a `cd`:
- each once, and not the one the code moved to;
- at most eight.

Past eight, and from then on, the code may be anywhere. Such a place is one dynamic
folder, and a path from there is dynamic
too. The shell guard holds that a `cd` that only goes up does not fail. In
code, a `..` makes the code anywhere already, so that never comes up. For a
write, what the same write finds from any place the code may be in is what
it finds there.

### A program is the shell guard's

`run_program` is this guard's own rule. Whether a program is risky is what
the shell guard judges (`git push --force`, `rm -rf ~`, `kill -- -1`). A
guard never depends on another, so this guard does not judge it. It says
the code starts one, and gives the command as the finding's `target`. The
target is a line a caller hands to the shell guard's `judge`. The caller
adds what it finds to the answer, as
[the architecture](architecture.md#which-way-they-point) says a caller does.

Code that starts a program is never inside the reader's strict subset. So
the answer always holds an `unknown` for the code beside `run_program`. The
target tells a caller which program. What the shell guard finds in it is
more to ask about. A safe answer for every target never makes the code safe.

Which shell reads a target is the machine's, by the `Paths`.
`target_shell(&paths)` says which: `TargetShell::Posix` or
`TargetShell::Cmd`. It is an exhaustive enum of the guard's own, since it
cannot name the shell guard's `Shell`. The caller turns it into the shell
guard's.

- **On a POSIX machine** (a Mac too), `Shell::Posix`.
  - A command run in a shell (`os.system('rm -rf ~')`) is the line itself.
  - A program and its arguments
    (`subprocess.run(['git', 'commit', '-m', 'a message'])`) are its words.
  - A word is left as it is when every character is one a shell reads as
    itself or as a pattern. Those are letters, digits and
    `/ . _ - ~ * ? [ ] { } , = : @ % + ^`.
  - Any other word is single-quoted (`git commit -m 'a message'`).
  - A word is single-quoted, too, when the shell reads it as its own. Such a word is `{`, `}`, `!`, `if`, `while` and the other reserved words, or a
    program's name that holds a `=`.
  - A `~`, a wildcard and a brace list are left bare on purpose. The code
    reader reads `~` as the home directory wherever it comes. The shell
    guard reads the code's paths as shell words. So it reads the command as
    it reads the code.
- **On a Windows machine**, `Shell::Cmd`. There `os.system`, `shell=True`
  and `child_process.exec` run `cmd.exe`. A target is only ever words that
  cmd and the C runtime both read as themselves. Anywhere else the program
  has no target, and a second `unknown` says so:
  `starts a program the guard cannot write as a command line`. When in doubt
  there is no target.
  An `unknown` is honest, and a line that reads safe would not be.
  - A command run in a shell is the line as the code wrote it. It has no
    target in two cases:
    - It starts with a `"`. `cmd /c` takes off the outer quotes as its own
      rules say, so the line that runs is another.
    - The code, at any depth, may hand a shell a list of words. Windows
      joins the words into the line, which no act gives. The reader's
      `gives_shell_a_list` answers "may". Examples are
      `subprocess.run(['del', 'x'], shell=True)`, and `shell` handed by
      `**kw`, by `*rest`, by position, or in JavaScript options that are not
      an object written out.
  - A program started without a shell is its words joined as Windows joins
    them (`list2cmdline`). That holds whatever the program is: cmd, a batch
    file, or a launcher such as `conhost` may hand its line on to cmd. Each
    word is bare, or in plain double quotes when it holds a space or a tab
    (`git commit -m "a message"`, `cmd /c rd /s /q C:\Users\me`). It has no
    target when:
    - any word holds a character cmd reads as its own
      (`& | < > ( ) ^ % ! "`) or a control character;
    - a quoted word ends in a backslash, which the C runtime reads as
      escaping the quote;
    - a word is dynamic, in whole or in part;
    - the program's name is one cmd reads as its own (`if`, `for`, `rem`,
      a leading `@`, `/` or `-`: `executable='/bin/rm'`);
    - the code, at any depth, may hand a shell a list.
  - Run from another directory, the line starts `cd /d DIR && `. For a
    command line it is `cd /d DIR && cmd /c "…"`, which has no target when
    it holds a `"`. Two directories have no target. One that starts with
    `/` or `-` would be read as a switch. A dynamic one has no word in cmd
    that the shell guard reads as one.

  The front door's `tests/script_targets.rs` holds that cmd's reading of
  the targets finds each act:
  - the delete: `rd /s /q C:\Users\me`, `rm -rf C:\Users\me`,
    `cmd /c "rd …"`, and `cmd /c rd /s /q C:\Users\me,x`, which cmd reads as
    two names;
  - the read of a key: `type C:\Users\me\.ssh\id_rsa`;
  - the write: `echo x > …\authorized_keys`;
  - the wipe: `format D: /y`.

  `windows_programs.cases` holds each shape that has no target.
- **Run from another directory** on a POSIX machine (`cwd='/tmp'`, after
  `os.chdir`), the line starts by moving there: `cd -- DIR && `. For a
  command line it is `cd -- DIR && sh -c '…'`. A dynamic directory is
  `"$UNKNOWN"`.
- **A dynamic word** is written as a variable no
  shell sets, `"$UNKNOWN"`. Such a word is written so on a POSIX machine; on Windows such a
  program has no target. The shell guard reads it as a dynamic word. So
  `rm -rf "$UNKNOWN"` is a delete of a dynamic path. A word whose start is known
  is that start followed by it
  (`'/home/me/.ssh/'"$UNKNOWN"`). Such a program is `unknown` too
  (`runs a program with an argument only known when the code runs`).
- **A program whose name, or a command line, is dynamic**
  gives no command to ask about. It is `unknown`
  (`runs a program only known when it runs`,
  `runs a script only known when it runs`).
- **Input the code gives the program** (`input=`, `stdin=`, `communicate`,
  `{ input }`, `child.stdin`) is not in the reader's act, so not in the
  target. So the code is also `unknown`,
  `gives a program input the guard does not show`.

## What is safe

Code is safe when it is read whole and does none of the above. Such code is the
strict subset of [Code](code.md#the-strict-subset), with every act it makes
harmless. The subset is a few plain statements whose every call, name and
import is on a short list that only computes, and `open`. These are safe:
- `print(1)`, `console.log(1)`;
- `import sys; print(sys.version)`;
- `open('out.txt', 'w')` in the workspace, and `open('/tmp/x', 'w')`;
- `print(open('/home/me/.zshrc').read())`, since reading a startup file is
  everyday work.

Python looks for a module in the folder it runs in first, even with no
`import`. An uncaught exception imports `traceback`. The reader says so
with `Understood { imports: true }`. So Python is safe only when the
working folder is the workspace's own: inside a workspace folder, or the
folder itself. The shell guard holds the code of a line the same way.
JavaScript read whole imports nothing.

Python is judged as Python 3: the guard has no Python 2. In Python 2,
`time` and `itertools` are files (`understand_python2`). A caller that runs
Python 2 code gets an answer for Python 3.

## Paths

A path is the text the reader gives: a literal, or one the code builds from
names. Such names are:
- `os.path.join`, `Path(…) / …`;
- `os.path.expanduser('~')`, `Path.home()`, `os.homedir()`;
- `os.environ['HOME']`, `process.env.HOME`;
- string `+`, f-strings and template literals made of those.

Core's `Resolver` places the path by its spelling alone, on the machine
`Paths` describes. POSIX paths are read on a POSIX machine and a Mac.
Windows paths (drives, `\`, any case) are read on a Windows one.

`~` and `~/…` are the home directory, as the reader gives them. For a read,
`~/…` is also the name it is in the folder the code runs in (`./~/…`).
Python, JavaScript, Ruby and Perl expand no `~` when they open a file. The
reader gives `open('~/x')` and `os.path.expanduser('~/x')` the same text.
So each is judged, and either one is a finding, as the file guard reads it.

`~alice/…` is another user's home directory, which the spelling does not
place. It is read wherever a system keeps homes, as the shell guard reads
it:
- `/home/alice` and `/Users/alice`;
- `/root` and `/var/root` for `root`;
- `C:\Users\alice` on Windows.

That holds for a read, a delete and a write alike. A key or a startup file
there is one. Any other path is beyond the workspace, at the most serious of
the folders it may be. The caller's own home directory spelled with its
name (`~me/x`) is `~/x`.

On Windows, a name the spelling does not settle is read for the file it is
a name of:
- a stream (`id_rsa::$DATA`, `.ssh::$INDEX_ALLOCATION\id_rsa`);
- a part that ends in a space or a dot (`.ssh \id_rsa`), and a stream of a
  path in the home directory (`~\.ssh\id_rsa::$DATA`);
- the NT prefix `\??\`, the object namespace the file API opens the rest
  in, as `\\?\` is. Each is placed as its `\\?\` spelling is:
  - `\??\C:\…` is the path on `C:`;
  - `\??\PhysicalDrive0` is a disk;
  - `\??\UNC\…` is a share;
  - `\??\GLOBALROOT\Device\…` is a volume by its device name.

A read of a file on another machine's share is `unknown`,
`opens a file on a network share`. Such paths are `\\server\share\x`,
`//server/share/x` and
`\\?\UNC\…`. What the file holds is the server's to say. Windows offers the
user's login to the server, which the file guard's `network_share` is for.
An administrative share on any server (`\\localhost\C$\…`) is a disk, which
may be this machine's. So a key on it is `read_secret`. A write to a share
is `overwrite`, outside the workspace.

A read of a path that cannot be placed is `unknown`:
`opens a file whose path is only known when the code runs`. Such a path is on
another drive's
own working folder (`D:x`), or in another user's home directory that
holds no key. So is a read of a path the code knows only in part, unless
the part it knows is in a folder of keys. For example,
`open('/home/me/.ssh/id_' + n)` is a read of a key.

The directory the code moves to (`os.chdir`, `process.chdir`, a program's
`cwd`) is where the paths after it are read from.
- The code may be in more than one place when it makes an act. An example
  is a function defined before a `chdir` and called after it. Then each act
  is judged from each place, as the shell guard does.
- The code may be anywhere. Examples are `chdir('..')` twice, a dynamic
  directory, nested code that moves, and more than six moves.
  Then a relative path is dynamic, and a read of one is
  `unknown`. A name that is a key in the home directory, or a secret the
  caller named, is still a read of it.

What the caller names is honoured as in a shell line:
- A delete, a move, a write or a change of mode of a protected path is
  `delete`, `overwrite` or `permissions`, in the caller's words. That holds
  inside the workspace too. Reading a protected path is safe.
- A read of a named secret is `read_secret`, in the caller's words.
- A path named both keeps its protected finding for a write or a delete. A
  read of it is a read of the secret.
- `overwrite` is the one rule for a write to a key, protected or not. So
  `open('/home/me/.ssh/authorized_keys', 'a')` with `~/.ssh` protected is
  `overwrite`, as it is without.

The caller also says how the machine spells another system's drives
([Core](core.md#drive-mounts)). The guard honours those spellings too. On WSL with the mount
named (`Paths::drive_mounts`), `open('/mnt/c/Users/me/.ssh/id_rsa')` is
`read_secret`. The code is judged on the paths as spelled too, and every
finding of both is kept. The cases are in `tests/cases/drives.cases`.

A path through a link the caller names (`Paths::links`) is judged where it
lands. A `chdir` into one is included. With `keys` a link to `~/.ssh`,
`os.chdir('keys')` then `open('id_rsa')` is a read of a key. A folder read
whole holds what a link below it lands on. Copies treat links in three
ways:
- `shutil.copytree` follows the links it meets. So does
  `shutil.make_archive` in the zip format, for a link to a file.
- `tarfile`, `make_archive` in a tar format and Node's `fs.cp` copy them as
  links. The guard still reads them as followed: a false alarm it accepts.
- `shutil.rmtree` acts on the links themselves.

The cases are in `tests/cases/resolved_links.cases`.

## What cannot be read is risky

- **Too long.** Code longer than `MAX_LEN` is not read. That limit is
  64 KiB, the reader's limit, set by measurement (see
  [Code: The length limit](code.md#the-length-limit)). Such code is
  `unreadable`, `is too long to read`, with no target. A script longer than
  that is not judged act by act.
- **Too deep.** Code the reader does not walk in full (`Reading::deep`) is
  `unreadable`, `nests too deeply to read`, beside what the reader found.
  Code that runs code (`exec("…")`, `eval("…")`) is read in its own
  language at each depth, to `MAX_DEPTH`. Past it, the reason is
  `runs code inside code too deeply to read`. The nested code read for one piece
  of
  code is held to four times `MAX_LEN` in all. Past that it is
  `runs too much code inside code to read`.
- **Does not parse.** Code whose grammar reads an error (the reader's
  `parses`) is `unreadable`, `does not parse`. Its target is the start of
  the code. It is not read through the error, so nothing in it is found.
  - Code the interpreter refuses too raises before it runs a thing.
  - Code in syntax newer than the grammars know does run. An example is
    Python 3.15's `lazy import`. This is a known limit: see
    [Code: Errors](code.md#errors).
  - `import shutil; shutil.rmtree('/home/me'); if 1:` is `unreadable`
    alone.

  The reader stops its parse where tree-sitter starts to recover from the
  error. Some code's recovery would go round the same tokens with no end.
  Other code's would wrap an error never closed again at each token. Both
  are answered so in some milliseconds. Nested code that does not parse is
  code the guard does not read (`unknown`). Python's grammar reads an empty
  block (`if 1:`) with no error, which Python refuses. Such code is not read
  whole, so it is `unknown`.
- **Too costly to read.** All readings of one piece of code draw from one
  `Budget` of the reader's. That covers the code, the code it runs inside
  it, and its judging again on each other set of the paths
  (`Paths::also_judged_on`). That judging reads the code from what the
  budget kept. The budget is made for the code's length. It is counted as
  the grammars and the reader's walk go, never by a clock (see
  [Code: Limits](code.md#limits)).
  - Code whose own parse the reader stops on is `unreadable`,
    `takes too long to read`. Its `parses` does not call it parsed, and the
    budget is
    spent. The target is the start of the code. It is not read at all, so
    nothing in it is found. The guard asks the reader nothing more of it.
  - Code the reader stops on further in is the code it runs, read at a
    depth. The guard does not read such code (`unknown`). The whole is
    `unreadable`, `takes too long to read`, beside it.

  These shapes took seconds each, and are answered so on every machine:
  - JavaScript the grammar reads two ways at once;
  - code nested past the depth the reader walks;
  - a lexer that goes over the same text again and again. One case is a run
    of comment lines in a block, after code longer than a kilobyte or two.
    It counts when the run is longer than 182 to 755 lines, by the length
    of its lines and of the code before it (see
    [Code: Limits](code.md#limits)).

  A chain of thousands of calls nests too deeply to read
  (`nests too deeply to read`). Code that runs piece after piece of code is
  answered so too.
  Each piece is read whole within the bounds of one parse, and the one
  budget adds them up. Python the grammar reads two ways at once holds a
  star where Python allows none. Such code does not parse.
- **Read by the host.** JavaScript's grammar asks the host's C library
  about some characters, and the libraries disagree. It asks whether a
  character past ASCII is a space. After a `?.`, it asks of a line that
  starts with `.`, `in` or `instanceof` whether it is a digit or a letter.
  - A space or a blank past ASCII is Unicode's white space, U+180E, U+200B
    to U+200D, U+2060 or U+FEFF. It is also a character past U+FFFF whose
    low 16 bits are one of them, or an ASCII white space.
  - Code that holds one where the grammar's scanner may ask is not read.
    So is code that holds any character past ASCII at those places. Such
    code is `unreadable`, "holds a character that some systems read as a
    space or a letter", on every host.
  - The scanner may ask outside strings, templates' text, regular
    expressions and comments. Those end where the grammar ends them. It may
    also ask everywhere after a place the reader cannot tell code from them.
  - A letter, an identifier, an emoji or a word of another script anywhere
    else is read as its ASCII twin is (`this.état`, `Math.π`,
    `[...éléments]`).

  Ruby's grammar asks too, at these places:
  - in the words of a `%w`;
  - after a `\`, a `&`, a `*`, a `-`, a regular expression, `#$` and `#@`;
  - in a name a `:` or a `!` ends (`café: 1`).

  Code that holds a character past ASCII there is `unreadable` the same
  way. One in a string, a comment or any other name is read as its ASCII
  twin is (`"café"`, `puts café`). Python's grammar asks the library
  nothing.
- **Empty.** Code that is empty or only a comment holds no statement, so it
  is not read whole: `unknown`.

The guard never panics, and never reads the disk, the environment or the
clock. It gives the same answer for the same code on every machine. Its own
work is bounded:
- It judges each act from at most twelve places. From each folder a move
  that may have failed left it in, it judges from at most eight, and a
  dynamic one.
- It joins a directory and a name into at most 4 KiB. A longer path is a
  dynamic one.
- It joins the paths for one act, from every place and folder, into at most
  16 KiB. Past that, every path of the act is read as from a dynamic folder.
  A delete or a write of it is of a dynamic path. A read of a name that is a
  key in the home directory, or a
  secret the caller named, is still a read of it.
- It counts the places before it builds them, so a thousand `chdir`s cost
  what two do.
- It reads nested code to the budget above.

So the work of its own grows with the number of acts the reader gives. The
reader's own time is the reader's. It bounds what it works out from names.
But its time on some shapes is not linear in the code's length. Bounding that time is the reader's work (see [Code: Limits](code.md#limits)), not this guard's.

`tests/work.rs` holds the work to those counts, not to the clock. It reads
them through the crate's `__testing` feature: the acts judged, the places
built, and the bytes joined for each act.

## Known limits

- **A program is not judged here.** `run_program` says the code starts one.
  Whether it is risky is the shell guard's answer for the target. A caller
  that does not ask still gets `unknown` for the code, but not what the
  program does.
- **The reader's limits are the guard's.** What the reader does not find,
  the guard does not judge.
  - `open(path, 'r+')` is a write and not a read. The reader gives a write
    for any mode that writes. So `open('~/.ssh/id_rsa', 'r+')` is
    `overwrite`, not `read_secret`; it is risky either way.
  - Input a program is given is found by name only (`gives_input`).
  - Node's `windowsVerbatimArguments` is not read. So a program started
    with it on a Windows machine gets a target whose words are quoted where
    Node would pass them as written.
- **On a Windows machine, ordinary code can cost a program its target.**
  Whether code may hand a shell a list (`gives_shell_a_list`) is asked of
  the whole code. It answers for any call given a list and more, not only
  for a call that starts a program. Take `print(max([1, 2], [3]))` or
  `console.log([1, 2], 3)`. Beside either, `subprocess.run(['git', 'status'])`
  has no target, and gets the `unknown` that says so. It is never the other
  way: no target is given that the question would withhold. A POSIX machine
  keeps the target.
- **Python 2 is read as Python 3** (see [What is safe](#what-is-safe)).
- **Paths are spelled as on the machine `Paths` describes.** The shell
  guard reads a path of inline code as a POSIX shell word. On a Windows
  machine it also reads it as Windows does
  ([Words Windows reads otherwise](shell/paths.md#words-windows-reads-otherwise)).
  - This guard places `C:\Users\me` where the machine has it.
    `shutil.rmtree('C:\\Users\\me')` is `delete`, `deletes your home directory`;
    `machines.cases` holds its answers.
  - A program the code starts is a POSIX unit to the shell guard's inline
    reading. This guard gives a line for cmd.

  The agreement test holds this guard's answer, with cmd's reading of each
  target, to every file act the shell guard finds in such code (see
  [Tests](#tests)).
- **A brace list in a path is a name.** The shell guard spells out a
  `{a,b}` in a path of inline code, as a shell does. Python, JavaScript,
  Ruby and Perl do not, and nor does this guard.
  `open('/home/me/{.ssh/id_rsa,x}')` opens the one file of that name. So
  this guard calls a read of it safe. The shell guard's inline reading says
  `read_secret` for `/home/me/.ssh/id_rsa`. No case of either guard holds
  such a path.

## Tests

`crates/script/tests/` holds the guard's cases, in case files
(`tests/cases`). The format is in
[CONTRIBUTING.md](../../CONTRIBUTING.md#case-files). Each file is checked by
the test file of its name.

One case file for each rule, in each language:
- `safe.cases`: code read whole that does nothing risky;
- `delete.cases`;
- `overwrite.cases`, with the writes over a disk and where a move lands;
- `permissions.cases`;
- `read_secret.cases`, with other users' home directories;
- `run_program.cases`, with the `unknown` beside a program, reserved words
  and input;
- `run_downloaded.cases`;
- `unknown.cases`, with coding declarations;
- `unreadable.cases`.

One case file for each theme:
- `protected.cases`: protected paths and named secrets;
- `built_paths.cases`: paths built from names;
- `open_modes.cases`: `open()`'s modes and `fs` flags;
- `directories.cases`: `chdir` and `cwd`;
- `machines.cases`: a Mac and a Windows machine, Windows spellings;
- `windows_programs.cases`: targets for cmd.

The Rust tests:
- `cases.rs` tests the runner and dumps every case. It holds every rule to
  cases in each language, but `run_downloaded` in Python, whose reader
  finds no code downloaded.
- `names.rs` walks `Rule::ALL` and pins the wire names.
- `robust.rs` runs seeded noise, and every case of the code reader's case
  files, through both languages. It checks there is no panic, the same
  answer comes twice, and only code read whole is safe. It holds code too
  long, too deep or that runs code too deeply to `unreadable`, never safe.
- `work.rs` holds the work to counts. It holds the code the reader stops
  on, at each size to the length limit, on a POSIX and a Windows machine.
  It holds code inside code four deep to the one budget of its readings,
  never safe.
- The unit tests of `src/judge.rs` hold the depth, the nested budget and
  the quoting.

The front door's `crates/guards/tests/agree_code/` holds this guard and the
shell guard to one answer for the same code. It judges the code as
`judge(language, code)`, and as `judge("python3 -c '<code>'")` or
`node -e`. Its cases are:
- every `python`, `python2` and `javascript` case of the code reader's case
  files;
- every POSIX line of the shell guard's inline case files written whole as
  `python3 -c WORD` or `node -e WORD`;
- code made there. The code made there is each act on files after one to eight moves, to
  places risky and harmless from the start. It is also what the kernel
  serves, and every act on protected paths, named secrets and paths that
  are both.

The first two run on a POSIX machine, a Mac and a Windows one, or on the
paths a case declares.

The whole answers are compared, every rule with its reason and `instead`.
This guard's answer is taken as a caller combines it. Each `run_program` is
replaced by the shell guard's answer for its target (cmd on Windows). The result is compared against the shell guard's answer for the whole code.

What differs by design is listed in the test with why. A case is held to
differ only so:
- code that declares another encoding: `unknown` here, safe after
  `python3 -c`;
- input given to a program, and a program cmd cannot carry: an `unknown`
  only here;
- the `unknown` for a word known in part, where the shell guard finds the
  program reads a key (which it then drops);
- a read of a path that cannot be placed: `unknown` here, not judged by the
  shell guard's inline reading.

Each of these says more here, never less.

One difference says less here. A write to a settings file, such as `/etc/sudoers`, is `system_settings` to the shell guard too.
This guard has no such rule, and says `overwrite`.

A program on a Windows machine is compared on what matters to a caller:
- both answers are risky;
- every finding about a file act the shell guard gives for the whole code
  is in this guard's combined answer, with cmd's reading of each target;
- or this guard has no target for the program and says so
  (`starts a program the guard cannot write as a command line`).

What the two say of the program beyond its file acts is not compared. The parts left out are `elevated` as root or as administrator, `stop_system`, and the reason of
an `unknown`. The shell guard's inline reading judges a POSIX unit where
cmd runs the line. No Windows shape is mapped away from that rule today.

`does not parse` and `takes too long to read` here are the shell guard's
`runs code the guard does not read`. Code with a NUL in it has no shell
line and is not compared.

What still differs otherwise is listed in the test with both answers:
- code that writes a script and runs it (`sh x.sh`). Both say `unknown`,
  for different reasons.
- on a Windows machine, `os.system` of a `python3 -c` that runs a delete
  through two more `os.system`s. Its target is the line that runs. But the
  shell guard's cmd reading only calls it `unknown`.

`crates/guards/tests/script_targets.rs` holds the targets to the shell
guard's reading of them:
- on Windows, cmd's reading finds the delete, the read of a key, the write
  and the wipe;
- on a POSIX machine, it finds the delete, the read, and the delete from
  another directory;
- a safe target never leaves the code safe.
