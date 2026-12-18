# Code

`milo-guards-code` reads code of another language and says what it is
certain to do. It reads Python, JavaScript (Node, Bun and Deno), Ruby and
Perl. Where each part lives in `crates/code/src` is in the
[code map](code/code-map.md).

Three callers use it:

- The shell guard, for `python3 -c`, `node -e`, `ruby -e`, `perl -e` and a
  here-document fed to an interpreter.
- The script guard ([Script](script.md)), for the code a tool runs directly,
  with no shell line around it.
- A guard of the files an agent writes could judge a `.py` or `.js` file the
  same way.

It is a reader, not a guard. It judges nothing: it has no `Rule`, no
`Assessment` and no `Paths`. A caller turns what it finds into what it
already judges, and decides what to do with that. The shell guard, for
example, turns a delete into `rm -rf PATH`.

So the reader keeps four of the five promises of
[the contract](architecture.md#the-contract) as they are written. It keeps
the fifth, *what cannot be read is risky*, as *what cannot be read is not
understood*.

## Read this first

This page is long: it is the reference for the code reader.
Each row says whether a newcomer reads the section in the first hour, or keeps it as reference for a change that touches its subject.

| Section | What it holds | Read |
| --- | --- | --- |
| [The API](#the-api) | `read`, `understand` and the questions a caller asks | First hour |
| [Why two questions](#why-two-questions) | Why what the code does and whether it is read whole are apart | First hour |
| [The languages behind features](#the-languages-behind-features) | The features that turn each language on | Reference |
| [What a caller meets next to the code](#what-a-caller-meets-next-to-the-code) | Six more functions: whether code parses, gives input, hands a shell a list or declares another encoding, and two about modules | Reference |
| [Limits and the budget](#limits-and-the-budget) | The `Budget` a caller makes for one piece of code | Reference |
| [What the reader finds](#what-the-reader-finds) | The calls the reader finds in each language, and what it does not follow | First hour |
| [The strict subset](#the-strict-subset) | The allow-list a piece of code must keep to be read whole | First hour |
| [Limits](#limits) | Argument lists, names kept, the length limit, errors and the budget | Reference |
| [Tests](#tests) | The reader's case files and its other tests | Reference |

## The API

Two functions take a `Language` (`Python`, `JavaScript`, `Ruby` or `Perl`)
and the text of the code: `read` and `understand`.

- `read(language, code)` gives a `Reading`. It holds the `acts` the code
  makes, in the order it makes them. It also holds `deep`, whether the code
  nests too deeply to read in full.
- `understand(language, code)` gives an `Understanding`. It is `Understood`
  when the code is nothing but a few plain statements the reader reads in
  full: the [strict subset](#the-strict-subset). It is `NotUnderstood` when
  anything is outside it.

An `Act` is what the code is certain to do, with the paths it names. It is a
delete, a write, a read, a move, a program started or an environment
changed. Each path is an `Arg`:

| `Arg` | Means | Example |
| --- | --- | --- |
| `Known` | The code gives the value. | `'/home/me/x'` |
| `Unknown` | The value is dynamic. Its source is kept. | `process.argv[1]` |
| `Below` | The path starts as the code says and ends in something dynamic, so the folder is known. | `'/home/me/.ssh/id_' + name` |

What the reader cannot follow is an `Act::Unread`, never left out. What it
finds is kept wherever the code comes from and however it is written. Code
with a syntax error is not read through the error. It gives an `Unread`
alone, since the interpreter raises before it runs a thing.

That nothing was found in code is only safe to take as "does nothing" when
the code is understood.

### Why two questions

The two are asked apart on purpose. A caller keeps every act for code it
does not understand: a delete in a function is still a delete. It says
"unknown" for such code only when it found no act.

`Understood { imports }` also says whether the code may load a module:

- **Python.** All Python code may, with or without an `import`. Python looks
  in the folder the code runs in first. An uncaught exception imports
  `traceback`, and the `idna` codec imports `stringprep`. So a caller
  understands Python code only where that folder is its own.
- **Python's `import`.** It is understood only for a module built into the
  interpreter binary, which no file in that folder can stand in for. So
  `import json` is not understood, since it runs `./json.py` when there is
  one.
- **JavaScript.** Understood JavaScript has no import at all.
- **Ruby.** Understood Ruby has no import either. Ruby looks in no folder of
  the code's own for what it loads by itself. Its `$LOAD_PATH` holds no `.`,
  and RubyGems and the gems it starts with load from where they are
  installed. So a caller that keeps apart the options and variables that add
  a folder (`-I`, `-r`, `RUBYOPT`, `RUBYLIB`) reads it from anywhere.
- **Perl.** Understood Perl has no `use` and no import, and says
  `imports: false`. But perls before 5.26 have `.` in `@INC`, and `-E` loads
  `feature.pm`. So the shell reads it whole only where the folder is the
  workspace's, as it does for `JRuby`.

### The languages behind features

Ruby is read behind the crate's `ruby` feature, on by default. Its grammar is
built only with it. Without it, `Language::Ruby` is still there, so a
caller's `match` does not change with a feature. But no Ruby code is read:

- `read` gives an `Unread` alone;
- `understand` says `NotUnderstood`;
- `parses` says no;
- `gives_input` and `gives_shell_a_list` say it may.

Perl is behind the `perl` feature the same way, on by default. Its grammar is
ts-parser-perl 2.1, the maintained grammar of the tree-sitter-perl
organisation. The older `tree-sitter-perl` crate is not used. Its scanner
writes a heredoc's word into a buffer of 1,000 bytes with no bound, and it
calls the host's `isw*` functions throughout.

Perl is read for its acts (see [What the reader finds](#what-the-reader-finds)).
It is understood only in a small subset (see item 6 of
[The strict subset](#the-strict-subset)).
`parses` says whether the grammar read it with no error. Two recoveries of
the grammar count as errors here:

- a token of its own, holding no text, that closes a parenthesis left open
  at the end of the code, so `print (` does not parse;
- a string with an `unterminated_quote`.

The shell hands the reader `perl -e`, `perl -E`, their bundles, and Perl read
from the input.

PHP and Lua are later work, a language at a time. Each needs what `read`
finds, the strict subset `understand` accepts, a scan of its own before the
parse, and a feature of its own.

### What a caller meets next to the code

Six more functions answer questions a caller meets next to the code.

**`parses(language, code)`** says whether the code parses whole: its grammar
reads it with no error, as `read` reads it.

- Code that does not parse is not read: `read` gives an `Unread` alone. A
  caller asks `parses` to tell such code from code it parses but does not
  follow. The script guard does so, to call it `unreadable`.
- Python's grammar reads an empty block (`if 1:`) with no error, which Python
  refuses. It parses, and is not understood.
- Code the reader stops on (see [Limits](#limits)) does not parse.

**`gives_input(language, code)`** says whether the code may give a program it
starts something to read on its input. `read` does not give that with the
program. It is read loosely, by name, on any call. These may give input:

- in Python, a keyword argument `input` or `stdin`, or a `communicate` or
  `stdin` member;
- in JavaScript, an option `input`, `stdin` or `stdio`, or a `stdin` member;
- a `popen` given more than its command (`os.popen('sh', 'w')`);
- a `['stdin']` subscript;
- a `stdin` taken apart (`const { stdin: s } = spawn(…)`).

Code that does not parse may give input, and so may code the reader stops
on. The script guard asks this of code that starts a program.

**`gives_shell_a_list(language, code)`** says whether code may hand a shell a
list of words. It answers "may" for these:

- In Python, a call whose first argument (or `args=`) is a list or a tuple,
  given `shell=` with anything but `False`.
- In Python, the same call given arguments that may carry `shell=`: `**kw`,
  `*rest`, or positional arguments past the list.
- In JavaScript, a call given an array of words and options that are not an
  object written out without a spread: a name, a call, `{ ...o }`.
- In JavaScript, any call with a spread among its arguments.
- Code that does not parse, and code the reader stops on.

Why it matters: on POSIX the shell runs the first word as the line and the
rest as its arguments, and `read` gives that as the script. On Windows the
words are joined into the line, which no act gives. An object written out
with `shell: true` is read where the call is: its words are joined into the
script `read` gives.

**`declares_other_encoding(code)`** is about Python code given as bytes, such
as a here-document or the bytes literal of `exec`. Such code honours a coding
declaration in its first two lines. When that declaration decodes it to
other text than the reader sees, the code is not read.

- UTF-8 reads the same, and so do the ASCII-compatible encodings for a text
  that is all ASCII.
- It is asked only of code Python reads as bytes. The string given to `-c` is
  text, which Python compiles with the coding declaration ignored. There it
  is a comment, and `read` and `understand` take the code as written. A
  caller that hands them such code does not ask.

**`is_foreign_module(specifier)`** says whether a module that a `--import`
option or an `import` names is loaded from outside the workspace. These are
foreign:

- a module from the network, or from a registry that downloads it;
- an absolute path, or one in the home directory;
- a `file:` URL;
- a path that goes up from where the code runs.

A relative `./x.js` and an installed package (`fs`, `node:fs`) are not
foreign.

**`is_data_url(specifier)`** says whether it is a `data:` URL, whose code runs
where it is written. Both functions read the specifier as the URL parser
does. Leading control characters and spaces, and any tab or newline, are
dropped. The scheme has no case.

### Limits and the budget

The limits a caller holds code to are constants:

| Constant | Value | What it bounds |
| --- | --- | --- |
| `MAX_LEN` | 64 KiB | The longest code the reader reads, set by measurement ([The length limit](#the-length-limit)). |
| `MAX_DEPTH` | 8 | How deep code may run code: `exec("…")` inside `exec("…")`. |
| `MAX_TREE_DEPTH` | 400 | How deep a parse tree is walked. |

`read` and `understand` refuse longer code themselves, and a caller may
refuse it first.

The work the reader may do for code is a `Budget` (see [Limits](#limits)).
`Budget::new(len)` makes one for code or a line of `len` bytes. These can be
asked through it: `read`, `understand`, `understand_python2`, `parses`,
`gives_input` and `gives_shell_a_list`. Every reading draws from the one
budget. The method `is_spent` says whether a reading within it was stopped. The
functions above each make a budget for the code they are given.
## What the reader finds

Whatever the code comes from, the reader finds the calls below. A call is
found by its name once the reader puts back what `import`, `require` and
destructuring bound. So `from os import remove as rm`,
`const { rm } = require('fs')`, `o = os` and `getattr(os, 'remove')` are all
followed.

| Does | Python | JavaScript (Node, Bun, Deno) |
| --- | --- | --- |
| Deletes (`Remove`) | `os.remove`, `unlink`, `rmdir`, `removedirs`, `shutil.rmtree`, `Path.unlink`, `Path.rmdir` | `fs.rmSync`, `rm`, `unlinkSync`, `unlink`, `rmdirSync`, `fs.promises.rm`, `Deno.remove`, `Bun.file(…).delete()`, `rimraf` |
| Writes (`Write`) | `open(path, mode)` with a mode that writes (`w`, `a`, `x`, `+`, or a dynamic one), `Path.write_text`, `write_bytes`, `touch`, `mkdir`, `os.makedirs`, `shutil.copy*` (the destination), `extractall`, `urlretrieve` | `fs.writeFileSync`, `appendFileSync`, `createWriteStream`, `mkdirSync`, `openSync` with writing flags, `copyFileSync` (the destination), their async and `promises` forms, `Deno.writeTextFile`, `Bun.write` |
| Moves (`Move`) | `shutil.move`, `os.rename`, `os.replace`, `Path.rename` | `fs.renameSync`, `fs.promises.rename`, `Deno.rename` |
| Links, permissions (`Link`, `Chmod`, `Chown`) | `os.symlink`, `os.link`, `os.chmod`, `os.chown`, `shutil.copymode` | `fs.symlinkSync`, `chmodSync`, `chownSync`, `Deno.chmod` |
| Runs (`Script`, `Program`) | `os.system`, `os.popen`, `subprocess.run`/`call`/`Popen`/`check_call`/`check_output` | `child_process.exec`/`execSync`/`spawn`/`spawnSync`/`execFile`, `Deno.Command`, `Bun.spawn`, `execa`, `cross-spawn` |
| Kills (a `Program`, `kill -- PID`) | `os.kill`, `os.killpg` | `process.kill`, `Deno.kill` |
| Reads (`Read`, `ReadTree`) | `open(path)` with a mode that reads, `Path.read_text`, `read_bytes`, the source of `shutil.copy*`, `tarfile`, `fileinput`, `linecache`, `ConfigParser.read`, `netrc` | `fs.readFileSync`, `readFile`, `createReadStream`, `openSync` with reading flags, `Deno.readTextFile`, `Bun.file` |

How a call's arguments are read:

- A literal command string is a `Script`, to be read in the grammar of the
  shell that runs it.
- A literal argument list (`subprocess.run(['rm', '-rf', '~'])`) is a
  `Program`. `shell=True` or `{ shell: true }` makes it a `Script`.
- `cwd` wraps what the call does in an `In` of that directory.
- `exec("…")` of a literal is a `Code` of its own language. It is read at any
  depth, to the same limit.
- A `chdir` is a `Chdir`, and the paths after it are read from there.

### Paths

A path is one of these:

- a literal string;
- `os.path.expanduser('~…')`, `Path.home()`, `os.environ['HOME']`,
  `process.env.HOME` or `os.homedir()`;
- `os.path.join`, `path.join`, `Path(…) / …`, string `+`, f-strings and
  template literals made only of those;
- for a read, a name the code sets to one of those. Every string a name is set
  to anywhere is read.

Anything else is an `Unknown` path. A read of a path that starts as the code
says is a `Below` of its folder. A `Path` is text: the reader never asks the
disk. `~` is the home directory wherever it comes, as it is for a caller that
reads a shell word.

### The environment

A write to the code's own environment is an `Environment` act:
`os.environ[…] =`, `os.putenv`, `process.env.X =`. A call that starts a
program after such a write is a `Started` act. The program may be given a
variable that loads code:

- `PYTHONPATH`, `NODE_OPTIONS` and `LD_PRELOAD`;
- the families `LD_*`, `DYLD_*`, `PYTHON*`, `NODE_*` and `GIT_*`.

### What the reader does not follow

What the reader does not follow is an `Unread` act. Some cases have their own
act: `Opaque`, `Downloaded` or `Loads`. The reader does not follow:

- code that does not parse;
- `eval`, `exec`, `compile`, `Function` and `vm.*` of anything but a literal
  string;
- a library call that runs the code it is given or loads code: `timeit`,
  `cProfile.run`, `pickle`, `pdb`, `importlib`;
- `__import__`, `getattr`, `import()` and `require` of a computed name;
- an assignment to a member of a module, of a builtin class, or of
  `process`, `Deno` or `Bun`;
- an alias of a call it cannot follow: `r = os.remove`,
  `map(fs.unlinkSync, files)`;
- a module passed on as a value;
- a dynamic process id, which may be every process;
- a name bound by nested code, and a name written with an escape or not in
  ASCII.

Three cases have acts of their own:

- A call the reader has no row for that is given a path is an `Opaque`.
- A module from the network is a `Downloaded`.
- Code loaded from outside the workspace is a `Loads`: a file outside it, an
  absolute path, a `file:` URL, `../x.js` or a `data:` URL. A `sys.path`
  entry outside the workspace is not followed either.

### Ruby

A Ruby call is found by its receiver and its name. The receiver is a constant
as written: `FileUtils::Verbose` is `FileUtils`, and `Kernel.` and `self.` are
none. With `include FileUtils`, `FileUtils`'s calls are found by their names
alone.

| Does | Ruby |
| --- | --- |
| Deletes (`Remove`) | `File.delete`, `File.unlink` (each path), `FileUtils.rm`, `rm_f`, `rm_r`, `rm_rf`, `rmtree`, `remove`, `remove_dir`, `remove_entry`, `remove_entry_secure`, `remove_file`, `rmdir`, `safe_unlink` (a path or a list), `Dir.rmdir`, `delete`, `unlink`, a `Pathname`'s `delete`, `unlink`, `rmtree`, `rmdir` |
| Writes (`Write`) | `File.write`, `binwrite`, `IO.write`, `binwrite`, `File.open` and `File.new` and `Kernel#open` with a mode that writes (`w`, `a`, `+`, `mode:`, or a dynamic one, `File::WRONLY`), `File.truncate`, `mkfifo`, `FileUtils.touch`, `mkdir`, `mkdir_p`, `makedirs`, `mkpath`, `Dir.mkdir`, the destination of `FileUtils.cp`, `copy`, `cp_r`, `copy_file`, `copy_entry`, `install`, `cp_lr` and `IO.copy_stream`, a `Pathname`'s `write`, `mkdir`, `mkpath`; a file a program's output is redirected to (`system(…, out: 'f')`) |
| Moves, links, permissions | `File.rename`, `FileUtils.mv`, `move`; `File.symlink`, `link`, `FileUtils.ln`, `ln_s`, `ln_sf`, `ln_sr`, `symlink`, `link`; `File.chmod`, `lchmod`, `FileUtils.chmod`, `chmod_R`; `File.chown`, `lchown`, `FileUtils.chown`, `chown_R`; a `Pathname`'s `rename`, `make_symlink`, `chmod`, `chown` |
| Runs (`Script`, `Program`) | `system`, `exec`, `spawn` (also of `Kernel` and `Process`), `` `…` `` and `%x(…)`, `IO.popen`, `Open3.capture2`, `capture2e`, `capture3`, `popen2`, `popen2e`, `popen3` and each command of `Open3.pipeline`, `pipeline_r`, `pipeline_w`, `pipeline_rw`, `pipeline_start`, `PTY.spawn`; `Kernel#open`, `URI.open` and `IO.read`, `readlines`, `foreach`, `write` of a path that starts with `\|` |
| Kills | `Process.kill(SIGNAL, PID…)`, each process id |
| Reads (`Read`, `ReadTree`) | `File.read`, `binread`, `readlines`, `foreach`, `IO.read` and the same, `File.open` and `File.new` and `Kernel#open` with a mode that reads, the source of the copies (`cp_r`, `copy_entry` and `cp_lr` a `ReadTree`), a `Pathname`'s `read`, `binread`, `readlines`, `each_line`; a file a program's input is redirected from (`in: 'f'`) |

How a program's arguments are read:

- One string to `system`, `exec`, `spawn`, `IO.popen` and `Open3` is a
  `Script`, a line a shell reads.
- More strings, or an array, are a `Program` and its arguments. The first of
  them may be `[program, argv0]`.
- An environment hash first makes it a program `Started` with one.
- `chdir:` wraps it in an `In`.
- A redirect (`out:`, `err:`, `in:`, `2 =>`, `[:out, :err] =>`) is a write or
  a read of its file.
- `IO.popen('-')` forks the interpreter itself, and runs nothing else.

A write to `ENV` is an `Environment`: `ENV['X'] =`, `ENV.store`, `update`,
`delete`, `clear` and the rest of its writing methods.

`eval`, `instance_eval`, `class_eval` and `module_eval` depend on what they
are given:

- A literal string is a `Code` of Ruby, read again as Python's `exec` is.
- Anything the code fetches from the network is a `Downloaded`, the guards'
  `run_downloaded`. It covers `Net::HTTP`, `URI`, `OpenURI`, the HTTP clients,
  a URL of `http:`, `https:` or `ftp:`, or a name set to one.
- Anything else is an `Unread`.

These are an `Unread` too:

- `require`, `require_relative`, `load` and `autoload` of anything;
- the calls that call or define a method by a name, or reach into an object:
  `send`, `__send__`, `public_send`, `method`, `instance_method`,
  `define_method`, `const_get`, `instance_variable_get`, `alias_method`,
  `remove_method`, …;
- any call of `ObjectSpace`, `Fiddle`, `TracePoint`, `RubyVM` or anything
  under it (`RubyVM::InstructionSequence.compile`);
- `YAML.unsafe_load`, `Psych.unsafe_load_file` and `Marshal.load`;
- `alias` and `undef`;
- a write to `$LOAD_PATH` (`$:`, `$-I`): an assignment, `<<`, and any call of
  it, such as `unshift`, `push` and `concat`;
- `trap` with a string that is not one of its words (`IGNORE`, `DEFAULT`,
  `EXIT`, …);
- a call of a value (`x.()`).

A path given to a call the reader has no row for is an `Opaque`
(`YAML.load_file('/home/me/.ssh/id_rsa')`). Two kinds of call are exempt:

- the calls that only print and stop (`puts`, `p`, `warn`, `raise`, …);
- those of `File`, `Dir` and `Pathname` that only work a path out or ask
  what is there (`join`, `basename`, `exist?`, `directory?`, `size`, …).

A `flags:` that is not only `RDONLY` makes an open a write
(`File.open(p, flags: File::TRUNC)`).

tree-sitter-ruby ends the code at any `__END__` that starts a line's words.
Ruby ends it only at an `__END__` alone on its line, at its start. Past any
other (`__END__ x`, `  __END__`, `__END__\r`), the code after it is a `Code`
of Ruby, read again.

A Ruby path is one of these:

- a literal string (`'…'`, `"…"`, `%q(…)`), with the escapes Ruby reads. A
  code escape (`\x41`, `\u{…}`) is the end of what is known.
- `Dir.home`, `Dir.pwd`, `Dir.tmpdir`, `ENV['HOME']` or `ENV.fetch('HOME')`;
- `File.join`, and `File.expand_path` and `absolute_path` with a folder;
- `Pathname.new`, `Pathname()`, and a `Pathname` joined with `/`, `+` or
  `join`, to 16 links;
- `+`, `#{…}` and `.to_s` made only of those;
- the elements of an array or a `%w[…]`.

Anything else is a dynamic path, a name the code sets among
them too. A read of one that starts as the code says is a `Below` of its
folder.

### Perl

A Perl call is found by its name as written, bare or qualified (`unlink`,
`CORE::unlink`, `File::Path::rmtree`). Parentheses are optional, and the `&`
of `&foo` is dropped.

| Does | Perl |
| --- | --- |
| Deletes (`Remove`) | `unlink` (each path; none is `$_`), `rmdir`, `File::Path`'s `rmtree` and `remove_tree` (a path, a list, an array written out; the numbers and the options hash after the first path are left out) |
| Writes (`Write`) | `open` with a mode that writes (`>`, `>>`, `+<`, `+>`, `+>>`; a dynamic one, which is also an `Unread`), `sysopen` unless its flags are `O_RDONLY` alone, `mkdir`, `File::Path`'s `mkpath` and `make_path`, `truncate`, `utime`, the destination of `File::Copy`'s `copy`, `cp` and `syscopy` |
| Reads (`Read`) | `open` with `<` or none, `sysopen` with `O_RDONLY`, the source of `copy`; a name in a handle's place (`FH`, `\*STDIN`, `\$buffer`, a duplicate `>&`) is no file |
| Moves, links, permissions | `rename`, `File::Copy`'s `move` and `mv`; `link`, `symlink`; `chmod MODE, LIST` (an octal literal is the mode); `chown UID, GID, LIST`; `chdir` (none is the home directory) |
| Runs (`Script`, `Program`) | `system` and `exec` (one string is a `Script`, more a `Program`, a program in a block `system { $p } @a` a `Program` of a dynamic name), `` `…` ``, `qx`, `readpipe`, `open` of a pipe (`-\|`, `\|-` and a command; the two-argument `"cmd \|"` and `"\| cmd"`; `-` and `\|-` fork the interpreter and run nothing), `IPC::Open2::open2`, `IPC::Open3::open3` |
| Kills | `kill SIGNAL, PID…` (signal `0` is a check and no act) |
| Environment | a write to `%ENV`: `$ENV{X} =` (and `.=`, `++`), `delete $ENV{X}`, `%ENV =`, `local $ENV{X}`, a slice, `undef %ENV`, a reference `\%ENV` |
| Code (`Code`) | `eval` of a string that interpolates nothing (a literal, a `.` join of them); `eval { … }` is read where it is |

How `open` reads its mode:

- The three-argument `open` reads its mode as written. The layers after it
  (`<:encoding(UTF-8)`) are dropped.
- The two-argument `open` reads its mode off the start of its path, leading
  spaces dropped, as Perl does. `>`, `>>`, `+<` and `+>` write. `<` or none
  reads. A leading `|`, or a trailing `|` when no mode leads, runs the rest.
- A dynamic path, with a mode written first (`">$file"`), is
  the write of a dynamic path.
- A dynamic first argument may be any mode. It is a write
  and an `Unread`.

A `Script` or `Program` of a call given an environment is `Started`, as in the
other languages. The loader variables of Perl are `PERL5OPT`, `PERL5LIB`,
`PERLLIB` and `PERL5DB`.

A Perl path is one of these:

- a `'…'` or `q()` string;
- a `"…"` or `qq()` string that interpolates nothing, or only `$ENV{HOME}`
  (the home directory; `PWD`, `TMPDIR` and the like too). Its escapes are
  `\n`, `\t`, `\r` and a backslash before a punctuation mark. `\x41` and the
  rest are the end of what is known.
- a `.` join of those, and `join` of a literal separator;
- `File::Spec->catfile` and `catdir` of those, and `tmpdir`, `curdir` and
  `rootdir`;
- the words of a `qw()`;
- the start of a `glob('…')` or `<…>` up to its first wildcard. A read of it
  is `Below` its folder. A delete or a write of it is a dynamic path.

A name, a call, an array, or any other value is a dynamic path. A read of
one that starts as the code says is a `Below` of its folder.

### What the Perl reader does not follow

What the Perl reader does not follow is an `Unread` act:

- code that does not parse;
- `eval` of anything but a literal or a block, `do FILE` and `require`;
- a `use` or `no` of a module off the list below. A bare `use POSIX`,
  `use lib`, `use parent`, `use constant` and every other module load code
  or change what a name is.
- any mention of `@INC` or `%INC`;
- `s///` with an `e` flag, and a pattern or a replacement with `(?{ … })` or
  `(??{ … })` in it;
- calls by a value or a name the code holds: `&$f`, `&{"…"}`, `$f->()`,
  `->$name`, `->can`, `goto`;
- an assignment to a glob, to `$0`, `$^X` or `$^I`;
- an assignment to `$SIG{…}` of anything but a sub written out, a reference
  to a named sub, `IGNORE` or `DEFAULT`;
- `AUTOLOAD`, `DESTROY`, `import` and `unimport` declared, and
  `CORE::GLOBAL::`;
- `sort NAME LIST`, and the one-argument `open`;
- `<>`, `<<>>` and `<ARGV>`, which open the files the command line names as
  a two-argument `open` does;
- `format`, `class`, `role`, `async` and `await`;
- a `pod` the grammar starts in the middle of an expression: `my $x` and then
  `=foo();` on the next line, which Perl reads as an assignment;
- a first line `#!` that has no `perl` in it, or a switch after it;
- a call that has no row (below).

The modules a `use` or `no` may name are `strict`, `warnings`, `utf8`,
`integer`, `feature`, `File::Spec`, `File::Basename`, `File::Path`,
`File::Copy`, `IPC::Open2` and `IPC::Open3`. Each is imported only by the
names the reader has rows for. `POSIX` may be imported by a list of `floor`,
`ceil`, `fmod`, `pow`, `strftime` and `mktime`.

A call has a row when it is one of these:

- a built-in that only works on values:
  - `print`, `say`, `printf`, `sprintf`, `length`;
  - `join`, `split`, `push`, `shift`, `keys`, `defined`;
  - `die`, `sleep`, `close`, `binmode`, `stat`, the file tests;
  - `map` and `grep`, with their blocks walked, …;
- a handle's method: `autoflush`, `close`, `print`, …;
- a `File::Spec` method;
- a sub the code declares.

Calls without a row include `syscall`, `dump`, `tie`, `socket`, `chroot`,
`fcntl`, `Foo::bar`, and `Foo->new` of a class the code does not declare. A
call of `opendir` and `glob` of a path that names a place are an `Opaque`. A string
with code in it (`"@{[ … ]}"`, `"${\ … }"`, a here-doc's `@{[ … ]}`) is read
where the code is, as the tree gives it.

### A known limit of the grammar: Ruby's locals

tree-sitter-ruby does not know which names are locals. It reads a `/`, a `%`
or a `<<WORD` after a name as a call's argument. Ruby, for a local, reads an
operator there. Two examples:

- `x = 1; x /2; system("…") #/` is a regular expression to the grammar.
- `arr<<A`, followed by lines and then `A`, is a heredoc to the grammar.

What the grammar reads as a literal there, Ruby runs, and the reader does not
find it. Such code is not understood either: a regular expression and a
heredoc are outside the strict subset. So a caller says `unknown`, never
safe.
## The strict subset

`understand` holds the code to an allow-list of what the grammar may hold. It
is never a list of what is known to be dangerous. Code with anything else in
it is not understood, because the reader has no row for what it does. Code is
understood only when all of these hold.

1. **It parses and holds a statement.** These are not understood:
   - a parse error (`python3 -c 'if 1:'`);
   - code that is empty or only comments;
   - an empty block (`{}`, `if (1) {}`);
   - code with a control character other than a line feed or tab, or with a
     Unicode line separator, which the grammar and the language read
     differently.
2. **It runs straight through.** Its statements are expression statements,
   assignments to a plain name, and `if` with `else`. An assignment may be
   `x = 1`, `a, b = 1, 2`, `x += 1`, `const`, `let` or `var`. None of these
   is allowed: a `def`, `class`, `lambda`, arrow function, `function`, loop,
   comprehension, generator expression, `try`, `with`, `switch`, `match`,
   `async`, `await`, `yield`, decorator, `new`, spread or `*args`.
3. **Every call is on the list, and is a call.** A name on the list used as a
   value (`x = print; x(1)`, `map(open, paths)`) is not understood. The lists
   follow.
   - **Python:** these built-ins.
     - `print`, `len`, `str`, `int`, `float`, `bool`, `repr`, `abs`;
     - `min`, `max`, `sum`, `round`, `sorted`, `reversed`;
     - `list`, `tuple`, `dict`, `set`, `frozenset`, `range`, `enumerate`,
       `zip`;
     - `any`, `all`, `ord`, `chr`, `hex`, `bin`, `oct`, `divmod`, `pow`;
     - `bytes`, `bytearray`, `format`, `ascii`, `iter`, `next`, `complex`
       and `slice`.

     Also `open`,
     which the reader judges by its path and mode. Also `time.time`,
     `time_ns`, `monotonic`, `monotonic_ns` and `perf_counter`. Also a method
     of a value the code made: a string, a list, a file from `open`, or
     `sys.stdin`.
   - **JavaScript:** `parseInt`, `parseFloat`, `String`, `Number`, `Boolean`,
     `isNaN` and `isFinite`. Also `console.log`, `error`, `warn`, `info` and
     `debug`, and `JSON.stringify` and `parse`. Also `Math.abs`, `ceil`,
     `floor`, `round`, `max`, `min`, `pow`, `sqrt`, `trunc`, `sign`, `cbrt`,
     `hypot`, `log`, `log2`, `log10`, `exp`, `sin`, `cos`, `tan`, `atan`,
     `atan2`, `random`, `PI` and `E`. Also these methods:
     - `toString`, `toUpperCase`, `toLowerCase`, `trim`, `trimStart`,
       `trimEnd`;
     - `split`, `join`, `slice`, `substring`, `indexOf`, `lastIndexOf`;
     - `includes`, `startsWith`, `endsWith`, `replace`, `replaceAll`,
       `repeat`;
     - `padStart`, `padEnd`, `concat`, `charAt`, `charCodeAt`;
     - `push`, `pop`, `shift`, `unshift`, `reverse`, `sort`, `at`;
     - `toFixed`, `test` and `match`.

     The only other member is `length`.
   - **Ruby:** `puts`, `print`, `p`, `format`, `sprintf`, `Integer`, `Float`
     and `String`. Also `Math.sqrt`, `cbrt`, `sin`, `cos`, `tan`, `atan`,
     `atan2`, `exp`, `log`, `log2`, `log10` and `hypot`, and `Math::PI` and
     `Math::E`. Also a method of a value the code made (a string, a number,
     an array, a hash) from this list:
     - `to_s`, `to_i`, `to_f`, `to_a`, `inspect`, `length`, `size`;
     - `upcase`, `downcase`, `capitalize`, `swapcase`;
     - `strip`, `lstrip`, `rstrip`, `chomp`, `chop`;
     - `chars`, `bytes`, `lines`, `split`, `join`, `reverse`;
     - `include?`, `start_with?`, `end_with?`, `index`, `rindex`, `count`;
     - `sub`, `gsub`, `tr`, `center`, `ljust`, `rjust`;
     - `first`, `last`, `min`, `max`, `sum`, `sort`, `uniq`;
     - `zero?`, `even?`, `odd?`, `abs`, `round`, `floor`, `ceil`;
     - `push`, `pop`,
     `shift`, `unshift`, `empty?`, `nil?`, `succ`, `pred`, `ord`, `chr`,
     `keys`, `values`, `key?`, `freeze`, `frozen?`, `between?`, `divmod`,
     `pow`, `concat`, `squeeze`, `flatten`, `compact` and `hex`.
   - **Ruby's statements** are those above, with Ruby's `if`, `unless`,
     `elsif`, `else` and their modifiers (`x if y`), and the conditional
     (`a ? b : c`). There is no block (`{ … }`, `do … end`), lambda, `def`,
     `class`, `module`, loop, `begin`, `case`, `return`, `BEGIN`, `alias`,
     splat, `defined?` or `::` call.
   - **Anything else is not on the list.** For example: `os.getcwd`,
     `os.listdir`, `sys.exit`, `sys.stdout.write`, `time.sleep`, `input`,
     `dir`, `id`, `hash`, `exit`, `getattr`, `glob.*`, `platform.*` and
     `base64.*`. In JavaScript: `process.*`, `setTimeout`, `new Date()`,
     `Date.now()`, `Buffer.from`, `Object.*`, `require("fs").*`, `Bun.*` and
     `Deno.*`. Nor is a call of a name nothing bound, of a name the code set,
     of a call (`f()()`), or with a spread (`print(*args)`).
4. **No import, run-time code or environment write is outside the list.**
   - **Python imports only the modules built into the interpreter binary,
     plainly.** They are `sys`, `errno`, `itertools` and `time`. Those are
     the ones CPython's `Modules/Setup.bootstrap` compiles in, and `sys`,
     which is the interpreter itself.
   - **`builtins` is not one of them.** It is `__builtin__` in Python 2, where
     `import builtins` searches the path. The code may use none of its
     members anyway.
   - **Python 2 (`understand_python2`) has only `sys` and `errno` built in.**
     There `time` and `itertools` are shared files of its `lib-dynload`,
     which the path reaches after the working folder. So a caller that may
     be running Python 2 asks for that one: `python2`, and `python`, which is
     Python 2 on some systems.
   - **Why built-in modules are safe.** The import system tries its built-in
     finder before it looks at the import path. So no file in the folder the
     code runs in can stand in for one of them, and importing one reads
     nothing from disk.
   - **Why every other import is not understood.** Every other module is
     looked up in that folder first: `python3 -c` puts it at the front of
     the path. So `import json` runs `./json.py` when there is one, and so
     does each module `json` loads in turn (`import re` loads `enum`). So
     `json`, `re` and `math` are not understood either; `math` is a file on
     many builds. There is no table of what each module loads.
   - **No alias and no `from … import`.** `import sys as s` is not
     understood.
   - **The members used are few.** They are `sys.stdin`, `sys.argv` and
     `sys.version`; `time.time` and the four clocks above; `errno.<NAME>`;
     and none of `itertools`. So importing `itertools` is understood, and
     using it is not.
   - **JavaScript has no `import`, `require` or `import()`.**
   - **No run-time code.** No `eval`, `exec`, `compile`, `__import__` or
     `Function`.
   - **No write to the environment or a module.** No write to
     `os.environ`, `process.env`, or a member of a module
     (`console.log = 1`).
   - **Names stay plain.** No name the code sets is a name above, or starts
     with an underscore. No member starts with one (`().__class__`). Every
     name is plain ASCII letters, digits, `_` and `$`. Python reads a name in
     its NFKC form, so a full-width `＿＿class＿＿` is `__class__`.
     JavaScript reads a name written with escapes (`\u0063onsole`) as
     `console`. In neither case is the written name the one the checks see.
   - **A name the code did not set is not understood.** So `os.getcwd()` with
     no `import os` is not. A module on the list is a name only once the code
     imports it: `print(time.time())` with no import is not understood. It
     only fails, but the reader does not say so.
5. **Ruby is held to more.**
   - No `require`, `load` or `eval`.
   - No constant but `Math` and `File`: no `ENV`, `ARGV`, `Kernel` or
     `Object`.
   - `File` only to `read`, `readlines`, `write`, `exist?` and `file?` the
     one file it is given. The file is named by a string written whole that
     does not start with `|`. Ruby 2.5 and before, and JRuby, run
     `File.read('|cmd')`.
   - A read takes no option but `chomp`, `encoding`, `external_encoding` and
     `binmode`. `mode: 'w'`, `flags:` and `open_args:` open the file for
     writing, which the reader reports as a write. The reader's acts say
     which file.
   - No global, instance or class variable, and no `self` or `__FILE__`.
   - A name is a local only past where the code first sets it, as Ruby's own
     parser reads one. Before it, and anywhere the code never sets it, a name
     alone is a call of a method of that name (`exit`, `fork`, `gets`), and
     not understood.
   - No name on the list is set (`puts = 1`).
   - The code is ASCII. So no encoding Ruby may read it in reads it
     otherwise: not a magic comment, nor the locale `ruby -e` reads code in.
   - It holds no literal that the grammar may read otherwise than Ruby does,
     or that runs. Such a literal is a heredoc, a `%` literal (`%q(…)`, `%w[…]`), a
     regular expression, a command string (`` `…` ``, `%x(…)`), a character
     (`?a`), a symbol with `#{…}`, and `__END__`.
   - An escape in a string is one of these:
     - `\n \t \s \r \e \a \b \f \v \\ \" \' \#`;
     - an escaped line end;
     - one to three octal digits;
     - `\x` and one or two hex digits, or `\u` and four.

     Any other (`\c`, `\C-`, `\M-`, `\u{…}`,
     `\z`) is not understood.
   - A first line `#!` is read by Ruby when it runs the code as a file, its
     switches too (`-r`, `-I`, `-C`, `-x`). A line without `ruby` in it is run
     as the program it names. So code whose `#!` line has a word that starts
     with `-`, or no `ruby`, is not understood, and `read` gives an `Unread`
     act for it.
   - Understood values are strings between quotes (with `#{…}` of what is
     understood), numbers, symbols, and arrays and hashes of them.
6. **Perl is held to a smaller subset, read from the text, not the tree.**
   Perl's lexer decides three things from the tokens before it:
   - whether `/` divides or starts a pattern;
   - whether `<` is less-than, or a glob, or a heredoc;
   - whether `{` is a block or a hash.

   No grammar reproduces
   that. So the check is a pass over the bytes (`read_whole/perl.rs`) that
   keeps the state Perl does: whether a term or an operator comes next. It
   runs after the grammar has read the code with no error. What it does not
   name is not understood.
   - **The text.** The code is ASCII, with no control character but a line
     feed and a tab. It has no first line `#!`, no line that starts with `=`
     and a letter (a document), and no `__END__` or `__DATA__`.
   - **Statements.** These are understood:
     - an expression;
     - `my` of `$x`, `@a`, `%h` or a list of them, with or without `=`;
     - `if`, `elsif`, `else` and `unless` with blocks;
     - the modifiers `if` and `unless`.
   - **Declarations.** A name is declared once its statement ends, in the
     block it is in. So `my $x = $x`, and a name past the block that declared
     it, are not understood. An assignment or `op=` is to what `my`
     declared: a scalar, an element, an array or a hash.
   - **Values.** Numbers, with no `0x`, `0b`, `_`, leading zero, `1.` or
     `1..2`. Strings in `'…'`. Strings in `"…"` whose escapes are
     `\n \t \r \0 \\ \" \$ \@ \e \a`. Such a string interpolates only
     `$name`, `${name}` and `@name` of declared names, not followed by `[`,
     `{`, `-`, `:` or `'`. Parenthesised lists. A plain word before `=>`.
     `$a[…]` and `$h{…}` of declared names, where a plain word in the braces
     is the key.
   - **Operators.** These are understood:
     - `+ - * / % **` and `.`;
     - `x`, only before a number;
     - `== != < > <= >= <=>` and `eq ne lt gt le ge cmp`;
     - `&& || ! and or`, and `?:`.

     A `/` comes only right after a number, a `$name` or `)`. A sign
     comes only before a number, a variable or a group: `-e $x` is a file
     test, and `-foo` a string.
   - **Operators that are not understood.** `++`, `--`, `//`, `..`, `->`,
     `=~`, `!~`, `<<`, `>>`, `&`, `|`, `^`, `~`, `\`, `xor` and `not`. A sign
     after a scalar, with a space before it and none after (`print $x -1`),
     is not understood: Perl reads `$x` as a file handle there.
   - **Calls.** These are understood:
     - `print`, `printf`, `say`, `sprintf`;
     - `length`, `uc`, `lc`, `ucfirst`, `lcfirst`, `join`, `reverse`;
     - `abs`, `int`, `sqrt`, `sin`, `cos`, `atan2`, `exp`, `log`;
     - `hex`, `oct`, `ord`, `chr`, `index`, `rindex`, `substr`;
     - `scalar`, `defined` and `time`.

     Also `push`, `pop`,
     `shift` and `unshift` of a declared array, and `sort` of one, with no
     block and no sub. Also `keys` and `values` of a declared hash, and
     `exists` and `delete` of an element of one.
   - **How a call is written.** Each is given its arguments: `shift` and
     `print` alone work on `@ARGV` and `$_`. Each is called, never named as a
     value. `STDOUT` or `STDERR` may come right after `print`, `printf` and
     `say`. No other handle is allowed (`print $fh "x"`, `print {$fh} …`).
   - **Any other word is not understood.** That includes `use`, `no`,
     `require`, `do`, `eval`, `local`, `our`, `return`, `goto`, `die`,
     `exit`, `sub`, `package`, `BEGIN`, `format`, a label and a loop. It
     includes a quote-like operator (`q qq qw qx qr m s tr y`, also as a hash
     key), a pattern, a heredoc, a backtick and `<…>`. It includes a file
     test, `&name`, `*name`, `$$x`, `${ … }` and `$#a`.
   - **Names.** A name nothing declared is not understood, so there is no
     `%ENV`, `@ARGV`, `$_` or punctuation variable. A `my` may not declare
     `ENV`, `INC`, `SIG`, `ARGV`, `STDIN`, `STDOUT`, `STDERR` or `_`. A name
     joined to a package (`Foo::bar`, `print'x'`) is not understood, nor is
     `my` anywhere but the start of a statement.
   - **Switches.** The shell hands Perl `-e` and `-E` alone for a line to be
     safe. The switches `-n` and `-p` wrap the code in `while (<>)`. Then
     `<>` opens each operand as `open` does with two arguments, so a name that ends in `|`
     runs a program.

Examples of code that is understood:

- `print(1+1)`
- `console.log(1)`
- `puts 'a-b'.split('-').join`
- `import sys; print(sys.version)`
- `open('out.txt','w')`

Examples of code that is not: `import json; print(json.dumps(1))`,
`import re`, `import os; print(os.getcwd())`, `process.env`,
`require 'json'`, `puts ENV['HOME']` and `def f(): return 1`. Even so,
`read` still finds a delete, an overwrite or a key in such code.
`shutil.rmtree('/home/me')` in a function body is still a `Remove`.
## Limits

Reading ends whatever the code is, and fits a thread's stack of 1 MiB.

- **Depth.** Code nested deeper than the reader walks a tree
  (`MAX_TREE_DEPTH`, 400 levels) is not read, before it is parsed (see
  [The budget](#the-budget)). A walk goes no deeper.
- **Strings worked out from names.** A string built from names is cut at
  4 KB. The strings noted for all names together are bounded, and so are the
  paths read out of them. So a few hundred bytes of `a = a + a` cannot take
  seconds or gigabytes.
- **A name past a limit** is dropped, not read as any string. It is an
  unknown path, never a known one: no limit makes code understood.

A bound may make a dynamic word. That happens to a
name read past the paths read out of names (`MAX_EXPANDED`), and to a word of
a call past the bounds of its lists (below). It also happens to a known word
longer than 256 bytes. Such a path is kept as well, as a path handed to a
call the reader does not know (`Opaque`). It is kept once for a reading, up
to the bytes the noted strings may hold (`MAX_NOTED`). So a key among the
strings of such a name is still judged as `cat PATH` is: `read_secret`, not
lost to `unknown`. A send of it is `read_secret` too.

### Argument lists

A list of arguments to a program is built in work that grows with the list:
each word is put at the end of each list as it is. A call has one list for
each choice of a string for each name that is set to several. Its lists are
bounded as they would end:

| Bound | Constant |
| --- | --- |
| at most 32 Ki arguments in all | `MAX_LISTED` |
| at most 256 KiB in all | `MAX_LISTED_BYTES` |
| at most 256 lists | `MAX_CHOICES` |

Past a bound, the names left are each one dynamic word, never fewer words.
So a call of thousands of words with seven names of
two strings among them is not 128 lists that each hold every word (1.1 GB at
64 KiB).

The lists of all the calls of a piece of code are held together too:

- The bytes of every list a reading builds are spent from the budget, each
  word counting at least 8 (`LISTED_BYTES`, `LISTED_WORD`, `LISTED_BASE`).
- What is left bounds the lists a call forks into.
- Once it is spent, a call is one list. Each word of several strings, and
  each word longer than 256 bytes, is then a dynamic one.

So many calls that each build lists of 15 KB are not judged by the thousand:
4,900 lists took the shell guard 0.33 s. The reading is never stopped for
it. Every act after such a call is found as it was, a later `rm -rf ~` too.
So is a later command of a shell line, which shares the budget.

A call may spend more than the base. It may spend the bytes
`MAX_LISTED_BYTES` lets its lists hold, and the shortened text (up to 243
bytes) of each word it replaces. It may replace as many words as the names'
expansions (`MAX_EXPANDED`) allow.

### Names kept

The dotted names worked out from the code are kept for the next time they are
asked, up to 32 MiB in all (`NAMES_KEPT`). So a name as long as the code,
read thousands of times, is not held thousands of times (546 MB at 64 KiB).

A chain of assignments is followed to its end once for the chain. A chain of
calls or members found too deep to read (past `MAX_TREE_DEPTH` levels) is
worked out once, not again from each of its links. The code is then `deep`,
which the guards answer as code too deeply nested to read, never safe.

A long name the walk works out costs work by its bytes. A name that is not
an identifier (a member, a call, a chain of assignments) spends one unit of
the walk for each 256 bytes it is long (`WALK_NAME_BYTES`). The charge comes on top of the unit for working it out.

- A plain identifier is not charged. Its copies are held by the measured
  shape of a long name read many times (131 ms and 48 MB at 64 KiB).
- Real code spends none of it, since its names are tens of bytes.
- A name read from the names kept costs what it did. Its bytes are bound by
  `NAMES_KEPT`.
- It is a count, so the same answer holds on every machine.

So a name set to a long value, then read through member chains on each line
(`x = aaa…`, then `x.b.b.b…`), is stopped at 64 KiB by the budget. The code is
not read, and says so.

### The length limit

The reader reads code of at most `MAX_LEN` bytes, 64 KiB, and no longer.
Longer code is not read, before it is scanned or parsed:

- `read` gives an `Unread` act;
- `understand` says `NotUnderstood`;
- `parses` says no;
- `gives_input` and `gives_shell_a_list` say it may.

The script guard calls such code `unreadable`: "is too long to read". The
shell guard calls a line that long `unreadable` for its length, before its
code is looked at. Its own limit on a line is the same, 64 KiB. So no line
holds inline code the reader refuses for its length. A line holds the code
and the words around it, so its code is a little shorter than the line.

One limit holds for the three languages. Every shape measured fits the bar at
64 KiB in each, so none has a limit of its own. `MAX_LEN` is the public upper
bound a caller holds code to. The measures behind 64 KiB, and the smaller
limits they replaced, are in the [0.4.0 release notes](../releases/0.4.0.md#how-the-code-readers-length-limit-came-to-64-kib).

The reader's own tests of its budget (`tests/parse_budget.rs`,
`tests/argument_lists.rs`) read code at every size from 1 KiB to 64 KiB. The limit is the length the budget was measured to (`MEASURED_LEN`). The limit may not
fall below it: a check as the crate builds holds that. So the budget stays
held to every shape it stops, at every length it was measured at.

#### How the limit is set

The scan and the budget below hold every shape of costly code found, as the
grammars' lexers read the text. What they would not hold costs what the
grammar's own reading of it costs. Some readings grow faster than the code:
in time and memory with its square, or in stack with its depth. The length
limit bounds that cost, whatever the scan makes of the code.

The limit is set by measurement, to one bar, in a release build. At the
limit, every costly shape stays within:

- a quarter of a second for the slowest single call;
- 256 MB of peak memory, Rust and tree-sitter together;
- no abort on a thread of 1 MiB.

How a shape is measured:

- It is brought to each length by repeating its unit. It is measured with no
  head, with a real head of a few lines, and with half the code as plain lines
  before it.
- Every call is made on a thread of 1 MiB.
- The time is the least of the runs (three for the slowest rows). The memory
  is the most allocated.
- The calls are `read`, `understand`, the script guard's judgement, and the
  shell guard on `python3 -c`, `node -e` and `ruby -e` with the code in one
  word. The shell guard is also measured on a here-document handing the code
  to the interpreter.
- The memory is counted by an allocator written for the measuring program. It
  counts Rust's allocations, and tree-sitter's own through its
  `set_allocator`. The measuring program is one of its own, since the
  workspace's `unsafe_code = forbid` keeps it out of the tests.

#### The shapes measured

The measuring program was run at 3, 8, 12 and 16 KiB, and the tables below
are of those runs. The repository's own tests then hold the shapes at 64 KiB,
as set out after the tables. The shapes were:

- every shape of `tests/parse_budget.rs`, `tests/timing.rs` and
  `tests/stack.rs`, and every row of the scan's table below. The shapes number 1,336 to
  1,374 for each length, in Python, JavaScript and Ruby. Among them are:
  - Python the grammar reads two ways at once;
  - `await` read as a name between operators, with a list's element every
    few units;
  - runs of comment lines in a block;
  - an opener left open, and a document opened on every line;
  - brackets nested to the most the scan lets through, on one line and line
    after line.
- each unit of one or two tokens, repeated to the length. The units come
  from a vocabulary of 54 to 60 tokens of each language. There were 7,361
  of them, at 3 KiB and 16 KiB.
- the first 3, 8, 12 and 16 KiB of real files at least half as long. The
  files are this machine's Python 3.11 (site-packages too), npm's
  JavaScript and Homebrew's Ruby. That made 7,382 windows of 3 KiB, and
  2,238 of 16 KiB. They were
  read as data only, never run.
- the generators of costly shapes at the length limit. They make the shapes
  below, nested ambiguity, chains of every kind, `eval` and `exec` of long
  code, strings, alias churn, and argument lists near their bounds.
- the shapes those generators found. The other inputs miss them, because each
  is costly only through a count that the shapes before it do not make
  large. They follow.

**A chain of calls with arguments.** `x = a`, then
`.b(a,a,a,a,a,a,a,a,a,a)` repeated.

- Without a bound, the name of each link is worked out from the names
  below it. Those are only kept once the walk has begun, and past 400 levels
  (the most the walk reads) not at all.
- So each link is worked out again about 400 levels, each a walk of the
  arguments of a call. That took 0.7 to 0.9 s at 64 KiB and 0.4 s at 32 KiB.
  A shell line of 21 pieces of 3,000 bytes took 273 ms.
- What bounds it: the names are kept in every pass over the tree, and
  dropped when a name is bound anew. Code found too deep to read is worked
  out no further, so a chain is told once.

**A name read many times.** `x = ` and a name of half the code, then `x` on
each of the lines after it.

- Without a bound, each read gives back the whole name, and each is kept.
  The names kept come to 546 MB at 64 KiB, growing with the square of the length (139 MB at
  32 KiB).
- What bounds it: the names kept are held to 32 MiB (`NAMES_KEPT`).
  Past that, a name is worked out again where it is asked.

**A call with names of several strings among thousands of words.** Seven
names set to two strings each, and
`subprocess.run(['rm', a0, …, a6, b0, b0, …])`.

- Without a bound, that makes 128 lists that each hold every word: 1.1 GB
  and 1 s at 64 KiB in the shell guard. With names of 4 KB each it took
  11.8 s and 1.4 GB for 3,000 bytes.
- What bounds it: the lists of a call hold 32 Ki arguments and 256 KiB
  together at most (`MAX_LISTED`, `MAX_LISTED_BYTES`). The names left past
  that are each one dynamic word. The shape takes
  milliseconds.

**Many calls with names of two long strings.** Four names that each hold one
of two strings of 3.8 KB, and `r('rm', [a0, a1, a2, a3])` repeated.

- Each call is 16 lists of 15 KB, within the bound of one call. In all,
  4,900 of them took the shell guard 0.33 s.
- What bounds it: the bytes of the lists of all the calls of a piece of
  code are held together. The bound is `LISTED_BYTES`: 16 for each byte of the
  code, and 256 KiB, each word counting at least 8. The calls past them are one list
  each. The reading goes on, never stopped for the count: 20 ms through the
  shell guard ([#403](https://github.com/camiloazula/milo-guards/issues/403)).
- Eight names of two short strings, 256 lists a call, spend it in some 16
  calls of 40 bytes. So the acts after them must be read, and are.

**A name set to a long value, read through member chains on each line.**
It takes 13 ms and 35 MB at 16 KiB. At
64 KiB it takes 61 to 65 ms for `read` and 35 ms for `understand`, since the
bytes of the names are counted and the budget stops it.

#### What was measured

The table is the slowest single call and the most memory of every row
measured at the length:

| Length | Slowest call | Most memory | Aborted on a thread of 1 MiB |
| --- | --- | --- | --- |
| 3 KiB | 91 ms (`ruby -e`, a unit of the vocabulary of two quotes and a backslash) | 56 MB (here-document, Python, a call of 120 words with names of two strings) | none |
| 8 KiB | 131 ms (here-document, JavaScript, many calls with a long name) | 59 MB (here-document, Python, the same call) | none |
| 12 KiB | 139 ms (`node -e`, JavaScript, many calls with a long name) | 59 MB (here-document, Python, the same call) | none |
| 16 KiB | 129 ms (`node -e`, JavaScript, quotes) | 66 MB (here-document, Python, the same call) | none |

The costliest shapes at the length limit, at the same lengths, give the
slowest call and the most memory of a shape. The calls are `read`, `understand`, the script
guard's judgement and the shell guard on its code, the least of three runs:

| Shape | 3 KiB | 8 KiB | 12 KiB | 16 KiB |
| --- | --- | --- | --- | --- |
| a chain of calls with arguments (JavaScript) | 5 ms, 1 MB | 9 ms, 2 MB | 13 ms, 2 MB | 18 ms, 3 MB |
| a name read many times (Python) | 3 ms, 2 MB | 7 ms, 10 MB | 10 ms, 21 MB | 14 ms, 36 MB |
| names of two strings among many words (JavaScript) | 17 ms, 10 MB | 23 ms, 14 MB | 24 ms, 10 MB | 31 ms, 15 MB |
| a name set to a long value read through member chains | 2 ms, 2 MB | 8 ms, 9 MB | 9 ms, 20 MB | 12 ms, 35 MB |

At 64 KiB, the repository's own tests hold every costly shape of
`tests/common/shapes.rs`, and the shapes of the scan's table, at the limit.
They are `tests/timing.rs`, `tests/memory.rs` and `tests/stack.rs` of the
reader, the script guard and the shell guard, run by `just timing` in a
release build on a thread of 1 MiB. The slowest single calls of the reader at
the limit are:

| Call | Shape | Time |
| --- | --- | --- |
| `read`, Python | starred names in a list, or brackets nested deep | some 150 ms |
| `read`, Python | a name of half the code read many times | 122 ms |
| `read`, JavaScript | names of several strings among many words | 101 ms |
| | a chain of calls with arguments | 100 ms |

All are within the bar of a quarter of a second. The shell guard takes 120 to
130 ms at the limit on the shape of many calls with names of two long
strings. Its `tests/timing.rs` holds it to the bar.

The most memory is 48 MB, for the reader on a name of half the code read many
times (65,535 bytes). The shell guard's most is 40 MB, on inline code of
thousands of `chdir`s (65,531 bytes). The bar is 256 MB, and no reading
overflows a thread of 1 MiB. These are the runs of one machine, the least of
three, and they vary by some ten per cent with its load. The ratio to plain
code that `tests/timing.rs` holds the shapes to does not vary.

#### Why these shapes stay bounded

The slowest calls are of two kinds: plain valid code read at the grammar's
own speed, and the shapes the budget stops at its counts. These take at most
what the counts allow. None grows with the square of the code but the one
above, which is why the limit stops where it does.

The costliest in memory is a name as long as half the code read many times.
The cache of names holds it to 32 MiB, so the memory grows with the length
until the cache is full, and no further.

Python the grammar reads two ways at once costs 469 MB at 4 KiB, unbounded.
The scan counts and refuses the stars that shape needs
(`MAX_STARS_AFTER_OPERATORS`, `MAX_RAW_STARS`). The drops and merges of
versions are counted over the code (`TANGLE_RATE`). So the same shape is
stopped before it costs memory, at every length.

Each of the three bounds above is a count of what the code is made of, never
the clock. So the answer is the same on every machine. The rows of the tables are the least
of three runs for the files and the generators. They are one run for the
1,336 to 1,374 shapes, the vocabulary and the real files. A call varies by
some ten milliseconds between runs, with the machine's load.

Two more bounds keep the slow scanners in check:

- The raw scan refuses a Ruby document that never ends and holds another
  `=begin`. The grammar's scanner goes over the rest of the text again from
  each `=begin`. Ruby has a syntax error there, so nothing runs, and that row
  takes well under a millisecond.
- The bytes the lexers may be handed beside the code's own (`HANDED_BASE`)
  are 16 MiB. A lexer that goes over the same text again is work that CI's
  runner does some nine times slower than a laptop. Real code is handed a few
  times its length, a few hundred KB at 64 KiB. The bound limits a run of
  comment lines in a block, which the Python scanner reads again at each line,
  and which is handed some `4·n²` bytes. Such a run is read up to some 2,100
  short lines (20 KB of comments).

#### How the tests hold it

What bounds time and memory is a measured bound, and the tests hold it two
ways:

- **The counts run in every build.** `tests/parse_budget.rs` holds the units
  of the walk and the bytes of names kept. `tests/argument_lists.rs` holds the
  lists of a call. The script guard's `tests/work.rs` holds its own.
- **The clock and the memory are read in the optimized build of
  `just timing`.** The test `tests/timing.rs` holds the costliest shapes
  at the limit. It holds them to a few times what plain code of the
  same length takes in the same run. A ratio cancels out a machine's speed: the chain of
  calls with arguments took twenty times. The test `tests/memory.rs` holds
  them to 256 MB of the
  process's own peak, read from `/proc` on Linux and reset before each shape.
  A counting allocator would read it everywhere, but it needs `unsafe`, which
  the workspace forbids.

So every shape measured fits the bar at 64 KiB. The claim is that, not that
every shape fits.

The real files, windowed as above, cost at most 18 ms (Python), 12 ms
(JavaScript) and 13 ms (Ruby) a call at 16 KiB, and no more than 4 MB. They
were not measured again at 64 KiB.

#### The price of the limit

The price of the limit is code that is not read. Of the files on this
machine, these shares are longer than each length. They were counted by the
bytes of each file that is UTF-8.

| Language | Files | Over 3 KiB | Over 16 KiB | Over 64 KiB |
| --- | --- | --- | --- | --- |
| Python | 650 | 60 % | 19 % | 1.7 % |
| JavaScript | 1,144 | 39 % | 7 % | 0.9 % |
| Ruby | 10,321 | 41 % | 8 % | 1.5 % |

The script guard calls a file over the limit `unreadable`: today the last
column. Inline code that long on a shell line is as rare as such lines are.

### Errors

Code the grammars read with an error is not read through the error. Python
and Node read a file whole before they run it, and a syntax error stops it
before it runs a thing. What a grammar's recovery makes of the code past an
error is a guess, and tree-sitter's recovery is the costliest work it does.
So a parse stops at the first error and the code is not read:

- `read` gives an `Unread` alone;
- `understand` says `NotUnderstood`;
- `parses` says no;
- `gives_input` and `gives_shell_a_list` say it may.

The rule is exact:

- tree-sitter writes `resume version` in its log when the best version of the
  parse has met an error and is about to recover. Every recovery starts
  there.
- The entry `detect_error` pauses one version. It is written for a version
  that meets an error where another reads on, as in code the grammar reads
  two ways. It is no error of the code.
- Once a version has read the code to its end (`accept`), a recovery of
  another loses to it, and is no error either.
- The parse stops at the first progress report (each 100 steps) after the
  entry. A tree that a parse finishes is taken as an error if it holds one.
  So the answer does not depend on where a report falls.
- Without the log, the progress report's own error flag says only that a
  recovery left every version in error, which is later or never. The run
  without the log stops at it, and code it reads to its end is held to its
  tree.

Literal code that `exec` or `eval` run, with an error in it, raises before it
runs. It is the code act it is (`python if (:`), and what is beside it is
read. Code with an error spends nothing of the budget past the reports that
led to it.

#### A known limit: syntax newer than the grammars

The grammars of `Cargo.lock` do not know every syntax the interpreters run.
Code written in it is read as code with an error, and not read. The answer is
the cautious one: `Unread` alone, `unknown` in the shell guard, and
`unreadable` ("does not parse") in the script guard. Yet the code may run, and
do what the earlier reader found beside the error. Examples:

- Python 3.15's `lazy import x` and `lazy from x import y` (PEP 810, in 20
  modules of its own standard library);
- type parameter defaults (`def f[T = int]()`);
- in JavaScript, `export { _null as null }` and `export { m as in }`;
- a private field after a line with no semicolon;
- a `[...a]` line after one with no semicolon;
- some bundled import lists.

So `python3 -c "lazy import shutil; shutil.rmtree('/home/me')"` is `unknown`
alone. Reading a tree beside its errors, when they are few and small, is
possible later work. It is not done, as what the grammar makes of code past
an error is a guess.
### The budget

All the other work is held to a `Budget`. It is counted as the grammars and
the walk go, never by the clock, so the answer is the same on every machine.

- `read` and the other functions make one for the code they are given.
- A caller that asks more than one question of a piece of code makes one for
  the whole, and asks each question through it (`Budget::read`,
  `Budget::understand` and the others). So does a caller that reads several
  pieces of one line, or the code inside code. It makes it with
  `Budget::new` and its length; past the length limit, the length is the
  limit.
- The budget keeps the last four trees its parses built, or that a parse met
  an error. So a question asked again of the same code is answered with no
  parse.
- The code that `exec` and `eval` run inside it draws from the one budget, so
  nesting does not multiply the work.
- The shell guard makes one budget for each line it judges, and the script
  guard one for each piece of code.

#### The scan before a parse

Before it is parsed, code is scanned in one pass over its text, with a stack
of the scan's own. The scan reads strings, comments, templates' text, regular
expressions and JSX's text as the grammar does:

- In Python, a string's prefix is any run of `f`, `t`, `r`, `b` and `u`
  before its quote, as tree-sitter-python reads one.
- In JavaScript, `<!--` and `-->` where an operand goes start a comment to the
  end of the line.
- In JavaScript, a JSX tag may hold comments.

Beside that reading, the costly marks and the depth are counted on the bytes.
So a misreading of a string, a comment, an escape or a regular expression
cannot make them fewer than the grammar's. Code past either
count's bound is refused.

A reading of the text can differ from the grammar in these details of a
lexer, and the scan reads each as the grammar does:

- a named escape whose braces hold quotes;
- a quote in a format spec;
- a backslash before a NUL;
- a carriage return in a regular expression, after a backslash in a string,
  or in an HTML-like comment;
- a byte-order mark, or a space or a comment before a hashbang;
- closers in a comment;
- a comment between an operator and its star.

The claim is as strong as the test that holds it against the grammar itself,
and no stronger. The test `tests/oracle.rs` makes small code at random from every piece
that ever misled a reading: 21,000 cases in each language in every build.
Millions in each, outside the suite, found the last such readings. For all of
them, the counts on the bytes are never fewer than the brackets, stars and
`await`s in the tree tree-sitter builds, up to its first error. The test finds
the readings its pieces can reach. It does not prove there is none.

The scan only ever refuses code, which is then not parsed:

| What the scan counts | Bound | What it stops |
| --- | --- | --- |
| the code's length | 64 KiB (`MAX_LEN`): past it, not read | code longer than the reader reads (see [The length limit](#the-length-limit)) |
| the openers left open at once: brackets; in Python each string in a format string's field, and each field; in JavaScript each template and `${…}` field, and each JSX element and `{…}` in one | 400 (`MAX_TREE_DEPTH`): past it, not read | the parser's recursion back through its stack, as deep as what is left open, as it merges the ways it reads the code |
| the brackets (`(`, `[`, `{`) left open at once, counted on the bytes so that no misreading lowers the count (note 1) | 2,000 (`MAX_RAW_DEPTH`): past it, not read | the same, where the reading of the text was misled (note 1) |
| in JavaScript, on the bytes alone, the word `await` followed by a `/`, in strings and comments too (note 2) | 4 (`MAX_AWAITED_SLASHES`): past it, not read | an `await` read both as a name divided and as the keyword before a regular expression |
| in Python, a star (`*`, not `**`) after an operator (but an assignment, plain or augmented) or after `not`, `and`, `or`, `is`, `if`, `elif`, `else`, `while`, `with`, `assert`, `del` or `await`, in code and in format strings' fields | 4 (`MAX_STARS_AFTER_OPERATORS`): past it, code that does not parse | Python read two ways at once that never part |
| in Python, on the bytes alone, a star or `**` after an operator or one of those keywords, in strings and comments too (note 3) | 256 (`MAX_RAW_STARS`): past it, not read | the same, where the reading of the text was misled (note 3) |
| a space a grammar passes over that is not an ASCII space, tab, line end or form feed (Unicode's white space, the vertical tab, U+200B, U+2060 and U+FEFF but a byte-order mark at the start), outside the strings and comments | 4 (`MAX_ODD_SPACES`): past it, not read | a scan that reads such a space otherwise than the grammar does: a zero-width space between an operator and its star is a name to such a scan and nothing to the grammar (9 KB would take most of a second and a gigabyte), and one after `await` would hide the `await` from a `/` |
| in JavaScript, a space or a blank past ASCII where the grammar's scanner may ask the host's C library about it, and a character past ASCII after a few tokens (note 4) | any: not read, and `refusal` says why | code read one way on one host and another way on the next (note 4) |
| in Python, a backtick outside the strings and comments | any: code that does not parse (Python 3 reads none) | tree-sitter-python takes one for a string's quote, so a scan that does not would hide every star after it behind a triple-quoted string it takes to run to the end (a few KB would take most of a second and hundreds of MB) |
| in Ruby, the openers left open at once: brackets, the blocks a keyword opens to its `end`, each literal, each `#{…}` field and the body of a heredoc (note 5) | 400 (`MAX_TREE_DEPTH`): past it, not read | the parser's recursion back through its stack, the reader's walk and the strings it works out |
| in Ruby, the literals open at once, one inside the other's `#{…}` | 64 (`MAX_RUBY_LITERALS`): past it, not read | tree-sitter-ruby's scanner keeps them in a state of 1 KB, five bytes each, and past some 200 keeps none and reads what follows as code |
| in Ruby, how deep a `%` literal nests its own delimiter (`%q(((…)))`) | 200 (`MAX_RUBY_NESTING`): past it, not read | the scanner keeps the count in a byte, which comes back to nothing past 255 |
| in Ruby, a heredoc's word (`<<~WORD`, `<<"WORD"`): its length, and whether it is ASCII; a quoted word a line's end cuts, an empty one | 64 bytes of ASCII (`MAX_HEREDOC_WORD`): past it, not read | a word the scanner cannot hold, or whose end it never finds (note 6) |
| in Ruby, the heredocs a line starts, open at once | 8 (`MAX_HEREDOCS`): past it, not read | their words share the scanner's state with the literals |
| in Ruby, a character past ASCII where the grammar's scanner may ask the host's C library about it, and every character after a place the scan is unsure of (note 7) | any: not read, and `refusal` says why | code read one way on one host and another way on the next (note 7) |
| in Perl, the openers left open at once (brackets), counted on the bytes alone so that no misreading lowers the count (see JavaScript's above) | 400 (`MAX_TREE_DEPTH`): past it, not read | the parser's recursion back through its stack and the reader's walk; the count is higher than the grammar's in real code, since a closer cancels an opener only with nothing between them that could start or end a string, a pattern or a comment |
| in Perl, the bytes that may push a quote of the grammar's scanner, but the two quotes of a plain string (note 8) | 40 (`MAX_PERL_QUOTES`): past it, not read | a stack of quotes that outgrows the scanner's state (note 8) |
| in Perl, the `<<` in all | 7: past it, not read | the scanner queues 8 heredocs and writes a ninth over the eighth, so the heredocs after it read as the eighth's body |
| in Perl, a heredoc's word (`<<WORD`, `<<~WORD`, `<<\WORD`, `<<"WORD"`) in characters; a quoted word a line's end or the code's end cuts | 8 (`MAX_HEREDOC_WORD`): past it, not read | the scanner keeps a word's length and its first 8 characters and compares a body's line by them, so a longer word ends at a line that merely starts as it does; a quoted word with a line's end in it is one the grammar reads and Perl does not |
| in Perl, a blank past ASCII (Unicode's white space, U+180E, U+200B to U+200D, U+2060, U+FEFF, and a character past U+FFFF whose low 16 bits are one) or a control U+001C to U+001F, anywhere in the code | any: not read, and `refusal` says why | code read one way on one host and another way on the next (note 9) |

The notes on the rows:

1. **Brackets on the bytes.** Every opener counts, in strings and comments
   too. A closer closes the last opener where the reading of the text saw
   code, and no comment may be open by the bytes alone. A comment may be
   open after a `#`, `//`, `<!--` or `-->` on its line, or between `/*` and
   `*/`. Anywhere else, a closer closes only an opener of its kind. It does
   so only with nothing between them that could start or end a string, a
   comment, a regular expression, a template's text or JSX. The bound stops a
   misled reading. Closers inside a comment once cancelled the openers before
   them. So blocks nested some thousands deep to the grammar overflowed a
   thread of 1 MiB. Tree-sitter's parse overflowed one at some 11,000 blocks
   nested by labels. No shape the other bounds let through overflows it with
   fewer.
2. **`await` and a slash.** The word counts wherever it stands, after a `.`
   or `...` too. The scan looks past anything after it that is not part of a
   name, for a `/`. It looks past an HTML-like comment there too, taken both
   as a comment and as none. Taken as a comment, it runs to where the grammar
   ends it: a line feed, U+2028 or U+2029, but not a carriage return.
3. **Python's stars on the bytes.** The operators include `==`, `!=`, `<=`,
   `>=` and `:=`, but not an assignment. Between the operator and its star,
   the scan passes anything that is not part of a name, an operator or a
   bracket. That covers spaces of any kind, line ends, a NUL, a backslash and
   quotes. It passes a comment too: a line before that holds a `#` is taken
   both as a comment and as none. The bound stops a misled reading. A comment
   between each operator and its star, repeated behind a misleading head,
   took gigabytes at 8 KB. At the bound, stars in the costliest shape cost
   22 ms and 40 MB read whole.
4. **JavaScript and the C library.** The blanks are Unicode's white space,
   U+180E, U+200B to U+200D, U+2060 and U+FEFF. A character past U+FFFF
   whose low 16 bits are one of them counts too. The scan counts them outside
   strings, templates' text, regular expressions and comments. It counts
   them everywhere after a place where it cannot tell code from those:
   - a `/` after a `)`, `]`, `}`, `++`, `--`, `await`, `yield`, `of` or
     `let`;
   - a `<` where an operand goes, or at the start of a line;
   - `<!--` and `-->`.

   It also counts any character past ASCII right after a `?.`. It counts one
   after a `.`, `in` or `instanceof` that starts a line, past line breaks,
   white space and comments. There the lookahead of an automatic semicolon
   asks of a digit or a letter.

   The scanner of tree-sitter-javascript asks `iswspace` at the start of a
   token, after a statement and in a JSX text. It asks `iswalpha` after `in`
   and `instanceof`. It asks `iswdigit` after a `.` in the lookahead of an
   automatic semicolon. The C libraries disagree past ASCII. The C locales of
   glibc and Apple class no other character. Those of musl and Microsoft
   class Unicode's, and Microsoft's classes a character past U+FFFF by its
   low 16 bits. So one code was read one way on one host and another way on
   the next. Anywhere else, a letter, an identifier, an emoji or a word of
   another script is taken as its ASCII twin is.
5. **Ruby's openers.** A keyword block runs to its `end`. The keywords are
   `begin`, `do`, `def`, `class`, `module` and `case`. The words `if`,
   `unless`, `while`, `until` and `for` open one where they start an
   expression. They open none where they end a statement: `x if y`,
   `return if y`. A loop's `do` is its own. A literal is a string, a symbol,
   a regular expression, a command string or a `%` literal. Each counts one
   at a time.
6. **Ruby's heredoc word.** The scanner keeps the word's length in a byte. A
   word longer than a byte holds fails an assertion that aborts the process.
   A long one fills the scanner's state. The scanner reads a word not in
   ASCII by its bytes, and compares it by its characters. So it never finds
   the end (`x = <<"É"`). The rest of the code is then the heredoc's text,
   where Ruby runs it.
7. **Ruby and the C library.** The scan counts:
   - a space past ASCII, as in note 4, in the words of a `%w`, `%W`, `%i` or
     `%I` literal, and after a `\`, a `&` and a `*`;
   - any character past ASCII right after a `-`, and after the flags of a
     regular expression (`/a/é`, `%r{a}é`);
   - one after `#$`, `#$-`, `#@` and `#@@` in a literal that reads `#{…}`,
     such as a string, a `%` literal or a heredoc's body;
   - one in a name that ends at a `:` (not `::`) or a `!` (not `!=`), such
     as a hash key `café: 1` or a call `café!`;
   - a control U+001C to U+001F in a `%w` literal, and after a `\`, `&` and
     `*`, in JavaScript's code too;
   - every character after a place the scan is unsure of.

   One such place is a `:` after a name and a space with a `?` open
   (`a ? b :c`). Another is a name given a literal or a heredoc after the
   colon of a conditional. They include a lone carriage return in or after a heredoc's
   start, and a `%` literal's kind and delimiter right after a name. The
   other places the scan is unsure of are below.

   The scanner of tree-sitter-ruby asks `iswspace` in the words of a `%w`,
   and after a `\`, a `&`, a `*` and a `**`. It asks `iswdigit` after a `-`,
   and `iswlower` after a regular expression. It asks `iswalpha`, `iswalnum`
   and `iswdigit` after `#$` and `#@`. It asks `iswalpha`, `iswupper` and
   `iswalnum` through a word, to see whether a `:` or a `!` ends it. The
   libraries disagree, as note 4 says. So one code was read one way on one
   host and another way on the next.

   Anywhere else, a character past ASCII is taken as its ASCII twin is. That
   holds in a string, a comment, a document and a heredoc's body. It holds in
   a `%` literal's text, but for a space in a `%w`, and in a name that no `:`
   or `!` ends. A heredoc's word past ASCII (`<<~é`) is refused already, as
   one the scanner cuts to bytes.
8. **Perl's quotes.** The bytes are `'`, `"`, a backtick, `/`, `<`, and the
   whole words `q`, `qq`, `qw`, `qr`, `qx`, `m`, `s`, `tr` and `y`. They are
   counted on the whole text, strings, comments and pod included. The two
   quotes of a plain string are not counted. A plain string opens with a
   `'`, `"` or backtick after a blank, a comma, `=`, `;` or an opening
   bracket. Its closer is on the same line. Between them is no `)`, no `?{`,
   no escape-free backslash and no sigil but a plain variable's.

   The scanner holds its stack of quotes in the 1 KB the runtime gives its
   state, 16 bytes each. Past 43, it keeps the outer ones and takes the
   closers of the rest as theirs. So `print qq{@{[ qq{@{[ …` nested 44 deep
   parses with an error. In a parse that reads the code whole, the stack is
   the nesting of the quotes. In the state of an error, any `'`, `"`,
   backtick, `/` and `<` with a closer after it pushes one. It does so a few
   tokens before the reader stops the parse. So a sound bound has to count
   the bytes. Only two kinds of pair may be left out: a push and its pop, or
   two bytes that push nothing. Either needs nothing between them that could
   start code. The page below says why.
9. **Perl and the C library.** The scanner asks `iswspace` (`scanner.c:1036`)
   of the character after a sigil or an arrow. It does so in a string, a
   pattern or a heredoc that interpolates (`"a@ b"`). The libraries disagree,
   as note 4 says. This call is the only one into the host's C library in
   ts-parser-perl 2.1.2. Every other class of a character comes from the
   parser's own tables (`tsp_unicode.h`). The scan does not tell a string
   from code, so it counts the blanks everywhere.

#### Where the grammars ask the C library

Python's grammar asks the C library nothing.

JavaScript has a pass of its own over the text for a blank past ASCII
(`pre_parse_scan/host_chars_javascript.rs`), with a stack and no recursion.

- A string, a template's text, a regular expression and a comment hold such a
  character as text. Any other place counts, and so does one the pass cannot
  tell from them.
- A string, a template and a regular expression end where the grammar ends
  them. A backslash, a carriage return and a line feed are one escape in a
  string. A regular expression ends at a line feed, and at no other line
  break.
- A tag named past ASCII is JSX.
- A hashbang is a comment after the white space and comments that start the
  code.

So none of them leaves the pass reading code as text. A byte-order mark that
starts the code is read, as the grammar passes over it. The exception is an
HTML-like comment after it and white space, where the scanner asks of it.

The Ruby scan counts the same, in the pass it makes for the openers
(`pre_parse_scan/ruby.rs`, with the places in
`pre_parse_scan/host_chars_ruby.rs`). That pass already reads where a string,
a `%` literal, a regular expression, a comment, a document and a heredoc's
body are. A character past ASCII there is text, with three exceptions where
the scanner asks:

- a space in a `%w`;
- the character after a `#$` or a `#@`;
- the character after a regular expression's flags.

In code, the characters that follow the operators count, and so does a name
that ends at a `:` or a `!`. Where the scan is unsure of what the text is (see
below), every character past ASCII counts, to where it is unsure to.

Some details of the Ruby pass:

- A short interpolation in a heredoc's body (`#@name`, `#$x`) leaves the scan
  sure. The exception is when the rest of its line is the heredoc's word: the
  grammar may then read the heredoc's end again after the variable.
- A `%` literal ends at its delimiter before an escape or a field, as the
  grammar's scanner has it.
- An `__END__` ends the code at its top level, and only after a line that
  ends a statement. As the grammar reads it, a line goes on in three cases:
  - while a conditional's `?` is open;
  - after `defined?` with nothing after it;
  - after `alias` or `undef`, until their names have come.
- A `:` after a value (a string, a number, a `)`) is the operator it is: a
  conditional's, or a string key's.

The scan commits to one reading where the grammar reads two and both parse: a
name and a space, then a `/`, a `%` or a `<<`. Each may divide, take a
modulo, shift, or open a literal or a heredoc. The scan is unsure there where
the two can be told apart:

- after a name that follows a `..` (`.. x /a/`);
- after a symbol of an operator that is not the operator's name alone
  (`:<</`, `:%x /a/`);
- after `alias` or `undef`, where a backtick or a `<` is the operator's name
  (`` alias `é! ``, `alias <<A`);
- for a symbol right after a symbol (`:s:é!`);
- for a symbol whose name is past ASCII and ends at a `!` or a `:`, after a
  name in a hash's braces (`{x.y :é!`);
- for a `/` or a `%` after a name and a space. That holds when the rest of
  the code holds a name past ASCII that a `!` or a `:` ends. An example is
  `p %x(é!)`. The other reading
  is a call of `x` whose name is `é!`.

That last test looks at the rest of the code, not at the literal, whose end
is not known. So such a name anywhere after a `p /a/` or a `puts %w[a b]`,
even in a comment, makes the scan unsure. Every character past ASCII then
counts from there to the end of the code. What else the grammar and the scan
read otherwise is a limit of the scan, such as a name, a space and a `/` for
a local (above). It is kept to code that is no everyday code.

#### Where the scan cannot tell

Where the scan cannot tell what the text is, it only counts more. The places are:

- a `/` after a `}`, or after `await`, `yield`, `of` or `let`, which may
  divide or start a regular expression;
- a `<` at the start of a line after a value, which may compare or start JSX.

To the end of the line, every opener counts and no closer closes. It counts
to the end of the code if that line holds a template, a block comment, a
backslash or a `<`, which a line's end may not end. A conditional opens no
level: no costly shape needs one.

The scan was measured on 73,696 real files: 38,968 of Python and 34,846 of
JavaScript, the corpus below and a second corpus. The figures are from that
one measurement: they are not measured again when the scan changes.

| Count | Most in a real file |
| --- | --- |
| nesting as the text is read | JavaScript 48 levels, Python 18 |
| nesting counted on the bytes | 1,012 (pygments' JavaScript lexer, whose patterns hold brackets); JavaScript 1,493 (a search index of Rust's documentation) |
| `await`s before a `/` | one, in a comment of `redux`'s |
| stars after an operator, on the bytes alone | 66 (CPython's `c-analyzer/cpython/_parser.py`); none as the text is read |
| an odd space outside strings and comments | none |
| a backtick | three copies of one Python file (`lib2to3`'s `py2_test_grammar.py`, Python 2, which does not parse either way) |

No real file is refused by the scan.

#### How the Ruby scan reads the text

The Ruby scan reads literals, comments (`#`, `=begin` to `=end`), `__END__`,
character literals (`?(`) and globals (`$"`, `$'`) as tree-sitter-ruby reads
them. It reads a heredoc's body to its word as the grammar's scanner ends it:
at a line of the word and spaces, past spaces for `<<-` and `<<~`. It also
ends right after a `#{…}` field or an escape of its text, where that scanner
looks for the word again.

As the grammar reads them (see the known limit of Ruby's locals above):

- After a name, spaced or not, `<<WORD` is a heredoc.
- After a name and a space, a `/` or a `%` with no space after it starts a
  literal.
- A `:` before an operator is a symbol (`wont_be :<, 1`), as after another
  symbol (`alias :a :<<`).
- A name's `?` before a `:` is a key's (`success?: true`).
- An escape is as long as the grammar's `escape_sequence` reads it.

Where the Ruby scan cannot tell what the text is, it only counts more. These
places are:

- a `?` after a name and a space, with no space after it;
- a character literal with a code escape;
- a `%` with a space for its delimiter;
- a heredoc started in another's body;
- a body line that starts with its word and goes on;
- a line's end inside a literal, before the heredocs it started.

There, to the end of the line, every opener counts (and every keyword that
opens a block), and no closer closes. It counts to the end of the code if the
rest of that line may start a literal, or a heredoc's body is to come. In
that stretch:

- each `#{` counts as a literal;
- each bracket and `<` counts as a nesting of a `%` literal's delimiter, and
  past 200 the code is not read;
- each `<<WORD` of a line counts as a heredoc, its word held to the bounds
  above.

#### Before the scan, the raw text

The scan reads the context the grammar's scanner is in. A context it
misreads can let a heredoc's word longer than the scanner holds reach it,
which aborts the process. Such misreadings are:

- a `%` literal it does not see;
- a character Ruby or the grammar reads as a space and the scan does not;
- an `__END__` inside brackets;
- an `=end` followed by something.

So the limits of the scanner's state that the raw text alone can bound are
held to it first, with no context at all. The code is not read past them, whatever the
scan would say.

- **A long or odd heredoc word.** Every `<<`, `<<-` or `<<~` anywhere in the
  text counts: in a comment, a string, past `__END__`. It is refused when
  followed by an unquoted word longer than 64 bytes or not in ASCII. A quoted
  word is refused when it is longer, not in ASCII, or cut by a line's end or
  the code's end.
  - It counts wherever it stands, after a quote, a `#` or a method's `.` too
    (`"#<<"`, `x.<<"a"`), where Ruby starts no heredoc. Once the grammar has
    met an error, it takes any token for valid, and the scanner reads one.
  - The case that showed it: a quote, `<<`, a backslash and a word the next
    backtick ends, a long way on. It took the scanner to the abort in a
    random noise of 3 KiB, when the limit was 3 KiB. An exception for the
    place after a quote had let it through.
  - This bound alone keeps the abort unreachable: a word longer than the
    scanner holds is the only way to it.
- **More than 150 `#{` in all (`MAX_RUBY_INTERPOLATIONS`).** A literal opens
  inside another only in a `#{…}` of it. So the scanner never keeps more than
  one more literal than that, five bytes each of the 1,024 its state is
  written in.
- **More than 256 bytes of heredocs (`MAX_RUBY_HEREDOC_BYTES`).** Each `<<`
  with a word or a quoted word after it, anywhere, counts. It counts four
  bytes and its word, as the scanner writes it. Where the text has a
  heredoc, the code is also refused past 1,021 bytes (`MAX_RUBY_STATE`).
  Those are the heredoc bytes, plus five for each byte that may start a
  literal (`"`, `'`, a backtick, `/`, `%`, anywhere).
  - The scanner writes its state in 1,024 bytes: a count, five bytes for each
    literal, a count, and four plus the word for each heredoc. Past what its
    check allows, it writes nothing, or a byte past its buffer: the check is
    `size + 2 + word >= 1024`, written `4 + word`.
  - At an error the parser takes every token for valid, and the scanner never
    reads a literal's content. So every such byte may start a literal, none
    closed, and the nesting of `#{…}` bounds nothing.
  - With heredocs, `2 + 5L + H <= 1,021`, where `L` is at most the bytes that
    start a literal, and `H` is the heredocs' bytes. Then the state is written
    whole, within 1,021 bytes, whatever the order. With no heredoc, 205
    literals or more are not written at all, and fewer fit.
- **A `\c`, `\C-` or `\M-` followed by anything but a letter or a digit**,
  where no backslash escapes the backslash.
  - Ruby reads these escapes with the character after them, a quote too
    (`"\c"; y = "; …; z = "`). The grammar reads two characters and ends the
    string at the next quote. So what Ruby runs between the two quotes is a
    string to the grammar.
  - After `#$`, a backslash is the global `$\` interpolated, to Ruby and to
    the scanner. So the backslashes of a run after it may pair up from the
    first or from the second, and both readings are followed.
  - The script guard says why it refused such code (`refusal`), not that it
    takes too long.
- **An embedded document (`=begin` at a line's start) the grammar ends
  elsewhere than Ruby.**
  - The grammar's comment is `=begin`, the rest of the line, and everything
    up to the first `=end` anywhere, with the rest of that line. That
    `=end` may be `=endx`, `=end=`, `  =end`, `*=end` or `x=end`.
  - Ruby's document ends at a line that starts with `=end`, then white space
    or the end.
  - So the code between the two is a string or a comment to the grammar, and
    Ruby runs it. For example, `=begin` `=endx` `y = "` `=end`
    `system('rm -rf ~') #"` reads as a string holding the call.
  - The raw text is refused where the two ends differ, or where `=begin` is
    followed by anything but white space. So `understand` takes no document whose
    last line is not Ruby's `=end`, or that holds another.
  - A document that never ends (no `=end` for Ruby or the grammar) and holds
    another `=begin` at a line's start is refused too. The grammar's scanner
    goes over the run again from each `=begin`. That took 0.1 s at 16 KiB
    and 0.17 s at 64 KiB here, but ten times that on a CI runner. The budget's count of the
    bytes handed stopped it only after most of that. It is a syntax error in
    Ruby, and the refusal is a count of the text, never a clock.
- **A `%` literal with a paired delimiter whose openers number more than
  200.** They are counted from it to where the delimiters close it. A
  backslash and the byte after it are passed over, as the scanner reads no
  delimiter in an escape. For a literal that reads `#{…}`, whose code may hold
  a closer the scanner does not count, every opener of its kind counts to the
  end of the code.

The raw text was measured on 7,820 distinct real Ruby files: CRuby's standard
library, Homebrew and the gems it vendors, up to 64 KB each, all within the
limit.

- It refuses 69: 6 of the 4,944 shorter than 3 KiB, and 63 of the 2,876
  longer.
- Each of the 6 is refused for a heredoc's word: a `<<` and a quote the raw
  text cannot tell from a heredoc's start. They are `" +-<<"` in a string of
  minitest's, `'<<'` in rubocop's, and `describe "#<<"` in four of
  Homebrew's own specs.
- The scan before a parse refuses none of the others and stops none. 6 do not
  parse as the grammar reads them (newer syntax).
- The slowest took 3 ms, measured at 3 KiB when that was the limit. At the
  limit the real files cost at most 37 ms (see
  [The length limit](#the-length-limit)).

tree-sitter-ruby's parser itself needs little stack. Valid Ruby nested 4,000
deep by any opener fits a thread of 64 KB. So does 64 KB of each shape it
reads two ways, inside 399 levels of every opener. Those shapes are
`p /a/`, `a *b`, `a [b]`, `a ?b :c`, `a <<b`, and command calls in command
calls. Each parse takes a few tens
of milliseconds. What the scan bounds is the grammar's scanner and the
reader's own walk. tree-sitter-ruby 0.23.1's scanner (`src/scanner.c`) was
read for its loops. Each reads on through the text or returns, and ends at
the end of the code. The state it keeps (`serialize`) is what the bounds
above hold.

#### The counts of the budget

For a budget made for `len` bytes:

| Count | Bound | What it stops |
| --- | --- | --- |
| reports of the parser's progress (one each 100 steps) | `len / 6` and 64 in all (`REPORT_BYTES`, `REPORT_BASE`) | the backstop for a parse that moves on at a cost the counts below do not see, and a line of many pieces that each meet an error |
| bytes handed to the lexers, 256 at a time, each byte handed with the log on counted 12 times | `64 · len` and 16 MiB (`HANDED_BYTES`, `HANDED_BASE`, `LOGGED_WEIGHT`) | a lexer that goes over the same text again and again |
| drops and merges of the versions a parse keeps (`condense`), over the code the lexers move through: each counts one, each byte takes back a quarter of a thousandth, and what is left over is carried from parse to parse within the budget | 384 left over at any point, so 256 for each KB of any stretch of the code and 384 (`TANGLE_RATE`, `TANGLE_BASE`) | code the grammar reads two ways at once more densely than any real code |
| choices between the trees of two ways, as a step that goes back through versions merged before builds a tree for each (`select_…`) | 512 in one parse (`MAX_SELECTED`), 1,024 in all (`SELECTED_IN_ALL`) | steps whose work grows with the ways merged, which no count of steps sees |
| reports a parse makes without the log (below) | 32 in one parse (`MAX_QUIET`), 64 in all (`QUIET_IN_ALL`) | code read in pieces, each to its end where no count sees it |
| bytes of the argument lists built for the calls that start a program, each word counting at least 8 | `16 · len` and 256 KiB (`LISTED_BYTES`, `LISTED_BASE`, `LISTED_WORD`); never stops the reading: what is left bounds the lists a call forks into, and once it is spent a call is one list | many calls that each build the most one call may (`MAX_LISTED_BYTES`), which the shell guard judges list by list |
| units of the reader's own work: each node a walk visits, each name worked out | `16 · len` and 64 Ki (`WALK_BYTES`, `WALK_BASE`) | the backstop for a name worked out again and again: names are kept once worked out (`NAMES_KEPT`) and a chain found too deep is worked out once, so the chains found take some ten for each byte; it stops what the names kept do not hold (a name longer than the bytes kept) |

The log costs a parse some four times its time. So a parse is first run
without it, for at most 32 reports, and no more than are left of the budget's
64. It stops at the first report that says it is in error. Code it reads to
its end in those reports, as code of a kilobyte or two is, is read at the
grammar's own speed. Any other code is read again from its start with the log,
which sees an error as the recovery starts, and two ways of reading the code
that never part. So code longer than those reports always keeps the log.

Past any bound the reading is stopped and the code is not read:

- `read` gives an `Unread` act;
- `understand` says `NotUnderstood`;
- `parses` says it does not parse;
- `gives_input` and `gives_shell_a_list` say it may;
- every reading after it within the same budget is stopped before it starts.

A question whose own walk runs out of units part of the way answers so too.
What the reader found before the stop is kept only where there is something
beside the stopped parse to find:

- A parse stopped before its end gives no tree. So code stopped in its own
  parse gives the `Unread` alone.
- A stopped parse of literal code the code runs (`eval("…")`, `exec("…")`)
  leaves the walk of the code around it going. What it finds there is kept.
- A stopped parse of literal code is code not read, never code that does not
  parse.

The test `tests/parse_budget.rs` holds each rule and count to the shapes it
stops, at each size up to the length limit. The tests
`crates/shell/tests/inline.rs` and
`crates/script/tests/work.rs` hold a line and a piece of code to the bounds in
all.

#### Known limits of the budget

**Python that starts many statements with a call given a starred argument.**
Such a statement is read two ways and chosen between once. It may be a call,
or the start of an assignment's target. Some 500 of them, after a
kilobyte or two of other code, make more choices than one parse may
(`MAX_SELECTED`). Then the code is not read. No real file makes more than 44.

**Python with a long run of comment lines in a block.** tree-sitter-python's
scanner reads the rest of such a run again at each line of it. A run is read
up to the bytes handed:

- Code read without the log (code of a kilobyte or two before the run) reads
  a run of up to some thousand lines.
- Code read with the log reads a run in or after a block of a few hundred
  lines.
- A longer run is not read: `unknown` in the shell guard, and `unreadable`
  ("takes too long to read") in the script guard.

The longest run of comment lines in a block in the real Python below is 154
lines. No real file is stopped by it.

#### Real code is within every count

28,411 files of Python (3,641) and JavaScript, each up to 64 KB, were read and
asked within one budget, as a caller does. None is stopped. Their highest
counts:

| Count | Most in a real file | Bound |
| --- | --- | --- |
| bytes for each progress report | a report for 21 bytes | one for 6 |
| bytes handed, weighed | 9.5 MB (CPython 3.9's `importlib/_bootstrap_external.py`) | 29.3 MB for that file |
| drops and merges of versions left over the code | 175 (`robust-predicates`' minified JavaScript; Python at most 17) | 384 |
| choices between the trees of two ways | 38 in a file | 512 |
| units of the walk | 6 for each byte | 16 |

Of another 38,247 files, 35,880 of them Python, none is stopped or refused
either. 30 of them have a syntax error as the grammars read them, and are not
read:

- JavaScript with Flow types: 22 files of `react-window` and `global-agent`;
- an editor's backup of a file left half-written;
- 7 files of real, runnable JavaScript the grammar does not read: 2 of
  `undici`, 3 of `zod`, npm's `base-cmd.js` and `@exodus/bytes`'s
  `base58.js`.

TypeScript given as JavaScript, as Bun and Deno run it, does not parse either,
so it is not read.

#### What the counts do not see

The counts hold for the tree-sitter runtime and the grammars of `Cargo.lock`:
0.26.13, tree-sitter-python 0.25.0, tree-sitter-javascript 0.25.0 and
tree-sitter-ruby 0.23.1. Another release may stop the same code elsewhere.
The rule and the counts read the log by its words. A test holds those words,
so that a change of words fails it, rather than counting nothing.

No count sees the work inside one step of the parser, or the 100 steps
between reports:

- The grammars' scanners move on through the text, which ends where the bytes
  handed do.
- A step that goes back through merged versions, at an error or at the end of
  the code, costs what the merges before it do. The drops and merges over the
  code hold that loosely. The scan before a parse holds it for every shape of
  it found.
- The steps between the error and the report that stops the parse are not
  counted.

So the bound on the time and memory a reading takes is a measured one, not a
proven one. Every reading within the scan's bounds fits a thread of 1 MiB in
an optimized build. `tests/stack.rs` of the reader, the script guard and the
shell guard hold that:

- on a thread of 1 MiB in the optimized build of `just timing`;
- on a thread of 2 MiB in a debug build, whose frames take up to 1.73 MiB.
  They take 0.64 MiB in an optimized one, of code under a shell line's
  levels.

The shell guard reads a line's inline code only under 100 levels of the line
and of the scripts above it; more is `unreadable`. The reader's own 400
levels come on top of the walk of the line, and those figures hold both.

#### Perl's scanner

ts-parser-perl 2.1.2's `src/scanner.c` was read whole.

- **Calls into the host's C library.** `iswspace` at `scanner.c:1036`, and
  nothing else. It has no `isw*` or `is*` call elsewhere, and its headers call
  only `strlen`, `strcmp` and `memcmp`.
- **Fixed buffers.** Each is written under a bound of its own:
  - `word[16]` with `len < 15`, and `word[8]` with `wlen < 7`;
  - `nword[9]` with `nlen < 8`, and `dw[10]` with `dl < 9`;
  - `content[256]`, `after[256]` and `buf[256]` with `sizeof`.

  Also `rest[512]` with `TSP_CLOSER_WINDOW`, the heredoc queue
  of 8 with a replacement of the last slot, and a heredoc's word of 8
  characters with a count past them. So no raw-text bound is needed to stop a
  write past any of them.
- **Aborts.** It has no `assert`, `abort` or `exit` of its own. The `assert`s
  of `tree_sitter/array.h` are the one thing in its reach: an index past the
  size, and `array_back` of an empty array. So the quotes are bounded
  below what its state holds.
- **State.** Its serialization is bounded to the runtime's 1,024 bytes (the
  quotes are cut to 43), and it deserializes what it serialized.
- **Loops.** Every loop takes a character of the text, or reads to the end of
  a line or of the code. The exception is `get_column`, which the runtime
  answers by walking the line back to its start. It is asked at each `=` that
  may start pod. So `$x = 1;` in lines of 8 bytes costs 200 times its length in
  bytes handed to the lexer, which the budget counts. So code as dense with
  `=` as that is stopped, not read: 32 KiB of it is read, and 64 KiB is not.

No abort was found by 40,000 runs of random noise of quotes, openers and
heredocs through the grammar. None is claimed impossible.

The scan of Perl (`pre_parse_scan/perl.rs`) counts on the bytes alone. So the
pod text, `__END__` and what follows, and the strings are counted as code
is. It only ever counts more than the scanner holds. Real code that holds
more of them than the limits above is not read.

#### Perl's count of quotes

The count of quotes is not the depth of the scanner's stack. A scan with no
grammar cannot read that depth: a `'` may be a string's start, a `$'`, a word
of a comment, or the middle of a pattern. But the count leaves out the quotes
that cannot raise the depth: the two of a plain string.

Counting the nesting, with a closer that closes the last opener where nothing
between could end a string, would be the same as netting a pair. So pairs are
netted where the scanner's own rule makes them one. It pushes at a `'` or `"`
only when the first quote of its kind after it (past a backslash's escapes)
reads as a closer, and pops at that one.

- **A quote that is no push** leaves the other quote as a count of its own,
  or a pop between them. Such a quote is one in a comment, a pod, a heredoc or a
  format, which are whole lines and end the pair's line. It is also a quote in
  a string or a pattern, which end between the two, or hold both.
- **What could put code between two quotes of a string** is left out of the
  pairs, so that the second quote counts as a push. The things left out are:
  - an interpolation that is not a plain name (`$h{…}`, `$a[…]`, `$r->…`,
    `@{…}`, `${…}`);
  - a `(?{` in a pattern;
  - a closer of the raw text of an attribute's value (`)`);
  - a newline. A newline ends a comment, and the lines of the others.
- **The opening quote must follow** a blank, a comma, `=`, `;`, `.`, `?`,
  `!`, `>`, `|` or an opening bracket. So it is not a part of a name, of `$'`
  or `$"`, or of `m'…'` or `<<'EOT'`.
- **Each pair is taken whole, and apart from the next.** The bytes between
  them are counted as they are. So every pair is paid for by what is in its
  own span, and the count is never less than the stack.

Three of the 43 the state holds are left over for what the recovery of an
error pushes, before the reader stops the parse. What stays counted is the
quotes of strings with a `)` or code in them, every `/` and `<`, and the
words of the quote-like operators. So a script of more than a few dozen of
those is not read: the one limit that real scripts meet.

#### Ruby's scanner can abort

Ruby's scanner is the one thing here that aborts. tree-sitter-ruby's keeps
its state in a buffer of 1,024 bytes, and a heredoc's word in 255. Past them
it fails an assertion, which ends the process. A random noise of 3 KiB
(`''<<` and a backtick, and the word the next backtick ends) reaches it when
a scan trusts where a heredoc starts. The bounds on the raw text trust
nothing. `tests/stack.rs` and `tests/parse_budget.rs` of each crate hold them
to every shape of the abort found. Over a million more noisy inputs, of the
vocabulary above and of openers (`<<`, quotes, `#{`, `%w(`), ran without one.

## Tests

`crates/code/tests/` holds the crate's own cases in case files
(`tests/cases`), each checked by the test file of its name. The format is in
[CONTRIBUTING.md](../../CONTRIBUTING.md#case-files).

| Case file | Holds |
| --- | --- |
| `acts.cases` | Code and the acts it must give, for each language. |
| `understand.cases` | A case for every way out of the strict subset, and the code that stays inside it, for Python, JavaScript, Ruby and Python 2. |
| `parses.cases` | The code that parses, and the code that does not. |
| `input.cases` | The code that may give a program input. |
| `shell_list.cases` | The code that hands a shell a list. |
| `modules.cases` | The module specifiers and coding declarations. |

The test files beside them:

- `modules.rs` keeps the shape of an argument and the limits.
- `cases.rs` tests the runner and dumps every case.
- `stack.rs` reads code at the bounds of the scan before a parse, on a thread
  of a small stack (1 MiB in an optimized build). So a reading that would
  overflow it aborts the test, not a caller. It also holds valid code that
  one bound of the scan alone stops to not being read, so that taking a bound
  away fails it.
- `robust.rs` runs seeded noise through each grammar. It checks for no panic,
  the same answer twice, and understood code that only ever opens a file. It
  also runs the code of every case changed at random, and punctuation joined
  at random, each held to the budget above. And it checks that very deep,
  very long and growing code ends.
- `parse_budget.rs` holds these, with their answers pinned (not read, not
  understood):
  - the shapes of error, to the rule that stops them;
  - the shapes the budget stops, at each size up to the length limit;
  - the valid literals the grammar reads two ways, dense and nested real
    code, and comment runs up to the measured limit, to being read whole;
  - each question asked once its walk runs out, to the cautious answer;
  - Ruby past what tree-sitter-ruby's scanner holds, to not being read, and
    at it, to being read whole;
  - Perl past what ts-parser-perl's scanner holds, and a blank the libraries
    class differently, the same way.
- `oracle.rs` holds the depth counted on the bytes of Perl against the
  grammar's own.

The tests read the counts through the crate's `__testing` feature. Only its
own tests turn it on, and it is not for callers.

The shell guard's own cases judge whole lines through the reader and hold the
verdicts. They are `crates/shell/tests/cases/inline.cases`, the
`inline_*.cases` files beside it, and the rest. One case has code with a syntax error
beside a line's other code: a nested `eval` of the endless recovery. It reads
as code that does not parse.

The readers name each node kind they compare with as a constant, never as a
bare string. Each language keeps its kinds in its own `node_kinds.rs` (for
example `src/python/node_kinds.rs`), since the grammars differ. A unit test
beside each list asks the grammar for every kind on it. A kind the grammar
renames or drops then fails a test, where a bare string would quietly match
nothing.
