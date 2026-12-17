# Splitting

Part of [the shell guard's design](../shell.md).

The line is split with the grammar of the shell that runs it. The caller says
which shell, with `Shell::Posix`, `Shell::PowerShell` or `Shell::Cmd`.
`Shell::for_program` maps a name such as `/bin/zsh` or `pwsh.exe` to one. The
parsers are tree-sitter's bash, PowerShell and batch grammars.

- Chains (`&&`, `||`, `;`), pipes, substitutions (`$(...)`), loops, blocks and
  subshells are walked.
- **Every branch counts**, whether or not it would run. `false && rm -rf ~` is
  risky.

## Where a grammar reads a line differently

- Where a grammar reads a line differently from the shell, the shell wins.
  A POSIX line's backslash-newlines are joined first, so `r\<newline>m` is
  `rm`. cmd's built-ins also split arguments at `,`, `;` and `=`. PowerShell's
  stop-parsing token `--%` hands the rest of the line up to a `|` or the end
  of the line to the program as written, and the program splits it by its own
  rules: by the C runtime's (white space between words, double quotes around
  one, `\"` a quote, backslashes before a quote halved), or, for `cmd`, not
  at all, as it runs the text as it is (`git --% push --force` is
  `git_remote`, `cmd /c --% rd /s /q C:\Users\me` a `delete`); a `>` there is
  the program's argument, a typographic quote is no quote, and `%NAME%` is the
  environment variable, a known place (`%USERPROFILE%`) or only known when it
  runs. When the command after cmd's `/c`, `/k` or `/r` starts with a quote,
  cmd drops the first and the last quote of it unless `/s` came before, there
  are just two, white space and none of `&<>()@^|` is between them, and what
  is between them is a program it finds; whether it finds one is not known
  here, so then both readings are judged (`cmd /c --% "rd /s /q C:\Users\me"`
  is a `delete`). What follows a `|` after `--%` is read as a script of its
  own, not as the next stage of the pipeline. PowerShell does not hand a
  native program an unquoted `$null` at all, nor an empty `$()` or `@()`, nor
  what a pipeline that ends in `Out-Null` gives, so the arguments after it
  move up (`git $null push --force` and `git (Out-Null) push --force` are
  `git push --force`); a cmdlet (a name of an approved verb, a dash and a
  noun, or a built-in `-Object` cmdlet) binds it, and `'$null'` is a file of
  that name. PowerShell reads a space that is not an ASCII one (U+0085, U+00A0,
  U+1680, U+2000 to U+200A, U+2028, U+2029, U+202F, U+205F, U+3000) as a
  space, a typographic quote (U+2018 to U+201B, U+201C to U+201E) as a quote
  and an en dash, em dash or horizontal bar at the start of a word as `-`,
  which its grammar does not, so a line, and each script it runs, is written
  with the ASCII ones before it is parsed (`Remove-Item<U+00A0>C:\Windows
  -Recurse` is a `delete`, `iex –Command $x` is `unknown`); inside a string
  they are the text it holds, as they are after a backtick, in a comment and
  after `--%`, but a `$( … )` in a double-quoted string or a `@" … "@`
  here-string is code again. A here-string opens only at the start of a word
  with nothing after its marker on the line (`ssh me@"host"` is a word with a
  string in it).
  PowerShell takes the letters of a number in any case (`1MB`, `0X1F`, `1E3`,
  `10L`), its grammar only in lower case, so a line is also written with the
  letters of each number in its code in lower case before it is parsed
  (`powershell/numbers.rs`): a number starts after white space, a bracket, a
  separator or an operator and ends where its word does (`a1MB` and `1MBx` are
  words, left as written); text in quotes and comments is left as written,
  but a `$( … )` in a double-quoted string is code, followed to the `)`
  that closes it (`-like "*$(Get-Date -f yyyy)*"`); a line the scan cannot
  follow (a here-string, a quote or a `$( … )` that does not end, `$( … )`
  nested more than 64 deep) is left whole, for the grammar to fail on.
  `Where-Object { $_.Length -gt 1MB }` is read as `-gt 1mb`.
  PowerShell's grammar knows `>`, `>>`, `2>` to `6>`, `*>`
  and their doubled forms as redirects, but lexes `1>`, `7>` and a `>` glued
  to its word (`echo x>f`, `echo x 1>f`) as words; the guard reads each as the
  redirect it is, with the stream number dropped, and the file glued to it or
  the next argument as the file it writes (`echo x 1> ..\x.txt` is an
  `overwrite`); a word glued to the `>` that the grammar lexes as a
  parameter (`git log --format=%h>..\x.txt`) is read the same way, with the
  part before the `>` kept as the parameter. A `1>` followed by a parameter
  (`git reset 1> --hard`) is `unknown`: the guard keeps the parameter an
  argument and cannot tell whether it is the file. The grammar also knows
  `<` as a redirect, but PowerShell reserves it and refuses the whole line
  (below, under [What cannot be read is risky](unknown-values.md#what-cannot-be-read-is-risky)),
  so it writes nothing. PowerShell reads `$HOME\.ssh\id` as one word but its
  grammar fails at the backslash, so such a word is put in quotes first. A cmd
  "comment" that hides a command is read as that command, or cannot be
  read (below).

## How cmd reads a line

- cmd's first word is read as cmd reads it, not where the grammar ends the
  name (it reads `C:\Windows\System32\cmd.exe` as `C` given
  `:\Windows…`, and `r^d` as `r` given `^d`). The word is every piece that
  touches the name, with the carets taken off and the variables that name a
  known place put in (an unknown one leaves the program `unknown`). cmd
  ends the name at a `,`, `;` or `=` outside quotes as at a space
  (`shutdown,/s` is `shutdown /s`). It then looks for a built-in at the
  name's start: the whole name, or the part before the first `+`, `/`,
  `[`, `]` or `(` (`rd/s/q`, `echo(x`), or the part before the first `.`, `\` or `:` (`echo.x`,
  `cd..`, `cd\x`); the rest of the word is the built-in's first argument,
  and `echo` drops the one character after its name (`echo.DROP TABLE t`
  says `DROP TABLE t`). In the last case cmd runs the file the word names
  when there is one, which only the disk can say, so a word that names a
  program (`dir.bat`, `echo\..\..\Windows\System32\shutdown.exe`) is
  read both ways and the riskier counts; each reading may be the one that
  does not run, so a `cd` among them may not have moved the line. Read as
  the built-in, a `call` found so (`call.bat`) runs the program the rest of
  the word names, read both with the character that ends the name (`.bat`)
  and without it, as `echo` drops it (`bat`; `call.rd /s /q C:\Windows` is
  the `delete` of `rd`); a `for` found so (`for.exe`) whose next word starts
  neither a loop variable (`%`) nor an option (`/`), with that character or
  without it, is a syntax error cmd refuses, and runs nothing, when the rest
  of the word is one piece the line shows whole (`for.;%%i in …` may start
  a loop variable after the delimiters). Any other (`call.`, `for. %%i in
  …`, `for.;%%i in …`, `if.exe`) is a `call`, `if` or `for` the guard
  does not read (below). Any other
  name, quoted or not, is the path of a program, judged by its last part as
  the bare name is (`%SystemRoot%\System32\cmd.exe /c …` is `cmd /c …`).
  A drive with no folder after it is read past too: cmd and PowerShell run
  `C:shutdown` from that drive's current folder, which for an elevated cmd
  is `C:\Windows\System32`, so it is `shutdown`. Windows drops the dots and
  spaces that end a file's name, and the guard does too
  (`shutdown.exe. /s` is `shutdown /s`). PowerShell runs a program's
  `.ps1` shim (npm installs `npx.ps1`) by its name, so a program named
  `X.ps1` there, bare or by a full path, is judged as `X` (`rm.ps1 -r C:\`,
  `cdk.ps1 destroy`, `C:\nodejs\npx.ps1`); one named by a relative path
  (`.\scripts\format.ps1`) is the project's own script, and stays that.
  A `/` outside the quotes ends the name (`cmd/c`) unless it follows a
  drive (`C:/Windows/System32/shutdown.exe` is `shutdown`); one after a
  folder in a name with no quotes (`C:\Windows/System32/shutdown.exe`)
  may end it or not, so both are read. One inside the quotes is part of
  the path.
- cmd reads a `^"` outside double quotes as a quote character that opens no
  quoted text, and the grammar as a quote that does, so the grammar is
  handed the line with each such quote written as a letter, the same
  length, and the words are read from the line as written: `echo ^" & echo
  x & echo ^"` is three commands. A `^^` is a caret, so a quote after it is
  a quote, and a caret before a line break joins the next line and escapes
  its first character, a quote among them, where the line is split at its
  operators too (`set x=^<LF>" & rd /s /q C:\Users\me` is two commands; a `^` in double quotes is a character, and a redirect after
  the value of a `set` creates or reads its file).
- A caret and a line break inside a word join the lines: the word goes on
  (`r^<LF>d /s /q C:\Users\me` is `rd`), where the grammar ends the word at
  the break or reads the rest as a statement of its own. The grammar is
  handed the line with the break a caret joins written as a space, and a
  piece after it touches the one before it when only that caret and break
  are between them, so the first word, the arguments and the carets taken off
  all read as cmd reads them. A caret and a break followed by white space
  or another break after a command's first word escape it, and the guard
  cannot be sure how cmd then reads the word (`r^<LF> d` may be `rd`): the
  line is `unknown`, and the word is still read as it ends at the white
  space. A label, a `::` comment or a `rem` that holds a caret and a break is
  one cmd may skip with the line after it or run that line as a command, and
  the guard cannot tell which: the line is `unknown`, and the text after the
  break is read again as a command, as it was before the lines were
  joined. That holds for a `rem` however cmd takes it for the command: the
  grammar reads `rem x` as a comment, but `rem.x`, `rem/x`, `rem,x`, `rem;x`,
  `rem=x`, `@rem.x`, any case, and a name with carets (`r^em`) are a command
  word, or a comment that ends before the delimiter, and the rest of the line
  is skipped just the same. The text after the break is read as cmd's first
  phase reads it (a quote a caret escapes is a character, a `%…%` is put in),
  with the lines a caret joins read as one, not as it is written. Where the grammar cannot read the line with the lines joined (a
  caret and a break at the start of a statement) it is read once more with
  the lines apart, so what that finds is still found. A line in a chain of
  them that holds only a label, a comment or a `rem` finds nothing when it is
  read again, and the line after it is read from where it ends, so a chain is
  read once, not once for each line of it (a line with a quote, a `%`, an
  operator, a parenthesis or a `'VBS` marker in it, or one in a `( … )` block,
  is read as before).
- cmd puts in the value of each `%name%` before it reads the quotes, the
  carets and the operators, so the guard reads a line as cmd's first phase
  leaves it. On a command line a `%` that closes a name no variable has stays
  in the text and starts the next pair (`%%CD%` is a `%` and the value of
  `CD`); no variable has an empty name or one with white space in it. A caret
  before a part of a value that is nothing (`^%CD:~0,0%"`) escapes the
  character after it, a quote among them. Only a variable cmd defines itself
  (`CD`, `DATE`, `TIME`, `RANDOM`, `ERRORLEVEL`, `CMDEXTVERSION`,
  `HIGHESTNUMANODENUMBER`) is known to be there, so only its `:~N,0` is
  nothing, with `N` a `0` or digits after an optional `-` and no zero before
  them (`:~+0,0`, `:~08,0` and `:~-0,0` are read another way, or not known to
  be read as nothing); an ordinary variable (`PATH`, `HOMEDRIVE`,
  `USERPROFILE`, `TEMP`) may not be defined, and a name no variable has stays
  in a command line as it is. Those variables are not defined with command
  extensions off, so a line that holds `/e:` before anything but `on`, or `/y`,
  in any shell (a `cmd` launch among it), reads them as it does an ordinary
  one. A line cannot say whether the cmd it is run in has them off, which
  the registry sets, so a caret before a part of one that is nothing
  followed by a quote, a caret, an operator or a line break
  (`^%CD:~0,0%"`) is read both ways, as the caret escapes that character or
  the `%`, even after `/e:on`: the line is `unknown`, and what each reading
  finds is found. The line is read both ways once, whole: each text the guard
  reads again inside it (a `call`, a comment) is read the way the line is
  being read and not both ways again, so a line costs twice one reading, not
  twice for each such text inside it. A caret before several parts that may each be nothing may
  escape the first character after all of them, so the guard reads past the
  whole run, not its first part. Whether any other name is defined the line
  does not say, and a pair that is not one moves where the next starts, so a line is `unknown`
  (on top of what is found in it read the other way) when one reading finds a
  quote, a caret or an operator the other does not: a name or a replacement
  with one in it (`%CD:"=%`, `%X:a=& rd x%`), `%CMDCMDLINE%`, which is the
  line cmd was started with, a name that may start a pair where another
  closed one (`%NOPE%CD:"=%`), and a caret before parts of a value that may
  all be nothing when a quote or an operator follows them. This holds for
  every command, not only the value of a `set`, and for the text of a
  statement the guard reads again on its own (a `call`, an `if` or a `for`
  after an operator or spelled with carets, a comment with `'VBS`): that text
  is read as cmd's first phase leaves it too, a quote a caret escapes being a
  character, not as it is written.
- The batch grammar reads an `if` or a `for` only at the start of a line:
  after `&&`, `||` or `|` it is a command named `if` with its condition and
  body as arguments. The guard splits that command's text again on its own,
  so `ver && if exist q rd /s /q C:\Windows` is the `delete` that
  `if exist q rd /s /q C:\Windows` is. Nor does it read a `call`, `if` or
  `for` spelled with carets (`ca^ll`, `i^f`), which cmd takes off first:
  that command's text is split again with the carets of its first word
  taken off. A `call` of the program `call` (`call call rd /s /q C:\x`)
  runs the command after it, so the text from the second `call` is split
  again the same way. A `,`, `;` or `=` ends such a first word as a space
  does (`ca^ll,rd …` and `call call,rd …` are `call rd …`). A command the
  guard still reads as the program `call`, `if` or `for`, spelled some way
  it does not split again (`call^,rd …`), is `unreadable`; a `call` of a
  label (`call:sub`) runs no program. Each text split again counts against the line's
  budget of nested script text, so a line of `f^or … do f^or … do …`,
  where each command holds the rest of the line, is `unreadable` past it
  instead of read once for each command. A `for` typed at the prompt
  (`for %i in …`, not `%%i`) is not read by the grammar and is `unreadable`
  wherever it stands.
- The guard trusts two kinds of comment, both of which cmd skips: the `rem`
  command spelled `rem` or `@rem`, in any case, then a space, a tab or the
  end of the line, which skips the rest of the line, `&`, `|` and a `'VBS`
  included, and `::` at the start of a statement, a label that never runs.
  cmd takes `rem` before its other delimiters too; the guard judges those as
  text cmd runs, a false alarm at worst. Only the trusted ones judge
  nothing. The batch grammar's `comment` token reads more as a comment
  running to the end of the line, all of it text cmd runs: any line with
  `'VBS` after a space or a tab (a marker for files that are also VBScript;
  to cmd, one more argument, so `rd /s /q C:\ 'VBS` deletes the root of the
  disk), `%#…#%` (a variable to cmd), `<#` (a redirect from a file named
  `#`), a `:` that `::` does not start, and a `::` right after a label in a
  `( … )` block, where cmd runs the line after a label as a command (and
  more in a block, below). A comment with `'VBS` is split again with a caret
  before each `'VBS` outside double quotes, which cmd takes off, so the
  grammar reads the command cmd runs and the line gets what it gets without
  the marker (in `&` chains, `( … )`, and `if`, `else` and `for` bodies
  alike). A `'VBS` in double quotes keeps a caret there, so a line with one
  the grammar may read a comment for is `unreadable`, as is every other
  comment the guard does not trust: what cannot be read is risky. Each text
  split again counts against the line's budget of nested script text, and
  has no unescaped marker left, so it is split again at most once more.
  After `goto`'s label the comment is words `goto` ignores, but cmd still
  ends the statement at a `&`, `|` or redirect in them: such words are
  `unreadable`. A `rem` spelled with another character after it (`rem.`,
  `rem/`) the grammar does not read as a comment; with a `'VBS` it is split
  again and judged as the command the guard reads, which may find more than
  cmd runs.
- In a `( … )` block cmd does not always skip a label (`:name`, which the
  grammar reads to the end of the line, `&` and all) or a `::`: it runs a
  line as a command when the line above ended with a label it skipped,
  wherever that label stands (at the end of an `&` chain, in an `if`, `else`
  or `for` body, or joined to that line by a `^`), and runs every command
  joined to it. Any statement of a block but its first may be such a line,
  so a label or `::` there that holds an `&`, `|`, `<` or `>` outside
  quotes, a `%` (a variable may hold any of them), or a `^` at the end that
  joins the next line to it is `unreadable`: `(`, `:a`, `:b & rd /s /q C:\`,
  `)` on four lines runs the `rd`. Without those it stays a label, which
  runs nothing; outside a block, and as the first statement of one, a label
  judges nothing.

## Fish, and the words after a redirect

- Fish has no grammar here. The commands it is given (`-c`, `-C`) are read
  with the POSIX grammar after they are spelled the way POSIX reads what fish
  reads (below), and what the grammar cannot parse comes back risky.
- The bash grammar reads every word after the operator of a redirect as one
  more file (`rm 2>/dev/null -rf ~`, `command >out rm -rf ~`) and the shell
  only the first: the rest are arguments of the command, after the ones
  written before the redirect, so the line is read as `rm -rf ~`. The same
  for the words after a here-document's delimiter on the line it starts
  (`rm <<EOF -rf ~`) and a redirect the grammar holds inside a
  here-document's (`cat <<EOF > out -n`). On a list, a pipeline or a
  negation they are the last command's, as the redirect is. A group, a loop,
  a subshell or a function takes no arguments, and the shell refuses such a
  line (`{ ls; } > out rm -rf ~`): it is `unreadable`, `has words after a
  redirect that cannot be read`. So is a declaration (`export`, `declare`,
  `local`, `readonly`, `typeset`) or an `unset` with words after the file of
  its redirect (`export 2>/dev/null FOO=1`): the shell runs it, but the
  grammar reads it as no plain command, and the guard does not give it the
  words back. A `{NAME}` stuck to a redirect operator (`exec {fd}>out`,
  `exec {fd}>&-`) is where bash puts the descriptor it opens, not an
  argument.

## Hidden names

A POSIX wildcard skips a name that starts with a dot, so `rm -rf *git` leaves
`.git` alone. A line can switch that off, and then `*git` takes `.git`: bash's
`shopt -s dotglob`, zsh's `setopt globdots` (also spelled `dotglob`),
`set -o globdots`, and a non-empty `GLOBIGNORE` (bash turns `dotglob` on for
it). Once a POSIX line has turned one on, every later pattern in that shell is
judged as core judges a PowerShell or cmd wildcard: it can match a leading dot
(see [Core](../core.md)). Each unit and each redirect carries the flag, like the
folder a `cd` moved to.

- **On.** `shopt -s dotglob` (also with `nullglob` and the like, `-sq`);
  zsh's `setopt globdots`, `GLOB_DOTS`, `glob_dots`, `dotglob` and `DOT_GLOB`
  (zsh ignores case and underscores), `unsetopt noglobdots` and `unsetopt
  nodotglob`; `set -o globdots`, `set -o dotglob`; zsh's flag `-4` for
  `set` and `setopt` (`+4` undoes it); `setopt -m` and `unsetopt -m` with any
  pattern, which may name it. An option name or flag only known when it runs
  counts as on.
- **`GLOBIGNORE`** turns it on when it is not empty: as `GLOBIGNORE=x` on a
  line of its own, after `export`, `declare`, `typeset`, `local` or `readonly`
  (quoted too: `export "GLOBIGNORE=x"`), with `+=`, as `let GLOBIGNORE=1` or
  `(( GLOBIGNORE=1 ))`, `(( GLOBIGNORE++ ))` (also `--` and in front, and
  `+=` and the like), `(( x = GLOBIGNORE = 1 ))` (anywhere in a chain of
  assignments, however the parse nests it), `let` reading its words as `(( ))` does (`let
  GLOBIGNORE++`, `let ++GLOBIGNORE`, `let GLOBIGNORE+=1`, `let
  "GLOBIGNORE+=1"`, in any comma-separated part or value of a word), as
  `read GLOBIGNORE` or `printf -v GLOBIGNORE`, as a `for` variable, or by an
  expansion that assigns it: `: ${GLOBIGNORE:=x}`, `${GLOBIGNORE=x}`,
  `${GLOBIGNORE[0]:=x}`, anywhere a word is expanded (an argument, an
  assignment's value, inside quotes). Whether the variable was already set is
  not known, so the assignment counts as made; `${GLOBIGNORE:=}` assigns
  nothing that matters and `${GLOBIGNORE:-x}` and `${GLOBIGNORE:+x}` do not
  assign. A command expands its words before its wildcards, so `rm -rf
  ${GLOBIGNORE:=x}*git` is judged with the option on. An empty value turns
  nothing on. A command with
  `GLOBIGNORE=x` in front of it, or after `env`, was expanded by the shell
  before the variable applies, so only a script it starts (`GLOBIGNORE=x bash
  -c '…'`) is judged with it on. `BASHOPTS=dotglob` does the same for the bash
  it starts; as a statement it counts as on.
- **zsh's `(D)` glob qualifier** lets the patterns of one command match hidden
  names without any option: `rm -rf *git(D)`. The grammar cannot read a
  qualifier, so before the line is parsed each one is taken out of its word
  (`*git(D)` becomes `*git`) and its place kept; a command with a word that
  had one is judged with hidden names matching, and so is a redirect target
  that had one, a `for` list (the loop's body), and, through a listing, the
  command it feeds. It is the command's alone: `rm -rf *.o(D); rm -rf *git`
  is still safe. A command that turns its words into a script (`eval rm -rf
  *git(D)`, `watch rm -rf *git(D)`, `trap rm\ -rf\ *git(D) EXIT`) keeps it for
  the commands that script holds: the shell expanded the pattern first, so the
  `rm` inside is handed `.git`. A word is read as having one when a `(…)` ends it (the next
  character is a space, `;`, `&`, `|`, `<`, `>` or `)`), the character in
  front is not what makes `$(`, `<(`, `>(`, `((`, `a=(`, `+(`, `@(` or `!(`, the
  `(` is not inside quotes, and what is inside holds `D` and nothing but
  letters other than `e` and `P`, digits, and `.^/@=%*,-` (`(D)`, `(.D)`,
  `(D/)`, `(^D)`, `(mh-1D)`). A qualifier with `e` (runs a string), `+` (runs
  a function), `P` (adds the string it holds as an extra word before each
  match: `*(DP./usr.)` is `/usr` and every name), `:`, `[`, or a substitution
  is not taken out and stays unreadable as before, and so does one without `D`
  (`*.o(N)`), which says nothing about hidden names. So does a qualifier on a
  word that holds `^`, `#` or a `~` that does not start it: with `extendedglob`
  (an rc file may set it) `^x(D)`, `*git~x(D)` and `.#git(D)` match `.git`, and
  the word cannot be read as a plain pattern. Where hidden names match, `**/`
  and `***/` also stand for no folder, so `**/*git(D)` is read as `*git(D)` too,
  which reaches `.git` of the workspace folder (so does `**/*git` with
  `dotglob` and `globstar`). `bash -c 'rm -rf *git(D)'` and the rest read the qualifier in
  the script, where it is not inside quotes.
- **A shell's own start-up options** turn it on for the script that shell runs:
  `bash -O dotglob -c '…'`, `zsh -o globdots -c '…'`, `zsh -o dotglob`, `zsh -4`,
  `zsh --globdots`, and a name only known when it runs.
- **`source` and `.`** run a file the guard cannot read, which may turn it on,
  so a line that sources one is judged with it on afterwards.
- **Two flags.** The guard keeps bash's option and zsh's apart, and hidden
  names match when either is on. Bash's is turned on by `shopt -s`,
  `GLOBIGNORE` and `BASHOPTS`, and off by `shopt -u` and `unset GLOBIGNORE`
  (`unset -f GLOBIGNORE` removes a function and changes nothing). zsh's is
  turned on by `setopt`, `unsetopt no…`, `set -o globdots` or `dotglob`, and
  `-4`, and off by their opposites. `source`, a shell started with the option
  on, and a name only known when it runs turn both on. An off switch clears only
  its own flag, since in the other shell it is an error: `setopt globdots;
  shopt -u dotglob; rm -rf *git` and `shopt -s dotglob; unsetopt globdots; rm
  -rf *git` are still risky.
- **Off.** `shopt -u dotglob`, `unsetopt globdots`, `set +o globdots` and
  `unset GLOBIGNORE` turn their flag off, but only where the line is sure to run
  them in this shell. They count when the unit is reached directly or through
  `command`, `builtin`, `time`, `!` or `eval`, except that zsh's `command` does
  not count for zsh's flag (it looks up programs only) and `time` counts only
  in front (later it is the program of that name). zsh's `noglob`, `nocorrect` and
  `-` count for zsh's flag only: in bash and sh they are not found and the
  builtin after them never runs, so `shopt -s dotglob; noglob shopt -u dotglob;
  rm -rf *git` is still risky and `setopt globdots; noglob unsetopt globdots;
  rm -rf *git` is not. `nocorrect` is a reserved word in zsh, so like `time` it
  counts only in front, alone or after a leading `time` or `nocorrect`; after
  `noglob`, `-` or `builtin` zsh looks it up as a command and fails, so
  `setopt globdots; noglob nocorrect unsetopt globdots; rm -rf *git` is still
  risky. Behind `env`, `nohup`, `timeout`, `nice`, `stdbuf`,
  `sudo` or `find -exec` they run in a process of their own and change nothing.
  In a pipeline, after `&`, on the right of `&&` or `||`, in an `if`, `case`,
  loop or function body, they change nothing either: the line may not run them,
  or runs them in a subshell, so the rest stays judged with the option on.
- **Where it reaches.** It stays on for the rest of the line. A subshell,
  `$(…)`, and a script in a process of its own (`bash -c '…'`) give it back as
  it was: an option set inside `bash -c 'shopt -s dotglob'` does not reach the
  units after it. A script started while it is on inherits it, since an
  exported `GLOBIGNORE` would reach it. `eval` runs in this shell, so its change
  stays, except that an `eval` that is a stage of a pipeline runs in a subshell
  and can turn the option on but not off. An on switch in any pipeline stage
  reaches the units after it, which is conservative: zsh runs the last stage in
  the current shell, so `setopt globdots | cat; rm -rf *git` is risky.
- **Bodies.** A function body or a loop may run after the option is on, whenever
  it is called or comes round again. The guard records the units and redirects
  in them, and after the whole line is read, if the line ever turned the option
  on (anywhere, a script it ran included, even if it turned it off again), it
  judges them with it on: `f() { rm -rf *git; }; eval 'shopt -s dotglob'; f`.
  A script started with the option on (`bash -O dotglob -c f`, `GLOBIGNORE=x
  bash -c f`) counts, since the line may have exported a function to it, and so
  does a `GLOBIGNORE=x` in front of a call to a function the line defines
  (`GLOBIGNORE=x f`), which sets it while the body runs. A
  line that never turns it on is not changed by a body that only mentions the
  name (`echo dotglob`).
- **Listings.** A listing hands its pattern on with the flag it was written
  under, so `shopt -s dotglob; ls -d *git | xargs rm -rf` is the delete of
  `*git` with hidden names matching.

Not read, so the caller has to account for them: an option set by `~/.zshenv`
or `~/.bashrc`, a `BASH_ENV` file, an inherited `GLOBIGNORE` or `BASHOPTS`
from the environment the guard's caller runs in.

## Extended patterns

With zsh's `extendedglob` on, `#`, `##`, `^` and `~` in an unquoted word are
parts of a pattern: `x#` is any number of `x` and `x##` one or more, `^x` is
any name but `x` (to the end of its part, so `^foo/bar` is `bar` in every
folder but `foo`), and `x~y` is what `x` matches and `y` does not. So `rm -rf
.gi#t` and `rm -rf .g^x` delete `.git`. Read as plain names they do not.
zsh does not glob a word whose only operator is `~` (`.git~x` is that name),
but the guard reads `x~y` as `x` all the same: `rm -rf .git~x` is judged as
the delete of `.git`, which costs only a word that names nothing.

- **On.** `setopt extendedglob` (any case, any underscores:
  `EXTENDED_GLOB`), `unsetopt noextendedglob`, `set -o extendedglob`,
  `setopt -m` with any pattern, an option name only known when it runs,
  `emulate`'s `-o extendedglob` before its `-c` (`emulate -L zsh -o
  extendedglob`: `-L` does not limit it outside a function), an assignment to
  zsh's `options` table that names it or a key only known when it runs and is
  not `off` (`options[extendedglob]=on`, `options+=(extendedglob on)`),
  `source` and `.` (the file may set it), and a zsh started with `-o
  extendedglob`, `--extendedglob` or `--extended-glob`. Off by the opposite
  switches, where the line is sure to run them in this shell, as for zsh's
  `globdots` (see Hidden names); it reaches as far, and a subshell or a script
  in a process of its own gives it back as it was.
- **Both readings.** bash has no such option and `setopt` fails there, so the
  line may be run either way: a command with a word the option reads another
  way is judged twice, with the word as written and with it as zsh reads it,
  and the riskier counts (a fork, as for `bun`, counted against the same 32
  per line, past which the line is unreadable). `curl -F f=@~/.aws/credentials`
  is still the send of a key, though zsh reads that word as `f=@` but not
  `/.aws/credentials`. A redirect target zsh reads another way is opened both
  ways too (`echo x > .gi#t/config`), and a listing piped on hands on what
  each reading lists (`ls -d .gi#t | xargs rm -rf` deletes `.git`): every
  listing at the stage before the delete is read, not only the first. A
  `cd`, `pushd` or `popd` is not read
  twice, since the second would start where the first went: a word the option
  changes in it is only known when it runs.
- **zsh's reading** is a plain pattern that takes every name zsh's does:
  `x#` and `x##` are `*` (`.gi#t` is `.g*t`), `^` and the rest of its part
  are `*` (`.g^x` is `.g*`), and `x~y` is `x` (`*.o~*.c` is `*.o`, which still
  cannot match a hidden name). The finding names that pattern. A single `#`
  on plain characters that start a name may leave them out, so a dot after
  them starts the name: `x#.git` matches `.git` and `x.git`, and is read as
  two patterns, `.git` and `*.git`, each judged (a third reading, one more
  fork). A wildcard or a bracket that starts a name never takes its dot,
  even repeated (`[x]#.git` is not `.git`), so it reads as `*`. A leading dot
  repeated (`.#git` is `git` and `.git`), a second such split in the word,
  or a group (`(a|b)#`, `(#i)`) has no plain pattern that takes what it
  does, so the word is a place only known when it runs. A quoted or escaped
  operator (`'.gi#t'`, `.gi\#t`) is itself, a `~` that starts the word is
  the home folder, and one in a bracket (`[~]`) is a member. What an
  expansion gives is itself too (zsh reads its value as a pattern only with
  `globsubst`), but the rest of the word is still read: `$PWD/.gi#t` is
  `$PWD/.g*t`. When the value is only known when it runs and the rest of the
  word holds an operator, the word is a place only known when it runs.
  Where each bracket closes is found in one pass from the end of the word, so
  a long run of `[` that never closes is read in linear time.
- **Bodies.** A function body or a loop may run after the option is on, so
  when the line turns it on anywhere, the line is read again with the words in
  them read as zsh reads them: `f() { rm -rf .gi#t; }; setopt extendedglob;
  f`.

Not read: the option set by an rc file (a plain word is read as written
then, so `rm -rf .gi#t` alone is safe), the script of `emulate -c`, a `for`
list, and the program's own name.

