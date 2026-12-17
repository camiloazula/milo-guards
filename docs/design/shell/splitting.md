# Splitting

Part of [the shell guard's design](../shell.md).

This page is about how the shell guard splits a line into the commands it judges.
It covers where a grammar reads a line differently from the shell, how cmd reads a line, and fish.
It also covers the words after a redirect, and the wildcards that take hidden names or zsh's extended patterns.

The line is split with the grammar of the shell that runs it.
The caller says which shell, with `Shell::Posix`, `Shell::PowerShell` or `Shell::Cmd`.
`Shell::for_program` maps a name such as `/bin/zsh` or `pwsh.exe` to one.
The parsers are tree-sitter's bash, PowerShell and batch grammars.

- Chains (`&&`, `||`, `;`), pipes, substitutions (`$(...)`), loops, blocks and subshells are walked.
- **Every branch counts**, whether or not it would run. `false && rm -rf ~` is risky.

## Where a grammar reads a line differently

Where a grammar reads a line differently from the shell, the shell wins.

### POSIX and cmd

A POSIX line's backslash-newlines are joined first, so `r\<newline>m` is `rm`.
cmd's built-ins also split arguments at `,`, `;` and `=`.

### PowerShell's `--%`

PowerShell's stop-parsing token `--%` hands the rest of the line to the program as written.
The rest runs up to a `|` or the end of the line.
The program splits it by its own rules:

- by the C runtime's rules: white space between words, double quotes around one, `\"` a quote, and backslashes before a quote halved;
- for `cmd`, not at all, as it runs the text as it is.

So `git --% push --force` is `git_remote`, and `cmd /c --% rd /s /q C:\Users\me` is a `delete`.
There, these hold:

- a `>` is the program's argument;
- a typographic quote is no quote;
- `%NAME%` is the environment variable: a known place (`%USERPROFILE%`), or only known when it runs.

The command after cmd's `/c`, `/k` or `/r` may start with a quote.
Then cmd drops the first and the last quote of it, unless one of these holds:

- `/s` came before;
- there are more than two quotes;
- what is between them holds white space, or one of `&<>()@^|`;
- what is between them is not a program it finds.

Whether it finds one is not known here, so then both readings are judged.
So `cmd /c --% "rd /s /q C:\Users\me"` is a `delete`.

What follows a `|` after `--%` is read as a script of its own, not as the next stage of the pipeline.

### Arguments PowerShell does not hand on

PowerShell does not hand a native program these at all:

- an unquoted `$null`;
- an empty `$()` or `@()`;
- what a pipeline that ends in `Out-Null` gives.

So the arguments after it move up.
So `git $null push --force` and `git (Out-Null) push --force` are `git push --force`.
A cmdlet binds it.
A cmdlet is a name of an approved verb, a dash and a noun, or a built-in `-Object` cmdlet.
And `'$null'` is a file of that name.

### Unicode spaces, quotes and dashes in PowerShell

PowerShell reads some characters as ASCII ones, which its grammar does not:

- a space that is not an ASCII one (U+0085, U+00A0, U+1680, U+2000 to U+200A, U+2028, U+2029, U+202F, U+205F, U+3000) is a space;
- a typographic quote (U+2018 to U+201B, U+201C to U+201E) is a quote;
- an en dash, em dash or horizontal bar at the start of a word is `-`.

So a line, and each script it runs, is written with the ASCII ones before it is parsed.
So `Remove-Item<U+00A0>C:\Windows -Recurse` is a `delete`, and `iex –Command $x` is `unknown`.

Inside a string they are the text it holds.
So they are after a backtick, in a comment, and after `--%`.
But a `$( … )` in a double-quoted string or a `@" … "@` here-string is code again.

A here-string opens only at the start of a word, with nothing after its marker on the line.
So `ssh me@"host"` is a word with a string in it.

### Numbers in PowerShell

PowerShell takes the letters of a number in any case (`1MB`, `0X1F`, `1E3`, `10L`).
Its grammar takes them only in lower case.
So a line is also written with the letters of each number in its code in lower case, before it is parsed (`powershell/numbers.rs`).

- A number starts after white space, a bracket, a separator or an operator.
- It ends where its word does. So `a1MB` and `1MBx` are words, left as written.
- Text in quotes and comments is left as written.
- But a `$( … )` in a double-quoted string is code, followed to the `)` that closes it (`-like "*$(Get-Date -f yyyy)*"`).

A line the scan cannot follow is left whole, for the grammar to fail on.
That is a here-string, a quote or a `$( … )` that does not end, or a `$( … )` nested more than 64 deep.

So `Where-Object { $_.Length -gt 1MB }` is read as `-gt 1mb`.

### Redirects in PowerShell

PowerShell's grammar knows `>`, `>>`, `2>` to `6>`, `*>` and their doubled forms as redirects.
But it lexes some as words:

- `1>` and `7>`;
- a `>` glued to its word (`echo x>f`, `echo x 1>f`).

The guard reads each as the redirect it is, with the stream number dropped.
The file glued to it, or the next argument, is the file it writes.
So `echo x 1> ..\x.txt` is an `overwrite`.

The grammar may lex a word glued to the `>` as a parameter (`git log --format=%h>..\x.txt`).
That is read the same way, with the part before the `>` kept as the parameter.

A `1>` followed by a parameter (`git reset 1> --hard`) is `unknown`.
The guard keeps the parameter an argument, and cannot tell whether it is the file.

The grammar also knows `<` as a redirect.
But PowerShell reserves it, and refuses the whole line (below, under [What cannot be read is risky](unknown-values.md#what-cannot-be-read-is-risky)).
So it writes nothing.

PowerShell reads `$HOME\.ssh\id` as one word, but its grammar fails at the backslash.
So such a word is put in quotes first.

A cmd "comment" that hides a command is read as that command, or cannot be read (below).

## How cmd reads a line

### The first word

cmd's first word is read as cmd reads it, not where the grammar ends the name.
The grammar reads `C:\Windows\System32\cmd.exe` as `C` given `:\Windows…`, and `r^d` as `r` given `^d`.

The word is every piece that touches the name.
The carets are taken off.
The variables that name a known place are put in.
An unknown variable leaves the program `unknown`.

cmd ends the name at a `,`, `;` or `=` outside quotes, as at a space.
So `shutdown,/s` is `shutdown /s`.

### Built-ins at the start of a name

cmd then looks for a built-in at the name's start.
It may be one of these:

- the whole name;
- the part before the first `+`, `/`, `[`, `]` or `(` (`rd/s/q`, `echo(x`);
- the part before the first `.`, `\` or `:` (`echo.x`, `cd..`, `cd\x`).

The rest of the word is the built-in's first argument.
`echo` drops the one character after its name.
So `echo.DROP TABLE t` says `DROP TABLE t`.

In the last case cmd runs the file the word names when there is one.
Only the disk can say that.
So a word that names a program is read both ways, and the riskier counts.
Examples are `dir.bat` and `echo\..\..\Windows\System32\shutdown.exe`.
Each reading may be the one that does not run, so a `cd` among them may not have moved the line.

### `call` and `for` found so

Read as the built-in, a `call` found so (`call.bat`) runs the program the rest of the word names.
It is read both with the character that ends the name (`.bat`) and without it (`bat`), as `echo` drops it.
So `call.rd /s /q C:\Windows` is the `delete` of `rd`.

A `for` found so (`for.exe`) may have a next word that starts neither a loop variable (`%`) nor an option (`/`).
That is checked with that character, and without it.
If the rest of the word is one piece the line shows whole, that is a syntax error.
cmd refuses it, and it runs nothing.
But `for.;%%i in …` may start a loop variable after the delimiters.

Any other is a `call`, `if` or `for` the guard does not read (below).
Examples are `call.`, `for. %%i in …`, `for.;%%i in …` and `if.exe`.

### Paths of programs

Any other name, quoted or not, is the path of a program.
It is judged by its last part, as the bare name is.
So `%SystemRoot%\System32\cmd.exe /c …` is `cmd /c …`.

A drive with no folder after it is read past too.
cmd and PowerShell run `C:shutdown` from that drive's current folder.
For an elevated cmd that is `C:\Windows\System32`, so it is `shutdown`.

Windows drops the dots and spaces that end a file's name, and the guard does too.
So `shutdown.exe. /s` is `shutdown /s`.

PowerShell runs a program's `.ps1` shim by its name; npm installs `npx.ps1`.
So a program named `X.ps1` there, bare or by a full path, is judged as `X`.
Examples are `rm.ps1 -r C:\`, `cdk.ps1 destroy` and `C:\nodejs\npx.ps1`.
One named by a relative path (`.\scripts\format.ps1`) is the project's own script, and stays that.

A `/` outside the quotes ends the name (`cmd/c`).
The exception is a `/` after a drive: `C:/Windows/System32/shutdown.exe` is `shutdown`.
A `/` after a folder in a name with no quotes (`C:\Windows/System32/shutdown.exe`) may end it or not.
So both are read.
A `/` inside the quotes is part of the path.

### `^"` outside double quotes

cmd reads a `^"` outside double quotes as a quote character that opens no quoted text.
The grammar reads it as a quote that does.
So the grammar is handed the line with each such quote written as a letter, the same length.
The words are read from the line as written.
So `echo ^" & echo x & echo ^"` is three commands.

A `^^` is a caret, so a quote after it is a quote.

A caret before a line break joins the next line, and escapes its first character, a quote among them.
There the line is split at its operators too.
So `set x=^<LF>" & rd /s /q C:\Users\me` is two commands.
A `^` in double quotes is a character.
A redirect after the value of a `set` creates or reads its file.

### A caret and a line break inside a word

A caret and a line break inside a word join the lines, and the word goes on.
So `r^<LF>d /s /q C:\Users\me` is `rd`.
The grammar ends the word at the break, or reads the rest as a statement of its own.

The grammar is handed the line with the break a caret joins written as a space.
A piece after it touches the one before it when only that caret and break are between them.
So the first word, the arguments and the carets taken off all read as cmd reads them.

A caret and a break may be followed by white space or another break after a command's first word.
Then they escape it, and the guard cannot be sure how cmd reads the word (`r^<LF> d` may be `rd`).
The line is `unknown`, and the word is still read as it ends at the white space.

### Comments that hold a caret and a line break

A label, a `::` comment or a `rem` may hold a caret and a break.
Then cmd may skip it with the line after it, or run that line as a command.
The guard cannot tell which.
So the line is `unknown`, and the text after the break is read again as a command, as it was before the lines were joined.

That holds for a `rem` however cmd takes it for the command.
The grammar reads `rem x` as a comment.
But some forms are a command word, or a comment that ends before the delimiter:

- `rem.x`, `rem/x`, `rem,x`, `rem;x`, `rem=x`;
- `@rem.x`;
- any case of these;
- a name with carets (`r^em`).

The rest of the line is skipped just the same.

The text after the break is read as cmd's first phase reads it, not as it is written:

- a quote a caret escapes is a character;
- a `%…%` is put in;
- the lines a caret joins are read as one.

The grammar may not read the line with the lines joined, as with a caret and a break at the start of a statement.
Then it is read once more with the lines apart, so what that finds is still found.

Take a line in a chain of lines that holds only a label, a comment or a `rem`.
It finds nothing when it is read again, and the line after it is read from where it ends.
So a chain is read once, not once for each line of it.
Some lines are read as before:

- a line with a quote, a `%`, an operator, a parenthesis or a `'VBS` marker in it;
- a line in a `( … )` block.

### Variables put in before the rest is read

cmd puts in the value of each `%name%` before it reads the quotes, the carets and the operators.
So the guard reads a line as cmd's first phase leaves it.

On a command line, a `%` that closes a name no variable has stays in the text, and starts the next pair.
So `%%CD%` is a `%` and the value of `CD`.
No variable has an empty name, or one with white space in it.

A caret before a part of a value that is nothing (`^%CD:~0,0%"`) escapes the character after it, a quote among them.

Only a variable cmd defines itself is known to be there.
Those are `CD`, `DATE`, `TIME`, `RANDOM`, `ERRORLEVEL`, `CMDEXTVERSION` and `HIGHESTNUMANODENUMBER`.
So only its `:~N,0` is nothing.
The `N` must be a `0`, or digits after an optional `-` with no zero before them.
The forms `:~+0,0`, `:~08,0` and `:~-0,0` are read another way, or not known to be read as nothing.

An ordinary variable (`PATH`, `HOMEDRIVE`, `USERPROFILE`, `TEMP`) may not be defined.
A name no variable has stays in a command line as it is.

### Command extensions

Those variables are not defined with command extensions off.
So some lines read them as an ordinary one.
That is a line that holds `/e:` before anything but `on`, or `/y`, in any shell, a `cmd` launch among it.

A line cannot say whether the cmd it is run in has them off, which the registry sets.
So a caret before a part of one that is nothing is read both ways, even after `/e:on`.
That holds when a quote, a caret, an operator or a line break follows it (`^%CD:~0,0%"`).
The two ways are: the caret escapes that character, or the caret escapes the `%`.
The line is `unknown`, and what each reading finds is found.

The line is read both ways once, whole.
Each text the guard reads again inside it is read the way the line is being read, and not both ways again.
Such a text is a `call` or a comment.
So a line costs twice one reading, not twice for each such text inside it.

A caret before several parts that may each be nothing may escape the first character after all of them.
So the guard reads past the whole run, not its first part.

### When a line is `unknown`

Whether any other name is defined the line does not say.
And a pair that is not one moves where the next starts.
So a line is `unknown` when one reading finds a quote, a caret or an operator the other does not.
That is on top of what is found in it read the other way.
These do so:

- a name or a replacement with one in it (`%CD:"=%`, `%X:a=& rd x%`);
- `%CMDCMDLINE%`, which is the line cmd was started with;
- a name that may start a pair where another closed one (`%NOPE%CD:"=%`);
- a caret before parts of a value that may all be nothing, when a quote or an operator follows them.

This holds for every command, not only the value of a `set`.
It holds for the text of a statement the guard reads again on its own too:

- a `call`, an `if` or a `for` after an operator, or spelled with carets;
- a comment with `'VBS`.

That text is read as cmd's first phase leaves it too, a quote a caret escapes being a character, not as it is written.

### `if`, `for` and `call` after an operator

The batch grammar reads an `if` or a `for` only at the start of a line.
After `&&`, `||` or `|`, it is a command named `if`, with its condition and body as arguments.
The guard splits that command's text again on its own.
So `ver && if exist q rd /s /q C:\Windows` is the `delete` that `if exist q rd /s /q C:\Windows` is.

Nor does the grammar read a `call`, `if` or `for` spelled with carets (`ca^ll`, `i^f`), which cmd takes off first.
That command's text is split again with the carets of its first word taken off.

A `call` of the program `call` (`call call rd /s /q C:\x`) runs the command after it.
So the text from the second `call` is split again the same way.
A `,`, `;` or `=` ends such a first word as a space does.
So `ca^ll,rd …` and `call call,rd …` are `call rd …`.

A command the guard still reads as the program `call`, `if` or `for` is `unreadable`.
That is one spelled some way the guard does not split again (`call^,rd …`).
A `call` of a label (`call:sub`) runs no program.

Each text split again counts against the line's budget of nested script text.
So a line of `f^or … do f^or … do …`, where each command holds the rest of the line, is `unreadable` past it.
It is not read once for each command.

A `for` typed at the prompt (`for %i in …`, not `%%i`) is not read by the grammar.
It is `unreadable` wherever it stands.

### Comments the guard trusts

The guard trusts two kinds of comment, both of which cmd skips:

- the `rem` command, spelled `rem` or `@rem`, in any case, then a space, a tab or the end of the line. It skips the rest of the line, `&`, `|` and a `'VBS` included;
- `::` at the start of a statement, a label that never runs.

cmd takes `rem` before its other delimiters too.
The guard judges those as text cmd runs, a false alarm at worst.
Only the trusted ones judge nothing.

### The grammar's comment token

The batch grammar's `comment` token reads more as a comment running to the end of the line.
All of it is text cmd runs:

- any line with `'VBS` after a space or a tab. That is a marker for files that are also VBScript. To cmd it is one more argument, so `rd /s /q C:\ 'VBS` deletes the root of the disk;
- `%#…#%`, a variable to cmd;
- `<#`, a redirect from a file named `#`;
- a `:` that `::` does not start;
- a `::` right after a label in a `( … )` block, where cmd runs the line after a label as a command (and more in a block, below).

A comment with `'VBS` is split again with a caret before each `'VBS` outside double quotes, which cmd takes off.
So the grammar reads the command cmd runs.
The line gets what it gets without the marker.
That holds in `&` chains, in `( … )`, and in `if`, `else` and `for` bodies alike.

A `'VBS` in double quotes keeps a caret there.
So a line with one that the grammar may read a comment for is `unreadable`.
So is every other comment the guard does not trust: what cannot be read is risky.

Each text split again counts against the line's budget of nested script text.
It has no unescaped marker left, so it is split again at most once more.

After `goto`'s label, the comment is words `goto` ignores.
But cmd still ends the statement at a `&`, `|` or redirect in them.
So such words are `unreadable`.

The grammar does not read a `rem` spelled with another character after it (`rem.`, `rem/`) as a comment.
With a `'VBS`, it is split again and judged as the command the guard reads.
That may find more than cmd runs.

### Labels in a block

In a `( … )` block, cmd does not always skip a label or a `::`.
The grammar reads a label (`:name`) to the end of the line, `&` and all.
But cmd runs a line as a command when the line above ended with a label it skipped.
That holds wherever that label stands:

- at the end of an `&` chain;
- in an `if`, `else` or `for` body;
- joined to that line by a `^`.

It runs every command joined to that line.

Any statement of a block but its first may be such a line.
So a label or `::` there is `unreadable` when it holds any of these:

- an `&`, `|`, `<` or `>` outside quotes;
- a `%`, since a variable may hold any of them;
- a `^` at the end that joins the next line to it.

So `(`, `:a`, `:b & rd /s /q C:\`, `)` on four lines runs the `rd`.
Without those, it stays a label, which runs nothing.
Outside a block, and as the first statement of one, a label judges nothing.

## Fish, and the words after a redirect

### Fish

Fish has no grammar here.
The commands it is given (`-c`, `-C`) are read with the POSIX grammar.
First they are spelled the way POSIX reads what fish reads (below).
What the grammar cannot parse comes back risky.

### Words after a redirect

The bash grammar reads every word after the operator of a redirect as one more file.
The shell reads only the first.
The rest are arguments of the command, after the ones written before the redirect.
So `rm 2>/dev/null -rf ~` and `command >out rm -rf ~` are read as `rm -rf ~`.

The same holds for these:

- the words after a here-document's delimiter, on the line it starts (`rm <<EOF -rf ~`);
- a redirect the grammar holds inside a here-document's (`cat <<EOF > out -n`).

On a list, a pipeline or a negation, they are the last command's, as the redirect is.

A group, a loop, a subshell or a function takes no arguments.
The shell refuses such a line (`{ ls; } > out rm -rf ~`).
It is `unreadable`, `has words after a redirect that cannot be read`.

So is a declaration or an `unset` with words after the file of its redirect (`export 2>/dev/null FOO=1`).
The declarations are `export`, `declare`, `local`, `readonly` and `typeset`.
The shell runs it.
But the grammar reads it as no plain command, and the guard does not give it the words back.

A `{NAME}` stuck to a redirect operator (`exec {fd}>out`, `exec {fd}>&-`) is not an argument.
It is where bash puts the descriptor it opens.

## Hidden names

A POSIX wildcard skips a name that starts with a dot, so `rm -rf *git` leaves `.git` alone.
A line can switch that off, and then `*git` takes `.git`:

- bash's `shopt -s dotglob`;
- zsh's `setopt globdots` (also spelled `dotglob`);
- `set -o globdots`;
- a non-empty `GLOBIGNORE`, since bash turns `dotglob` on for it.

Once a POSIX line has turned one on, every later pattern in that shell is judged as core judges a PowerShell or cmd wildcard.
That is, it can match a leading dot (see [Core](../core.md)).
Each unit and each redirect carries the flag, like the folder a `cd` moved to.

### On

These turn it on:

- `shopt -s dotglob`, also with `nullglob` and the like, and `-sq`;
- zsh's `setopt globdots`, `GLOB_DOTS`, `glob_dots`, `dotglob` and `DOT_GLOB`. zsh ignores case and underscores;
- `unsetopt noglobdots` and `unsetopt nodotglob`;
- `set -o globdots` and `set -o dotglob`;
- zsh's flag `-4` for `set` and `setopt`. `+4` undoes it;
- `setopt -m` and `unsetopt -m` with any pattern, which may name it.

An option name or flag only known when it runs counts as on.

### `GLOBIGNORE`

**`GLOBIGNORE`** turns it on when it is not empty.
It may be set in these ways:

- as `GLOBIGNORE=x` on a line of its own;
- after `export`, `declare`, `typeset`, `local` or `readonly`, quoted too (`export "GLOBIGNORE=x"`);
- with `+=`;
- as `let GLOBIGNORE=1` or `(( GLOBIGNORE=1 ))`;
- as `(( GLOBIGNORE++ ))`, also `--`, in front, `+=` and the like;
- as `(( x = GLOBIGNORE = 1 ))`, anywhere in a chain of assignments, however the parse nests it;
- by `let`, reading its words as `(( ))` does (`let GLOBIGNORE++`, `let ++GLOBIGNORE`, `let GLOBIGNORE+=1`, `let "GLOBIGNORE+=1"`), in any comma-separated part or value of a word;
- as `read GLOBIGNORE` or `printf -v GLOBIGNORE`;
- as a `for` variable;
- by an expansion that assigns it: `: ${GLOBIGNORE:=x}`, `${GLOBIGNORE=x}`, `${GLOBIGNORE[0]:=x}`. That holds anywhere a word is expanded: an argument, an assignment's value, inside quotes.

Whether the variable was already set is not known, so the assignment counts as made.
`${GLOBIGNORE:=}` assigns nothing that matters.
`${GLOBIGNORE:-x}` and `${GLOBIGNORE:+x}` do not assign.

A command expands its words before its wildcards.
So `rm -rf ${GLOBIGNORE:=x}*git` is judged with the option on.
An empty value turns nothing on.

A command with `GLOBIGNORE=x` in front of it, or after `env`, was expanded by the shell before the variable applies.
So only a script it starts (`GLOBIGNORE=x bash -c '…'`) is judged with it on.
`BASHOPTS=dotglob` does the same for the bash it starts.
As a statement, it counts as on.

### zsh's `(D)` glob qualifier

**zsh's `(D)` glob qualifier** lets the patterns of one command match hidden names, without any option: `rm -rf *git(D)`.

The grammar cannot read a qualifier.
So before the line is parsed, each one is taken out of its word, and its place kept.
So `*git(D)` becomes `*git`.
These are judged with hidden names matching:

- a command with a word that had one;
- a redirect target that had one;
- a `for` list, for the loop's body;
- through a listing, the command it feeds.

It is the command's alone, so `rm -rf *.o(D); rm -rf *git` is still safe.

Some commands turn their words into a script (`eval rm -rf *git(D)`, `watch rm -rf *git(D)`, `trap rm\ -rf\ *git(D) EXIT`).
They keep it for the commands that script holds.
The shell expanded the pattern first, so the `rm` inside is handed `.git`.

A word is read as having one when all of these hold:

- a `(…)` ends it: the next character is a space, `;`, `&`, `|`, `<`, `>` or `)`;
- the character in front is not what makes `$(`, `<(`, `>(`, `((`, `a=(`, `+(`, `@(` or `!(`;
- the `(` is not inside quotes;
- what is inside holds `D`, and nothing but letters other than `e` and `P`, digits, and `.^/@=%*,-`.

Examples are `(D)`, `(.D)`, `(D/)`, `(^D)` and `(mh-1D)`.

Some qualifiers are not taken out, and stay unreadable as before:

- one with `e`, which runs a string;
- one with `+`, which runs a function;
- one with `P`, which adds the string it holds as an extra word before each match. So `*(DP./usr.)` is `/usr` and every name;
- one with `:`, `[`, or a substitution;
- one without `D` (`*.o(N)`), which says nothing about hidden names;
- one on a word that holds `^`, `#`, or a `~` that does not start it.

For the last: with `extendedglob`, which an rc file may set, `^x(D)`, `*git~x(D)` and `.#git(D)` match `.git`.
So the word cannot be read as a plain pattern.

Where hidden names match, `**/` and `***/` also stand for no folder.
So `**/*git(D)` is read as `*git(D)` too, which reaches `.git` of the workspace folder.
So does `**/*git` with `dotglob` and `globstar`.

`bash -c 'rm -rf *git(D)'` and the rest read the qualifier in the script, where it is not inside quotes.

### A shell's own start-up options

**A shell's own start-up options** turn it on for the script that shell runs:

- `bash -O dotglob -c '…'`;
- `zsh -o globdots -c '…'`, `zsh -o dotglob`, `zsh -4` and `zsh --globdots`;
- a name only known when it runs.

### `source` and `.`

**`source` and `.`** run a file the guard cannot read, which may turn it on.
So a line that sources one is judged with it on afterwards.

### Two flags

**Two flags.** The guard keeps bash's option and zsh's apart.
Hidden names match when either is on.

| Flag | On | Off |
| --- | --- | --- |
| bash's | `shopt -s`, `GLOBIGNORE`, `BASHOPTS` | `shopt -u`, `unset GLOBIGNORE` |
| zsh's | `setopt`, `unsetopt no…`, `set -o globdots` or `dotglob`, `-4` | their opposites |

`unset -f GLOBIGNORE` removes a function and changes nothing.
`source`, a shell started with the option on, and a name only known when it runs turn both on.

An off switch clears only its own flag, since in the other shell it is an error.
So these are still risky:

- `setopt globdots; shopt -u dotglob; rm -rf *git`;
- `shopt -s dotglob; unsetopt globdots; rm -rf *git`.

### Off

**Off.** `shopt -u dotglob`, `unsetopt globdots`, `set +o globdots` and `unset GLOBIGNORE` turn their flag off.
But they do so only where the line is sure to run them in this shell.

They count when the unit is reached directly, or through `command`, `builtin`, `time`, `!` or `eval`.
There are two exceptions:

- zsh's `command` does not count for zsh's flag, since it looks up programs only;
- `time` counts only in front. Later it is the program of that name.

zsh's `noglob`, `nocorrect` and `-` count for zsh's flag only.
In bash and sh they are not found, and the builtin after them never runs.
So `shopt -s dotglob; noglob shopt -u dotglob; rm -rf *git` is still risky.
And `setopt globdots; noglob unsetopt globdots; rm -rf *git` is not.

`nocorrect` is a reserved word in zsh.
So like `time` it counts only in front, alone or after a leading `time` or `nocorrect`.
After `noglob`, `-` or `builtin`, zsh looks it up as a command and fails.
So `setopt globdots; noglob nocorrect unsetopt globdots; rm -rf *git` is still risky.

Behind `env`, `nohup`, `timeout`, `nice`, `stdbuf`, `sudo` or `find -exec`, they run in a process of their own and change nothing.

They change nothing in these places either:

- in a pipeline;
- after `&`;
- on the right of `&&` or `||`;
- in an `if`, `case`, loop or function body.

The line may not run them there, or runs them in a subshell.
So the rest stays judged with the option on.

### Where it reaches

**Where it reaches.** It stays on for the rest of the line.

A subshell, `$(…)`, and a script in a process of its own (`bash -c '…'`) give it back as it was.
So an option set inside `bash -c 'shopt -s dotglob'` does not reach the units after it.
A script started while it is on inherits it, since an exported `GLOBIGNORE` would reach it.

`eval` runs in this shell, so its change stays.
But an `eval` that is a stage of a pipeline runs in a subshell.
It can turn the option on, but not off.

An on switch in any pipeline stage reaches the units after it.
That is conservative, since zsh runs the last stage in the current shell.
So `setopt globdots | cat; rm -rf *git` is risky.

### Bodies

**Bodies.** A function body or a loop may run after the option is on, whenever it is called or comes round again.
The guard records the units and redirects in them.
After the whole line is read, it checks whether the line ever turned the option on.
That counts anywhere, a script it ran included, even if it turned it off again.
If so, it judges them with it on: `f() { rm -rf *git; }; eval 'shopt -s dotglob'; f`.

A script started with the option on counts, since the line may have exported a function to it.
Examples are `bash -O dotglob -c f` and `GLOBIGNORE=x bash -c f`.
So does a `GLOBIGNORE=x` in front of a call to a function the line defines (`GLOBIGNORE=x f`).
That sets it while the body runs.

A line that never turns it on is not changed by a body that only mentions the name (`echo dotglob`).

### Listings

**Listings.** A listing hands its pattern on with the flag it was written under.
So `shopt -s dotglob; ls -d *git | xargs rm -rf` is the delete of `*git` with hidden names matching.

### Not read

These are not read, so the caller has to account for them:

- an option set by `~/.zshenv` or `~/.bashrc`;
- a `BASH_ENV` file;
- an inherited `GLOBIGNORE` or `BASHOPTS` from the environment the guard's caller runs in.

## Extended patterns

With zsh's `extendedglob` on, `#`, `##`, `^` and `~` in an unquoted word are parts of a pattern:

- `x#` is any number of `x`, and `x##` one or more;
- `^x` is any name but `x`, to the end of its part. So `^foo/bar` is `bar` in every folder but `foo`;
- `x~y` is what `x` matches and `y` does not.

So `rm -rf .gi#t` and `rm -rf .g^x` delete `.git`.
Read as plain names they do not.

zsh does not glob a word whose only operator is `~`, so `.git~x` is that name.
But the guard reads `x~y` as `x` all the same.
So `rm -rf .git~x` is judged as the delete of `.git`.
That costs only a word that names nothing.

### On

**On.** These turn the option on:

- `setopt extendedglob`, in any case, with any underscores (`EXTENDED_GLOB`);
- `unsetopt noextendedglob`;
- `set -o extendedglob`;
- `setopt -m` with any pattern;
- an option name only known when it runs;
- `emulate`'s `-o extendedglob` before its `-c` (`emulate -L zsh -o extendedglob`). `-L` does not limit it outside a function;
- an assignment to zsh's `options` table that names it, or a key only known when it runs, and is not `off` (`options[extendedglob]=on`, `options+=(extendedglob on)`);
- `source` and `.`, since the file may set it;
- a zsh started with `-o extendedglob`, `--extendedglob` or `--extended-glob`.

The opposite switches turn it off, where the line is sure to run them in this shell.
That is as for zsh's `globdots` (see Hidden names).
It reaches as far.
A subshell, or a script in a process of its own, gives it back as it was.

### Both readings

**Both readings.** bash has no such option, and `setopt` fails there.
So the line may be run either way.
A command with a word the option reads another way is judged twice.
It is judged with the word as written, and with it as zsh reads it, and the riskier counts.
That is a fork, as for `bun`.
It counts against the same 32 forks per line, past which the line is unreadable.

So `curl -F f=@~/.aws/credentials` is still the send of a key.
zsh reads that word as `f=@` but not `/.aws/credentials`.

A redirect target zsh reads another way is opened both ways too (`echo x > .gi#t/config`).
A listing piped on hands on what each reading lists.
So `ls -d .gi#t | xargs rm -rf` deletes `.git`.
Every listing at the stage before the delete is read, not only the first.

A `cd`, `pushd` or `popd` is not read twice, since the second would start where the first went.
So a word the option changes in it is only known when it runs.

### zsh's reading

**zsh's reading** is a plain pattern that takes every name zsh's does:

- `x#` and `x##` are `*`, so `.gi#t` is `.g*t`;
- `^` and the rest of its part are `*`, so `.g^x` is `.g*`;
- `x~y` is `x`, so `*.o~*.c` is `*.o`, which still cannot match a hidden name.

The finding names that pattern.

A single `#` on plain characters that start a name may leave them out.
So a dot after them starts the name.
So `x#.git` matches `.git` and `x.git`.
It is read as two patterns, `.git` and `*.git`, each judged.
That is a third reading, one more fork.

A wildcard or a bracket that starts a name never takes its dot, even repeated.
So `[x]#.git` is not `.git`, and it reads as `*`.

Some words have no plain pattern that takes what they do.
They are a place only known when it runs:

- a leading dot repeated (`.#git` is `git` and `.git`);
- a second such split in the word;
- a group (`(a|b)#`, `(#i)`).

Some words keep an operator as itself:

- a quoted or escaped operator (`'.gi#t'`, `.gi\#t`) is itself;
- a `~` that starts the word is the home folder;
- a `~` in a bracket (`[~]`) is a member.

What an expansion gives is itself too, since zsh reads its value as a pattern only with `globsubst`.
But the rest of the word is still read, so `$PWD/.gi#t` is `$PWD/.g*t`.
When the value is only known when it runs and the rest of the word holds an operator, the word is a place only known when it runs.

Where each bracket closes is found in one pass from the end of the word.
So a long run of `[` that never closes is read in linear time.

### Bodies

**Bodies.** A function body or a loop may run after the option is on.
So when the line turns it on anywhere, the line is read again, with the words in them read as zsh reads them.
An example is `f() { rm -rf .gi#t; }; setopt extendedglob; f`.

### Not read

These are not read:

- the option set by an rc file. A plain word is read as written then, so `rm -rf .gi#t` alone is safe;
- the script of `emulate -c`;
- a `for` list;
- the program's own name.
