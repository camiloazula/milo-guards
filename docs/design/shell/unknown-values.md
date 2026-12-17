# Values only known when they run

Part of [the shell guard's design](../shell.md).

Contents:

- [Values in git commands](#values-in-git-commands)
- [What the finding says](#what-the-finding-says)
- [What cannot be read is risky](#what-cannot-be-read-is-risky)

A value only known when it runs can hide an operand or an option the line
does not show, and a rule takes the worst it may be:

- **An output of `dd`.** An `of=` whose value is only known when it runs
  (`of=$DISK`, `of="$DISK"`, `of=$(…)`, PowerShell's `of=$d`), an operand
  wholly only known then (`dd if=a "$OUT"`), and one that may split into
  words (`bs=$B`) may each name a disk, so each is `wipe_disk`, "writes over
  a disk or file only known when it runs", as an unknown output of `cp` is
  `overwrite`. So is a known `of=` after a `cd` the guard cannot follow, and
  one in another user's home directory (`of=~user/x`), which a system may keep
  anywhere. An `of=` below a folder only known when it runs (`of=$X/.bashrc`,
  PowerShell's `of=$X\.bashrc`, cmd's `of=%X%\.bashrc`) is read as a read of a
  key is: the folder may be the home directory, or one that holds it or sits
  below it, so a key or a startup file that name picks there is `overwrite`,
  in the words of that place (`dd of=$X/.ssh/authorized_keys` `writes to your
  SSH keys`; the caller's words when it protects `~/.ssh`), not `wipe_disk`; any other name below such a folder
  (`of=$X/out`) stays `wipe_disk`, as does the folder alone (`of=$X`). Every
  other write is read so too (`Checker::written_in_home`): a redirect, `tee`,
  `cp`, `sed -i` and the cmdlets and cmd writers below such a folder name the
  key or startup file they may write (`echo key >> $X/.ssh/authorized_keys`
  `writes to your SSH keys`, `tee -a "$X/.bashrc"` `writes to a shell startup
  file`), and any other name stays `writes to a file only known when it
  runs`. `dd`
  is read in PowerShell and cmd for what it writes, as `tee` and `sed -i`
  are; what it reads (`if=`) is read in a POSIX shell only, as `grep`, `head`
  and `sed` are, since those shells' readers are their own programs (see
  [The readers](effect.md#the-readers)).
  `dd if=a of=out.bin`, `dd if=a of=/dev/null` and `dd bs="$B" if=a
  of=out.bin` stay safe.
- **Words a value splits into.** A value that may split into several words
  when it runs (`may_split` in `arg/readers.rs`): in a POSIX shell an expansion
  outside quotes (`$a`, `x$a`, `$(…)`, a backtick) and a quoted list
  (`"$@"`, `"${a[@]}"`, `"${!p@}"`); in PowerShell a variable but `$env:`, a
  splat (`@a`) or a subexpression, which hand a program each item of an
  array as its own argument; in cmd a `%X%` or `!X!`, quoted or not; and
  what a pipeline hands a program (`xargs`). cmd puts a variable in as text
  before the program splits its own command line with the C runtime's rules
  (see [Splitting](splitting.md#splitting)), so a value that holds a `"` ends the quotes
  around it: with `F=x" --force "y`, `git push "%F%" origin main` hands git
  `--force`. A quoted expansion in a POSIX shell or PowerShell (`"$a"`,
  `"$(…)"`) and a known value are one word. Among the operands of a delete, a
  move or an archive that removes what it packs, the value of an option that
  splits is an operand too, a path only known when it runs: `tar -cf $A src
  --remove-files` (and `A='x.tar /etc'; tar -cf $A --remove-files`), `tar
  --exclude $E …`, `zip -b $T …`, `shred -n $N f`, `mv -S $X a b` and
  `mv -t $T a`. `tar -cf "$A" src` stays safe.
- **A word that starts as an option.** One word only known when it runs is
  an option, whatever it holds, when the text it is sure to start with is
  one (`option_start` in `arg/readers.rs`): a `-` written before the expansion
  (`"-$F"`, `-"$F"`, `"--remove-$X"`; in cmd a `/` too), the value a default
  or an alternate writes out, which is the word when the variable is unset
  or empty (`"${X:---force}"`, `"${X:+--force}"`, `"--${M:-hard}"`), and an
  ANSI-C or locale quote (`$'--force'`, `$"-f"`), which the reader keeps as
  only known when it runs and is read here to its text, or to any option
  when an escape starts it. In find's expression, after the places it
  searches, every word is a test or an action unless it is a test's value,
  so `find ~ -name x "$A"` may be `-delete`, while `find . -name "$p"` stays
  a search. A `git push` refspec that starts with `+` or `:` forces or
  deletes the branch whatever follows (`git push origin "+$B"`, `":$B"`), as
  `+main` does. A word that starts as an option is no member of an archive,
  and `cp`, `install`, `mv` and `ln` read `--target-directory=$T`,
  `--target-directory="$T"` and `-t` in a bundle (`-rt"$T"`) as a folder only
  known when it runs, as `-t $T` is.
- **An option that destroys.** Where a rule looks for an option that
  destroys, an argument before `--` that may split into words, or that
  starts as that option (`could_be` in `arg/readers.rs`: `-` and a bundle for a
  short one, `--` and a prefix for a long one), may be it, and is taken as
  given (`may_be_option` and `flagged` in `arg/readers.rs`): `git push $F origin
  main` and `git push origin $BRANCH` are `git_remote`; `git reset $X`, `git
  checkout $B`, `git clean $F`, `git switch $B`, `git branch $B`, `git tag
  $T` and the others git reads by their force or delete option are
  `git_discard`, and `git gc $X` is `git_history`; `docker image prune
  $FLAGS` (`-a`), `docker swarm leave $F`, `kube play $F` (`--down`),
  `docker compose down $F` (`-v`), `kubectl replace $F` and `apply $F`
  (`--force`, `--prune`), `oc adm prune $F` (`--confirm`), `terraform apply
  $TF_ARGS` (`-destroy`, also under terragrunt), `aws s3 sync … $F`
  (`--delete`), `gcloud storage rsync $SRC …`, `gsutil rsync $F` (`-d`) and
  `nomad job stop $F` (`-purge`) are `destroy_resources`; `rsync -a $F a/
  ../b/` (`--delete`), `find ~ $F` (`-delete`) and `robocopy a ..\b %F%`
  (`/MIR`) are `delete`; `sed $F … ~/.bashrc` (`-i`) is an `overwrite` of
  `~/.bashrc`; `tar`, `zip` and `7z` take one as `--remove-files`, `-m` and
  `-sdel`, and `7z a -p"$PASS" …` stays safe, since `-p` cannot be `-sdel`.
  An option that keeps work (`--dry-run`, `git restore --staged`) is taken
  only as written, and `git branch` and `git tag` refuse a delete beside a
  listing, so `git tag -l $P` and `git branch --list $P` stay safe. `git
  push origin "$BRANCH"` and `terraform apply "$PLAN"` are one word each, a
  value, and are judged as before.

## Values in git commands

- **A git subcommand.** git's first word after its own options names what
  it does, so one only known when it runs may be any subcommand, those that
  throw work away among them (`clean -fdx`, `reset --hard`, `push
  --force`): `git $CMD`, `git "$CMD"`, `git -C repo $CMD`, `git "$@"`, `git
  $(cat cmd.txt)`, PowerShell's `git $cmd` and cmd's `git %CMD%` are
  `unknown`, "runs a git command only known when it runs". `git status`
  stays safe, and so does PowerShell's `git "$null" status`, whose empty
  string git refuses as a subcommand. A long option of git's own with its
  value joined to it is one of its options whatever the value holds, and the
  subcommand comes after it: `git --git-dir="$D" status` and `git
  --work-tree="$W" status` stay safe, and `git --git-dir="$D" clean -fdx` is
  a `git_discard`. One whose name is only known when it runs (`git --$o
  status`) may take the next word as its value, so what comes after it is
  `unknown`.
- **git config.** A `-c` value only known when it runs, or any
  `--config-env` (`git --config-env core.pager=PAGER log`), whose value git
  takes from the environment, may set a key whose value git runs
  (`core.pager=!cmd`, `alias.status=!cmd`, `core.fsmonitor=…`), so `git -c
  "$cfg" status`, `git -c "core.pager=$p" log` and `git -c "pager.status=$p"
  status` are `unknown`, "gives git config only known when it runs". It
  stays safe only where the setting is one word when it runs and what is
  written of it names, before the `=`, a key whose value git only records
  or shows: `user.name`, `user.email`, the `author.` and `committer.` name
  and email, and any key of `color.` and `advice.` (`git -c
  "user.name=$NAME" commit`, `git --config-env user.email=EMAIL commit`).
  A word that splits when it runs (`-c user.name=$NAME`, cmd's
  `%NAME%`) may hand git more of its own options (`-c alias.st=!cmd st`),
  so it is `unknown` whatever key it starts with. A PowerShell variable is
  read as one word, as PowerShell 7.3 and later hand it to a native
  program; Windows PowerShell 5.1 passes arguments the legacy way, where a
  value that holds a quote and a space can hand git more words, which the
  guard, here as everywhere, does not model.

  The same holds for config git takes from its environment, which the line
  sets in front of git, with `env`, or for the rest of the line (`export`,
  `$env:`, cmd's `set`): `GIT_CONFIG_PARAMETERS`, the variable git hands
  its `-c` settings to the git it starts in, and the
  `GIT_CONFIG_KEY_<n>` and `GIT_CONFIG_VALUE_<n>` pairs below
  `GIT_CONFIG_COUNT`. A known value is read as `-c` is
  (`GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=core.pager GIT_CONFIG_VALUE_0='rm
  -rf ~' git log` is `unknown`, "runs a command through git config", and
  `GIT_CONFIG_PARAMETERS="'core.pager=x'"` too, read as git quotes it). A
  `GIT_CONFIG_PARAMETERS` or a count only known when it runs, one git
  would not read, a key only known when it runs, a pair the line gives no
  key (the environment may), or a value only known when it runs of a key
  not in the list above is `unknown`, "gives git config only known when it
  runs" (`GIT_CONFIG_PARAMETERS="$x" git status`). A count the line sets
  reads the pairs below it alone; with none, every pair the line sets is
  read, since the count may be in the environment. Each of these variables
  holds any value the line may have given it, back to the newest it surely
  gives (a value in a branch, a subshell, after `||` or a command's own does
  not hide the one before it, as for `GIT_SSH_COMMAND`): every count it may
  hold reads the pairs below it, and each pair is every key with every value
  its two variables may hold (`export GIT_CONFIG_COUNT=1
  GIT_CONFIG_KEY_0=core.pager GIT_CONFIG_VALUE_0='rm -rf ~'; if c; then
  GIT_CONFIG_COUNT=0; fi; git log` is `unknown`, as it is without the
  branch). At most 64 values of a variable and 64 pairs are read one by one;
  more is config only known when it runs. A value the line surely gives
  hides those before it, and a harmless key stays so in every branch.

  The files of config git reads, and the folders it looks for them in, are
  settings it takes from where the line points it, and what is in them runs
  as `-c` does (`core.fsmonitor`, `core.pager`, an alias that starts with
  `!`, `core.hooksPath`): `GIT_CONFIG_GLOBAL`, `GIT_CONFIG_SYSTEM`,
  `GIT_CONFIG`, `XDG_CONFIG_HOME`, `HOME` and, on a Windows machine,
  `USERPROFILE`, set in front of git, with `env`, or for the rest of the line
  as the variables above are. A value outside the workspace or only known
  when it runs makes the line `unknown`, "takes git config from a file the
  guard does not read" (`GIT_CONFIG_GLOBAL=/tmp/x git status`, `HOME=/tmp/x
  git status`, `HOME=$(mktemp -d) git init`), as `HOME=/tmp/x curl` is for
  curl's options file (see [What reads](secrets.md#what-reads)); an absolute value in
  the workspace is the project's own, as a script there is, and so are a value
  that is empty or the null device (`GIT_CONFIG_GLOBAL=/dev/null git
  status`, which reads no config), where git reads the user's own config
  from when it is not told (#483): a `HOME` (`USERPROFILE`) set to the home
  directory itself (`HOME=~`, `HOME=$HOME`, `$env:HOME="$env:USERPROFILE"`,
  cmd's `set HOME=%USERPROFILE%`), an `XDG_CONFIG_HOME` of `~/.config` and a
  `GIT_CONFIG_GLOBAL` of `~/.gitconfig` or `~/.config/git/config`, by the path
  each lands on; a `~` the shell leaves as it is (quoted or escaped in a
  POSIX shell, `GIT_CONFIG_GLOBAL='~/.gitconfig'`, any `~` in cmd and in a
  PowerShell string, and one the walk does not see expanded, as in a word
  `env` is given) is a folder of that name where git runs, `./~`, which is
  relative, so `unknown`; or the working folder when that is in the
  workspace (`HOME=$PWD`, `GIT_CONFIG_GLOBAL=$PWD/gitconfig`, `HOME=$(pwd)`),
  written in an assignment right in front of git or a `git-` program: the
  shell that starts it expands the word to the folder the command runs in
  before git moves anywhere, so `HOME=$PWD git -C /tmp/x status` is the
  workspace's (`$(pwd)` as long as the line defines no function or alias
  named `pwd`, which may print any folder, and no function named `git`; the
  `pwd` is asked where the value is judged, after the whole line, so one
  defined after the assignment, run later by a function, a loop or a trap,
  counts: `f() { HOME=$(pwd) git status; }; pwd() { echo /tmp; }; f` is
  `unknown`). The walk keeps such a value as a template of the path and what it was written
  from (`unit::from_pwd`), and the path is relative to the command's own
  folder. A `$PWD` written any other way is a relative value like any other,
  only known when it runs: handed by `env`, `command` or `sudo`, set for the
  commands after it (`export HOME=$PWD`, cmd's `set HOME=%CD%`), in an inline
  `sh -c` or in PowerShell, the folder it names is the one where the word is
  expanded, not the one where git ends up (`cd /tmp; env -C /work/app
  HOME=$PWD git status`, `cd /tmp; HOME=$PWD bash -c 'cd /work/app && git
  status'`), and the line does not show the folders in between; it is
  `unknown`, a cautious answer where the folder is the workspace's
  (`export HOME=$PWD; git status`). Such a value is one more the variable may
  hold, and one the line gives after it is another, not the same again: a
  value only known when it runs is not added after another of the name, as
  the readers count every value, and a template of a folder is not one of
  those (`HOME=$PWD HOME=$(mktemp -d) git status` is `unknown`). An empty value
  is no file of config for `GIT_CONFIG_GLOBAL`, `GIT_CONFIG_SYSTEM`,
  `GIT_CONFIG` and `XDG_CONFIG_HOME` (which falls back to `HOME`, judged by
  itself), but an empty `HOME` is the root, where git reads `/.gitconfig`
  (`HOME= git status` is `unknown`); PowerShell and cmd remove a variable
  they set to nothing, so there it is as it was. A relative value is never a
  place of the workspace's: git moves before it reads config, to the
  repository `-C`, `--git-dir`, `GIT_DIR` or `--work-tree` name, to one an
  operand names (`git-upload-pack /tmp/evil`, `git fetch /tmp/evil`, `git
  clone file:///tmp/evil x`), or to the top folder of the work tree, and
  reads the relative path from there, which the line does not place:
  `GIT_CONFIG_GLOBAL=gitconfig git -C sub status`, `HOME=. git status` and
  `GIT_CONFIG_GLOBAL=gitconfig git upload-pack /tmp/evil` are `unknown`, as
  `git -C ~/evil status` is. (An absolute value is the same from anywhere.)
  The programs git is run as by a dashed name (`git-upload-pack`,
  `git-receive-pack`, `git-upload-archive`, any `git-*`) read the same
  config, and are judged the same way. Each program is judged against the
  values of those variables only, found by a chain of them kept with the
  values (as the loaders Ruby reads and the libraries a program loads are), so
  a line that sets one at every `git` costs the same at each, and no more
  than sixteen of them, the last given, are judged: past that where the
  config is read from is only known when it runs, `unknown`. A descriptor is not the null device (`GIT_CONFIG_GLOBAL=/dev/fd/3 git
  status 3< ~/x`, `/dev/stdin`, `/dev/stderr`): it holds what the line
  opened on it, so it is `unknown`. `HOME=/tmp/x npm test` is as it was: only
  the programs that read the variable for their own files are judged, git,
  curl, wget, aria2c and cargo.

  Config git reads from a file the line names, a repository it works in and
  the folder it runs its programs from are code the guard does not read in
  the same way, when they are outside the workspace or only known when they
  run:
  - A `-c` setting (also through `GIT_CONFIG_PARAMETERS` and
    `GIT_CONFIG_COUNT` with its `GIT_CONFIG_KEY_<n>` and
    `GIT_CONFIG_VALUE_<n>`) of `include.path` or `includeIf.<condition>.path`,
    the section and the key in any case, makes git read the config of that
    file, as `GIT_CONFIG_GLOBAL` does, and is judged as that is, "takes git
    config from a file the guard does not read" (`git -c include.path=/tmp/x
    status`); a path in the workspace is the project's own, a relative path is
    never the workspace's, and an empty one is none. A value only known when
    it runs is "gives git config only known when it runs", as for any key that
    is not harmless, and `--config-env` is that for every key.
  - The repository git works in is `unknown`, "takes git config from a
    repository the guard does not read", when it is outside the workspace or
    only known when it runs: where the `-C` options move it to (each read from
    the one before, an empty one moves nothing), and the places `--git-dir`,
    `--work-tree`, `GIT_DIR` and `GIT_WORK_TREE` name, a relative one read from
    where `-C` moved, as git reads it (`git -C /tmp/x status`, `GIT_DIR=/tmp/x/.git
    git status`, `git --work-tree=/tmp/x status`); `GIT_DIR=.git`, `git -C
    sub status` and the value `$PWD` stands for are the workspace's. The folder
    `-C` moves to may also be next to the workspace folder the line runs in,
    in the folder that holds it (`git -C ../other status` from `/work/app`):
    the repositories one works on beside each other, which are the user's own,
    and which the place of the folder must call neither a temporary folder, a
    home directory nor a system folder; the folder that holds them
    (`git -C .. status`) is not. Where the line is, with none of these
    given, is not judged here.
  - The folder git runs its programs from, `GIT_EXEC_PATH` or `git
    --exec-path=DIR` (the value joined to the option: a bare `--exec-path`
    only prints it), is `unknown`, "runs git programs from a folder the guard
    does not read", outside the workspace or only known when it runs
    (`GIT_EXEC_PATH=/tmp/x git fetch`): `fetch` starts `git-remote-https` and
    `git-upload-pack` from there. A relative path is never the workspace's, as
    for config, and an empty one is git's own folder.

  The programs git is run as by a dashed name are judged against the
  variables of these too.

  `git config KEY VALUE` (and `git config set`) keeps an argument only known
  when it runs in its place: a key so may be any (`git config "$k"
  '!rm -rf ~'` is `unknown`, "sets git config only known when it runs"),
  but alone it is read, unless it splits; a value so is judged by its key:
  a key whose value git runs is `system_settings` as its known form is
  (`git config core.pager "$p"`), an alias is `unknown` unless its body is
  sure to start with a git command (`git config alias.st "status $x"`
  stays safe), and any other key is read as `-c` is.

## What the finding says

- **What the finding says.** A finding that only such an option turns on
  says what the program may do, not that it does it: `git tag $TAG` is
  `git_discard`, "may delete a tag with an option only known when it runs",
  and `terraform apply $PLAN` "may destroy the infrastructure a
  configuration manages with an option only known when it runs". Where the
  option is written out, the reason is the usual one. `docker system prune
  $F` says what it does without `--volumes`, which it surely does. For
  `effect` such a finding is not a change but a line not understood, so
  `find $dir -name '*.rs'` and `git tag $TAG` are `Unknown`, as a line the
  guard cannot read is.
- **A machine setting.** See [Machine settings on macOS and
  Linux](machine-settings.md#machine-settings-on-macos-and-linux).

A value the reader cannot place as a word at all is still judged where it
stands: `rm $n` deletes a path only known when it runs, and `cp a $n` and
`tee $n` write one. PowerShell puts a variable's value in a bare word in
argument mode as in a double-quoted string, so the reader takes a bare word
that holds `$name`, `${…}` or `$(…)` (not after a backtick, nor inside single
quotes) as only known when it runs: `dd if=/dev/zero of=$d` is `wipe_disk`,
`rm -r x$d` a `delete` and `cp a x$d` an `overwrite`. A bare word that
starts with a variable and goes on with a path (`$HOME\notes.txt`) is read
as the double-quoted string it is, and where it is an argument it is no
finding of its own (see the paths below). The other bare word it spells out
is an option whose attached value is a variable and a path
(`--post-file=$HOME\.ssh\id_rsa`; see the paths below). PowerShell ends a
bare word at a comma that is not quoted, escaped or inside an expansion, and
hands each item to a native program as an argument of its own; the grammar
splits such a word itself (`.env,x`), but keeps a parameter word whole
(`--post-file=.env,x`), so the reader splits it, and reads each item as a
bare word: `wget.exe --post-file=.env,x` posts `.env`.

## What cannot be read is risky

A line is never safe because the guard gave up on it. These come back risky:

### Characters and POSIX text that cannot be read

- A line that holds a NUL (U+0000), in every shell, `unreadable`, "holds a
  NUL character": no program can be handed one in an argument, and a shell
  fed the line by its input drops it, so the line runs as no reading of it
  says. A grammar's scanner reads a NUL as the end of its input, so the
  grammar is handed a space in its place where the NUL stands by a space or
  an operator, and a `,` inside a word, and what the line does past it is
  still found, as the shell finds it with the NUL dropped.
- A POSIX text (the line, a script it runs, the string a shell's `-c` is
  given) that holds a space or a blank some C library reads as one where a
  grammar's scanner may ask it, or a character past ASCII in the name of an
  assignment, `unknown`, "holds a character that some systems read as a
  space or a letter". The bash grammar's scanner asks `iswspace`, `iswalpha`,
  `iswalnum` and `iswdigit`, and the libraries disagree past ASCII: glibc's
  and Apple's C locale class no other character, musl's and Microsoft's
  class Unicode's, each by its own table, and Microsoft's reads a character
  past U+FFFF by its low 16 bits, so the same line could be read one way on
  one host and another way on the next. So the grammar is handed none of
  them: each character past ASCII is written as `_` once for each byte it
  has (a name's character to every scanner, the way the grammar's own lexer
  reads it in a word), except right after the letters, digits and `_` of a
  `$NAME`, where a shell ends the name at a character past ASCII and the
  grammar is handed one that is no name's character, of the same length
  (U+00A1, U+2020 or U+1F600, which no library classes as a space, a letter
  or a digit), and the words are read from the text as written, so a target
  never shows what the grammar was handed. A letter, a name of a file, a word
  of another script or an emoji is therefore read as its ASCII twin is, and
  the line gets its answer. What is `unknown` is a fixed table of Unicode's
  properties, which are the same on every host: Unicode's white space past
  ASCII (U+0085, U+00A0, U+1680, U+2000 to U+200A, U+2028, U+2029, U+202F,
  U+205F, U+3000), U+180E, U+200B to U+200D, U+2060, U+FEFF and a character
  past U+FFFF whose low 16 bits are one of them or an ASCII white space
  (U+10009 to U+1000D, U+1001C to U+1001F, U+10020), and the ASCII controls
  U+001C to U+001F themselves, where a scanner may ask: outside quotes,
  comments and escapes; inside `$( … )`, a backtick, `$(( … ))` and `${ … }`
  wherever they stand, in double quotes and an unquoted here-document's body
  too; in the text of double quotes and of such a body right after a bare
  `$` (the grammar reads a space there as the end of the `$` and the word
  after it as its name), not in a run of text, where it starts, goes on
  (after the quote, an escape or a line break) or follows an expansion: there
  it is text in every shell, and the grammar is handed `_`, or a character
  that is no name's where a name ends, so its reading is the shell's on every
  host ([#400](https://github.com/camiloazula/milo-guards/issues/400)); and where a line of any here-document's body starts, after its
  white space. Not inside single quotes, a `$'…'`, a comment or a run of text
  in double quotes. And any character past ASCII in a word before its first
  `=` where a command's name or a prefix assignment may stand (at the start
  of the text, after `;`, `&`, `|`, `(`, a line break, a substitution, a
  prefix assignment or a keyword such as `if`, `then` and `do`): zsh reads
  such a word as an assignment where bash runs it as a command. A
  here-document whose delimiter holds a character past ASCII, quoted or not,
  is `unreadable`, "cannot be read in full": the grammar is handed the same
  word for every character of a length, so two delimiters that differ only
  there would end each other's body, and a command after the first would be
  read as text. The line is still read, with a blank written as a space, where
  a library that reads it so ends the delimiter at it, and what the line does
  beside such a here-document is found with that finding, never alone. `<<` inside `$(( … ))`, `(( … ))`, a subscript (`a[1<<2]`,
  `${a[1<<2]}`, `$[1<<2]`) or a group in one is a shift, and starts no
  here-document: the lines after it are code. The text is read once for this,
  with a stack and no recursion, so its cost grows with its length however
  its quotes, substitutions and here-documents nest, and a script in it is
  read the same way at its own level. What the line does beside it is found.
  PowerShell's own reading writes the other spaces as an ASCII one before the
  grammar sees them, and its scanner asks only whether a character is a
  space, so there only a character past U+FFFF whose low 16 bits Microsoft's
  table classes as a space counts: it is handed to the grammar as U+20041,
  which no library classes as a space, and read as PowerShell reads it, a
  letter. cmd's and Python's grammars ask the library nothing; the code
  reader does not read JavaScript that holds one where its scanner may ask
  (see [Code](../code.md#the-budget)).
  `tests/host_classes.rs` holds every character of a class to one answer.
- A POSIX line that holds a control character a terminal acts on,
  `unreadable`, "holds a control character a terminal acts on": every C0
  control character (U+0001 to U+001F) but a tab and a line feed, a carriage
  return unless a line feed follows it, and DEL (U+007F), anywhere in the
  line, quoted or not, since a terminal reads the line before the shell
  does. Typed into a terminal, `\x15` drops what came before it on the
  line, `\x08` and DEL erase, `\x17` erases a
  word, `\x03` and `\x1a` stop the command, `\x04` ends the input, `\x16`
  quotes the next character, a lone `\r` ends the line, and `\x1b` starts
  the keys an editing shell reads. Only the caller's line is read so; a
  script it hands a shell is not typed. PowerShell and cmd lines are read
  as they are (a lone `\r` there is already unreadable).

### Programs and scripts only known when they run

- A program or script known only when it runs: `$CMD`, `eval "$x"`, `trap "$x" EXIT`, `iex $s`,
  `-EncodedCommand`.
- Code handed to an interpreter that is not read: PHP and Lua (Ruby and Perl
  are read, but not after an option that loads other code: see
  [Inline code](inline-code.md#inline-code)), `erb`'s templates, and xonsh's, a shell
  whose language is Python and its own (`xonsh -c 'rm -rf ~'`, `echo … | xonsh`; a script file it is
  given, `xonsh build.xsh`, is the workspace's own, as `python3 x.py` is;
  its `-D`, `--shell-type` and `-st` take a value, and `--rc` every word
  after it that is not an option, as Python's `argparse` reads them, by a
  shorter start of their names too, so `xonsh --rc a.xsh build.xsh` has no
  script and reads its input; `xonsh -V` prints), and any code piped into an interpreter, or read
  from a file it is redirected from, or from a here-document after an option
  that took the next word (`perl -I lib <<'PL'`). A script only known when it
  runs (`python3 $F`, `node <(…)`), a module that runs what it is given
  (`python3 -m timeit CODE`), and `NODE_OPTIONS` that load a module in front
  of a program (see [Inline code](inline-code.md#inline-code)); a process substitution that
  downloads, or a script deno fetches from the network, run as a script, is
  `run_downloaded`. Python, JavaScript, Ruby and Perl given inline
  (`python3 -c`, `node -e`, `bun -e`, `deno eval`, `ruby -e`, `perl -e`) are read, and what they do
  is judged, but a line is safe only for code read whole: written whole on the
  line, with no option or environment around the interpreter, and made of
  plain statements and calls on a short list. Any other code is `unknown`,
  `runs code the guard does not read fully`, unless it is found to do
  something worse (see [Inline code](inline-code.md#inline-code)).

### PowerShell code that cannot be read

- A .NET call that deletes, writes or starts a program.
- A PowerShell command whose name the line sets to something only known
  when it runs: an alias to a command not written out (`Set-Alias x $t; x`),
  a function whose body is not a block written out (`$function:f = $b; f`),
  an alias whose name is not written out (`Set-Alias $n Remove-Item`), and a
  name a script the line runs sets after a command of that name was judged
  (see [Aliases and functions a PowerShell line sets](run-later.md#aliases-and-functions-a-powershell-line-sets)).
- PowerShell code known only when it runs: a script block that is not written
  out where a cmdlet takes it (`Invoke-Command $b`, `-ScriptBlock $b`, `Start-Job`,
  `Start-ThreadJob`, `Register-ScheduledJob`, `Set-PSBreakpoint -Action`,
  `-Process`/`-Begin`/`-End`/`-RemainingScripts` and the first block of
  `ForEach-Object`, `Where-Object -FilterScript`, `New-Module` (also `nmo`),
  `Measure-Command`, `Trace-Command -Expression`), a hook set on `$ExecutionContext.InvokeCommand` (by
  assignment or its `set_` method, `LocationChangedAction` among them), and code built
  from text (`[scriptblock]::Create(…)`, `NewScriptBlock`, `InvokeScript`,
  `ExpandString`, whose `$( )` subexpressions run). A block
  written out is read where it stands, and so is a string written out as the
  text of the code; a method name quoted (`.'InvokeScript'(…)`) is the same
  method. A method called by a name only known when it runs
  (`.$m('…')`, `.($m)('…')`, `."Invoke$x"('…')`) may be any method, `InvokeScript`
  and `Delete` among them, so it is risky; a property read (`$row.$col`) has no
  call and is not. A member of the session named only when it runs, or
  reached by a way the guard cannot name (its `psobject`, `psbase`,
  `psadapted` or `psextended`, an item by index, the result of a call), may
  be a hook or a method that runs code, so a call of one or an assignment to
  one is `unknown` when it comes after a member that leads to the session
  (`InvokeCommand`, `SessionState`, `SessionStateProxy`), whatever the chain
  starts at (`$Host.Runspace.SessionStateProxy.InvokeCommand.$h = $b`,
  `$PSCmdlet.SessionState.InvokeCommand.$h = $b`,
  `$ExecutionContext.InvokeCommand.psobject.Properties['CommandNotFoundAction']
  .Value = $b`), or anywhere in a chain that starts at `$ExecutionContext`,
  `(Get-Variable ExecutionContext)` or a variable the line sets to something
  that may reach the session (`$ec = (Get-Variable ExecutionContext).Value;
  $ec.$m.$h = $b`, `$ic = $ExecutionContext.InvokeCommand; $ic.$h = $b`, and a
  variable set from such a variable, `$a = $ic`). A value may reach the
  session when it names `$ExecutionContext`, one of those members or
  `Get-Variable`; each variable a value names is followed to the ones set
  from it once. A hook named as text, as an item or an argument of a call
  in a chain (`$x.psobject.Properties['CommandNotFoundAction'].Value = $b`,
  `$x.GetType().GetProperty('PreCommandLookupAction').SetValue($x, $b)`), is
  the hook on any object: `unknown` unless its block is written out, which
  then runs later. `::Create`
  on a type only known when it runs (`$t::Create(…)`, `([type]'scriptblock')
  ::Create(…)`) may be `[scriptblock]::Create`, and is read as it is; code
  built or run from text with a download in its arguments
  (`[scriptblock]::Create((iwr …))`, `InvokeScript((irm …))`) is
  `run_downloaded` as well. `BeginInvoke` and `InvokeAsync`, like `Invoke`,
  run what a `[powershell]` instance's `AddScript` or `AddCommand` gave it,
  or a delegate, so they are `unknown` on any object. `Where-Object Name -eq x` takes a word first as the property
  of the comparison, so only another first argument that is not a block
  written out (`? $b`, `Where-Object $prop -eq 1`) is risky, as is
  `Trace-Command`'s second argument (`Trace-Command Name $b`) or its `-Command`.
  `ForEach-Object Name` takes a member name, not a block, and what
  follows it is the member's arguments (`$list | % Add $item` is safe), but a
  member name is judged as the call written out is: a method that is
  risky as `.Invoke()` and `.Delete()` are (`% Invoke`, `-MemberName Delete`),
  `InvokeScript`, `NewScriptBlock` and `ExpandString` (their text is read when
  written out, positionally or after `-ArgumentList`), and a hook set by
  `set_` or by its property given an argument. `Start-Job` takes
  `-InitializationScript` by position after the block, so `Start-Job { … } $init` is risky, and a named
  `-InitializationScript` on `Start-ThreadJob` or `Register-ScheduledJob` does not
  make a block given by position safe. A splat (`@p`) on these cmdlets may hold a
  block, so it is risky unless the cmdlet runs one block only and one is written
  out. A comma list stays with the parameter it follows (`-ArgumentList $x, $y`),
  and so does the argument after a parameter written with a colon
  (`-Confirm:$false`), a common parameter (`-ErrorAction Stop`) and `-Args`.
  The same holds for `Register-ArgumentCompleter -ScriptBlock`,
  `Set-PSReadLineKeyHandler -ScriptBlock` (also the second argument by
  position, after the key) and `Use-Transaction -TransactedScript` (also by
  position), and for `.Where(…)` and `.ForEach(…)`, whose argument may be a
  block. A script file only known when it runs (`-FilePath $f`, also
  `-LiteralPath` on `Start-Job`) given to `Invoke-Command`, `Start-Job`,
  `Start-ThreadJob` or `Register-ScheduledJob` is `unknown` too. One of these
  cmdlets given no block, no argument by position, no splat and nothing in
  its place (`-FilePath`, `-DefinitionName` and `-DefinitionPath` on
  `Start-Job`, `-MemberName`, `Where-Object -Property`,
  `Set-PSReadLineKeyHandler -Function`) takes its block from
  `$PSDefaultParameterValues`, set anywhere in the session, or fails: so
  `Invoke-Command`, `Start-Job -Name x` and `Get-ChildItem | Where-Object`
  are `unknown`, and a block set as a default on an earlier line is not run
  unseen by a later `Set-Location ~; Invoke-Command`. `Set-PSBreakpoint`,
  which runs without an action, is not.

### PowerShell properties, members and defaults

- A PowerShell property that may be a script block only known when it runs.
  `Sort-Object`, `Group-Object`, `Select-Object`, `Measure-Object`,
  `ConvertTo-Html`, `Join-String` and the `Format-` cmdlets take a property
  (`-Property` and first by position, and `-GroupBy` on the `Format-`
  cmdlets), and `Compare-Object` (also `compare` and `diff`) one by name
  only, that may be a block or a calculated property, a table with one
  (`@{n='x';e={ … }}`), which they run on each item. An argument by position
  after the first and its list is another parameter's value (the separator
  of `Join-String`, the head of `ConvertTo-Html`), never a block. A word the
  grammar reads with its comma (`Name, @{e=$b}`) is a list with what follows
  it. A name, text, a number, a block written out, or a list or table of
  them is read (`Sort-Object Length`, `Select-Object Name, @{e={ $_.Length
  }}`), as `$true`, `$false` and `$null` are; any other value (`Sort-Object
  $b`, `Select-Object @{n='x';e=$b}`, `(Get-Prop)`) and a splat are
  `unknown`. A table is read at most 16 deep.
- A PowerShell script member only known when it runs. `Add-Member` and
  `Update-TypeData` add a member whose value, for a `ScriptMethod` or a
  `ScriptProperty`, runs as a block whenever the member is used: a `-Value`
  or `-SecondValue` (for `Add-Member` also by position, after the type and
  the name) that is not a block written out is `unknown` unless the member
  type is written out as one that runs no script (`NoteProperty`,
  `AliasProperty`, `CodeProperty`, `CodeMethod`, `PropertySet`, `MemberSet`,
  `Property`, `Method`), or `Add-Member` is given `-NotePropertyName`,
  `-NotePropertyValue` or `-NotePropertyMembers`. A type only known when it
  runs, a splat and `Update-TypeData -TypeData` (objects that may hold script
  members) are `unknown`.
- A PowerShell type or format file. `Update-TypeData` and
  `Update-FormatData` given a file (`-AppendPath`, `-PrependPath`, by any
  prefix, `-Path` and `-PSPath`, the aliases of `-AppendPath`, whole, or
  first by position, also after a switch such as `-Force`, and a default
  parameter value that gives one, below) load
  its script members and blocks, which run whenever an object of the type is
  used or formatted; the guard does not read the file, so the cmdlet is
  `unknown`, with the reason `loads a type or format file whose scripts run
  later`, and so is a splat, which may give one. Without a file they load
  again the files the session already has (`Update-TypeData` alone), or add
  the members the line writes out (above), and stay as those are judged.
- A PowerShell replacement that may be a script block. Since PowerShell 6
  `-replace` (also `-ireplace` and `-creplace`) runs a block given as the
  replacement for each match: a replacement that is not text, a number or a
  block written out (`'a' -replace 'a', $b`), and a right side that is not a
  list written out (`-replace $pair`, which may hold a pattern and a block),
  are `unknown`. `-split` (also `-isplit` and `-csplit`) takes a block as its
  delimiter, first in its list, and runs it for each character: a delimiter
  or another value of the list that is not text, a number or a block written
  out is `unknown` (`'a' -split $b`, `'a,b' -split $b, 2`); `$env:PATH
  -split ';'` is safe.
- A PowerShell default parameter value that may be a script block only
  known when it runs: an entry of `$PSDefaultParameterValues` set to one
  (`$PSDefaultParameterValues['Invoke-Command:ScriptBlock'] = $b`, the whole
  table set to a table with one, `.Add(key, $b)`, `.set_Item(key, $b)`) is
  `unknown`, as the cmdlet it names runs it, unless its key is written out
  and names, with no wildcard, a parameter that never takes a block
  (`'*:Encoding'`, `'Out-File:Width'`, a common parameter and a few more
  `powershell/blocks.rs` lists).
- A PowerShell default parameter value of any kind is a parameter of each
  cmdlet its key matches (`powershell/defaults.rs`, read once for the whole
  line, wherever on it the value is set, since a command before it may run
  after it). A key written out, `Cmdlet:Parameter`, gives each cmdlet whose
  name (an alias read as its cmdlet) its cmdlet part matches, with
  PowerShell's wildcards and in any case, the parameter by name with the
  value after its own arguments (`-Path:` and `~`), as if the line wrote it,
  unless the command names that parameter itself, before any rule reads the
  command, the ones for script blocks and type files among them: so
  `$PSDefaultParameterValues['Remove-Item:Path'] = '~'; Remove-Item
  -Recurse` deletes the home directory, `'Remove-Item:Path' = $p` deletes a
  path only known when it runs, `'Update-TypeData:AppendPath' = 'x.ps1xml'`
  loads a type file, and `$PSDefaultParameterValues['Get-ChildItem:Force'] =
  $true; Get-ChildItem` stays safe. A value written out as text is that
  text, and a block written out is a block (read where it is set); any other
  value (a variable, `$true`, an expression, whose result PowerShell takes
  as the value) is only known when it runs. A key only known when it runs,
  or one whose parameter part holds a wildcard, gives the value by position
  instead. The defaults are the session's: text `Invoke-Expression` runs
  takes the ones set before it and may set more for what follows
  (`$PSDefaultParameterValues['Remove-Item:Path'] = '~'; iex 'Remove-Item
  -Recurse'` deletes the home directory), while the text a new process runs
  (`powershell -c '…'`) starts with none; a block written out, a job's among
  them, is read where it stands, with the line's.

  A line that may set defaults the guard does not read gives every cmdlet
  an argument only known when it runs, so its paths are only known when it
  runs: the whole table set to a value only known when it runs, a method
  only known when it runs, the variable reached any other way (`$d =
  $PSDefaultParameterValues`), more than 16 entries, and the variable got,
  set or made by its name. That is `Get-Variable`, `Set-Variable` and
  `New-Variable` (by name or alias) given its name, a wildcard that matches
  it (`Get-Variable PSDefaultP* -ValueOnly`) or a name only known when it
  runs (`Set-Variable -Name ('PSDefault' + 'ParameterValues')`, `-Name
  $n`), and `Get-Variable` given no name, which gets every variable; any
  cmdlet given a path on the `Variable:` drive that may name it, the drive
  itself among them (`Get-Item Variable:PSDefaultP*`, `New-Item -Path
  Variable: -Name …`), or a plain name that may after the line went to the
  drive (`cd Variable:`); `-OutVariable` and `-PipelineVariable` naming it;
  and a method given its name as text
  (`$ExecutionContext.SessionState.PSVariable.Set('PSDefaultParameterValues',
  …)`). A cmdlet that only gets, alone as a statement of the line, prints
  what it gets and sets nothing (`Get-Variable PSDefaultParameterValues`,
  `Get-ChildItem Variable:`), and text that only says the name
  (`Write-Host 'PSDefaultParameterValues'`) is no use of it. A key with no
  parameter part (`Disabled`), `.Remove` and `.Clear` set none, and a
  program that is no cmdlet takes none. Default values give the cmdlets of
  a line, and of the text it runs in the same session, at most 1024
  arguments, as a line does not pay in length for them: past that, the line
  is `unknown`, with the reason `gives default parameter values to more
  commands than the guard reads`, and nothing more is given. A parameter the
  command gives by position is not matched against the default, which
  PowerShell then leaves unused: an accepted false alarm.

### PowerShell variables and redirects

- A PowerShell variable is only known when it runs unless the line shows what
  it holds for certain (`powershell/variables.rs`, read once for the whole
  line before its commands are judged): a variable the line sets once, by a
  plain `=` that is a statement of its own at the top of the line (not in a
  branch, a loop, a block, a function or a chain, which may not run it), to a
  block written out or to text, a number or a list or table of them, holds
  that value where the line uses it after the assignment. A list or a table
  is held only when nothing on the line may change it in place without an
  assignment: no member, item or method of the variable is reached, and the
  line calls no method, sets no member or item of anything (which may be the
  same table under another name, `$t = $h; $t.e = $b`, or `$_`) and runs no
  `ForEach-Object` without a block (`$h | % Add e $b`). So `$sb = {
  Get-ChildItem }; Invoke-Command $sb` and `$p = 'Name', 'Length';
  Select-Object $p` are read as written out; the block is read where it is
  written, as an action that runs later, so a `cd` after it makes its
  relative paths known only when it runs (`$sb = { Remove-Item -Recurse
  -Force .\build }; cd ~; Invoke-Command $sb` is a `delete`). A variable set
  more than once anywhere on the line (in a block, a function, a `foreach`, a
  parameter, `$global:sb`), used before the assignment or with a scope
  (`$global:sb`, `$using:sb`), and one PowerShell sets itself (`$args`,
  `$input`, `$_` and the other automatic variables) are not read; nor is any
  variable on a line that may set one the guard does not see: `Set-Variable`
  (also `set`, `sv`), `New-Variable`, `Clear-Variable`, `Remove-Variable`,
  `Get-Variable`, `Invoke-Expression`, `Tee-Object -Variable` (also `tee`),
  `Import-LocalizedData -BindingVariable`, `Update-List`, an alias the line
  sets, `New-PSDrive`, a command whose name is only known when it runs (`&
  $c`, `& ('Set-' + 'Variable')`), `Set-Item`, `New-Item`, `Rename-Item`,
  `Copy-Item`, `Move-Item`, `Set-Content` or `Add-Content` with a path not
  written out or piped to it, a splat (but one of a table the line holds,
  below), a `-OutVariable` or another common
  parameter that stores into a variable, a path on the `Variable:` or `Alias:`
  drive, `[ref]`, a `data` section, a `trap` (which may run before an
  assignment ahead of it), a member name only known when it runs, a member
  set named `Value`, and the members `PSVariable`, `GetFrameVariables`,
  `SetVariable`, `set_Value` and `SetValue`, however their names are quoted
  (also as a member name `ForEach-Object` is given). A variable the session made constant before the line keeps its
  value though the line assigns it; the guard reads the line, not the
  session, and does not see that.
- A PowerShell word that may be a redirect and cannot be told apart: a `>`
  with no file after it (`echo x 1>`), two in one word (`a>b>c`), a `>` in a
  word that also holds a quote or an escape (`1>"..\x.txt"`, `` 1>x`.txt ``),
  or one in the name of the command (`echo>f`, `& echo>f`). It is `unknown`,
  `has a word that may be a redirect the guard cannot read`. A `>` inside a
  closed quote of a word is read as text (`--format="%an <%ae>"`), unless a
  double-quoted span holds `$(` or a backtick (`--format="$(echo a>f)"`).
- A PowerShell line that holds a `<` outside a string, a comment, a braced
  variable's name (`${a<b}`), a backtick's escape (`` a`<b ``) and what `--%`
  passes on as it is. PowerShell reserves the operator and refuses the line
  before any of it runs, in an argument as in an expression: `sort < x.txt`,
  `sort <x`, `python 0<&3`, `ssh-keygen -C <comment>`, `1 < 2`, `echo
  <<EOF`. The grammar reads it as an input redirect, a word or part of one
  (`0<`, then `&3` as a job), so the guard looks for it in the tree: the
  text of each node that none of its children covers, outside quotes opened
  there (`--author="Me <m>"` is text), with the text of a string left out
  but a `$( … )` in it read (`"a$(1 < 2)b"` is refused too). Such a line is
  `unreadable`, `holds a <, which PowerShell refuses to run`; a merge
  (`2>&1`) is no `<`, and in cmd `<` is the program's input (`sort <
  x.txt`, `python 0<&3`).

### Other values and lines that cannot be read

- A database statement known only when it runs: `psql -c "$Q"`.
- A value only known when it runs that may hide an output of `dd`, an
  operand of a delete, or an option that destroys or changes a machine
  setting (see [Values only known when they
  run](#values-only-known-when-they-run)).
- A path built at run time or by a brace list.
- A value only known when it runs where bash reads a value again as code:
  arithmetic, `${!x}` and `${x@P}` (see
  [Values read again as code](run-later.md#values-read-again-as-code)).
- A program named by a brace list or a wildcard (`r{m,x} -rf ~`, `./*
  -rf /`).
- A loop, a conditional or a `{` stuck to a word after `time`, `!`, `coproc`
  or zsh's `repeat` (`time for …; do …; done`, `! {rm -rf ~;}`), and words
  after the file of a redirect on a group, a loop or a subshell (`{ ls; } >
  out rm -rf ~`), which the grammar cuts up, and a zsh `repeat N` with no
  statement after it.
- A line the grammar cannot parse.
- Shells nested past a limit, a parse tree nested too deep, a line longer
  than the limit, or one the grammar would read over and over past its
  budget (see the limits under [Splitting](splitting.md#splitting)).

`unknown` is for a program or a script. `unreadable` is for a line the guard
could not read.

