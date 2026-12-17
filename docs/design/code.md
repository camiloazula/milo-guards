# Code

`milo-guards-code` reads code of another language and says what it is
certain to do. It holds the readers of Python, JavaScript (Node, Bun and
Deno), Ruby and Perl that the shell guard uses for `python3 -c`, `node -e`, `ruby
-e`, `perl -e` and a here-document fed to an interpreter, as a crate of its own: the
script guard
([Script](script.md)) judges with it the code a tool runs directly, with no
shell line around it, and a guard of the files an agent writes could judge a
`.py` or `.js` file the same way.

It is a reader, not a guard. It judges nothing: it has no `Rule`, no
`Assessment`, no `Paths`. A caller turns what it finds into what it already
judges (the shell guard turns a delete into `rm -rf PATH`) and decides what
to do with that. So it keeps four of the five promises of
[the contract](architecture.md#the-contract) as they are written, and the
fifth, *what cannot be read is risky*, as *what cannot be read is not
understood*.

## The API

Two functions take a `Language` (`Python`, `JavaScript`, `Ruby` or `Perl`)
and the text of the code. Ruby is read behind the crate's `ruby` feature, on by
default, and its grammar is built only with it: without it, `Language::Ruby`
is still there (a caller's `match` does not change with a feature) and no
Ruby code is read: `read` gives an `Unread` alone, `understand` says
`NotUnderstood`, `parses` says no, and `gives_input` and
`gives_shell_a_list` say it may. Perl is behind the `perl` feature the same
way, on by default, with ts-parser-perl 2.1 (the maintained grammar of the
tree-sitter-perl organisation; the older `tree-sitter-perl` crate is not used:
its scanner writes a heredoc's word into a buffer of 1,000 bytes with no
bound and calls the host's `isw*` functions throughout). Perl is read
for its acts (see "What the reader finds") and understood only in a small
subset (see "Perl is held to a smaller subset"): `parses` says whether the
grammar read it with no error (the grammar's recovery closes a parenthesis
left open at the end of the code with a token of its own that holds no text,
and a string with an `unterminated_quote`; both are taken as an error here, so
`print (` does not parse). The shell hands it `perl -e` and `perl -E` (and
their bundles) and Perl read from the input. PHP and Lua are later work, a
language at a time, each with what `read` finds, the strict subset
`understand` accepts, a scan of its own before the parse and a feature of
its own.

- `read(language, code)` gives a `Reading`: the `acts` the code makes, in the
  order it makes them, and `deep`, whether the code nests too deeply to read
  in full. An `Act` is what the code is certain to do (a delete, a write, a
  read, a move, a program started, an environment changed) with the paths it
  names, as an `Arg`: `Known` (the code gives the value), `Unknown` (only known
  when the code runs; its source is kept) or `Below` (a path that starts as the
  code says and ends in something only known when it runs, so the folder is
  known: `'/home/me/.ssh/id_' + name`). What the reader cannot follow is an
  `Act::Unread` and never left out. What it finds is kept wherever the code
  comes from and however it is written; code with a syntax error is not read
  through the error, and gives an `Unread` alone (the interpreter raises
  before it runs a thing).
- `understand(language, code)` gives an `Understanding`: `Understood` when the
  code is nothing but a few plain statements the reader reads in full (the
  [strict subset](#the-strict-subset)), `NotUnderstood` when anything is
  outside it. That nothing was found in code is only safe to take as "does
  nothing" when it is understood.

The two are asked apart on purpose. A caller keeps every act for code it does
not understand (a delete in a function is still a delete), and says "unknown"
for it only when it found none. `Understood { imports }` also says whether the
code may load a module: all Python code does, with or without an `import`,
and it looks in the folder the code runs in first (an uncaught exception
imports `traceback`, the `idna` codec imports `stringprep`). A caller
understands Python code only where that folder is its own. An `import` is
understood only for a module built into the interpreter binary, which no file
in that folder can stand in for: `import json` is not understood, since it
runs `./json.py` when there is one. Understood JavaScript has no import at
all, and nor has understood Ruby: Ruby looks in no folder of the code's own
for what it loads by itself (its `$LOAD_PATH` holds no `.`, and RubyGems
and the gems it starts with load from where they are installed), so a
caller that keeps the options and the variables that add one (`-I`, `-r`,
`RUBYOPT`, `RUBYLIB`) apart reads it from anywhere. Understood Perl has no
`use` and no import either, and says `imports: false`; but perls before 5.26
have `.` in `@INC`, and `-E` loads `feature.pm`, so the shell reads it whole
only where the folder is the workspace's, as it does for `JRuby`.

Six more functions are for what a caller meets next to the code:

- `parses(language, code)`: whether the code parses whole, its grammar reading
  it with no error, as `read` reads it. Code that does not parse is not read
  (`read` gives an `Unread` alone); a caller asks this to tell such code from
  code it parses but does not follow, as the script guard does to call it
  `unreadable`. Python's grammar reads an empty block
  (`if 1:`) with no error, which Python refuses: it parses, and is not
  understood. Code the reader stops on (see [Limits](#limits)) does not
  parse.
- `gives_input(language, code)`: whether the code may give a program it starts
  something to read on its input, which `read` does not give with the
  program: in Python a keyword argument `input` or `stdin`, or a `communicate`
  or `stdin` member; in JavaScript an option `input`, `stdin` or `stdio`, or
  a `stdin` member, a `popen` given more than its command (`os.popen('sh',
  'w')`), a `['stdin']` subscript, and a `stdin` taken apart (`const { stdin:
  s } = spawn(…)`). It is read loosely, by name, on any call, and code that
  does not parse may, as may code the reader stops on: the script guard asks
  it of code that starts a program.
- `gives_shell_a_list(language, code)`: whether code may hand a shell a list
  of words. It answers "may". In Python, a call whose first argument (or
  `args=`) is a list or a tuple and that is given `shell=` with anything but
  `False`, or arguments that may carry it (`**kw`, `*rest`, positional
  arguments past the list); in JavaScript, a call given an array of words and
  options that are not an object written out without a spread (a name, a
  call, `{ ...o }`), or any call with a spread among its arguments. On POSIX
  the shell runs the first word as the line and the rest as its arguments,
  which `read` gives as the script; on Windows the words are joined into the
  line, which no act gives. An object written out with `shell: true` is read
  where the call is: its words are joined into the script `read` gives. Code
  that does not parse may, as may code the reader stops on.

- `declares_other_encoding(code)`: Python code given as bytes (a
  here-document, the bytes literal of `exec`) honours a coding declaration in
  its first two lines that decodes it to other text than the reader sees. Such
  code is not read. UTF-8, and the ASCII-compatible encodings for a text that
  is all ASCII, read the same. It is asked only of code Python reads as
  bytes: the string given to `-c` is text, which Python compiles with the
  coding declaration ignored, so there it is a comment and `read` and
  `understand` take the code as it is written; a caller that hands them such
  code does not ask.
- `is_foreign_module(specifier)` and `is_data_url(specifier)`: whether a
  module a `--import` option or an `import` names is loaded from outside the
  workspace (the network, a registry that downloads it, an absolute path, one
  in the home directory, a `file:` URL, one that goes up from where the code
  runs), or is a `data:` URL, whose code runs where it is written. As the URL
  parser reads it, leading control characters and spaces and any tab or
  newline are dropped and the scheme has no case. A relative `./x.js` and an
  installed package (`fs`, `node:fs`) are not foreign.

The limits a caller holds code to are constants: `MAX_LEN` (64 KiB, the
longest code the reader reads, a limit set by measurement: see
[The length limit](#the-length-limit)), `MAX_DEPTH` (8, how deep code may run
code, `exec("…")` inside `exec("…")`) and `MAX_TREE_DEPTH` (400, how deep a
parse tree is walked). `read` and `understand` refuse longer code
themselves, and a caller may refuse it first.

The work the reader may do for code is a `Budget` (see [Limits](#limits)):
`Budget::new(len)` for code or a line of `len` bytes, with `read`,
`understand`, `understand_python2`, `parses`, `gives_input` and
`gives_shell_a_list` asked through it, every reading drawing from the one
budget, and `is_spent` saying whether a reading within it was stopped. The
functions above each make one for the code they are given.

## What the reader finds

Whatever the code comes from, the reader finds these, with calls found by
their name once what `import`, `require` and destructuring bound is put back
(`from os import remove as rm`, `const { rm } = require('fs')`, `o = os`,
`getattr(os, 'remove')`):

| Does | Python | JavaScript (Node, Bun, Deno) |
| --- | --- | --- |
| Deletes (`Remove`) | `os.remove`, `unlink`, `rmdir`, `removedirs`, `shutil.rmtree`, `Path.unlink`, `Path.rmdir` | `fs.rmSync`, `rm`, `unlinkSync`, `unlink`, `rmdirSync`, `fs.promises.rm`, `Deno.remove`, `Bun.file(…).delete()`, `rimraf` |
| Writes (`Write`) | `open(path, mode)` with a mode that writes (`w`, `a`, `x`, `+`, or one only known when it runs), `Path.write_text`, `write_bytes`, `touch`, `mkdir`, `os.makedirs`, `shutil.copy*` (the destination), `extractall`, `urlretrieve` | `fs.writeFileSync`, `appendFileSync`, `createWriteStream`, `mkdirSync`, `openSync` with writing flags, `copyFileSync` (the destination), their async and `promises` forms, `Deno.writeTextFile`, `Bun.write` |
| Moves (`Move`) | `shutil.move`, `os.rename`, `os.replace`, `Path.rename` | `fs.renameSync`, `fs.promises.rename`, `Deno.rename` |
| Links, permissions (`Link`, `Chmod`, `Chown`) | `os.symlink`, `os.link`, `os.chmod`, `os.chown`, `shutil.copymode` | `fs.symlinkSync`, `chmodSync`, `chownSync`, `Deno.chmod` |
| Runs (`Script`, `Program`) | `os.system`, `os.popen`, `subprocess.run`/`call`/`Popen`/`check_call`/`check_output` | `child_process.exec`/`execSync`/`spawn`/`spawnSync`/`execFile`, `Deno.Command`, `Bun.spawn`, `execa`, `cross-spawn` |
| Kills (a `Program`, `kill -- PID`) | `os.kill`, `os.killpg` | `process.kill`, `Deno.kill` |
| Reads (`Read`, `ReadTree`) | `open(path)` with a mode that reads, `Path.read_text`, `read_bytes`, the source of `shutil.copy*`, `tarfile`, `fileinput`, `linecache`, `ConfigParser.read`, `netrc` | `fs.readFileSync`, `readFile`, `createReadStream`, `openSync` with reading flags, `Deno.readTextFile`, `Bun.file` |

A literal command string is a `Script`, to be read in the grammar of the shell
that runs it; a literal argument list (`subprocess.run(['rm', '-rf', '~'])`)
is a `Program`, `shell=True` or `{ shell: true }` making it a `Script`; `cwd`
wraps what the call does in an `In` of that directory. `exec("…")` of a
literal is a `Code` of its own language, read at any depth to the same limit.
A `chdir` is a `Chdir`, and the paths after it are read from there.

A path is a literal string, `os.path.expanduser('~…')`, `Path.home()`,
`os.environ['HOME']`, `process.env.HOME`, `os.homedir()`, `os.path.join`,
`path.join`, `Path(…) / …`, string `+`, f-strings and template literals made
only of those, or, for a read, a name the code sets to one (every string a name
is set to anywhere is read). Anything else is an `Unknown` path, and a read of
a path that starts as the code says is a `Below` of its folder. A `Path` is
text: the reader never asks the disk, and `~` is the home directory wherever it
comes, as a caller that reads a shell word has it.

A call that starts a program after the code writes to its own environment
(`os.environ[…] =`, `os.putenv`, `process.env.X =`) is a `Started` act: the
program may be given a variable that loads code (`PYTHONPATH`, `NODE_OPTIONS`,
`LD_PRELOAD`, the families `LD_*`, `DYLD_*`, `PYTHON*`, `NODE_*`, `GIT_*`). The
write itself is an `Environment`.

**What the reader itself does not follow**, and says as an `Unread` act (or
`Opaque`, `Downloaded`, `Loads`): code that does not parse; `eval`, `exec`,
`compile`, `Function` and `vm.*` of anything but a literal string; a library
call that runs the code it is given or loads code (`timeit`, `cProfile.run`,
`pickle`, `pdb`, `importlib`); `__import__`, `getattr`, `import()` and
`require` of a computed name; an assignment to a member of a module, of a
builtin class or of `process`, `Deno` or `Bun`; an alias of a call it cannot
follow (`r = os.remove`, `map(fs.unlinkSync, files)`); a module handed on as a
value; a process id only known when it runs (it may be every process); a call
it has no row for that is given a path (an `Opaque`); and code loaded from
outside the workspace: a module from the network (`Downloaded`), a file outside
it, an absolute path, a `file:` URL, `../x.js` or a `data:` URL (`Loads`), a
`sys.path` entry outside it. A name bound by nested code, and a name written
with an escape or not in ASCII, is a name the reader does not follow.

**Ruby.** A call is found by its receiver, a constant as written
(`FileUtils::Verbose` is `FileUtils`; `Kernel.` and `self.` are none), and
its name; with `include FileUtils`, `FileUtils`'s calls by their names alone.

| Does | Ruby |
| --- | --- |
| Deletes (`Remove`) | `File.delete`, `File.unlink` (each path), `FileUtils.rm`, `rm_f`, `rm_r`, `rm_rf`, `rmtree`, `remove`, `remove_dir`, `remove_entry`, `remove_entry_secure`, `remove_file`, `rmdir`, `safe_unlink` (a path or a list), `Dir.rmdir`, `delete`, `unlink`, a `Pathname`'s `delete`, `unlink`, `rmtree`, `rmdir` |
| Writes (`Write`) | `File.write`, `binwrite`, `IO.write`, `binwrite`, `File.open` and `File.new` and `Kernel#open` with a mode that writes (`w`, `a`, `+`, `mode:`, or one only known when it runs, `File::WRONLY`), `File.truncate`, `mkfifo`, `FileUtils.touch`, `mkdir`, `mkdir_p`, `makedirs`, `mkpath`, `Dir.mkdir`, the destination of `FileUtils.cp`, `copy`, `cp_r`, `copy_file`, `copy_entry`, `install`, `cp_lr` and `IO.copy_stream`, a `Pathname`'s `write`, `mkdir`, `mkpath`; a file a program's output is redirected to (`system(…, out: 'f')`) |
| Moves, links, permissions | `File.rename`, `FileUtils.mv`, `move`; `File.symlink`, `link`, `FileUtils.ln`, `ln_s`, `ln_sf`, `ln_sr`, `symlink`, `link`; `File.chmod`, `lchmod`, `FileUtils.chmod`, `chmod_R`; `File.chown`, `lchown`, `FileUtils.chown`, `chown_R`; a `Pathname`'s `rename`, `make_symlink`, `chmod`, `chown` |
| Runs (`Script`, `Program`) | `system`, `exec`, `spawn` (also of `Kernel` and `Process`), `` `…` `` and `%x(…)`, `IO.popen`, `Open3.capture2`, `capture2e`, `capture3`, `popen2`, `popen2e`, `popen3` and each command of `Open3.pipeline`, `pipeline_r`, `pipeline_w`, `pipeline_rw`, `pipeline_start`, `PTY.spawn`; `Kernel#open`, `URI.open` and `IO.read`, `readlines`, `foreach`, `write` of a path that starts with `\|` |
| Kills | `Process.kill(SIGNAL, PID…)`, each process id |
| Reads (`Read`, `ReadTree`) | `File.read`, `binread`, `readlines`, `foreach`, `IO.read` and the same, `File.open` and `File.new` and `Kernel#open` with a mode that reads, the source of the copies (`cp_r`, `copy_entry` and `cp_lr` a `ReadTree`), a `Pathname`'s `read`, `binread`, `readlines`, `each_line`; a file a program's input is redirected from (`in: 'f'`) |

One string to `system`, `exec`, `spawn`, `IO.popen` and `Open3` is a
`Script`, a line a shell reads; more, or an array, are a `Program` and its
arguments (the first of them `[program, argv0]`), and an environment hash
first makes it a program `Started` with one; `chdir:` wraps it in an `In`,
and a redirect (`out:`, `err:`, `in:`, `2 =>`, `[:out, :err] =>`) is a
write or a read of its file. `IO.popen('-')` forks the interpreter itself,
and runs nothing else. A write to `ENV` (`ENV['X'] =`, `ENV.store`,
`update`, `delete`, `clear` and the rest of its writing methods) is an
`Environment`. `eval`, `instance_eval`, `class_eval` and `module_eval` of a
literal string are a `Code` of Ruby, read again as Python's `exec` is; of
anything the code fetches from the network (`Net::HTTP`, `URI`, `OpenURI`,
the HTTP clients, a URL of `http:`, `https:` or `ftp:`, or a name set to
one) a `Downloaded`, the guards' `run_downloaded`; of anything else an
`Unread`. `require`, `require_relative`, `load` and `autoload` of anything
are an `Unread`, as are the calls that call or define a method by a name or
reach into an object (`send`, `__send__`, `public_send`, `method`,
`instance_method`, `define_method`, `const_get`, `instance_variable_get`,
`alias_method`, `remove_method`, …), any call of `ObjectSpace`, `Fiddle`,
`TracePoint`, `RubyVM` or anything under it
(`RubyVM::InstructionSequence.compile`), `YAML.unsafe_load`,
`Psych.unsafe_load_file`, `Marshal.load`, `alias` and `undef`, a write to
`$LOAD_PATH` (`$:`, `$-I`: an assignment, `<<`, and any call of it,
`unshift`, `push`, `concat`), `trap` with a string that is not one of its words (`IGNORE`, `DEFAULT`,
`EXIT`, …), and a call of a value (`x.()`). A path given to a call it has no
row for is an `Opaque` (`YAML.load_file('/home/me/.ssh/id_rsa')`), but for
the calls that only print and stop (`puts`, `p`, `warn`, `raise`, …) and
those of `File`, `Dir` and `Pathname` that only work a path out or ask what
is there (`join`, `basename`, `exist?`, `directory?`, `size`, …). A
`flags:` that is not only `RDONLY` (`File.open(p, flags: File::TRUNC)`)
makes an open a write. tree-sitter-ruby ends the code at any `__END__` that
starts a line's words; Ruby only at one alone on its line, at its start:
past any other (`__END__ x`, `  __END__`, `__END__\r`) the code after it is a
`Code` of Ruby, read again.

A Ruby path is a literal string (`'…'`, `"…"`, `%q(…)`, with the escapes
Ruby reads; a code escape, `\x41`, `\u{…}`, is the end of what is known),
`Dir.home`, `Dir.pwd`, `Dir.tmpdir`, `ENV['HOME']`, `ENV.fetch('HOME')`,
`File.join`, `File.expand_path` and `absolute_path` (with a folder),
`Pathname.new`, `Pathname()` and a `Pathname` joined (`/`, `+`, `join`, to
16 links), `+`, `#{…}` and `.to_s` made only of those, the elements of an
array or a `%w[…]`; anything else, a name the code sets among them, is a
path only known when it runs, and a read of one that starts as the code
says a `Below` of its folder.

**Perl.** A call is found by its name as written, bare or qualified
(`unlink`, `CORE::unlink`, `File::Path::rmtree`), with or without
parentheses, after the `&` of `&foo` is dropped.

| Does | Perl |
| --- | --- |
| Deletes (`Remove`) | `unlink` (each path; none is `$_`), `rmdir`, `File::Path`'s `rmtree` and `remove_tree` (a path, a list, an array written out; the numbers and the options hash after the first path are left out) |
| Writes (`Write`) | `open` with a mode that writes (`>`, `>>`, `+<`, `+>`, `+>>`; one only known when it runs, which is also an `Unread`), `sysopen` unless its flags are `O_RDONLY` alone, `mkdir`, `File::Path`'s `mkpath` and `make_path`, `truncate`, `utime`, the destination of `File::Copy`'s `copy`, `cp` and `syscopy` |
| Reads (`Read`) | `open` with `<` or none, `sysopen` with `O_RDONLY`, the source of `copy`; a name in a handle's place (`FH`, `\*STDIN`, `\$buffer`, a duplicate `>&`) is no file |
| Moves, links, permissions | `rename`, `File::Copy`'s `move` and `mv`; `link`, `symlink`; `chmod MODE, LIST` (an octal literal is the mode); `chown UID, GID, LIST`; `chdir` (none is the home directory) |
| Runs (`Script`, `Program`) | `system` and `exec` (one string is a `Script`, more a `Program`, a program in a block `system { $p } @a` a `Program` of a name only known when it runs), `` `…` ``, `qx`, `readpipe`, `open` of a pipe (`-\|`, `\|-` and a command; the two-argument `"cmd \|"` and `"\| cmd"`; `-` and `\|-` fork the interpreter and run nothing), `IPC::Open2::open2`, `IPC::Open3::open3` |
| Kills | `kill SIGNAL, PID…` (signal `0` is a check and no act) |
| Environment | a write to `%ENV`: `$ENV{X} =` (and `.=`, `++`), `delete $ENV{X}`, `%ENV =`, `local $ENV{X}`, a slice, `undef %ENV`, a reference `\%ENV` |
| Code (`Code`) | `eval` of a string that interpolates nothing (a literal, a `.` join of them); `eval { … }` is read where it is |

The `open` of three arguments reads its mode as written, the layers after it
(`<:encoding(UTF-8)`) dropped; the two-argument one reads its mode off the
start of its path, leading spaces dropped, as Perl does: `>`, `>>`, `+<` and
`+>` write, `<` or none reads, a leading `|` or a trailing `|` (when no mode
leads) runs the rest. A path only known when it runs, with a mode written
first (`">$file"`), is the write of a path only known when it runs; a first
argument only known when it runs may be any mode, and is a write and an
`Unread`. A `Script` or `Program` of a call given an environment is `Started`
as in the other languages (the loader variables of Perl are `PERL5OPT`,
`PERL5LIB`, `PERLLIB` and `PERL5DB`).

A Perl path is a `'…'` or `q()` string, a `"…"` or `qq()` string that
interpolates nothing or only `$ENV{HOME}` (the home directory; `PWD`, `TMPDIR`
and the like too) with the escapes `\n`, `\t`, `\r` and a backslash before a
punctuation mark (`\x41` and the rest are the end of what is known), a `.`
join of those, `join` of a literal separator, `File::Spec->catfile` and
`catdir` (and `tmpdir`, `curdir`, `rootdir`) of those, the words of a `qw()`,
and the start of a `glob('…')` or `<…>` up to its first wildcard (a read of
it is `Below` its folder, and a delete or a write of it is a path only known
when it runs). A name, a call, an array, any other value is a path only known
when it runs, a read of one that starts as the code says a `Below` of its
folder.

**What the Perl reader does not follow**, an `Unread` act: code that does not
parse; `eval` of anything but a literal or a block, `do FILE`, `require`; a
`use` or `no` of anything but `strict`, `warnings`, `utf8`, `integer`,
`feature`, `File::Spec`, `File::Basename`, `File::Path`, `File::Copy`,
`IPC::Open2` and `IPC::Open3` imported only by the names the reader has rows
for, and `POSIX` imported by a list of `floor`, `ceil`, `fmod`, `pow`,
`strftime` and `mktime` (a bare `use POSIX`, `use lib`, `use parent`, `use
constant`, and every other module load code or change what a name is); any
mention of `@INC` or `%INC`; `s///` with an `e` flag, and a pattern or a
replacement with `(?{ … })` or `(??{ … })` in it; calls by a value or a name
the code holds (`&$f`, `&{"…"}`, `$f->()`, `->$name`, `->can`, `goto`); an
assignment to a glob, to `$0`, `$^X` or `$^I`, to `$SIG{…}` of anything but a
sub written out, a reference to a named sub, `IGNORE` or `DEFAULT`; `AUTOLOAD`,
`DESTROY`, `import` and `unimport` declared; `CORE::GLOBAL::`; `sort NAME
LIST`; the one-argument `open`; `<>`, `<<>>` and `<ARGV>`, which open the
files the command line names as a two-argument `open` does; `format`,
`class`, `role`, `async` and `await`; a `pod` the grammar starts in the middle
of an expression (`my $x` and then `=foo();` on the next line, which Perl
reads as an assignment); a first line `#!` that has no `perl` in it or a
switch after it; and a call that has no row, that is neither a built-in
that only works on values (`print`, `say`, `printf`, `sprintf`, `length`,
`join`, `split`, `push`, `shift`, `keys`, `defined`, `die`, `sleep`,
`close`, `binmode`, `stat`, the file tests, `map` and `grep` with their
blocks walked, …), a handle's method (`autoflush`, `close`, `print`, …), a
`File::Spec` method, nor a sub the code declares (`syscall`, `dump`, `tie`,
`socket`, `chroot`, `fcntl`, `Foo::bar`, `Foo->new` of a class the code does
not declare). `opendir` and `glob` of a path that names a place are an
`Opaque`. A string with code in it (`"@{[ … ]}"`, `"${\ … }"`, a here-doc's
`@{[ … ]}`) is read where the code is, as the tree gives it.

**A known limit of the grammar: Ruby's locals.** tree-sitter-ruby does not
know which names are locals, and reads a `/`, a `%` or a `<<WORD` after a
name as a call's argument where Ruby, for a local, reads an operator: `x =
1; x /2; system("…") #/` is a regular expression to the grammar, and
`arr<<A`, followed by lines and then `A`, a heredoc. What the grammar reads
as a literal there Ruby runs, and the reader does not find it: such code is
not understood either (a regular expression and a heredoc are outside the
strict subset), so a caller says `unknown`, never safe.

## The strict subset

`understand` holds the code to an allow-list of what the grammar may hold, never
a list of what is known to be dangerous: code that has anything else in it is
not understood, because the reader has no row for what it does. Code is
understood only when all of these hold:

1. **It parses and holds a statement.** A parse error (`python3 -c 'if 1:'`),
   code that is empty or only comments, and an empty block (`{}`, `if (1)
   {}`) are not understood. Neither is code with a control character other than
   a line feed or tab, or a Unicode line separator, which the grammar and the
   language read differently.
2. **It runs straight through.** Its statements are expression statements,
   assignments to a plain name (`x = 1`, `a, b = 1, 2`, `x += 1`, `const`,
   `let`, `var`) and `if` with `else`. A `def`, `class`, `lambda`, arrow
   function, `function`, loop, comprehension, generator expression, `try`,
   `with`, `switch`, `match`, `async`, `await`, `yield`, decorator, `new`,
   spread or `*args` is not.
3. **Every call is on the list**, and is a call: a name on the list used as a
   value (`x = print; x(1)`, `map(open, paths)`) is not understood.
   - Python: `print`, `len`, `str`, `int`, `float`, `bool`, `repr`, `abs`,
     `min`, `max`, `sum`, `round`, `sorted`, `reversed`, `list`, `tuple`,
     `dict`, `set`, `frozenset`, `range`, `enumerate`, `zip`, `any`, `all`,
     `ord`, `chr`, `hex`, `bin`, `oct`, `divmod`, `pow`, `bytes`, `bytearray`,
     `format`, `ascii`, `iter`, `next`, `complex`, `slice`; `open`, which the
     reader judges by its path and mode; `time.time`, `time_ns`, `monotonic`,
     `monotonic_ns`, `perf_counter`; and a method of a value the code made (a
     string, a list, a file from `open`, `sys.stdin`).
   - JavaScript: `parseInt`, `parseFloat`, `String`, `Number`, `Boolean`,
     `isNaN`, `isFinite`; `console.log`, `error`, `warn`, `info`, `debug`;
     `JSON.stringify` and `parse`; `Math.abs`, `ceil`, `floor`, `round`, `max`,
     `min`, `pow`, `sqrt`, `trunc`, `sign`, `cbrt`, `hypot`, `log`, `log2`,
     `log10`, `exp`, `sin`, `cos`, `tan`, `atan`, `atan2`, `random`, `PI`, `E`;
     and the methods `toString`, `toUpperCase`, `toLowerCase`, `trim`,
     `trimStart`, `trimEnd`, `split`, `join`, `slice`, `substring`, `indexOf`,
     `lastIndexOf`, `includes`, `startsWith`, `endsWith`, `replace`,
     `replaceAll`, `repeat`, `padStart`, `padEnd`, `concat`, `charAt`,
     `charCodeAt`, `push`, `pop`, `shift`, `unshift`, `reverse`, `sort`, `at`,
     `toFixed`, `test` and `match`; the only other member is `length`.
   - Ruby: `puts`, `print`, `p`, `format`, `sprintf`, `Integer`, `Float`,
     `String`; `Math.sqrt`, `cbrt`, `sin`, `cos`, `tan`, `atan`, `atan2`,
     `exp`, `log`, `log2`, `log10`, `hypot`, and `Math::PI` and `Math::E`;
     and a method of a value the code made (a string, a number, an array, a
     hash) of the list `to_s`, `to_i`, `to_f`, `to_a`, `inspect`, `length`,
     `size`, `upcase`, `downcase`, `capitalize`, `swapcase`, `strip`,
     `lstrip`, `rstrip`, `chomp`, `chop`, `chars`, `bytes`, `lines`, `split`,
     `join`, `reverse`, `include?`, `start_with?`, `end_with?`, `index`,
     `rindex`, `count`, `sub`, `gsub`, `tr`, `center`, `ljust`, `rjust`,
     `first`, `last`, `min`, `max`, `sum`, `sort`, `uniq`, `zero?`, `even?`,
     `odd?`, `abs`, `round`, `floor`, `ceil`, `push`, `pop`, `shift`,
     `unshift`, `empty?`, `nil?`, `succ`, `pred`, `ord`, `chr`, `keys`,
     `values`, `key?`, `freeze`, `frozen?`, `between?`, `divmod`, `pow`,
     `concat`, `squeeze`, `flatten`, `compact`, `hex`. Its statements are
     those above with Ruby's `if`, `unless`, `elsif`, `else` and their
     modifiers (`x if y`), and the conditional (`a ? b : c`); no block (`{
     … }`, `do … end`), lambda, `def`, `class`, `module`, loop, `begin`,
     `case`, `return`, `BEGIN`, `alias`, splat, `defined?` or `::` call.
   - Anything else is not: `os.getcwd`, `os.listdir`, `sys.exit`,
     `sys.stdout.write`, `time.sleep`, `input`, `dir`, `id`, `hash`, `exit`,
     `getattr`, `glob.*`, `platform.*`, `base64.*`; `process.*`, `setTimeout`,
     `new Date()`, `Date.now()`, `Buffer.from`, `Object.*`, `require("fs").*`,
     `Bun.*`, `Deno.*`; a call of a name nothing bound, of a name the code
     set, of a call (`f()()`), or with a spread (`print(*args)`).
4. **No import, run-time code or environment write is outside the list.**
   Python imports only the modules built into the interpreter binary,
   plainly: `sys`, `errno`, `itertools` and `time` (the ones CPython's
   `Modules/Setup.bootstrap` compiles in, and `sys`, which is the interpreter
   itself). `builtins` is not one of them: it is `__builtin__` in Python 2,
   where `import builtins` searches the path, and code may use none of its
   members anyway. Python 2 (`understand_python2`) has only `sys` and `errno`
   built in; `time` and `itertools` are shared files of its `lib-dynload`,
   which the path reaches after the working folder, so a caller that may be
   running Python 2 (`python2`, and `python`, which is Python 2 on some
   systems) asks for that one. The import system tries its built-in
   finder before it looks at the import path, so no file in the folder the
   code runs in can stand in for one of them, and importing one reads
   nothing from disk. Every other module is looked up in that folder first
   (`python3 -c` puts it at the front of the path, so `import json` runs
   `./json.py` when there is one, and so does each module `json` loads in
   turn: `import re` loads `enum`), so any other import makes the code not
   understood: `json`, `re` and `math` too (`math` is a file on many builds).
   There is no table of what each module loads. No alias (`import sys as s`),
   no `from … import`. The members used are few: `sys.stdin`, `sys.argv` and
   `sys.version`; `time.time` and the four clocks above; `errno.<NAME>`; and
   none of `itertools`, so importing it is understood and using it is not. JavaScript has no
   `import`, `require` or `import()`.
   No `eval`, `exec`, `compile`, `__import__` or `Function`; no write to
   `os.environ`, `process.env` or a member of a module (`console.log = 1`); no
   name the code sets is a name above, or starts with an underscore; no member
   starts with one (`().__class__`); and every name is plain ASCII letters,
   digits, `_` and `$`, as Python reads a name in its NFKC form (a full-width
   `＿＿class＿＿` is `__class__`) and JavaScript reads `console` as
   `console`, so neither is the name the checks see. A name the code did not
   set is not understood either, so `os.getcwd()` with no `import os` is not,
   and a module on the list is a name only once the code imports it:
   `print(time.time())` with no import is not understood (it only fails, but
   the reader does not say so).
5. **Ruby is held to more.** No `require`, `load` or `eval`, and no
   constant but `Math` and `File` (no `ENV`, `ARGV`, `Kernel`, `Object`),
   and `File` only to `read`, `readlines`, `write`, `exist?` and `file?` the
   one file it is given, named by a string written whole that does not start
   with `|` (Ruby 2.5 and before, and JRuby, run `File.read('|cmd')`), and for
   a read with no option but `chomp`, `encoding`, `external_encoding` and
   `binmode` (`mode: 'w'`, `flags:` and `open_args:` open the file for
   writing, which the reader reports as a write; the reader's acts say which
   file), no
   global, instance or class variable, no `self` or `__FILE__`. A name is a
   local only past where the code first sets it, as Ruby's own parser reads
   one: before it, and anywhere the code never sets it, a name alone is a
   call of a method of that name (`exit`, `fork`, `gets`), and not
   understood. No name on the list is set (`puts = 1`). The code is ASCII,
   so no encoding Ruby may read it in (a magic comment, the locale `ruby
   -e` reads code in) reads it otherwise, and it holds no literal the
   grammar may read otherwise than Ruby does or that runs: a heredoc, a `%`
   literal (`%q(…)`, `%w[…]`), a regular expression, a command string
   (`` `…` ``, `%x(…)`), a character (`?a`), a symbol with `#{…}`, and no
   `__END__`. An escape in a string is one of `\n \t \s \r \e \a \b \f \v \\
   \" \' \#`, an escaped line end, one to three octal digits, `\x` and one or
   two hex digits, and `\u` and four: any other (`\c`, `\C-`, `\M-`, `\u{…}`,
   `\z`) is not understood. A first line `#!` is read by Ruby when it runs the code as a
   file, its switches too (`-r`, `-I`, `-C`, `-x`), and a line without
   `ruby` in it is run as the program it names: code that has one with a word
   that starts with `-`, or none with `ruby`, is not understood, and `read`
   gives an `Unread` act for it. Strings between quotes (with `#{…}` of what
   is understood), numbers, symbols, arrays and hashes of them are.

6. **Perl is held to a smaller subset, read from the text, not the tree.**
   Perl's lexer decides whether `/` divides or starts a pattern, whether `<`
   is less-than or a glob or a heredoc, and whether `{` is a block or a hash
   from the tokens before it, and no grammar reproduces that; so the check
   is a pass over the bytes (`read_whole/perl.rs`) that keeps the state
   Perl does (a term or an operator comes next), after the grammar has read
   the code with no error. What it does not name is not understood. The code
   is ASCII with no control character but a line feed and a tab, no first
   line `#!`, no line that starts with `=` and a letter (a document), no
   `__END__` or `__DATA__`. Its statements are an expression, `my` of `$x`,
   `@a`, `%h` or a list of them with or without `=` (a name is declared once
   its statement ends, in the block it is in, so `my $x = $x` and a name
   past the block that declared it are not understood), `if`, `elsif`,
   `else`, `unless` with blocks, and the modifiers `if` and `unless`; an
   assignment or `op=` is to what `my` declared (a scalar, an element, an
   array, a hash). Its values are numbers (no `0x`, `0b`, `_`, leading
   zero, `1.`, `1..2`); strings in `'…'`; strings in `"…"` whose escapes are
   `\n \t \r \0 \\ \" \$ \@ \e \a` and that interpolate only `$name`,
   `${name}` and `@name` of declared names, not followed by `[`, `{`, `-`, `:`
   or `'`; parenthesised lists; a plain word before `=>`; `$a[…]` and
   `$h{…}` of declared names (a plain word in the braces is the key). Its
   operators are `+ - * / % **` and `.`; `x` only before a number; `== != < >
   <= >= <=>`, `eq ne lt gt le ge cmp`; `&& || ! and or`; `?:`; `/` only right
   after a number, a `$name` or `)`; a sign only before a number, a variable
   or a group (`-e $x` is a file test, `-foo` a string); and no `++`, `--`,
   `//`, `..`, `->`, `=~`, `!~`, `<<`, `>>`, `&`, `|`, `^`, `~`, `\`, `xor`,
   `not`. A sign after a scalar, with a space before it and none after
   (`print $x -1`), is not understood: Perl reads `$x` as a file handle
   there. Its calls are `print`, `printf`, `say`, `sprintf`, `length`, `uc`,
   `lc`, `ucfirst`, `lcfirst`, `join`, `reverse`, `abs`, `int`, `sqrt`, `sin`,
   `cos`, `atan2`, `exp`, `log`, `hex`, `oct`, `ord`, `chr`, `index`, `rindex`,
   `substr`, `scalar`, `defined`, `time`, `push`, `pop`, `shift` and `unshift`
   of a declared array, `sort` of one (no block, no sub), `keys` and `values`
   of a declared hash, `exists` and `delete` of an element of one: each with
   its arguments given (`shift` and `print` alone work on `@ARGV` and `$_`),
   called and never named as a value, with `STDOUT` or `STDERR` allowed right
   after `print`, `printf` and `say`, and no other handle (`print $fh "x"`,
   `print {$fh} …`). Any other word is not understood, `use`, `no`,
   `require`, `do`, `eval`, `local`, `our`, `return`, `goto`, `die`, `exit`,
   `sub`, `package`, `BEGIN`, `format`, a label, a loop, a quote-like operator
   (`q qq qw qx qr m s tr y`, also as a hash key), a pattern, a heredoc, a
   backtick, `<…>`, a file test, `&name`, `*name`, `$$x`, `${ … }`, `$#a`, a
   name nothing declared (so no `%ENV`, `@ARGV`, `$_` or punctuation
   variable, and `my` may not declare `ENV`, `INC`, `SIG`, `ARGV`, `STDIN`,
   `STDOUT`, `STDERR` or `_`), a name joined to a package (`Foo::bar`,
   `print'x'`), and `my` anywhere but the start of a statement. The shell
   hands Perl `-e` and `-E` alone for a line to be safe: `-n` and `-p` wrap
   the code in `while (<>)`, and `<>` opens each operand as `open` does with
   two arguments, so a name that ends in `|` runs a program.

`print(1+1)`, `console.log(1)`, `puts 'a-b'.split('-').join`, `import
sys; print(sys.version)` and `open('out.txt','w')` are understood. `import
json; print(json.dumps(1))`, `import re`, `import os; print(os.getcwd())`,
`process.env`, `require 'json'`, `puts ENV['HOME']` and `def f(): return 1`
are not, and `read` still finds a
delete, an overwrite or a key in such code (`shutil.rmtree('/home/me')` in a
function body is still a `Remove`).

## Limits

Reading ends whatever the code is, and fits a thread's stack of 1 MiB: code
nested deeper than the reader walks a tree (`MAX_TREE_DEPTH`, 400 levels) is
not read before it is parsed (see [The budget](#the-budget)), and a walk goes no
deeper. The strings worked out from names are bounded: a
string built from names is cut at 4 KB, the strings noted for all names
together and the paths read out of them are bounded, and a name that went over
a limit is dropped, not read as any string, so a few hundred bytes of
`a = a + a` cannot take seconds or gigabytes. A name that went over a limit is
an unknown path, never a known one: no limit makes code understood. A path a
bound makes a word only known when the code runs (a name read past the paths
read out of names, `MAX_EXPANDED`, or a word of a call past the bounds of its
lists below, a known word longer than 256 bytes too) is kept as well, as a
path handed to a call the reader does not know (`Opaque`), once for a
reading and up to the bytes the noted strings may hold (`MAX_NOTED`): a key
among the strings of such a name is still judged as `cat PATH` is,
`read_secret`, not lost to `unknown`, and a send of it is `read_secret` too. A list of
arguments to a program is built in work that grows with the list: each word
is put at the end of each list as it is. The lists of one call, one for each
choice of a string for each name that is set to several, hold at most 32 Ki
arguments and 256 KiB in all, as they would end (`MAX_LISTED`,
`MAX_LISTED_BYTES`, and 256 lists, `MAX_CHOICES`): past it the names left
are each one word only known when the code runs, never fewer words, and a
call of thousands of words with seven names of two strings among them is not
128 lists that each hold every word (1.1 GB at 64 KiB). The lists of all the
calls of a piece of code are held together too: the bytes of every list a
reading builds, a word counting at least 8, are spent from the budget
(`LISTED_BYTES`, `LISTED_WORD`, `LISTED_BASE`), and what is left bounds the
lists a call forks into. Once it is spent a call is one list, each word of
several strings and each word longer than 256 bytes one only known when the
code runs, so many calls that each build lists of 15 KB are not judged by the
thousand (4,900 lists took the shell guard 0.33 s). The reading is never
stopped for it: every act after such a call is found as it was, a later
`rm -rf ~` too, and a later command of a shell line, which shares the budget.
A call may spend more than the base, by the bytes `MAX_LISTED_BYTES` lets its
lists hold and the shortened text (up to 243 bytes) of each of its words that
it replaces, as many as the names' expansions (`MAX_EXPANDED`) allow. The dotted names
worked out from the code are kept for the next time they are asked, up to
32 MiB in all (`NAMES_KEPT`): a name as long as the code, read thousands of
times, is not held thousands of times (546 MB at 64 KiB). A chain of
assignments is followed to its end once for the chain, and a chain of calls
or members found too deep to read (past `MAX_TREE_DEPTH` levels) is worked
out once, not again from each of its links; the code is then `deep`, which
the guards answer as code too deeply nested to read, never safe.

### The length limit

The reader reads code of at most `MAX_LEN` bytes, 64 KiB, and no longer. It
was 64 KiB in the first releases, 3 KiB from 0.2.0 (a deliberate limit, while
the cost of a reading was not bounded some other way), 16 KiB from 0.3.9, when
the scan, the budget and the bounds on what a reading keeps (below) held every
costly shape found up to it, and is 64 KiB again since the bytes of each name
the reader works out count as work ([#402](https://github.com/camiloazula/milo-guards/issues/402),
below). Longer
code is not read, before it is scanned or parsed: `read` gives an `Unread`
act, `understand` says `NotUnderstood`, `parses` says no, and `gives_input`
and `gives_shell_a_list` say it may; the script guard calls it `unreadable`,
`is too long to read`, and the shell guard calls a line that long
`unreadable` for its length before its code is looked at: its own limit on a
line is the same, 64 KiB, so no line holds inline code the reader refuses for
its length (a line holds the code and the words around it, so the code of a
line is a little shorter than the line). One limit holds for the three
languages: every shape measured fits the bar at 64 KiB in each, so none has a
limit of its own, and `MAX_LEN` is the public upper bound a caller holds code
to.

**Why it was 16 KiB, and what raised it.** One shape found by the review of
0.3.9 cost more than the bar in time from about 24 KiB on, whatever the
counts allowed: a name set to a long value (about 0.45 of the code), then
member chains of 200 to 390 links on that name, on each line (`x = aaa…`, then
`x.b.b.b…` on every line; JavaScript the same with `var` and `;`). The names a
reading keeps are held to 32 MiB (`NAMES_KEPT`); once that is full, each link
of each chain was worked out again down to its root, copying the long value
at each link, and the budget counted that work as one unit for each name, not
for its bytes. The names worked out now count their bytes: a name that is not
an identifier (a member, a call, a chain of assignments) that the walk works
out spends one unit of the walk for each 256 bytes it is long
(`WALK_NAME_BYTES`), beside the unit for working it out; a plain identifier
is not charged, since the copies of one are held by the measured "long name
read many times" shape (131 ms and 48 MB at 64 KiB). Real code spends
none of it (its names are tens of bytes), a name read from the names kept
costs what it did (its bytes are bound by `NAMES_KEPT`), and the same answer
holds on every machine, since it is a count. The shape is now stopped at
64 KiB by the budget (the code is not read, and says so) and takes 61 ms
there. Measured for `read`, the slowest of its calls, in a release build on a
thread of 1 MiB, before (the review's measurement and this one) and after:

| Length | `read`, a name of 0.45 of the code through chains of 300 links, before | after |
| --- | --- | --- |
| 16 KiB | 13 ms (35 MB) | 13 ms |
| 24 KiB | 173 ms | |
| 32 KiB | 252 ms | |
| 64 KiB | 938 ms (1.5 s JavaScript, with the load of the timing test) | 61 ms (Python), 65 ms (JavaScript) |

(The review measured 206 ms at 24 KiB, 423 ms at 32 KiB and 1 s at 64 KiB over
all of the calls, the shell guard's among them.) `tests/timing.rs` holds it
with the other costly shapes at the limit, and `tests/parse_budget.rs` holds
its count in every build.

At 64 KiB one other row came to the edge of the bar before the length was
raised: a document opened on every line of Ruby (`=begin` on each) took 250 to
265 ms at 48 KiB and past it here, and 2.1 s on CI's runner, where the budget
stops it: the grammar's scanner goes over the rest of the text again from
each `=begin`. The raw scan now refuses a document that never ends and holds
another `=begin` (Ruby has a syntax error there, so nothing runs), and the
row takes well under a millisecond. The bytes the lexers may be handed beside
the code's own (`HANDED_BASE`) were lowered from 24 MiB to 16 MiB on the way,
and stay there: a lexer that goes over the same text again is the work CI's
runner does some nine times slower than a laptop, and real code is handed a
few times its length, a few hundred KB at 64 KiB. What it changes is the run
of comment lines in a block, which the Python scanner reads again at each
line and which is handed some `4·n²` bytes: a run is read up to some 2,100
short lines (20 KB of comments) where it was read up to 2,570.

The reader's own tests of its budget (`tests/parse_budget.rs`,
`tests/argument_lists.rs`) read code at every size from 1 KiB to 64 KiB, the
length the budget was measured to (`MEASURED_LEN`), which the limit may not
fall below (a check as the crate builds), so the budget stays held to every
shape it stops at every length it was measured at.

The scan and the budget below hold every shape of costly code found, as the
grammars' lexers read the text. What they would not hold costs what the
grammar's own reading of it costs, and some readings grow faster than the
code: in time and memory with its square, or in stack with its depth. The
length limit bounds that cost whatever the scan makes of the code. It is set
by measurement, to one bar: at the limit every costly shape stays within a
quarter of a second for the slowest single call, 256 MB of peak memory
(Rust and tree-sitter together) and no abort on a thread of 1 MiB, all in a
release build. A shape is brought to
each length by repeating its unit, with
and without a head (none, a real head of a few lines, and half the code as
plain lines before it); every call is made on a thread of 1 MiB, and the
time is the least of the runs (three for the slowest rows) and the memory the most allocated:
`read`, `understand`, the script guard's judgement, the shell guard on
`python3 -c`, `node -e` and `ruby -e` with the code in one word, and on a
here-document handing the code to the interpreter. The memory is counted by
an allocator written for the measuring program (a program of its own, which
the workspace's `unsafe_code = forbid` keeps out of the tests) that counts
Rust's allocations and, through tree-sitter's `set_allocator`, its own.

The shapes measured, at 3, 8, 12 and 16 KiB (the measuring program, which
the tables below are of, was run at those lengths; the repository's own tests
then hold the shapes at 64 KiB, as set out after the tables): every shape of
`tests/parse_budget.rs`, `tests/timing.rs` and `tests/stack.rs` and every row
of the scan's table below (1,336 to 1,374 for each length, in Python,
JavaScript and Ruby, among them Python the grammar reads two ways at once,
`await` read as a name between operators with a list's element every few
units, runs of comment lines in a block, an opener left open, a document
opened on every line, and brackets nested to the most the scan lets through,
on one line and line after line); each unit of one or two tokens of a
vocabulary of 54 to 60 tokens of each language repeated to the length (7,361
of them, at 3 KiB and 16 KiB); the first 3, 8, 12 and 16 KiB of the real
files of this machine's Python 3.11 (site-packages too), npm's JavaScript and
Homebrew's Ruby that are at least half as long (7,382 windows of 3 KiB, 2,238
of 16 KiB), read as data only, never run; the generators of the two reviews of
the length limit (the shapes below among them, and nested ambiguity, chains of
every kind, `eval` and `exec` of long code, strings, alias churn and argument
lists near their bounds); and the shapes those found, which the first
measurement had missed because each is costly only through a count that the
shapes before it did not make large:

- **A chain of calls with arguments**, `x = a` and `.b(a,a,a,a,a,a,a,a,a,a)`
  repeated. The name of each link was worked out from the names below it,
  which are only kept once the walk has begun, and past 400 levels (the most
  the walk reads) not at all: each link worked out again about 400 levels,
  each costing a walk of the arguments of a call, 0.7 to 0.9 s at 64 KiB,
  0.4 s at 32 KiB, and 273 ms for a shell line of 21 pieces of 3,000 bytes
  (43 ms in 0.3.9). The names are kept in every pass over the tree, dropped
  when a name is bound anew, and code found too deep to read is worked out
  no further, so a chain is told once.
- **A name read many times**, `x = ` and a name of half the code, then `x` on
  each of the lines after it. Each read gave back the whole name, and each was
  kept: 546 MB at 64 KiB, with the square of the length (139 MB at 32 KiB).
  The names kept are held to 32 MiB (`NAMES_KEPT`), past which a name is
  worked out again where it is asked.
- **A call with names of several strings among thousands of words**, seven
  names set to two strings each and `subprocess.run(['rm', a0, …, a6, b0, b0,
  …])`: 128 lists that each hold every word, 1.1 GB and 1 s at 64 KiB in the
  shell guard, and with names of 4 KB each 11.8 s and 1.4 GB for 3,000
  bytes, in 0.3.9 too. The lists of a call hold 32 Ki arguments and 256 KiB
  together at most (`MAX_LISTED`, `MAX_LISTED_BYTES`), and the names left
  past it are each one word only known when the code runs. In behaviour
  words, the argument lists of a call are bounded now: that shape takes
  milliseconds where 0.3.9 took 11.8 s and 1.4 GB.
- **Many calls with names of two long strings**, four names that each hold
  one of two strings of 3.8 KB and `r('rm', [a0, a1, a2, a3])` repeated: each
  call is 16 lists of 15 KB, within the bound of one call, and 4,900 of them
  took the shell guard 0.33 s (0.76 s and 86 MB at 3 KiB in 0.3.9). The bytes
  of the lists of all the calls of a piece of code are held together
  (`LISTED_BYTES`: 16 for each byte of the code and 256 KiB, each word
  counting at least 8): the calls past them are one list each, and the
  reading goes on, never stopped for the count: 20 ms through the shell guard
  ([#403](https://github.com/camiloazula/milo-guards/issues/403)). Eight
  names of two short strings, 256 lists a call, spend it in some 16 calls of
  40 bytes, so the acts after them must be read, and are.
- **A name set to a long value, read through member chains on each line**,
  the shape above, which held the limit at 16 KiB: 13 ms and 35 MB at 16 KiB,
  and at 64 KiB 61 to 65 ms for `read` and 35 ms for `understand` (the
  bytes of the names counted, so the budget stops it).

The table is the slowest single call and the most memory of every row
measured at the length:

| Length | Slowest call | Most memory | Aborted on a thread of 1 MiB |
| --- | --- | --- | --- |
| 3 KiB | 91 ms (`ruby -e`, a unit of the vocabulary of two quotes and a backslash) | 56 MB (here-document, Python, a call of 120 words with names of two strings) | none |
| 8 KiB | 131 ms (here-document, JavaScript, many calls with a long name) | 59 MB (here-document, Python, the same call) | none |
| 12 KiB | 139 ms (`node -e`, JavaScript, many calls with a long name) | 59 MB (here-document, Python, the same call) | none |
| 16 KiB | 129 ms (`node -e`, JavaScript, quotes) | 66 MB (here-document, Python, the same call) | none |

The shapes of the reviews, at the same lengths, for the slowest call and the
most memory of a shape (`read`, `understand`, the script guard's judgement
and the shell guard on its code, the least of three runs):

| Shape | 3 KiB | 8 KiB | 12 KiB | 16 KiB |
| --- | --- | --- | --- | --- |
| a chain of calls with arguments (JavaScript) | 5 ms, 1 MB | 9 ms, 2 MB | 13 ms, 2 MB | 18 ms, 3 MB |
| a name read many times (Python) | 3 ms, 2 MB | 7 ms, 10 MB | 10 ms, 21 MB | 14 ms, 36 MB |
| names of two strings among many words (JavaScript) | 17 ms, 10 MB | 23 ms, 14 MB | 24 ms, 10 MB | 31 ms, 15 MB |
| a name set to a long value read through member chains | 2 ms, 2 MB | 8 ms, 9 MB | 9 ms, 20 MB | 12 ms, 35 MB |

At 64 KiB, the repository's own tests (`just timing`: `tests/timing.rs`,
`tests/memory.rs` and `tests/stack.rs` of the reader, the script guard and the
shell guard, in a release build, on a thread of 1 MiB) hold every costly shape
of `tests/common/shapes.rs` and the shapes of the scan's table at the limit,
and the slowest single call of the reader at the limit is some 150 ms
(`read`, Python, starred names in a list or brackets nested deep), then
122 ms (`read`, Python, a name of half the code read many times), 101 ms
(`read`, JavaScript, names of several strings among many words) and 100 ms (a chain of calls with arguments), within the bar of a
quarter of a second; the shell guard on the shape of many calls with names of
two long strings takes 120 to 130 ms at the limit (`tests/timing.rs` of the
shell guard holds it to the bar). The most memory is 48 MB (the reader, a name
of half the code read many times, 65,535 bytes) and 40 MB (the shell guard,
inline code of thousands of `chdir`s, 65,531 bytes), against 256 MB, and no
reading overflows a thread of 1 MiB. These are the runs of one machine, the
least of three, and vary by some ten per cent with its load; the ratio to
plain code that `tests/timing.rs` holds the shapes to does not.

The slowest calls are plain valid code read at the grammar's own speed and
the shapes the budget stops at its counts, which take at most what the
counts allow: none grows with the square of the code, but the one above, which
is why the limit stops where it does. The costliest in memory is a name as
long as half the code read many times, which the cache of names holds to
32 MiB, so the memory grows with the length until the cache is full and no
further. The 0.2.0 measurement found 469 MB at 4 KiB for Python
the grammar reads two ways at once; the stars it needs are counted and
refused by the scan now (`MAX_STARS_AFTER_OPERATORS`, `MAX_RAW_STARS`) and
the drops and merges of versions are counted over the code (`TANGLE_RATE`),
so the same shape is stopped before it costs memory, at every length. No
count of the budget changed to raise the limit; the three bounds above were
added, each a count of what the code is made of, never the clock, so the
same answer on every machine. The rows of the tables are the least of three
runs, for the files and the generators, and one run for the 1,336 to 1,374
shapes, the vocabulary and the real files, and a call varies by some ten
milliseconds between runs with the machine's load.

What bounds time and memory is a measured bound, and the tests hold it two
ways. The counts run in every build (`tests/parse_budget.rs`: the units of
the walk, the bytes of names kept; `tests/argument_lists.rs`: the lists of a
call; the script guard's `tests/work.rs`). The clock and the memory are
read in the optimized build of `just timing`: `tests/timing.rs` holds the
shapes of the reviews, the one above among them, at the limit, to a few times
what plain code of the same length takes in the same run (a ratio, so a
machine's speed cancels out of it: the chain of calls with arguments took
twenty times), and `tests/memory.rs` holds them to 256 MB of the process's own
peak, read from `/proc` on Linux (reset before each shape), where the counting
allocator that would read it everywhere needs `unsafe`, which the workspace
forbids.

A shape that was an exception, and is one no longer: the shell guard's own
reading of a here-document, not the reader's, took memory with the square of
the line's length for a body of `\||` repeated (270 MB and 0.23 s at 16 KiB,
1 GB for 32 KiB, 4 GB for 64 KiB, the same with `cat` as the program). It was
the bash grammar's recovery from an error at the end of a pipeline of
thousands of stages, which the count of pipes before the parse missed for an
escaped `|`, `;` and `&`, for a body that starts with a backslash, which
the grammar reads as code, and for a body the grammar ends at a line that
starts with the delimiter after the blanks at the start of the line (`EOF` and
a blank, ` EOF` and the run), reading the rest as code. The count reads them now and stops such a line
before the parse ([#401](https://github.com/camiloazula/milo-guards/issues/401)),
and `tests/memory.rs` of the shell guard holds the shapes at 64 KiB to 256
MB.

So every shape measured fits the bar at 64 KiB, and the claim is that, not
that every shape fits.

The real files, windowed so, cost at most 18 ms (Python), 12 ms (JavaScript)
and 13 ms (Ruby) a call at 16 KiB, and no more than 4 MB; they were not
measured again at 64 KiB.

The price of the limit is code that is not read. Of the files on this
machine, 60 % of 650 Python, 39 % of 1,144 JavaScript and 41 % of 10,321
Ruby are longer than 3 KiB, 19 %, 7 % and 8 % are longer than 16 KiB, and 1.7 %,
0.9 % and 1.5 % are longer than 64 KiB (counted as the first measurement did,
by the bytes of each file that is UTF-8): the script guard called each of
the first `unreadable` where the limit was 3 KiB, did so for the 19 %, 7 % and
8 % where it was 16 KiB, and does so for the 1.7 %, 0.9 % and 1.5 % now.
Inline code that long on a shell line is as rare as such lines are.

### Errors

Code the grammars read with an error is not read through the error. Python
and Node read a file whole before they run it, and a syntax error stops it
before it runs a thing; what a grammar's recovery makes of the code past an
error is a guess, and tree-sitter's recovery is the costliest work it does.
So a parse stops at the first error and the code is not read: `read` gives an
`Unread` alone, `understand` says `NotUnderstood`, `parses` says no, and
`gives_input` and `gives_shell_a_list` say it may.

The rule is exact. tree-sitter writes `resume version` in its log when the
best version of the parse has met an error and it is about to recover: every
recovery starts there (the entry that pauses one version, `detect_error`, is
written for a version that meets an error where another reads on, as in code
the grammar reads two ways, and is no error of the code). Once a version has
read the code to its end (`accept`), a recovery of another loses to it and is
no error either. The parse stops at the first progress report (each 100
steps) after the entry, and the tree a parse finishes is taken as an error if
it holds one, so the answer does not depend on where a report falls. Without
the log, the progress report's own error flag says only that a recovery left
every version in error, which is later or never: the run without the log
stops at it, and code it reads to its end is held to its tree.

Literal code that `exec` or `eval` run, with an error in it, raises before it
runs: it is the code act it is (`python if (:`), and what is beside it is
read. Code with an error spends nothing of the budget past the reports that
led to it.

**A known limit: syntax newer than the grammars.** The grammars (of
`Cargo.lock`) do not know every syntax the interpreters run, and code written
in it is read as code with an error, and not read: the cautious answer
(`Unread` alone; `unknown` in the shell guard, `unreadable`, `does not
parse`, in the script guard), where it may run and do what the earlier
reader found beside the error. Python 3.15's `lazy import x` and `lazy from x
import y` (PEP 810, in 20 modules of its own standard library), type
parameter defaults (`def f[T = int]()`), and in JavaScript `export { _null as
null }` and `export { m as in }`, a private field after a line with no
semicolon, a `[...a]` line after one with no semicolon, and some bundled
import lists: `python3 -c "lazy import shutil; shutil.rmtree('/home/me')"` is
`unknown` alone. Reading a tree whose errors are few and small, beside them,
is possible later work; it is not done, as what the grammar makes of code
past an error is a guess.

### The budget

All the other work is held to a `Budget`, counted as the grammars and the
walk go, never by the clock, so the answer is the same on every machine.
`read` and the other functions make one for the code they are given; a caller
that asks more than one question of a piece of code, reads several pieces of
one line, or the code inside code, makes one for the whole (`Budget::new` with
its length; past the length limit it is the limit) and asks each question
through it (`Budget::read`, `Budget::understand` and the others). The budget
keeps the last four trees its parses built, or that the parse met an error,
so each question asked again of the same code is answered with no parse; and
the code `exec` and `eval` run inside it draws from the one budget, so
nesting does not multiply the work. The shell guard makes one for each line
it judges, and the script guard one for each piece of code.

Before it is parsed, code is scanned, in one pass over its text with a stack
of the scan's own, that reads strings, comments, templates' text, regular
expressions and JSX's text as the grammar does: in Python a string's prefix
is any run of `f`, `t`, `r`, `b` and `u` before its quote, as
tree-sitter-python reads one, and in JavaScript `<!--` and `-->` where an
operand goes start a comment to the end of the line, and a JSX tag may hold
comments. Beside that reading, the costly marks and the depth are counted
on the bytes so that the misreading of a string, a comment, an escape or a
regular expression that once hid them cannot make them less than the grammar's
(each round of review found one more detail of a lexer the reading of the
text got otherwise than the grammar: a named escape whose braces hold quotes,
a quote in a format spec, a backslash before a NUL, a carriage return in a
regular expression, after a backslash in a string or in an HTML-like comment, a
byte-order mark, a space or a comment before a hashbang, closers in a comment,
a comment between an operator and its star); code past either count's bound
is refused. That claim is as strong as the test that holds it against the
grammar itself, and no stronger: for small code made at random from every
piece that ever misled a reading (`tests/oracle.rs`, 21,000 cases in each
language in every build; millions in each, outside the suite, found the last
such readings), the counts on the bytes are never fewer than the brackets,
stars and `await`s in the tree tree-sitter builds, up to its first error. It
finds the readings its pieces can reach; it does not prove there is none. The
scan only ever refuses code, which is then not parsed:

| What the scan counts | Bound | What it stops |
| --- | --- | --- |
| the code's length | 64 KiB (`MAX_LEN`): past it, not read | code longer than the reader reads (see [The length limit](#the-length-limit)) |
| the openers left open at once: brackets; in Python each string in a format string's field, and each field; in JavaScript each template and `${…}` field, and each JSX element and `{…}` in one | 400 (`MAX_TREE_DEPTH`): past it, not read | the parser's recursion back through its stack, as deep as what is left open, as it merges the ways it reads the code |
| the brackets (`(`, `[`, `{`) left open at once, counted so that no misreading lowers the count: every opener counts, in strings and comments too; a closer closes the last opener where the reading of the text saw code and no comment may be open by the bytes alone (after a `#`, `//`, `<!--` or `-->` on its line, or between `/*` and `*/`), and anywhere else only an opener of its kind with nothing between them that could start or end a string, a comment, a regular expression, a template's text or JSX | 2,000 (`MAX_RAW_DEPTH`): past it, not read | the same, where the reading of the text was misled: closers inside a comment once cancelled the openers before them, so blocks nested some thousands deep to the grammar overflowed a thread of 1 MiB; tree-sitter's parse overflowed one at some 11,000 blocks nested by labels, the least of any shape the other bounds let through |
| in JavaScript, on the bytes alone, the word `await` (wherever it stands, after a `.` or `...` too) followed, past anything that is not part of a name, and past an HTML-like comment read both as one, to where the grammar ends it (a line feed, U+2028 or U+2029; it runs past a carriage return), and as none, by a `/`, in strings and comments too | 4 (`MAX_AWAITED_SLASHES`): past it, not read | an `await` read both as a name divided and as the keyword before a regular expression |
| in Python, a star (`*`, not `**`) after an operator (but an assignment, plain or augmented) or after `not`, `and`, `or`, `is`, `if`, `elif`, `else`, `while`, `with`, `assert`, `del` or `await`, in code and in format strings' fields | 4 (`MAX_STARS_AFTER_OPERATORS`): past it, code that does not parse | Python read two ways at once that never part |
| in Python, on the bytes alone, a star or `**` after an operator (`==`, `!=`, `<=`, `>=` and `:=` among them, but not an assignment) or one of those keywords, past anything between them that is not part of a name, an operator or a bracket (spaces of any kind, line ends, a NUL, a backslash, quotes) and past a comment (a line before that holds a `#` is read both as a comment and as none), in strings and comments too | 256 (`MAX_RAW_STARS`): past it, not read | the same, where the reading of the text was misled (a comment between each operator and its star, repeated behind a misleading head, took gigabytes at 8 KB); 256 such stars in the costliest shape cost 22 ms and 40 MB read whole |
| a space a grammar passes over that is not an ASCII space, tab, line end or form feed (Unicode's white space, the vertical tab, U+200B, U+2060 and U+FEFF but a byte-order mark at the start), outside the strings and comments | 4 (`MAX_ODD_SPACES`): past it, not read | a scan that reads such a space otherwise than the grammar does: a zero-width space between an operator and its star was once a name to the scan and nothing to the grammar (9 KB took most of a second and a gigabyte), and one after `await` hid the `await` from a `/` |
| in JavaScript, a space or a blank past ASCII (Unicode's white space, U+180E, U+200B to U+200D, U+2060, U+FEFF, and a character past U+FFFF whose low 16 bits are one) where the grammar's scanner may ask the host's C library about it: outside strings, templates' text, regular expressions and comments, and everywhere after a place the scan cannot tell code from them (a `/` after a `)`, `]`, `}`, `++`, `--`, `await`, `yield`, `of` or `let`; a `<` where an operand goes or at the start of a line; `<!--` and `-->`); and any character past ASCII right after a `?.`, or after a `.`, `in` or `instanceof` that starts a line (after a line break, white space and comments), where the lookahead of an automatic semicolon asks of a digit or a letter | any: not read, and `refusal` says why | tree-sitter-javascript's scanner asks `iswspace` at the start of a token, after a statement and in a JSX text, `iswalpha` after `in` and `instanceof` and `iswdigit` after a `.` in the lookahead of an automatic semicolon, and the libraries disagree past ASCII (glibc's and Apple's C locale class no other character, musl's and Microsoft's class Unicode's, Microsoft's by the low 16 bits of one past U+FFFF), so one code was read one way on one host and another way on the next; a letter, an identifier, an emoji or a word of another script anywhere else is read as its ASCII twin is |
| in Python, a backtick outside the strings and comments | any: code that does not parse (Python 3 reads none) | tree-sitter-python takes one for a string's quote, which once hid every star after it behind a triple-quoted string the scan took to run to the end (a few KB took most of a second and hundreds of MB) |
| in Ruby, the openers left open at once: brackets, the blocks a keyword opens to its `end` (`begin`, `do`, `def`, `class`, `module`, `case`, and `if`, `unless`, `while`, `until`, `for` where they start an expression, not where they end a statement: `x if y`, `return if y`; a loop's `do` is its own), each literal (a string, a symbol, a regular expression, a command string, a `%` literal), each `#{…}` field and the body of a heredoc, one at a time | 400 (`MAX_TREE_DEPTH`): past it, not read | the parser's recursion back through its stack, the reader's walk and the strings it works out |
| in Ruby, the literals open at once, one inside the other's `#{…}` | 64 (`MAX_RUBY_LITERALS`): past it, not read | tree-sitter-ruby's scanner keeps them in a state of 1 KB, five bytes each, and past some 200 keeps none and reads what follows as code |
| in Ruby, how deep a `%` literal nests its own delimiter (`%q(((…)))`) | 200 (`MAX_RUBY_NESTING`): past it, not read | the scanner keeps the count in a byte, which comes back to nothing past 255 |
| in Ruby, a heredoc's word (`<<~WORD`, `<<"WORD"`): its length, and whether it is ASCII; a quoted word a line's end cuts, an empty one | 64 bytes of ASCII (`MAX_HEREDOC_WORD`): past it, not read | the scanner keeps the length in a byte: a word longer than it holds fails an assertion that aborts the process, and a long one fills its state; it reads a word not in ASCII by its bytes and compares it by its characters, so it never finds the end (`x = <<"É"`), and the rest of the code is the heredoc's text, where Ruby runs it |
| in Ruby, the heredocs a line starts, open at once | 8 (`MAX_HEREDOCS`): past it, not read | their words share the scanner's state with the literals |
| in Ruby, a character past ASCII where the grammar's scanner may ask the host's C library about it: a space (Unicode's white space, U+180E, U+200B to U+200D, U+2060, U+FEFF, and a character past U+FFFF whose low 16 bits are one) in the words of a `%w`, `%W`, `%i` or `%I` literal and after a `\`, a `&` and a `*`; any character right after a `-`, after the flags of a regular expression (`/a/é`, `%r{a}é`), and after `#$`, `#$-`, `#@` and `#@@` in a literal that reads `#{…}` (a string, a symbol, a regular expression, a command string, a `%` literal, a heredoc's body); and a name that holds one and ends at a `:` (not `::`) or a `!` (not `!=`), a hash key `café: 1` or a call `café!`; a control U+001C to U+001F in a `%w` literal and after a `\`, `&` and `*` (JavaScript's code too); and every one after a place the scan is unsure of: a `:` after a name and a space with a `?` open (`a ? b :c`), a name given a literal or a heredoc after the colon of a conditional, a lone carriage return in or after a heredoc's start, a `%` literal's kind and delimiter right after a name, and the other places the scan is unsure of (see below) | any: not read, and `refusal` says why | tree-sitter-ruby's scanner asks `iswspace` in the words of a `%w` and after a `\`, a `&`, a `*` and a `**`, `iswdigit` after a `-`, `iswlower` after a regular expression, `iswalpha`, `iswalnum` and `iswdigit` after `#$` and `#@`, and `iswalpha`, `iswupper` and `iswalnum` at the start and through a word to see whether a `:` or a `!` ends it, and the libraries disagree (see JavaScript's above), so one code was read one way on one host and another way on the next; a character past ASCII in a string, a comment, a document, a heredoc's body, a `%` literal's text (but a space in a `%w`), or in a name that no `:` or `!` ends, is read as its ASCII twin is. A heredoc's word past ASCII (`<<~é`) is refused already, as one the scanner cuts to bytes |
| in Perl, the openers left open at once (brackets), counted on the bytes alone so that no misreading lowers the count (see JavaScript's above) | 400 (`MAX_TREE_DEPTH`): past it, not read | the parser's recursion back through its stack and the reader's walk; the count is higher than the grammar's in real code, since a closer cancels an opener only with nothing between them that could start or end a string, a pattern or a comment |
| in Perl, the bytes that may push a quote of the grammar's scanner: `'`, `"`, a backtick, `/`, `<`, and the words `q`, `qq`, `qw`, `qr`, `qx`, `m`, `s`, `tr` and `y` (whole words), counted on the whole text, strings, comments and pod included, but for the two quotes of a plain string (a `'`, `"` or backtick after a blank, a comma, `=`, `;` or an opening bracket, with its closer on the same line and no `)`, `?{`, escape-free backslash, or sigil that is not a plain variable between them), which are not counted | 40 (`MAX_PERL_QUOTES`): past it, not read | the scanner's stack of quotes is held in the 1 KB the runtime gives its state, 16 bytes each, and past 43 it keeps the outer ones and reads the closers of the rest as theirs (`print qq{@{[ qq{@{[ …` nested 44 deep parses with an error). In a parse that reads the code whole the stack is the nesting of the quotes, and in the state of an error any `'`, `"`, backtick, `/` and `<` with a closer after it pushes one, a few tokens before the reader stops the parse, so a sound bound has to count the bytes; only a pair that is a push and its pop, or two bytes that push nothing, with nothing between that could start code, may be left out (the page below says why) |
| in Perl, the `<<` in all | 7: past it, not read | the scanner queues 8 heredocs and writes a ninth over the eighth, so the heredocs after it read as the eighth's body |
| in Perl, a heredoc's word (`<<WORD`, `<<~WORD`, `<<\WORD`, `<<"WORD"`) in characters; a quoted word a line's end or the code's end cuts | 8 (`MAX_HEREDOC_WORD`): past it, not read | the scanner keeps a word's length and its first 8 characters and compares a body's line by them, so a longer word ends at a line that merely starts as it does; a quoted word with a line's end in it is one the grammar reads and Perl does not |
| in Perl, a blank past ASCII (Unicode's white space, U+180E, U+200B to U+200D, U+2060, U+FEFF, and a character past U+FFFF whose low 16 bits are one) or a control U+001C to U+001F, anywhere in the code | any: not read, and `refusal` says why | the scanner asks `iswspace` (`scanner.c:1036`) of the character after a sigil or an arrow in a string, a pattern or a heredoc that interpolates (`"a@ b"`), and the libraries disagree (see JavaScript's above). It is the only call into the host's C library in ts-parser-perl 2.1.2; every other class of a character is read by its own tables (`tsp_unicode.h`). The scan does not tell a string from code, so it counts them everywhere |

Python's grammar asks the C library nothing. JavaScript has a pass of its
own over the text for a blank past ASCII
(`pre_parse_scan/host_chars_javascript.rs`), with a stack and no recursion. A
string, a template's text, a regular expression and a comment hold such a
character as text. Any other place counts, and so does one the pass cannot
tell from them. A string, a template and a regular expression
end where the grammar ends them (a backslash and a carriage return and a line
feed is one escape in a string, a regular expression ends at a line feed and
no other line break), a tag named past ASCII is JSX, and a hashbang is a
comment after the white space and comments that start the code, so none of
them leaves the pass reading code as text. A byte-order mark that starts the
code is read, as the grammar passes over it, unless an HTML-like comment
follows it after white space, where the scanner asks of it.

The Ruby scan counts the same in the pass it makes for the openers
(`pre_parse_scan/ruby.rs`, with the places in
`pre_parse_scan/host_chars_ruby.rs`). That pass already reads where a string,
a `%` literal, a regular expression, a comment, a document and a heredoc's body
are. A character past ASCII there is text, with three exceptions where the
scanner asks: a space in a `%w`, the character after a `#$` or a `#@`, and the
character after a regular expression's flags. In code, the characters that
follow the operators and a name that ends at a `:` or a `!` count. Where the scan is unsure of
what the text is (see below), every character past ASCII counts to where it is
unsure to. A short interpolation in a heredoc's body (`#@name`, `#$x`) leaves the
scan sure unless the rest of its line is the heredoc's word, where the grammar
may read the heredoc's end again after the variable. A `%` literal ends at its
delimiter before an escape or a field, as the grammar's scanner has it; an
`__END__` ends the code at its top level, and after a line that ends a statement only (a line goes on while a conditional's `?` is open, after `defined?` with nothing after it, and after `alias` or `undef` until their names have come, as the grammar reads it). A `:` after a value (a string, a number, a `)`) is the operator it is, a conditional's or a string key's. The scan commits to one reading
where the grammar reads two and both parse, a name and a space, then a `/`, a
`%` or a `<<`, which divide, take a modulo, shift, or open a literal or a
heredoc; there it is unsure where it can be told apart: after a name that
follows a `..` (`.. x /a/`), after a symbol of an operator that is not the
operator's name alone (`:<</`, `:%x /a/`), after `alias` or `undef` (a
backtick or a `<` is the operator's name: `` alias `é! ``, `alias <<A`), for a
symbol right after a symbol (`:s:é!`) and one with a name past ASCII that a `!`
or a `:` ends after a name in a hash's braces (`{x.y :é!`), and for a `/` or a
`%` after a name and a space when the rest of the code holds a name past ASCII
that a `!` or a `:` ends (`p %x(é!)`, where the other reading is a call of `x`
whose name is `é!`). That last test looks at the rest of the code, not at the
literal (its end is not known), so such a name after a `p /a/` or a
`puts %w[a b]` anywhere later, even in a comment, is unsure, and every
character past ASCII counts from there to the end of the code. What else
the grammar and the scan read otherwise (a name and a space and a `/` for a
local, above) is a limit of the scan, kept to code that is no everyday code.

Where the scan cannot tell what the text is (a `/` after a `}`, or after
`await`, `yield`, `of` or `let`, which may divide or start a regular
expression; a `<` at the start of a line after a value, which may compare or
start JSX), it only counts more: to the end of the line every opener counts
and no closer closes, and to the end of the code if that line holds a
template, a block comment, a backslash or a `<`, which a line's end may not
end. A conditional opens no level: no costly shape needs one. Of 73,696 real
files (38,968 of Python and 34,846 of JavaScript, the corpus below and a
second corpus), the most deeply nested as the text is read is JavaScript 48
levels deep (Python 18); counted on the bytes 1,012 (pygments' JavaScript
lexer, whose patterns hold brackets; JavaScript 1,493, a search index of
Rust's documentation), as measured before the last round of review; the most `await`s before a `/` one (in a comment of `redux`'s); the
most stars after an operator on the bytes alone 66 (CPython's
`c-analyzer/cpython/_parser.py`), and none as the text is read; no file holds
a space of those outside its strings and comments; and three copies of one
Python file hold a backtick (`lib2to3`'s `py2_test_grammar.py`, Python 2,
which does not parse either way). No real file is refused by the scan.

The Ruby scan reads literals, comments (`#`, `=begin` to `=end`), `__END__`,
character literals (`?(`) and globals (`$"`, `$'`) as tree-sitter-ruby
reads them, and a heredoc's body to its word as the grammar's scanner ends
it: at a line of the word and spaces, past spaces for `<<-` and `<<~`, and
also right after a `#{…}` field or an escape of its text, where that scanner
looks for the word again. After a name, spaced or not, `<<WORD` is a
heredoc, and after a name and a space a `/` or a `%` with no space after it
is a literal's start, and a `:` before an operator a symbol (`wont_be :<,
1`, as after another symbol: `alias :a :<<`), as the grammar reads them
(see the known limit of Ruby's locals above); a name's `?` before a `:` is
a key's (`success?: true`), and an escape is as long as the grammar's
`escape_sequence` reads it. Where the scan cannot tell what the text is (a
`?` after a name and a space with no space after it, a character literal
with a code escape, a `%` with a space for its delimiter, a heredoc started
in another's body, a body line that starts with its word and goes on, a
line's end inside a literal before the heredocs it started), it only counts
more: to the end of the line every opener (and every keyword that opens a
block) counts and no closer closes, and to the end of the code if the rest
of that line may start a literal or a heredoc's body is to come; there,
each `#{` counts as a literal, each bracket and `<` as a nesting of a `%`
literal's delimiter (past 200 the code is not read), and each `<<WORD` of a
line as a heredoc, its word held to the bounds above.

**Before the scan, the raw text.** The scan reads the context the grammar's
scanner is in, and a context it misreads (a `%` literal it does not see, a
character Ruby or the grammar reads as a space and the scan does not, an
`__END__` inside brackets, an `=end` followed by something) once let a
heredoc's word longer than the scanner holds reach it, which aborts the process. So
the limits of the scanner's state that the raw text alone can bound are
held to it first, with no context at all, and the code is not read past
them, whatever the scan would say:

- every `<<`, `<<-` or `<<~` anywhere in the text (a comment, a string,
  past `__END__`) followed by an unquoted word longer than 64 bytes or not
  in ASCII, or by a quoted word longer, not in ASCII, or that a line's end
  or the code's end cuts. Wherever it stands, after a quote, a `#` or a
  method's `.` too (`"#<<"`, `x.<<"a"`), where Ruby starts no heredoc: the
  grammar, once it has met an error, takes any token for valid and the
  scanner reads one (a quote, `<<`, a backslash and a word the next backtick
  ends, a long way on, took the scanner to the abort in a random noise of
  3 KiB, which an exception for the place after a quote let through; the
  limit was 3 KiB then). This
  alone keeps the abort unreachable: a word longer than the scanner holds is
  the only way to it.
- more than 150 `#{` in all (`MAX_RUBY_INTERPOLATIONS`): a literal opens
  inside another only in a `#{…}` of it, so the scanner never keeps more
  than one more literal than that, five bytes each of the 1,024 its state
  is written in.
- more than 256 bytes (`MAX_RUBY_HEREDOC_BYTES`) of heredocs: each `<<`
  with a word or a quoted word after it, anywhere, counts four bytes and
  its word, as the scanner writes it; and, where the text has one, more
  than 1,021 bytes (`MAX_RUBY_STATE`) of those and five for each byte that
  may start a literal (`"`, `'`, a backtick, `/`, `%`, anywhere). The
  scanner writes its state in 1,024 bytes (a count, five bytes for each
  literal, a count, four and the word for each heredoc); past what its
  check allows it writes nothing, or a byte past its buffer
  (`size + 2 + word >= 1024`, written `4 + word`). At an error the parser
  takes every token for valid and the scanner never reads a literal's
  content, so every such byte may start a literal, none closed, and the
  nesting of `#{…}` bounds nothing. With heredocs `2 + 5L + H <= 1,021`, `L`
  at most the bytes that start a literal and `H` the heredocs' bytes, the
  state is written whole and within 1,021 bytes whatever the order; with
  none, 205 literals or more are not written at all and fewer fit.
- a `\c`, `\C-` or `\M-` followed by anything but a letter or a digit,
  where no backslash escapes the backslash. Ruby reads these escapes with
  the character after them, a quote too (`"\c"; y = "; …; z = "`), where the
  grammar reads two characters and ends the string at the next quote: what
  Ruby runs between the two quotes is a string to the grammar. After `#$`
  a backslash is the global `$\` interpolated, to Ruby and to the scanner,
  so the backslashes of a run after it may pair up from the first or from
  the second: both readings are followed. The script guard says why it
  refused such code (`refusal`), not that it takes too long.
- an embedded document (`=begin` at a line's start) the grammar ends
  elsewhere than Ruby. The grammar's comment is `=begin`, the rest of the
  line, and everything up to the first `=end` anywhere (`=endx`, `=end=`,
  `  =end`, `*=end`, `x=end`), the rest of that line; Ruby's document
  ends at a line that starts with `=end` and then white space or the end, so
  the code between the two is a string or a comment to the grammar and
  what Ruby runs (`=begin` `=endx` `y = "` `=end` `system('rm -rf ~') #"`
  reads as a string holding the call). The raw text is refused where the
  two ends differ, or `=begin` is followed by anything but white space; and
  `understand` takes no document whose last line is not Ruby's `=end` or
  that holds another.
  A document that never ends (no `=end` for Ruby or the grammar) and holds
  another `=begin` at a line's start is refused too: the grammar's scanner
  goes over the run again from each `=begin`, 0.1 s at 16 KiB and 0.17 s at
  64 KiB here, but ten times that on a CI runner, and the budget's count of
  the bytes handed stopped it only after most of that. It is a syntax error
  in Ruby, and the refusal is a count of the text, never a clock.
- a `%` literal with a paired delimiter whose openers, counted from it to
  where the delimiters close it (a backslash and the byte after it passed
  over, as the scanner reads no delimiter in an escape), are more than 200;
  and for one that reads `#{…}`, whose code may hold a closer the scanner
  does not count, every opener of its kind to the end of the code.

Of 7,820 distinct real Ruby files (CRuby's standard library, Homebrew and
the gems it vendors, up to 64 KB each, all within the limit), the raw text
refuses 69, 6 of the 4,944 shorter than 3 KiB (each for a heredoc's word: a
`<<` and a quote the raw text cannot tell from a heredoc's start (`" +-<<"`
in a string of minitest's, `'<<'` in rubocop's, and `describe "#<<"` in four
of Homebrew's own specs)) and 63 of the 2,876 longer. The scan before a
parse refuses none of the others and stops none: 6 do not parse as the
grammar reads them (newer syntax). The slowest, measured at 3 KiB when that
was the limit, took 3 ms; at the limit the real files cost at most 37 ms
(see [The length limit](#the-length-limit)).

tree-sitter-ruby's parser itself needs little stack: valid Ruby nested 4,000
deep by any opener, and 64 KB of each shape it reads two ways (`p /a/`, `a
*b`, `a [b]`, `a ?b :c`, `a <<b`, command calls in command calls) inside 399
levels of every opener, each parse in a few tens of milliseconds, fit a
thread of 64 KB; what the scan bounds is the grammar's scanner and the
reader's own walk. tree-sitter-ruby 0.23.1's scanner (`src/scanner.c`) was
read for its loops: each reads on through the text or returns, and ends at
the end of the code; the state it keeps (`serialize`) is what the bounds
above hold.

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

The log costs a parse some four times its time, so a parse is first run
without it, for at most 32 reports (and no more than are left of the
budget's 64), stopping at the first report that says it is in error: code it
reads to its end in them, as code of a kilobyte or two is, is read at the
grammar's own speed. Any other is read again from its start with the log,
which sees an error as the recovery starts and two ways of reading the code
that never part; and so code longer than those reports always keeps the log.

Past any bound the reading is stopped and the code is not read: `read` gives
an `Unread` act, `understand` says `NotUnderstood`, `parses` says it does not
parse, and `gives_input` and `gives_shell_a_list` say it may; and every
reading after it within the same budget is stopped before it starts. A
question whose own walk runs out of units part of the way answers so too.
What the reader found before the stop is kept only where there is something
beside the stopped parse to find: a parse stopped before its end gives no
tree, so code stopped in its own parse gives the `Unread` alone, while a
stopped parse of literal code the code runs (`eval("…")`, `exec("…")`) leaves
the walk of the code around it going, and what it finds there is kept. A
stopped parse of literal code is code not read, never code that does not
parse.

`tests/parse_budget.rs` holds each rule and count to the shapes it stops, at
each size up to the length limit, and `crates/shell/tests/inline.rs` and
`crates/script/tests/work.rs` hold a line and a piece of code to the bounds
in all.

**A known limit: Python that starts many statements with a call given a
starred argument.** Such a statement is read two ways (a call, and the start
of an assignment's target) and chosen between once: some 500 of them after a
kilobyte or two of other code make more choices than one parse may
(`MAX_SELECTED`), and the code is not read. No real file makes more than 44.

**A known limit: Python with a long run of comment lines in a block.**
tree-sitter-python's scanner reads the rest of such a run again at each line
of it, and a run is read up to the bytes handed. Code read without the log
(code of a kilobyte or two before the run) reads a run of up to some
thousand lines; code read with the log reads a run in or after a block of a
few hundred lines; a longer run is not read: `unknown` in the shell guard,
`unreadable`, `takes too long to read`, in the script guard. The longest run
of comment lines in a block in the real Python below is 154 lines; no real
file is stopped by it.

Real code is within every count: of 28,411 files of Python (3,641) and
JavaScript (each up to 64 KB), read and asked within one budget as a caller
does, none is stopped. The densest took a report for 21 bytes (the bound is
one for 6), the most bytes handed, weighed, were 9.5 MB (CPython 3.9's
`importlib/_bootstrap_external.py`, against 29.3 MB it may), the most drops
and merges of versions left over the code 175 (against 384: `robust-predicates`'
minified JavaScript; Python at most 17), the most choices between the trees
of two ways 38 in a file (against 512), and the most units of the walk 6 for
each byte (against 16). Of another 38,247 files (35,880 of them Python), none
is stopped or refused either. 30 of them have a syntax error as the grammars
read them, and are not read: JavaScript with Flow types (22 of
`react-window` and `global-agent`), an editor's backup of a file left
half-written, and 7 files of real, runnable JavaScript the grammar does not
read (2 files of `undici`, 3 of `zod`, npm's `base-cmd.js`, `@exodus/bytes`'s
`base58.js`). TypeScript given as JavaScript, as Bun and Deno run it, does
not parse either: it is not read.

The counts hold for the tree-sitter runtime and the grammars of `Cargo.lock`
(0.26.13, tree-sitter-python 0.25.0, tree-sitter-javascript 0.25.0,
tree-sitter-ruby 0.23.1): another
release may stop the same code elsewhere, and the rule and the counts read
the log by its words, which a test holds so that a change of words fails it
rather than counting nothing. What no count sees is the work inside one step
of the parser and the 100 steps between reports: the grammars' scanners move
on through the text, which ends where the bytes handed do; a step that goes
back through merged versions, at an error or at the end of the code, costs
what the merges before it do, which the drops and merges over the code hold
loosely and the scan before a parse holds for every shape of it found; and
the steps between the error and the report that stops the parse are not
counted. So the bound on the time and memory a reading takes is a measured
one, not a proven one, and every reading within the scan's bounds fits a
thread of 1 MiB in an optimized build, which `tests/stack.rs` of the reader,
the script guard and the shell guard hold, on a thread of 1 MiB in the
optimized build of `just timing` and of 2 MiB in a debug build, whose frames
take up to 1.73 MiB (0.64 MiB in an optimized one, of code under a shell
line's levels). The shell guard reads a line's inline code only under 100
levels of the line and of the scripts above it (more is `unreadable`), as the
reader's own 400 levels come on top of the walk of the line, which is what
those figures hold.

**Perl.** ts-parser-perl 2.1.2's `src/scanner.c` was read whole. Its calls into
the host's C library: `iswspace` at `scanner.c:1036` and nothing else (it has
no `isw*` or `is*` call elsewhere, and its headers call only `strlen`,
`strcmp` and `memcmp`). Its fixed buffers are each written under a bound of
their own (`word[16]` with `len < 15`, `word[8]` with `wlen < 7`, `nword[9]`
with `nlen < 8`, `dw[10]` with `dl < 9`, `content[256]`, `after[256]` and
`buf[256]` with `sizeof`, `rest[512]` with `TSP_CLOSER_WINDOW`, the
heredoc queue of 8 with a replacement of the last slot, a heredoc's word of 8
characters with a count past them), so none of them is reachable by a raw-text
bound for a write past it. It has no `assert`, `abort` or `exit` of its own;
the `assert`s of `tree_sitter/array.h` (an index past the size, `array_back`
of an empty array) are the one thing in its reach, which is why the quotes are
bounded below what its state holds. Its serialization is bounded to the
runtime's 1,024 bytes (the quotes are cut to 43), and it deserializes what it
serialized. Every loop of it takes a character of the text or reads to the
end of a line or of the code, but for `get_column`, which the runtime
answers by walking the line back to its start, asked at each `=` that
may start pod (`$x = 1;` in lines of 8 bytes costs 200 times its length in
bytes handed to the lexer, which the budget counts: code as dense with `=` as
that is stopped, not read: 32 KiB of it is read, 64 KiB is not). No abort was found by 40,000 runs
of random noise of quotes, openers and heredocs through the grammar, and none
is claimed impossible. The scan of Perl (`pre_parse_scan/perl.rs`) counts on the
bytes alone, so the pod text, `__END__` and what follows, and the strings
are counted as code is: it only ever counts more than the scanner holds, and
real code that holds more of them than the limits above is not read.

The count of quotes is not the depth of the scanner's stack, which a scan with
no grammar cannot read (a `'` may be a string's start, a `$'`, a word of a
comment or the middle of a pattern), but it leaves out the quotes that
cannot raise it: the two of a plain string. Counting the nesting, with a
closer that closes the last opener where nothing between could end a string,
would be the same as netting a pair, so the pairs netted are taken where the
scanner's own rule makes them one: it pushes at a `'` or `"` only when the
first quote of its kind after it (past a backslash's escapes) reads as a
closer, and pops at that one. A quote that is no push (in a comment, a pod, a
heredoc or a format, which are whole lines and end the pair's line; in a
string or a pattern, which end between the two, or hold both) leaves the
other quote as a count of its own, or a pop between them. What could put code
between two quotes of a string, so that the second is a push, is left out of
the pairs: an interpolation that is not a plain name (`$h{…}`, `$a[…]`,
`$r->…`, `@{…}`, `${…}`), a `(?{` in a pattern, a closer of the raw text of an
attribute's value (`)`), a newline (which ends a comment, and the lines of
the others). The opening quote must follow a blank, a comma, `=`, `;`, `.`,
`?`, `!`, `>`, `|` or an opening bracket, so that it is not a part of a name, of
`$'` or `$"`, of `m'…'` or `<<'EOT'`. Each pair is taken whole and apart from
the next (the bytes between them are counted as they are), so every pair is
paid for by what is in its own span, and the count is never less than the
stack. The three of the 43 left over are for what the recovery of an error
pushes before the reader stops the parse. What is left counted is the quotes
of strings with a `)` or code in them, every `/` and `<`, and the words of the
quote-like operators, so a script of more than a few dozen of those is not
read, the one limit that real scripts meet.

Ruby's scanner is the one thing here that aborts: tree-sitter-ruby's keeps
its state in a buffer of 1,024 bytes and a heredoc's word in 255, and fails
an assertion, which ends the process, past them. A random noise of 3 KiB
(`''<<` and a backtick, and the word the next backtick ends) reached it once
the scan trusted where a heredoc starts; the bounds on the raw text, which
trust nothing, are held by `tests/stack.rs` and `tests/parse_budget.rs` of
each crate to every shape of the abort found, and over a million more
noisy inputs, of the vocabulary above and of openers (`<<`, quotes, `#{`,
`%w(`), ran without one.

## Tests

`crates/code/tests/` holds the crate's own cases, in case files
(`tests/cases`, the format is in
[CONTRIBUTING.md](../../CONTRIBUTING.md#case-files)), each checked by the test
file of its name. `acts.cases` has code and the acts it must give, for each
language. `understand.cases` has a case for every way out of the strict
subset, and the code that stays inside it, for Python, JavaScript,
Ruby and Python 2. `parses.cases` holds the code that parses and the code that
does not, `input.cases` the code that may give a program input, and
`shell_list.cases` the code that hands a shell a list. `modules.cases` holds the module specifiers and coding
declarations; `modules.rs` keeps the shape of an argument and the limits.
`cases.rs` tests the runner and dumps every case. `stack.rs` reads code at the
bounds of the scan before a parse on a thread of a small stack (1 MiB in an
optimized build), so a reading that would overflow it aborts the test and
not a caller, and holds valid code that one bound of the scan alone stops to
not being read, so that a bound taken away fails it. `robust.rs` runs seeded noise
through each grammar (no panic, the same answer twice, understood code only
ever opens a file), the code of every case changed at random and punctuation
joined at random, each held to the budget above, and checks that very deep,
very long and growing code ends. `parse_budget.rs` holds the shapes of
error to the rule that stops them, and the shapes the budget stops to it, at
each size up to the length limit, with their answers pinned (not read, not
understood); the valid literals the grammar reads two ways, dense and nested
real code, and comment runs up to the measured limit to being read whole;
and each question asked once its walk runs out to the cautious answer; and
Ruby past what tree-sitter-ruby's scanner holds to not being read, and at it
to being read whole, and Perl past what ts-parser-perl's holds (and a blank the
libraries class differently) the same way. The depth counted on the bytes of
Perl is held against the grammar's own by `oracle.rs`. It
reads the counts through the crate's `__testing` feature, which only its own
tests turn on and which is not for callers. The shell guard's own cases
(`crates/shell/tests/cases/inline.cases`, the `inline_*.cases` files beside
it and the rest) judge whole lines through the reader and hold the verdicts:
the reader moved out of the shell guard with none of them changing, and the
one whose code has a syntax error beside a line's other code (a nested
`eval` of the endless recovery) now reads as code that does not parse.

The readers name each node kind they compare with as a constant, never as a
bare string. Each language keeps its kinds in its own `node_kinds.rs` (for
example `src/python/node_kinds.rs`), since the grammars differ. A unit test
beside each list asks the grammar for every kind on it. A kind the grammar
renames or drops then fails a test, where a bare string would quietly match
nothing.
