# Wrappers and scripts

Part of [the shell guard's design](../shell.md).

Contents:

- [Package runners](#package-runners)
- [bun and deno](#bun-and-deno)
- [Words that start a command of their own](#words-that-start-a-command-of-their-own)
- [Brace lists and sequences among arguments](#brace-lists-and-sequences-among-arguments)
- [Tools that run their arguments as a command](#tools-that-run-their-arguments-as-a-command)
- [The files a wrapper writes its own output to](#the-files-a-wrapper-writes-its-own-output-to)
- [What fish keeps for later shells](#what-fish-keeps-for-later-shells)
- [parallel, env -S and the scripts they hand on](#parallel-env--s-and-the-scripts-they-hand-on)
- [Shells and interpreters started from cmd](#shells-and-interpreters-started-from-cmd)
- [Scripts handed to a shell](#scripts-handed-to-a-shell)
- [A command a variable or an option names](#a-command-a-variable-or-an-option-names)
- [The limits of a line](#the-limits-of-a-line)

Wrappers come off: `sudo`, `env`, `nice`, `timeout`, `xargs`, `find -exec`,
`Start-Process`, `start`. `sudo rm` is `rm`, run as root, and the `NAME=value`
words sudo takes after its options set the program's environment (`sudo FOO=1
rm` is `rm`). `Start-Process` reads its parameters as the cmdlet does: each
that takes a value takes the next argument whatever it is (`-WindowStyle
Hidden`, `-Credential`, `-WorkingDirectory`, `-Verb`, `-RedirectStandardInput`,
`-ArgumentList '-c x'`), so none is left where the program is read; the strings
of `-ArgumentList` are joined into one command line that the program splits as
it does after `--%` (`Start-Process psql -ArgumentList '-c "DROP TABLE t"'` is
`drop_data`); and `-RedirectStandardOutput` and `-RedirectStandardError` write
their file, as a redirect does. A wrapper's option that starts the program in
another folder (`env -C`, `start /d`, `Start-Process -WorkingDirectory`) is
followed (see [Where a line is](working-folder.md#where-a-line-is)). The words that run the
command after them in a POSIX shell come off too: `command`, `builtin`, zsh's
precommand modifiers `noglob`, `nocorrect` and `-` (they take no options, so
`noglob -- rm` runs a program named `--`), and `coproc`. An option of `xargs`
with its value attached and only known when it runs (`xargs --max-args="$N"
rm`, `--max-a=$N`, `-n$N`, `-0P$(nproc)`) is one word of `xargs`'s own, so the
program after it is still read (`xargs_valued`); one whose value says what
`xargs` puts each word in place of or where it reads them from (`--replace=$R`,
`-I$R`, `--arg-file=$F`), and an option whose name is only known when it runs,
leave the program unknown. `busybox` and the
multi-call firewall programs `xtables-nft-multi`, `xtables-legacy-multi` and
`xtables-multi` run the program they name (`xtables-nft-multi iptables -F`
is `iptables -F`), and their own names for it too: `main4` is `iptables`,
`main6` is `ip6tables`, `restore4` and `restore6` are `iptables-restore`
and `ip6tables-restore`, `save4` and `save6` their `-save`. `nsenter` runs
the program after its options in another process's namespaces (`nsenter -t
1 -a systemctl stop sshd` is `systemctl stop sshd`): `-t`, `-N`, `-S` and
`-G` (and `--target`, `--net-socket`, `--setuid`, `--setgid`, or a prefix
that names one alone) take a value, the namespace options, `-r`, `-w` and
`-W` take theirs only in the same word (`-m/proc/1/ns/mnt`, `-W/srv`), and
`-w`, `-W` and `-r` (`--wd`, `--wdns`, `--root`) start the program in a
folder of that process's, as entering its mount namespace does (`-m`,
`--mount`, `-a`, `--all`), since the kernel then moves it to that
namespace's root: where it runs is then only known when it does
(`nsenter -t 1 -m rm -rf etc` deletes a path only known when it runs).

`Start-Process` joins its argument list (`-ArgumentList`, `-Args`, or the
words after the program) with spaces into one command line, which the program
splits as Windows programs do: spaces separate words outside `"…"`, `""` in a
quote is a quote, and backslashes count only before a `"`. So
`-ArgumentList '-c "DROP TABLE t"'` hands `psql` the two words `-c` and
`DROP TABLE t`. The words no longer show that a value was quoted, so the word
after `-ArgumentList` is its value whatever it starts with, and a word that
starts with `-` and holds a space is the list given by position (`Start-Process
psql '-c …'`), not a parameter. A literal array of strings
(`-ArgumentList @('-c', 'DROP TABLE t')`) is its items, as a comma list is;
`-RedirectStandardInput FILE` (`-RSI`) is a redirect of the file onto the
program's input, as `psql < FILE` is, and the file of each redirect is not an
argument of the program.

## Package runners

**Package runners** come off too, with each runner's own options skipped:
`npx`, `npm exec`, `pnpm dlx` (also `pnpx` and `pnx`, its aliases), `pnpm exec`,
`yarn dlx`, `yarn exec`, `bunx`, `bun x`, `deno x`, `dx`, `uvx`, `uv tool run`, `uv run`, `pipx run`, and
`gem exec`, which installs the gem first as `npx` installs a package. The
program the runner names is judged (that a runner may download the package
is not a finding of its own: the guard's policy for `npx`, which `gem exec`
follows), with a version after the package taken
off (`npx rimraf@5`). Where the runner names the package apart from the
program (`npx -p pkg prog`, `uvx --from pkg prog`) the program is the one
after the options. An option that takes a value is skipped with it, because
one that is missed would turn its value into the program, so each table is
the runner's own list and not a guess: npm's is every setting of its config
definitions that is not a boolean with its shorthands (`npm -C dir`, `npx
--editor vim`, `npm exec --logs-dir x`), read as npm reads them (an
unambiguous start of a name is the option, `--ed vim`; `npm exec` takes a
`true` or `false` after a boolean; `npx` first puts its own `--` before the
program, so a word it took for a value that npm did not is the program);
pnpm's is its own string and number settings, `exec`'s `--resume-from`,
`dlx`'s `--allow-build` and npm's settings, which it reads too; yarn's is
the options of `yarn --help` that name a folder, a host, a number or a type;
bun's is the `--option=<val>` options of `bun --help` that also take the next
word (not `-c`, `--config` and `--inspect`, whose value only follows `=`);
bun itself takes the first word that does not start with a dash as its
subcommand, before any option reads a value (`bun -c rimraf a` runs `rimraf`,
`bun -F x echo` runs `bunx echo`, `bun --title repl` opens the REPL), so that
word is read too, and when it is `x`, `run`, `exec`, `repl` or a delete tool
both readings are judged and the riskier one counts (the two share the wrappers a line may have and at most 32 such forks are made in a line, past which it is unreadable, so a line that forks at every `bun` is too wrapped like any other, not slow); deno's is its option definitions that take one value; uv's is `uv run --help` and the hidden
options real uv still takes a value for (`--python-preference`,
`--python-fetch`, `--max-recursion-depth`); pipx's is `pipx run --help`
(`--fetch-missing-python` is a flag). `npm exec` and `npm x` take the first
`--` for themselves, before the program or after it (`npm exec sh -- -c
'cmd'` runs `sh -c 'cmd'`); `npx` hands it on. `npx -c`, `npm exec -c` and
`pnpm -c exec` (the option may stand before `exec` too) run a shell command,
and so does `yarn exec`, whose arguments are a script. npm's `-c` is found as
npm reads it, among every option before the program, also before `exec`: at
the end of a bundle (`npx -yc 'cmd'`), spelt `--c`, given its value after `=`
(`npx -c='cmd'`), or put before the subcommand (`npm -c 'cmd' exec`). A bundle
of any length is read to its end, never given up on as the program. Each is
read as a script: in cmd where the line is for Windows (npm and pnpm start the system
shell there, and PowerShell's own grammar does not apply), in POSIX otherwise.
`yarn` (also `yarn run`) and `bun` (also `bun run`) start a delete tool by its
name (`yarn run rimraf dist`). `pnpm NAME` runs the script NAME of the project
and, with none by that name, the program (pnpm: "will execute the command as a
shell script"), so it is read as `pnpm exec NAME` unless NAME is a command of
pnpm, its alias, or an npm command it passes on (`pnpm rm lodash` removes a
dependency): `recursive`, `multi` and `m` are pnpm's own spellings of `-r`, so
`pnpm recursive exec rm -rf ~` is read as `pnpm -r exec rm -rf ~`; `pnpm sh -c 'rm -rf ~'` and `pnpm find ~ -delete` are read like
the program, `pnpm rimraf dist` is a delete tool, and an unknown script name
(`pnpm lint`, `pnpm dev`, `pnpm build`) is safe. `bun run name`
also starts any program on the path when it is no script (`bun run rm -rf
x` deletes): a word after `bun run` and its options that is no file (no
folder in it, no extension) is judged as the program, so `bun run build` is
safe as an unknown name and `bun run sh -c 'rm -rf ~'` is read like `sh -c`.
Bare `bun name` runs only scripts and bins of the project, so only a delete
tool is read there. The delete tools that come as packages (`rimraf`, `del`
and `del-cli`, `premove`, `rmrf`) delete their operands, judged as `rm` judges them: `bunx rimraf /` and `pnpm dlx rimraf ~`
are `Delete`, `npx rimraf dist` is safe. Only `del` and `del-cli` have a dry
run, and only `--dry-run` is read as one: `del -n ~` deletes as far as the
guard knows. What a runner starts is a program, never a builtin of the shell,
so `npx cd src` does not move the rest of the line to `src`.

A runner's table lists the options that take a value; any other option may be
a flag or take the word after it (a table can miss one, and a runner may
read an option it does not document), so the program is any word the options
may leave first, and each is judged: `pipx run --index x rimraf ~` is
`Delete` whether `--index` takes `x` or not, and `uvx --isolated ruff check .`
is safe both ways. A word that starts with a dash is never such a value. The
same holds in front of the runner's subcommand: when the word after the
options is no subcommand but the one after an option the table does not list
is, that option takes the word (`micromamba --log-level info run rm -rf ~`,
`poetry --opt x run …`, `yarn --opt x workspace web exec …`).
This holds for the runners whose options are a list (`bunx`, `bun x`, `uvx`,
`uv`, `pipx`, `yarn`, `deno x`, `dx` and the environment runners below);
npm's and pnpm's options are read by their own parsers. The readings share the
32 forks a line may make, past which it is unreadable.

The runners of a project's environment start the command after `run` as `uv
run` does, past their own options before and after `run`: `poetry run` (`-C`,
`-P`), `pdm run` (`-p`, `-c`, `-L`, `--venv`), `hatch run` (`-e`, `-p`,
`--data-dir`, …; also `hatch env run [options] [--] CMD`; the matrix
variables in front of the command, `+py=3.12` and `-py=3.10`, and an
environment in front of it are taken off, so `hatch run +py=3.12 test:rm -rf
~` runs `rm`), `conda run`, `mamba run` and `micromamba run` (`-n`, `-p`,
`--cwd`, `-r`, `--log-level`, …), `pixi run` (`-e`, `--manifest-path`, …) and
`pixi exec`, read as `uvx` is (`-s`, `-c`, `-p`, …), `pipenv run`
(`--python`, `--pypi-mirror`), `rye run` (`--pyproject`) and `volta run`
(`--node`, `--npm`, `--pnpm`, `--yarn`, `--env`). `mise exec` (also `mise x`)
runs the command after its `--` (the words before it are tools: `mise exec
node@20 -- rm -rf ~`), and `-c` (`--command`) runs a shell line, its value
next or joined to it (`-c'cmd'`, `-c=cmd`, `--command=cmd`). `corepack` in front of a
package manager (`corepack pnpm@9 dlx rimraf ~`, `corepack npx …`) starts it,
read as the manager is; `corepack enable` and its other commands are its own
business. `yarn workspace NAME CMD…` runs `yarn CMD…` and `yarn workspaces
foreach [options] CMD…` runs it in each workspace, so both are read as `yarn
CMD…` (`yarn workspace web exec rm -rf ~`), and yarn 1's `yarn workspaces run
NAME` as `yarn run NAME`. `yarn NAME` and `yarn run NAME`, where NAME is no
command of yarn, run the project's script of that name or else its program,
so with words after NAME they are read as that program, as `pnpm NAME` is
(`yarn cdk destroy`, `yarn rimraf dist`; `yarn cdk synth` is safe). A name
alone is the project's script, not read as a program: `yarn format` in cmd
and `yarn shutdown` are safe (a delete tool alone, `yarn rimraf`, is still
read as the tool). `node` is no command of yarn, so `yarn node -e 'code'` is
`node -e 'code'`. `npm explore PKG -- CMD` (also
without `--`) runs CMD as a line of the system shell, and `deno task --eval
'cmd'` its words as a line of deno's own shell, read as POSIX.

Packages that run a command are read the same way, whether a runner starts
them or not: `shx` runs a command of the `shelljs` package by its name (`shx
rm -rf ~` is `rm -rf ~`), `cross-env` the command after its `NAME=value`
words (each of which it sets, as `env` does), `dotenv` the command after its
options or `--`.
`cross-env-shell` runs its words after the assignments as a shell line,
`concurrently` each of its arguments and its `--teardown`, with its shortcuts
spelt out (`npm:dev` is `npm run dev`), and `npm-run-all`, `run-s` and `run-p`
each of theirs: each line is read, the riskiest counts, and a word after an
option they do not list is read as a line too. With `-P`
(`--passthrough-arguments`) the words after concurrently's `--` are no lines:
they fill in the placeholders of its lines, `{1}` the first, `{@}` each and
`{*}` all as one, each quoted for the shell as concurrently quotes it (a `~`
stays as it is), so `concurrently -P 'rm -rf {1}' -- ~` runs `rm -rf ~`.
`npm-run-all` runs `npm run` with each argument: a name alone (`format`,
`reboot`) or a first word with a wildcard (`watch:*`) names the project's
scripts and is read as `npm run NAME`; a line with words after its first
(`'rimraf ~'`) is read as the program it names too.

A package that installs its program under another name is judged as that
program: `aws-cdk` is `cdk`, `cdktf-cli` is `cdktf`, `firebase-tools` is
`firebase`, `awscli` is `aws`, `azure-cli` is `az`, `dotenv-cli` is `dotenv`
and `npm-run-all2` is `npm-run-all` (`npx -y aws-cdk@2 destroy --all` is
`destroy_resources`). A Python runner (`uvx`, `uv`, `pipx`)
takes a version specifier or extras off the package as `@version` is taken
off for npm (`uvx rimraf==1.0 ~`, `pipx run 'black[jupyter]'`). The command
`npx` and `npm exec` run in place of a program is also the `npm_config_call`
the line sets where they run (npm reads the name in any case, so
`NPM_CONFIG_CALL` too), read as `-c` is: a prefix assignment, `env`, an
assignment or `export` earlier in the line, PowerShell's `$env:` and cmd's
`set`; a value only known when it runs is `unknown`. Every value the line gives
it is a command that may run, one set in a branch, a subshell or a function
body, or in front of the runner, as well as the one before it, so each is read
(past eight of them the command is only known when it runs). The line sets the
value once and may run it many times (`npx; npx; …`), each a reading of the whole
value, so those readings are bounded by the longest line (64 KiB), as they
would be had the line written the command out each time; past it, the line
is unreadable. `bun run -e`, `--eval`, `-p` and `--print` are `bun -e` and
the rest, also with the code joined to the option (`--eval='code'`), their
code read as such but not read whole, since `bun run` loads `.env` first.

## bun and deno

`bun` and `deno` are interpreters. The code given to `bun -e`, `--eval`, `-p`,
`--print` (also in a bundle, `bun -pe 'code'`, or with the code attached, `bun
-e'code'`) and `deno eval` is read and judged like the code of `node -e` (see
[Inline code](inline-code.md#inline-code)); in cmd and PowerShell lines it is not read, and
comes back as `Unknown`. `bun repl`, `deno repl`, a bare `deno` and a script
read from the input (`bun run -`, `deno run -`, `uv run -`) run code the guard
does not read: `Unknown`, or `RunDownloaded` after a download; in cmd and
PowerShell lines a REPL reads its input only when it is handed one, something
piped into it (`echo x | deno`) or a file redirected onto it (`deno < x.js`),
and in cmd lines so does a script read from the input (`type x.js | bun run
-`, `bun run - < x.js`). The options before the
subcommand are skipped with their values (`bun -d x:1 -e 'code'` is still
inline code). `bun exec 'script'` runs a shell script, read as POSIX like `sh
-c`. `bun run file`, `deno run file` and `bun file` are judged like `node
file`, so a script the same line writes is not read, also after options (`bun
--hot run file`) and after deno's `watch`, which is `run --hmr`. So is `uv run
file.py`, and `uv run --script file`: `uv` runs Python on the file, like
`python file`. `deno run npm:pkg` runs the package's program like a runner,
and so do `deno watch npm:pkg` and `deno npm:pkg`: deno's default subcommand
is `run`. A script deno fetches from the network, a URL of `http:` or
`https:` (its scheme in any case) or a package of the `jsr:` registry, is
code no line shows: `deno run https://…`, `deno https://…`, `deno watch
https://…` and `deno run -A jsr:@x/y` are `run_downloaded`, in every shell.
An npm package is judged by the program it runs, as `npx` judges one. A
script or a subcommand only known when it runs (`deno run $F`, `bun $F`) is
`unknown`. `deno serve` runs its module as `deno run` does, and `deno test`
and `deno bench` every module they are given; a module deno loads before
the script (`--preload`, `--import`, `--require`, the files of `deno repl
--eval-file`) is judged the same, and so is an import map it fetches
(`--import-map https://…`), which may point any import anywhere. Code in a
`data:` URL (`deno run 'data:application/javascript,…'`, `--preload
data:…`) is on the line and not read: `unknown`, `runs an encoded script
that cannot be read`. `deno x` and `dx` are package runners, like `bun x`. In cmd lines
`bun`, `deno` and `dx` are read as in the other shells (`bun x rimraf C:\`,
`bun run rimraf C:\`, `deno run npm:rimraf C:\`, `dx rimraf C:\`, and the
POSIX script of `bun exec "rm -rf ~"`), but a script from the input that
nothing is handed to is not, and inline code is `Unknown` there, also when the
code cannot be told (a loader in front of `-e`, as in `bun --import r.js -e
"$X"`). `deno -v` and `deno --help=full` only
print. The options of `deno` that take their value
only after `=` (`--reload`, `--env-file`) do not take the next word.

## Words that start a command of their own

`coproc` is read as the shells read it. A simple command takes no name, so the
first word is the program (`coproc NAME cat` runs `NAME`); a group may take
one (`coproc NAME { … }`). The program is the first word past the name, the
`{` words that open the group (`coproc { { rm -rf ~; }; }` is read through
both), `NAME=value` words and `!`, as it is without `coproc`: `coproc FOO=1 rm
-rf ~`, `coproc { ! rm -rf ~; }` and `coproc NAME { FOO=1 rm -rf ~; }` judge
the `rm`. A redirect in front of the command gives the command its words
back, as any redirect does (see [Splitting](splitting.md#splitting)): `coproc { 2>/dev/null
rm -rf ~; }` and `coproc > out rm -rf ~` are `Delete`. The grammar reads the
`}` that closes such a group as a command of its own; the shell runs nothing
for it, so the walk takes off one bare `}` with no arguments for each `{` a
`coproc` opened in the same script, and it is no unit: `coproc { ls *.txt; }`
and `coproc NAME { ls; }` only read, as `coproc cat` does, and a quoted `'}'`
is still a program. The same holds for a group after the other words that
start a command of their own, which the grammar reads as programs: `time {
ls; }`, `! { ls; }` and zsh's `repeat 3 { ls; }` only read too. A group whose commands start on the next line (`coproc
NAME {`, a newline, `ls`) leaves the `coproc` with nothing to run on its own
line: it is no unit either, and the lines after it are read as they stand. The
grammar has no `coproc`, so three forms are not read, and are risky:

- A loop, conditional, `case` or function after it, or inside its group
  (`coproc while …; do …; done`, `coproc NAME { for …; do …; done; }`), is cut
  into pieces whose body hides behind the program `do`: `Unreadable`.
- A `{` stuck to a word (`coproc {rm -rf ~;}`): zsh runs it as a group, the
  grammar reads `{rm` as a program of that name: `Unreadable`.
- A group that never closes in its script (`coproc {`, `coproc { ls }`, `coproc
  { ls; '}'`), which bash does not run as written: `Unreadable`.

The other words that start a command of their own are read the same way,
since the grammar does not read a group or a negation after them either.
bash's and zsh's `time` (after its `-p`) runs the command after it, past `{`,
`!` and `NAME=value` words: `time { rm -rf ~; }`, `time ! rm -rf ~` and
`time FOO=1 rm -rf ~` judge the `rm`. A word has the shape of an assignment
by how it is written (a name that is not quoted or escaped, an optional `+`,
`=`), as the shell reads it, not by the value it makes: `'X'=v`, `"X"=v`,
`X\=v` and `{X,Y}=v` are no assignment, the shell takes each for the program.
The walk that reads a command says so for each argument, from the written
word, in the unit's `lookalikes`, which goes with the arguments when a wrapper
is taken off, and a word is stepped over only when it is not one: so at any
depth, `not not 'X'=/bin/rm -rf ~`, `time ! time 'X'=…` and `coproc NAME {
'X'=…; }` read the word as the program, a path judged where it lands
(`Delete`), and a program that is no path (`time 'X'=1 cmd`) is `unknown`,
where it was once stepped over and the word after it read as the program.
`time`, `!`, `not` and the like after any wrapper that is not itself a word
of the shell (`command time X=/bin/rm -rf ~`, `env`, `nohup`, `sudo`, `nice`,
`timeout`, `xargs`, `stdbuf`, `flock`, `taskset`, `strace`, `chroot`,
`unbuffer`, `watch`, `find -exec`, and so any program) are programs of that
name, not the shell's: they step over nothing, and the first word is the
program, so `X=/bin/rm` is `Delete` and `X=1` is `unknown`. So is `time`
where the program of that name runs, not the shell's word: written as a
path (`/usr/bin/time X=/../bin/rm -rf ~`, `./time`), in another case
(`TIME`), or quoted or escaped (`'time'`, `"time"`, `\time`, `ti\me`, as the
shell finds a reserved word only unquoted); after another `time` that is the
program (`/usr/bin/time time X=…`); and in the script of dash or ash, which
have no `time` word (`dash -c`, `ash -c`, `busybox ash -c`). Its first word
after its options is the program there, `execvp`'s: `X=/../bin/rm` is judged
where it lands, as `./x/../bin/rm` is, and `X=1` is `unknown`. A `time`
written bare in a line, `bash -c`, `zsh -c` or `ksh -c`, or in what `eval`
and `trap` run there, is the shell's word, which steps over assignments
(`time X=1 make` is safe). `sh` is dash on Debian and Ubuntu and bash on
macOS, Fedora, Arch and openSUSE, which keeps the word in POSIX mode, so what
is handed to a `sh` is read both ways, and the line takes the findings of
each: `sh -c 'time X=/bin/true rm -rf ~'` is `Delete` (bash steps over the
assignment), and so is `sh -c 'time X=/../bin/rm -rf ~'` (dash runs the
path), and `sh -c 'time X=1 make'` is `unknown` (dash runs a program named
`X=1`). The same holds for `posh` (which comes from pdksh, which has the
word), `watch`, which hands its text to `sh -c`, and the programs that run a
line through `sh -c` (`git submodule foreach`, `git rebase -x`, `npx -c`,
`npm exec -c`, a package runner's shell mode, `mise exec -c`); a script that
does not name `time` is read once. A shell the line starts inside any of
them reads its own (`sh -c "bash -c 'time X=1 make'"`). The shell's own
words, which step over assignments after one another, are `time`, `!`, a
group's `{`, `coproc`, zsh's `repeat` and `do`, and fish's `begin`, `and`,
`or` and `not`; fish's `command` and `builtin` are not among them. In fish's
commands a word is an assignment only as fish takes it: a name of letters,
digits and `_` directly followed by `=`, so `NAME+=v` and `NAME[i]=v` are
the program, and a name with an escape in it (`\x58=v`) is spelled with a
backslash (`\X=v`), which is no assignment to the grammar either. A word
whose value is only known when it runs (`X=$(f)`, `X="$y"`, `X=$y`) is stepped
over as well, and the line is `unknown` for the variable, which the command
may be given for the shell or the program to read (`time RUBYOPT=$X ruby
x.rb`): `time X=$(echo 1) rm -rf ~` is `Delete` besides. A value of
`NODE_OPTIONS`, `PYTHONPATH`, `ZIPOPT` and `ZIP` given so, or appended to
(`NAME+=…`), is handed to the command as a value only known when it runs.
`env` steps over such a word too, and the line is `unknown` for it: `env
X=$(f) rm -rf ~` is `Delete` besides, and `env PATH=$PATH:/x make` is
`unknown`.
After `!` the grammar reads a group's `{` as a program; wherever `{` or `!`
is a program, the command after it is what runs: `! { rm -rf ~; }` is
`Delete`. zsh's `repeat
N` runs the command or group after its count (`repeat 3 rm -rf ~`, `repeat 3 {
rm -rf ~; }`), or the list after `do` (`repeat 3 do rm -rf ~; done`), N
times: it is read as a loop (see "Function bodies and loops" below). A loop,
a conditional or a function after any of them (`time for …`, `! while …`), and
a `{` stuck to a word (`time {rm -rf ~;}`, `! {rm -rf ~;}`), are cut up by the
grammar as after `coproc`, and are `Unreadable`: a program named `while`, `if`,
`for` or any of the words that open such a command, and one that starts with a
`{`, is read so wherever it stands. So is a program named `do`, `then`, `elif`
or `else`, the body of a loop or a conditional the grammar cut off from the
words that open it, but right after a `repeat` that stands alone: zsh skips
the separators after `repeat`'s count, so `repeat 3; do rm -rf ~; done`, on
one line or on three, runs the `rm` three times, and the grammar reads
`repeat 3` and a program named `do`, which the walk reads as the `repeat`'s
list (`Delete`; `repeat 3; do ls; done` is safe).

## Brace lists and sequences among arguments

A brace list or a sequence expression among a program's arguments is read
as the words it makes, as bash, zsh and ksh spell it out before the program
runs: a list can make an option and its value out of one word, so the words
the rules read are the ones the program is handed (`sudo {-u,root} rm -rf ~`
is `sudo -u root rm -rf ~`), for every program, interpreter and wrapper
alike. It is read both ways, as the line writes it and as the words it makes,
and the line's findings are every one of either, said once: dash and ash
spell nothing out, so the line as written is what they run, and `sh` may be
either; the line as written is also what the guard has always read, and no
finding of it goes. A second reading is made when spelling changes a word of
the command, and the units of both are judged as any are, so `effect` and
`explain` hold both and `locate` places the findings of both. A program
that changes how the shell reads the rest of the line is read as written
only, and a bare list in it is `Unknown`, `holds a brace list the guard does
not spell out`: the options and the folder (`shopt`, `set`, `setopt`,
`unsetopt`, `emulate`, `cd`, `pushd`, `popd`, `chdir`), the variables, names
and builtins it sets (`export`, `declare`, `typeset`, `local`, `readonly`,
`read`, `mapfile`, `readarray`, `printf -v`, `let`, `unset`, `alias`,
`unalias`, `hash`, `enable`), and `eval`, which reads its words again as
code. Which program it is is the one the command runs once its wrappers are
off, never a word among its arguments (`bash {-c,…} cd` is read as any
`bash`). The words are made where the line is walked, from the word as
written, so what is quoted or escaped (`'{a,b}'`, `\{a,b}`) is no list, as
is a brace with no comma or sequence in it (`{a}`, `{}`, `${x,,}`); the words
after the file of a redirect (`cmd 2>/dev/null {a,b}`) are spelt out too.
Each word is read as a plain word is, with its tilde (`~+` is `$PWD`) and its
quoting: an empty word the line quotes (`{'',}`) is an argument, and one it
does not is none; a part only known when the line runs (`{a,$x}`,
`{a,$(cmd)}`, a substitution in backticks, `<(…)`) makes that word a
template, as a string with an expansion in it is, and `$HOME`, `$PWD` and
`$TMPDIR` are the places they name, unless the line sets them.

A command spells out as many words as one of its length can hold (a word is a
byte and a space; 256 at least), the line 256 KiB, and a word at most 12
lists and 256 words, so that lists that make hundreds of words, many times
over, are read in the time the same bytes of plain words take. Past one, or
for a word zsh reads another way, the word is read as each element of each of
its lists alone, with every other list a `*` and nothing, when it has at most
64 lists and 1 KiB, so that an option or a secret among the words is still
read: `id_rsa{,{1..300}}` is `id_rsa` and `id_rsa*`, and `{{1..300},-x}` is
`*` and `-x`. Those words lose their order and what goes with what, so the
command has the `Unknown` finding as well (a word of one list or one sequence does not: its
elements alone are its words), and they are paid for from the line's bytes
and as many words as its length holds, like the others, so that a line of
long words of many lists is read in the time of the same bytes of plain
words. A word that cannot be read so either, or has nothing left to be paid
with (longer, more lists, a form zsh (`{a-z}`) or ksh93 (`{1..3%d}`) reads as
words that the guard does not model), is one only known when it runs, as `$x`
is, and the command has the same `Unknown` finding. A reading with the words of a list moves the line nowhere it
would not as written, except that a command left with no words that autocd
would take for a folder (`ls {,}` is `ls`) leaves it in a folder only known
when it runs. The words of a list that the grammar cuts in two where the pieces
touch (a substitution in backticks inside it, an escape after its `{`) are
joined, also after the file of a redirect. A word that holds a variable, more text
and then a second variable followed by more text is cut in two as well, at the
`$` of the second variable: the first piece ends in that bare `$` and the
next node, which touches it, starts with the variable's name. The pieces are one
word, a template whose second variable is a part only known when it runs, as a
word with one variable is. That holds for an argument, for a redirect's file and
for the value of a variable a command sets, with its range over all of the
word; and for a command's name, which the grammar then leaves as the rest of the
word a prefix assignment's value or a redirect's file starts, so that the
program is the first word after it (the words that come first and read as
assignments are unknown, and a command left with no program is the
no-op builtin; when a redirect that follows holds words after its file, which the
grammar takes for more files of it, the first of them that is no assignment is the
program and the rest are its arguments, and an assignment among them is not read as
one: the line is unknown; a here-string's word is cut so too). A piece that does not
start with a name makes the word one only known when it runs. A name only partly known in a folder that holds keys is a
name in that folder, as one wholly unknown is. Where it cuts a word apart at an escaped
blank after a quote, and drops the blank, the pieces are not joined: two nodes
of a command (its program, arguments, redirects and the words after one) with
`\` and a blank between them, in one pass over the gaps and with no model of
quotes, make the command `Unknown`, `has a word the guard reads as two`, with
or without a brace (a line continuation is no blank); so does a `\` right after the end of a node, which a word is never over before (the grammar ends the word there, or lexes what follows an escaped blank and a `#` as a comment), in the words of a command and of its redirects, of a `for`, a `case` and a declaration. A comment that starts right after `\` and a blank, whose backslash is not itself escaped, anywhere in the tree, makes the line `Unknown` the same way: in the shell a `\` and a blank never end a word, so the `#` is no comment, and what follows it runs (`X='a'\ # ; …`, `{ ls; } > 'a'\ # ; …`). The same check reads the parts of a statement with redirects, an assignment, an array, an `unset`, a `case` item, a test and an expansion. A `\`, a carriage return and a line feed is the control-character rule's: the grammar reads a line continuation, a shell the escaped carriage return and a line feed that ends the command, so the line is `Unreadable`. `set --` is given its parameters as it is. The words keep the place of the word
they were made from, so a finding about one covers the part of the line that
holds the list, not a target. PowerShell and cmd spell no braces out, and
are not read so.

The program after a wrapper is the word the shell makes of it. Where the
wrapper is given it among its arguments (`command {rm,-rf,~}`, `sudo r{m,x}
-rf ~`, `command r{m..m} -rf ~`) it is one of the words above, and the
command is judged as spelt out. A brace list or a sequence expression where
the program itself stands (`r{m,x} -rf ~`, `r{m..m} -rf ~`, `{1..3}`, `{a..c}`,
`{1..9..2}`) is spelt out into words, the first of which is the program:
`Unreadable`, `runs a program a brace list names, which
cannot be read`, behind a wrapper or not (`{rm,-rf,~}` alone is a line the
grammar cannot parse). The check reads the word as the shell has it after
quotes are taken out, so a quoted list (`'{rm,-rf,~}'`), which the shell does
not spell out, is `Unreadable` too. A word with an unquoted wildcard (`./* -rf
/`, `?? -rf /`, `[r]m`) names the first file it matches, so the program is
only known when it runs: `Unknown`, as for `$CMD`. A quoted one (`'*' -h`) is
the name as written; behind a wrapper (`env ./* -rf /`) the guard no longer
knows whether the word was quoted, and reads a wildcard as one either way,
also behind zsh's `noglob` (`noglob ./*`), which keeps the shell from
expanding it. A `[` alone is a name, as the program `[` is.

## Tools that run their arguments as a command

**Tools that run their arguments as a command** come off as `sudo` does,
each with the options it reads and those of them that take a value, as
`getopt` reads them (in a bundle, `strace -fo log rm`, or attached):

- Tracers and runners: `strace` (`-o`, `-e`, `-p`, `-s`, `--detach-on` and
  its other options that take one), `ltrace` (`-o`, `-e`, `-l`, `-p` and the
  rest, as `getopt_long` reads them, a long one also by a shorter start of
  it), `ssh-agent`, `chronic` and `script`.
  `script -c` (`--command`, wherever it stands, as util-linux reads it) runs
  a shell line; otherwise the words after the file it records to are the
  command (the BSDs and macOS), and `-p` plays a recording back and runs
  nothing. `-F` takes a value on FreeBSD (`-F pipe`) and none on macOS, so
  both readings are judged and the riskier counts.
- `launchctl asuser UID` and `launchctl bsexec PID` run the words after them;
  `launchctl submit … -- cmd` starts the command as a job (with `-p`, the
  program `-p` names, given the words after `--`).
- `limactl shell [OPTIONS] INSTANCE [--] CMD…` runs the words after the
  instance in the machine `INSTANCE` (`limactl shell default rm -rf ~` is
  `delete`); its options and `limactl`'s own end at the instance, and one
  `--` right after it is taken off. `lima` is `limactl shell --instance
  default`: `limactl shell`'s options may stand first, and a `--` ends
  them. Lima quotes each word into a line for the machine's shell, but
  leaves the leading words with a `=` as assignments, their names unquoted:
  `NAME=value` words are taken off, as `sudo` takes them, and a leading word
  whose name is not one (`'x;rm -rf ~;y=1'`) makes the line read as the
  shell reads it. `--workdir DIR` (or `--workdir=DIR`) starts the command in
  `DIR`, read as a POSIX path. Without it Lima runs `cd` to the folder the
  line is in, and to the home directory when that folder is not shared with
  the machine, so the command is read from both (`limactl shell default rm
  -rf build` is `delete`, as it deletes `~/build` then). With no command it
  opens a shell.
- `nix run INSTALLABLE -- ARGS` runs the package's program, named by the
  attribute after `#` (`nixpkgs#hello` runs `hello`, `nixpkgs#bash -- -c
  '…'` reads the script); a package sets which of its programs runs, which
  need not be its name and may be one that runs its arguments, so the words
  after `--` are also read as a command, and the riskier reading counts;
  with no installable (`nix run -- ARGS`, the flake of the folder it is in),
  they are read as one. `nix shell INSTALLABLES… -c CMD…` and `nix develop
  [INSTALLABLE] -c CMD…` (`--command`) run every word after `-c` as the
  command, with the options anywhere before it; without `-c` they open a
  shell. `nix env shell` is `nix shell`'s newer name and `nix dev-shell`
  `nix develop`'s old one, read the same. `nix-shell` runs the shell line `--run` or `--command` gives, the
  last of them as Nix keeps the last, in bash (`nix-shell -p hello --run 'rm
  -rf ~'` is `delete`, `nix-shell --run "$CMD"` is `unknown`); without one
  it opens a shell. Given a script whose first lines are `#!` and `#!
  nix-shell` as its first word, it runs that script (shebang mode), the
  words after it the script's: a first word that may be a file other than
  a Nix expression (not an option, a `.nix` file, a folder such as `.` or
  one that ends in `/`, a `<nixpkgs>` path, a URL, or a `channel:` or
  `flake:` name, which Nix fetches as it does a URL) runs code the guard
  does not read, `unknown`, beside the reading of the words as nix-shell's
  own (`nix-shell ./x.sh`, `nix-shell "$f"`; `nix-shell shell.nix` is
  Safe). Nix takes any of its settings as an option, so a known
  table is read (`-I`, `-j`, `--arg NAME VALUE`, `--option NAME VALUE`, a
  setting turned off, `--no-NAME`, or added to, `--extra-NAME VALUE`, and
  bundled short letters, `-vvL`, `-j4`, as Nix splits them).
- The runners that load secrets into the command's environment first:
  `aws-vault exec PROFILE [--] cmd`, `doppler run`, `op run`, `infisical
  run`, `direnv exec DIR cmd` and `dotenv` (dotenv-cli, `-e`, `-v`, `-p`
  and `-c` take a value). `doppler run --command` and `infisical run
  --command` run a shell line: POSIX on a POSIX line, cmd on Windows.
  `doppler run`, `op run` and `infisical run` are read from cmd as from
  POSIX and PowerShell: `doppler run -- rd /s /q C:\Users\me` is `delete`.
- GNU parallel's `sem` (`parallel --semaphore`) runs its command once, read
  as `parallel` reads a job (below) with no value: its options are
  `parallel`'s, and a command it is given as one word is a shell line (`sem
  'rm -rf ~'`). It reads no input for values; `sem --wait` runs nothing.
  `parallel` is `sem` too with `--semaphore`, or an option that starts
  semaphore mode as it does (`--id`, `--semaphorename`, `--st`,
  `--semaphoretimeout`, `--bg`, `--wait`, and `--fg` without `--tmux`).
- Windows' console hosts and runners, from any shell: `conhost` (its
  options compare without case, a handle such as `0x4` among them, and
  `--` ends them), Windows Terminal's `wt` (each `new-tab`/`nt` and
  `split-pane`/`sp`, and the command written with neither, runs the
  command line after its options, in the folder `-d`/`--startingDirectory`
  names; a `;` word sets the commands apart, each judged, and the
  subcommands that only move the focus or a pane run none), Sysinternals'
  `psexec` and `PsExec64` and their kin `paexec` (after a `\\COMPUTER` or
  `@FILE`, also after the options, options with `-` or `/` in any case,
  `-w DIR` the folder, `-i`
  taking a session only when a number follows; they run the program through
  a service they install, so as an administrator: `elevated`), `gsudo` (its
  own options, `-i`/`--integrity`, `-u`/`--user` and `--loglevel` taking a
  value), NirSoft's `nircmd` and `nircmdc` (`exec SHOW PROGRAM…`, `exec2
  SHOW FOLDER PROGRAM…`, `elevate` and `runassystem` run a program, `execmd
  …` a line of cmd, `elevatecmd …` and `cmdwait MS …` a command of its own),
  `pcalua -a PROGRAM -c ARGS -d FOLDER` (the program and its arguments read
  as a line of cmd, `-c` running to pcalua's next option; a library it is
  given, `-a x.dll`, is `unknown`, "runs code from a library") and `rundll32`'s functions that start the program after
  them (shell32's `ShellExec_RunDLL`, url's `FileProtocolHandler`, zipfldr's
  `RouteTheCall`); any other function of `rundll32` is native code the guard
  does not read, `unknown`, "runs code from a library" (but
  `user32.dll,LockWorkStation`, which PowerShell hands on as two words).
  `mshta` given a file on this machine's disk runs the workspace's own
  application, as a script file is; given one on another machine (`http:`,
  `https:`, `ftp:`, a share) a script it downloads, `run_downloaded`; and
  given any other scheme (`vbscript:`, `javascript:`, `about:`, `file:`,
  `res:`, `mhtml:`) code the guard does not read, `unknown`. nircmd's own
  commands that change the registry (`regdelkey`, `regdelval`,
  `regsetval`), delete a file (`filldelete`) or shut the computer down
  (`exitwin`) are those findings. Windows' own `sudo` reads as `sudo` does. PowerShell's
  `Invoke-WmiMethod` and `Invoke-CimMethod` of `Create` on `Win32_Process`
  start the command line they are given, as `wmic process call create`
  does: `unknown`, "starts a program through WMI".
- zsh's builtin `emulate MODE -c ARG` runs `ARG` in that mode (`-c` alone
  or among the other flags, `-Lc`, past each `-o` and `+o` with its value):
  it is a script, so `emulate sh -c 'rm -rf ~'` is `delete`.
- On POSIX systems, from any shell but cmd: `toybox` runs its applet as
  `busybox` does; the queues `tsp` (task-spooler; an option that acts on
  the queue, `-l`, `-t`, `-k` and the like, runs none) and `nq` run the
  command after their options later; `dbus-launch`, `dbus-run-session`,
  `xvfb-run`, `tini` and `dumb-init` run it on a bus, a display or as an
  init; `runuser` (`-c` a shell line, as `su -c`, also among the words
  after `--`, which it hands the shell; with `-u` the command after the
  options), `sg GROUP [-c] CMD` (a shell line; words a shell reads back as
  they are are the program and its arguments), `setpriv`,
  `numactl`, `cgexec`, `capsh` (the words after `--` handed to bash, or to
  the shell `--shell=` names; `==` runs capsh again), `gosu`, `su-exec`,
  runit's `chpst` (`-C DIR` starts it in `DIR`; `-/ ROOT` in a file system
  rooted elsewhere, read as bubblewrap's is) and daemontools' `setuidgid`,
  `envuidgid`, `envdir`, `softlimit`, `setlock` and `pgrphack` run it as
  another user or with other limits; `flatpak-spawn` (`--directory` the
  folder), `distrobox enter … -- CMD` and `toolbox run CMD`, whose
  containers share the home directory, run it there; and the terminal
  emulators (`xterm`, `uxterm`, `urxvt`, `rxvt`, `st`, `alacritty`,
  `konsole`, `gnome-terminal`, `mate-terminal`, `xfce4-terminal`,
  `terminator`, `tilix`, `lxterminal`, `sakura`, `qterminal`,
  `terminology`, `x-terminal-emulator`, `kgx`, `ptyxis`, `cool-retro-term`,
  `guake`, `eterm`, `aterm`) run the words after `-x`, `--execute` or `--`
  as a program, and after `-e`, `--command`, `--exec` or
  `--execute-command` the words or the one word as a line, since terminals
  differ there (xterm and alacritty take the words, gnome-terminal and
  xfce4-terminal a line), both judged.
- What runs code the line does not show: `fc` without `-l` runs again, or
  edits and runs, commands of the shell's history, and so do zsh's and
  ksh's `r` and PowerShell's `Invoke-History` (`r`, `ihy`); `fc.exe`,
  Windows' file compare, is no builtin: `unknown`, "runs commands from the shell's
  history". A library `LD_PRELOAD`, `LD_AUDIT` or macOS's
  `DYLD_INSERT_LIBRARIES` names (set in front of the program, with `env`
  or exported) is loaded into every program the line starts, but a builtin
  that starts none: `unknown`, "loads a library into the program"; an empty
  value loads none, and a search path (`LD_LIBRARY_PATH`) is not one.
  `history -w FILE` and `history -a FILE` write the file.
  `sudo -e` (`--edit`) and `sudoedit` edit their operands as root, each a
  write ("edits"), and run the editor their variables name, not a program
  the operands name.

### Options of launchers with a table of their own

An option one of `nix run`, `nix shell`, `nix develop`, `nix-shell`,
`limactl shell`, `doppler run`, `sem` or a launcher above that reads a
table of its own options (`conhost`, `wt`, `psexec`, `gsudo`, `tsp`, `nq`,
`dbus-launch`, `dbus-run-session`, `runuser`, `setpriv`, `numactl`,
`cgexec`, `dumb-init`, `flatpak-spawn`, `toolbox run`) does not know may
take the word after it as its value, so where the command
starts, or what it is, is not known: `Unreadable`, `runs a command after
an option that cannot be read` (`nix develop --frobnicate x -c ls`,
`limactl shell --frobnicate default ls`, `doppler run --frobnicate x rm
-rf ~`, `conhost --frobnicate cmd /c rd /s /q C:\Users\me`). One before the subcommand
(`nix --frobnicate x develop -c ls`, `limactl --frobnicate shell …`, `doppler
--frobnicate x run …`) is read the same when a subcommand that runs a command
follows it, since the option may be what takes the word; otherwise the
program is judged itself (`nix --frobnicate build`). A word only known when
it runs may be such an option, `-c`, `--run` or the subcommand itself, so it
is `Unreadable` too, `runs a command after a word only known when it runs`:
among the options and installables of `nix shell`, `nix develop`, `nix run`
(unless `--` follows it) or `nix-shell`, with a word after it (`nix develop
"$c" rm ~/.bashrc`, `nix-shell "$o" 'rm ~/.bashrc'`), and where the
subcommand of `nix`, `limactl` or `doppler` stands, when `-c`, `--command`
or `--` (`nix "$sub" nixpkgs#hello -c rm …`), `shell` (`limactl "$x" shell
…`), or `run` or `--` (`doppler "$x" run -- rm …`) follows it. A lone one at
the end, or one before none of those, leaves the program judged itself.
- `wsl` runs its words as a line in the Linux shell of a distribution, from
  any shell of Windows: after its options (`-d`, `-u`, `--cd`,
  `--shell-type`, `--distribution-id` take a value; a `~` among them starts
  in the home directory, as `--cd ~` does), or every word after
  `--`, read in the POSIX grammar. `-e` (`--exec`) runs the words after it
  as a program and its arguments, with no shell. Any other option
  (`--list`, `--install`, `--shutdown`) manages WSL and runs nothing. Windows
  hands `wsl` one command line, which it passes on to the shell as it is;
  whether the line it is started from quotes an argument with a space is not
  on the line, so both are read and the riskier counts: `wsl pwsh -c
  "Remove-Item C:\Windows -Recurse"` runs `Remove-Item` as one script, and
  `wsl 'rm -rf ~'` may run `rm -rf ~`. The shell starts in the folder
  `--cd` names, read as a Linux path: `~` is the home directory, and an
  absolute Windows path is where WSL mounts it (`C:\Windows` is
  `/mnt/c/Windows`), so `wsl --cd C:\Windows rm -rf System32` is `delete`.

## The files a wrapper writes its own output to

**The files a wrapper writes its own output to**, beside the command it
runs, are written as a redirect writes them: judged by where they land,
from the folder the wrapper runs in, a file only known when it runs is not
known, and a file the line writes and then runs is a script nobody read
(see "A script a line writes and then runs" under [What cannot be read is
risky](unknown-values.md#what-cannot-be-read-is-risky)). So
`strace -o /etc/passwd ls` is `overwrite` and `time -o ~/.bashrc ls` is
`overwrite`, `writes to a shell startup file`, while `strace -o trace.log
ls` is Safe. Only the wrapper's own options are read, before the command it
runs (`strace ls -o /etc/passwd` gives `ls` its `-o`); every one is judged,
not only the last, which is the one the program keeps.

- `strace -o FILE` (in a bundle, `-fo FILE`, or attached, `-oFILE`) and
  `--output FILE` (or `--output=FILE`). With `-ff` strace writes `FILE.PID`
  beside `FILE`, and the guard judges `FILE`, in the same folder. A
  `FILE` that starts with `|` or `!` is a command strace pipes its output to,
  which a shell runs: it is read as a POSIX line of its own (`strace -o '|rm
  -rf ~' ls` is `delete`), and one only known when it runs is `unknown`.
- `ltrace -o FILE` and `--output FILE`, which may be shortened (`--out=`).
- `time -o FILE` and `--output FILE` (GNU's, which may be shortened:
  `--out`; `-a` and `--append` add to the file, which is a write too), the
  BSDs' and macOS's `-o`. bash's and zsh's own `time` takes no `-o`, but a
  POSIX shell without one runs the program, so the option is read whichever
  runs. The options are read as GNU `time` reads them for what it runs too:
  `time -ao log rm -rf ~` and `time --out log rm -rf ~` judge the `rm`.
  Homebrew installs GNU `time` as `gtime`, read the same, though as a
  program and never a shell's word (`gtime rm -rf ~` is `delete`, `gtime
  -o ~/.bashrc ls` is `overwrite`).
- `script FILE`, the file it records to: the first word after its options,
  after `-c` too, or `typescript` in the folder it runs in when there is
  none (`cd /etc && script` is `overwrite`), unless `-p` plays it back,
  which reads it (a flag letter `-p`, as in `-dp`; not a `p` in an option's
  value, as in `-cpwd` or `-Bperf.log`, nor the value `-c -p`); and the files of util-linux's `-B`, `-I`, `-O` and `-T`
  (`--log-io`, `--log-in`, `--log-out`, `--log-timing`, any of them also
  shortened), `-t` (its file attached on util-linux, a time on the BSDs,
  read as a file either way) and `--timing=FILE`, wherever they stand, as
  util-linux reads its options, and FreeBSD's `-F pipe`. Both readings of
  `-F` are taken, so the file of either is judged.
- `fish -o FILE` (`--debug-output`) and `fish -p FILE` (`--profile`) and
  `--profile-startup FILE`, the debug output and the profiles fish writes,
  attached (`-pFILE`, `--profile=FILE`), in a bundle (`-ip FILE`), with the
  long options by any prefix of their name that no other starts with, and
  among the options before the first operand, where `getopt` stops. A
  file in the workspace is Safe, as for `strace -o`: `fish -p ~/.bashrc -c
  true` is `overwrite`, `writes to a shell startup file`, and `fish -p
  profile.txt -c true` is Safe. The commands it runs are judged as before.

## What fish keeps for later shells

**What fish keeps for later shells** is a write of the file of its
configuration folder it goes to, so that core's places say what it is: a
startup file, as `echo x > ~/.config/fish/fish_variables` is. They are read
at the top of a line as in `fish -c '…'`, since a caller whose agent runs
fish hands over the lines it runs as POSIX ones. They are fish's own, and not
read in code known to be another shell's: `zsh -c`, `bash -c`, `sh -c`,
`dash -c`, `ksh -c`, csh and tcsh (`split.other_shell`, set where the
guard reads what such a shell is given; `fish -c` inside it is fish's again,
and so is what a program that runs the user's own shell is given there,
`script -c`, `su -c` and `parallel`: `bash -c 'script -c "set -U x 1"'` is a
write, as the user's shell may be fish,
`launch::read::option_readers::runs_users_shell`).
`zsh -c 'set -U x'` and `bash -c 'alias -s txt=vim'` are Safe. At the top of
a line, where the shell is not known, `set -U` is read as fish's (zsh's `set
-U` is rare), and so is `alias` by its form: see below.

- `set` with a universal scope (`-U`, `--universal` or a start of it
  that no other option starts with, alone or in a bundle, with `-x`, `-a`,
  `-e` and the rest) and a variable name is a write of
  `~/.config/fish/fish_variables`: it sets or erases a universal variable,
  which every later fish reads (`set -U fish_user_paths /tmp/evil
  $fish_user_paths`, `set -xU EDITOR vim`, `set -eU x`). With no name it
  lists them, and `-q`, `-S`, `-n` and `-h` read: none is a write. The
  options are read as fish's `set` reads them, up to the first operand or a
  `--`: `set -- -U x` sets the positional parameters of bash and `set -l x
  -U` a variable to `-U`, and `set -u`, `-e` and `-x` of bash are no
  universal scope. A `set` with no scope that finds the variable already
  universal changes it where it is, which the guard cannot see; that is a
  limit, as the environment a variable was inherited with is for the same
  `set`.
- `funcsave NAME…` writes `~/.config/fish/functions/NAME.fish` for each name,
  `-d DIR` (`--directory`) writes `DIR/NAME.fish`, and so do `funced
  --save` (`-s`) and `alias --save` (`-s`) for the function they make
  (`alias NAME=BODY` and `alias NAME BODY`, the name only). zsh's `alias -s
  txt=vim` defines a suffix alias and saves nothing, so where the shell is
  not known `alias -s` is fish's save only when it is `--save` (or a start
  of it, which no other shell has), or an operand has no `=` (`alias
  -s ll 'ls -l'`); when every operand is `NAME=BODY` (`alias -s txt=vim`,
  `alias -s md=code pdf=open`) it is zsh's and Safe. In `fish -c` `alias -s
  ll='ls -l'` is a save. A name only
  known when it runs is any file of the folder (`functions/*.fish`), a
  folder only known when it runs is a file only known when it runs. Their
  options are read as `argparse` reads them, among the operands too, and
  none of them writes without a name, or with `-h`. What a saved alias runs
  is judged where it is called, as an alias of the line is.
- `abbr` that adds, erases or renames (`-a`, `-e`, `--rename`, and a name
  and an expansion with no option) is a write of `fish_variables` too,
  unless it is `-g` (`--global`), or it lists, shows or queries (`-l`,
  `-s`, `-q`, `-h`, or no name). Before fish 3.6 `abbr -a` kept the
  abbreviation in a universal variable, since 3.6 it does not, and the guard
  cannot tell which fish runs the line: as for an `&` in a word, it takes
  the riskier reading, and a fish from 3.6 on is asked about an `abbr` that
  saves nothing. A name alone (`abbr foo`) adds nothing either.
- `fish_add_path PATH…` saves `fish_user_paths` as a universal variable
  unless a scope says otherwise, so it is a write of `fish_variables`: with
  no scope, `-U` (`--universal`) or an option that only orders it (`-a`, `-p`,
  `-m`, `-v`). `-g` (`--global`) and `-P` (`--path`) keep it to the session,
  `-n` and `-h` change nothing, and with no path there is nothing to add.
  The options are read among the operands, as `argparse` does, and the
  last scope wins (`fish_add_path -U -g x` is Safe, `-g -U` is not); an
  option only known when it runs (`-$scope`) may be a scope and is a write.
- `fish_config prompt save [NAME]` writes `functions/fish_prompt.fish` (and
  may write `fish_right_prompt.fish` and `fish_mode_prompt.fish`: one finding
  for the folder is enough), and `fish_config theme save [NAME]` is a write of
  `fish_variables`. Any other subcommand (`prompt choose`, `theme show`,
  `browse`, none) writes nothing; a `save` only known when it runs
  (`fish_config prompt $x`) may be one, and a first word only known when it
  runs before a `save` (`fish_config $sub save`) may be `prompt` or `theme`,
  so both writes are said.
- The folder is `~/.config/fish`. fish reads `XDG_CONFIG_HOME` to move it,
  and the guard reads no environment; a line that sets it for the command
  (`XDG_CONFIG_HOME=/x fish -c 'set -U …'`) is not followed either: the
  variables a line sets for a program are kept for the files that program
  reads, a short list that is not fish's, and a value is not carried into
  the commands it is given. The answer is the one for `~/.config/fish`, a
  startup file. That is a deliberate limit, on the risky side: what the line
  writes is never judged safe for it.
- `effect` is `changes` for each of these, as it is for `strace -o`: a
  write is a change whatever it lands on.

## parallel, env -S and the scripts they hand on

GNU **`parallel`** runs a command once for each value: its options, the
command, then the values after `:::` (or the files after `::::`, or `-a`),
or with neither, its input. Each job is a line its shell runs: the command's
words joined with spaces, each value put in, quoted, where a replacement
string stands (`{}` or the `-I` string, `{.}`, `{/}`, `{//}`, `{/.}`, `{#}`,
`{%}`, and `{1}` to name a source) or after the words when none does. Every
job is judged, each source's values in turn, and one more line that gives
the command every value at once, since the jobs run together (`parallel
docker rm -f ::: web db` removes several containers). A word with a space
splits when the words are joined. `-q` quotes each word instead, its values
put in before it is quoted, so a value stays one word with the text around
it (`parallel -q sh -c 'make -C {}' ::: crates/*`). The guard reads a word
after the program that way too (`parallel sh -c 'rm -rf {}' ::: ~`), and the
riskier reading counts. `--trim` takes the spaces off the sides of each value
it names before the value is put in. With no command each
value is a line of its own, and lines read from the input are its input run
as a shell runs it. A command of plain words fed its input is read as
`xargs` reads it (`ls ~ | parallel rm -rf`). With values from `:::`,
`::::` or `-a`, `parallel` hands its own input, a pipe or a file redirected
onto it, to the job: a job whose program, a shell (or `powershell`) or an
interpreter, is read with its own words as reading what to run from its
input, or cannot be read, may run what it reads there, so the line reads it
as a shell or an interpreter reads its input, beside the jobs (`echo 'rm -rf
~' | parallel sh ::: a` is `run_input`; `echo x | parallel echo ::: a`, `echo
x | parallel sh -c 'echo {}' ::: a`, `echo x | parallel sh build.sh ::: a`
and `echo x | parallel python3 x.py ::: a` stay Safe). The program is the
job's first word as its shell splits it; one a replacement string makes is
each value, and a value read from a file or only known when it runs may be
any. A word after it that holds a replacement string, or is only known when
it runs, may be any too: it is read both as `-` and as a word only known
when it runs (`echo x | parallel sh {} ::: -s` is `run_input`). A value only known when it runs,
or read from the input or a file, stands in a line as `"$1"`. Past 256 jobs
or 32 sources, for jobs whose lines together are longer than the longest
line (64 KiB, which is as far as they are built), for a replacement string
that is empty or longer than 64 bytes, for a `{= … =}` expression (Perl),
a numbered string where several values go to a job (`-n`, `-N`, `-L`,
`-X`, `-m`, `--link`, `:::+`), an option that changes how values are
split, named or separated (`--colsep`, `--csv`, `--header`, `--plus`,
`--rpl`, `--arg-sep`, the `--…replace` options), or an option the guard
does not know (a long one may be shortened to an unambiguous start, as
`parallel` reads it), the line is `Unreadable`.

`env -S` splits its string into words that are `env`'s own arguments again,
with the arguments after it (`env -S 'rm -rf' ~`): GNU env puts them back
among its arguments, so they may hold its options and assignments as well
as the command (`env -S'-i X=1 rm -rf ~'`). The guard reads `env` again with
them in the string's place. The string may be attached (`env -S'rm -rf ~'`,
`env -iS'…'`), and `--split-string=` and a shorter start of the long name
(`--split=…`, `--s`) are the same. The string is split as `env` splits it,
its own escapes too (`\_` for a space, `\c` to end it); how a `${NAME}` in it
and a string `env` refuses are read is under [Where a line is](working-folder.md#where-a-line-is).

A script that `xargs` or `parallel` hands to a shell (`xargs -n1 sh -c 'docker
rm -f "$1"' _`) runs once for each item it reads, as a loop body runs, so it
is judged as one: its `$1` and `$@` name a different value each time, only
known when it runs.

## Shells and interpreters started from cmd

A cmd line reads the shells and interpreters it starts with the same tables
as the other shells: one that starts a POSIX shell (`bash -c "rm -rf /"`,
`sh`, `zsh` and the rest, by their name or their path, as
`C:\msys64\usr\bin\bash.exe`) has its script split in the POSIX grammar,
and a shell with no script reads its input (`RunInput`), as `cmd` does; a
shell's `--version` or `--help` prints and runs nothing, in every shell. A
shell handed an input of its own, a file redirected onto it or something
piped into it, hands it on to what its script runs: `cmd /c python < x.py`
and `type x.py | cmd /c python` run `x.py`, which is `Unknown` as `python <
x.py` is (an interpreter in cmd reads its input when it is handed one, see
[Inline code](inline-code.md#inline-code)). A handle copied onto the input hands it one
the line does not show, as a file does: cmd reads `N<&M` and `N>&M` alike as
a copy of handle `M` into handle `N` (0 for `<&` and 1 for `>&` when it is
not written), so `python 0<&3`, `python <&3` and `python 0>&3` are `Unknown`
and `cmd 0<&3` is `RunInput`, while `python 0<&0`, `python 2>&1` and
`python >&3` are handed no new input. Every input redirect of a command
counts, whatever its order. cmd applies redirects left to right and the last
one for handle 0 wins, so in `python < x.py < NUL` python reads nothing, but
the guard still reads `x.py` as an input given on purpose: it errs on the
risky side rather than track which redirect wins. The null device holds
nothing to read, so `python < NUL` is handed no input, but
`python < NUL < x.py` and `python < x.py < NUL` are.

cmd does not split a program's arguments: it hands every program it starts,
all but its own built-in commands, the text after its name as written, with
the carets outside quotes taken off and the variables put in, and the program
splits it. So a program started from a cmd line is given the words the C
runtime makes of that text (see [Splitting](splitting.md#splitting)): a quote does not
end a word and `\"` is a quote, so `bash -c "echo \"hi\"; rm -rf ~"` hands
bash `echo "hi"; rm -rf ~`, a `Delete`, where cmd's own quotes would give
`echo \hi\; rm -rf ~`. A runner or a wrapper splits its text the same way
and hands on the words it made (`uv run`, `npx`, `pnpm dlx`, `npm exec`,
`wsl`, `git submodule foreach`), and `start` hands the program it starts the
text after its title. A word that holds a variable only known when it runs
keeps its quotes, but cmd puts the value in before the program splits the
text, so a value that holds a `"` ends them: `docker rm -f "%IDS%"` may name
several containers, and `git push "%F%" origin main` may hand git `--force`
(see [Values only known when they run](unknown-values.md#values-only-known-when-they-run)).
A shell built on
Cygwin or MSYS2 also reads single quotes; a script that opens one and does
not close it in the C runtime's word is unreadable as POSIX, and so risky.
`cmd` itself is given the text as it is, quotes and all, with cmd's rule for
the quotes around the command after `/c` (see Splitting), so `cmd /c bash -c
"rm -rf ~"` runs `bash -c "rm -rf ~"`, not `bash -c rm -rf ~`.

A PowerShell or POSIX line that starts `cmd` hands it one command line made
of its words, which cmd reads by the same rules. PowerShell puts a word that
holds white space outside the quotes in it between double quotes and leaves
the quotes in it as they are (as it does for `cmd.exe` in every mode of
passing arguments); a POSIX shell on Windows (Cygwin, MSYS2) quotes a word
with white space or a quote in it and puts a `\` before each quote, as the C
runtime reads them. So `cmd /c bash -c "rm -rf ~"` from PowerShell or a POSIX
shell runs `bash -c "rm -rf ~"` too. A word only known when it runs stays one
where it stands.

## Scripts handed to a shell

A script handed to a shell is split again, in its own grammar: `bash -c`,
`eval`, `cmd /c`, `powershell -Command`, `Invoke-Expression`, the command
`git submodule foreach` runs in each submodule (see Git tags and submodules),
and the commands an archiver runs through a shell besides packing (see
Commands an archiver runs). So is the value
of each `NAME=VALUE` a POSIX `alias` defines: what a use of the name runs,
in this shell, read as a function's body is (see the function bodies in
[Actions that run later](run-later.md#actions-that-run-later)). A script written as
one ANSI-C word (`bash -c $'echo hi\nrm -rf ~'`, `eval $'…'`, `trap $'…'
EXIT`) is the text its escapes make, as bash and zsh hand it on; the shell
it is handed to then reads that text, so a `~` in it is the home directory.
Where the line is read as dash's, ash's, csh's, tcsh's or fish's, which read
`$'` otherwise, and for a word only partly ANSI-C (`$'a'"$b"`), it stays a
script only known when it runs. A nested script
counts as far as a depth limit, and the text of all the nested scripts read
for one line as far as a budget a few times the longest line; a cmd command
the guard reads again as a statement of its own (`ver && if …`, `i^f`,
`call call`, a line with the `'VBS` marker) counts against the same budget.
Past either, the line is unreadable.

## A command a variable or an option names

**A command a variable or an option names** is run by the program beside
what it does itself, and is read as a line of the shell the program hands
it to and judged by every rule, as `rsync -e` and `man -P` are. git runs
every one through `sh`, on Windows too (Git for Windows ships one), and so
do the POSIX tools ported there (rsync, less, man and the rest); the
others (`ssh`, `gh`, `aws`, `kubectl`, `bat`, `svn`, `hg`, `rg`) run
it through the system's shell, `sh` on a POSIX line and cmd on a Windows
one. A value that names a program run with no shell is read as a line of
that one word.

- Variables, set in front of the program, with `env`, `export` (also a
  plain assignment exported later, `X=…; export X`), PowerShell's `$env:`
  and cmd's `set` (the name in any case there, as Windows reads it): git's
  `GIT_SSH_COMMAND`, `GIT_SSH` (a program), `GIT_PAGER`, `PAGER`,
  `GIT_EDITOR`, `GIT_SEQUENCE_EDITOR`, `VISUAL`, `EDITOR`,
  `GIT_EXTERNAL_DIFF`, `GIT_ASKPASS`, `SSH_ASKPASS` and
  `GIT_PROXY_COMMAND`; rsync's `RSYNC_RSH` and `RSYNC_CONNECT_PROG`;
  less's `LESSOPEN` and `LESSCLOSE` (the line after the `|`, `||` or `-`
  that say how less reads it); man's `MANPAGER`, `PAGER` and `BROWSER`;
  `VISUAL` and `EDITOR` for `crontab`, `vipw` and `vigr`, and with
  `SUDO_EDITOR` for `visudo` and `sudoedit`; `SYSTEMD_PAGER` and `PAGER`
  for systemd's tools (`journalctl`, `loginctl`, `busctl` and the rest),
  with `SYSTEMD_EDITOR`, `EDITOR` and `VISUAL` for `systemctl`;
  `SSH_ASKPASS` for OpenSSH's programs and `ssh-add`; `GH_PAGER`, `PAGER`,
  `GH_EDITOR`, `VISUAL`, `EDITOR`, `GH_BROWSER` and `BROWSER` for `gh`;
  `AWS_PAGER` and `PAGER` for `aws`; `KUBE_EDITOR` and `EDITOR` for
  `kubectl`; `BAT_PAGER` and `PAGER` for `bat`; `SVN_EDITOR`, `VISUAL`,
  `EDITOR` and `SVN_SSH` for `svn`; `HGEDITOR`, `VISUAL`, `EDITOR`,
  `HGMERGE` and `PAGER` for `hg`. `psql`'s (`PAGER`, `EDITOR` and the rest,
  under [Data in a database](databases.md#data-in-a-database)) are read on Windows
  lines too. An empty value names no command. A variable that names a file
  of settings (`GIT_CONFIG_GLOBAL`), a folder of programs
  (`GIT_EXEC_PATH`) or the program's own options (`LESS`, `MANOPT`,
  `TAR_OPTIONS`) is not one of them, nor is a variable a program reads only
  when a person presses a key (less's `v` and its `EDITOR`). The files of
  config git reads are judged by where they are, not as a command (see
  [Values only known when they run](unknown-values.md#values-only-known-when-they-run)).
- Options: OpenSSH's `-o` settings `ProxyCommand`, `LocalCommand` and
  `KnownHostsCommand` (the key in any case, its value after `=` or white
  space, `none` running nothing; read after the host too, where OpenSSH
  reads options as well) for `ssh`, `scp`, `sftp`, `autossh` and
  `ssh-copy-id`, and among `sshfs -o`'s comma-separated options with its
  `ssh_command`; `scp -S` and `sftp -S` (a program), `sftp -D` and `mosh
  --ssh`; git's `rebase -x`
  (`--exec`), `bisect run`, `grep -O` (`--open-files-in-pager`), `difftool
  -x` (`--extcmd`), `clone -u` and the `--upload-pack` of `clone`,
  `fetch`, `pull`, `ls-remote` and `archive`, the `--receive-pack` of
  `push` and `send-pack`, and `send-email`'s `--sendmail-cmd`,
  `--to-cmd`, `--cc-cmd`, `--header-cmd` and a `--smtp-server` that is a
  program's path, a long one by any prefix of its
  name, as git takes it; GNU `sort --compress-program` (by any prefix that
  names it alone, and as `tar -I` is read, though `sort` runs the program
  by its name with no shell: its value is a command line, so `sort
  --compress-program='rm -rf ~'` deletes your home directory, `gzip` and
  `zstd -19` stay safe, and a program outside the workspace is the answer
  `tar -I` gives); `less` started with `+!CMD`, also after
  other commands (`+G!CMD`), or `+|mCMD`;
  `rg --pre` and `--hostname-bin` (a program); and `fd -x` (`--exec`) and
  `-X` (`--exec-batch`), whose command, the words after the option up to a
  `;`, is judged as written, each placeholder (`{}`, `{/}`, `{//}`, `{.}`,
  `{/.}`) a path only known when it runs, put after the words when none is
  written (`fd -x rm -rf` deletes a path only known when it runs). A value
  joined to its option, with `=` to a long name (`--compress-program=$X`,
  `--pre="$X"`, `--exec=$X` of git's commands) or to the letter of a short
  one (`-x$CMD`, `-oProxyCommand=$X`, `-S$X`, `-D$X`, `-u$X`), is a
  command only known when it runs, `unknown`, as the same value in the next
  word is, for every option read this way, `git grep -O$X` and
  `--open-files-in-pager=$X`, `fd --exec=$X`, `--exec-batch=$X`, `-x$X` and
  `-X$X` among them (`unit::unknown_joined` and `unit::unknown_attached` read
  it, and a letter of a bundle before it that takes a value of its own takes
  the rest of the word). A word quoted whole in PowerShell or cmd
  (`"--exec=$env:X"`, `"-O%X%"`) is read as the same word unquoted, and a
  quote that closes before the value (`'-x'$CMD`) is no part of it. The name
  is read as the program gets it: a quote that closes and opens inside it
  (cmd's `"--out"put=%X%`) and the backtick PowerShell escapes a letter with
  (``"--out`put=$env:X"``) are no part of it, so those are `--output=…`. A
  backtick before `a`, `b`, `e`, `f`, `n`, `r`, `t`, `u` or `v` in double
  quotes is another character (a tab, an escape), and the name stays as it
  is. The backtick is read so in every shell, as the quote is: in cmd it is
  a plain character, and the line then runs a long option git refuses. A long
  option that is the whole name of another (`git send-email --to`, `--cc`) is
  not the start of `--to-cmd` or `--cc-cmd`. `git grep` reads its options up
  to the first word that is not one, and the value of one that takes the next
  word (`-e`, `-f`, `-A`, `-B`, `-C`, `-m`, `--max-depth`, `--threads`) is not
  an option; `(` and `)` are options of it, written with no dash, and do not
  end them. `git grep foo -O$X` runs nothing: git refuses it, an option `-O…`
  must come before the non-option arguments.

`git clone -c KEY=VALUE` (`--config`) is read as `git -c` is, since the
clone already uses the config it sets (`core.sshCommand`), also joined to its
option and only known when it runs (`--config=core.sshCommand=$X`,
`-ccore.sshCommand=$X`). The long option is read as any start of its name
git takes, as the other git options are (`--con=core.sshCommand=x`, `--conf`),
and `--checkout` is not it (`--c` is also its start, which git refuses, and is
read as `--config` too). A library
OpenSSH is told to load (`ssh -I LIB`, the `PKCS11Provider` and
`SecurityKeyProvider` settings) is native code the guard does not read:
`unknown`, "loads a library into the program".
A configuration file given to OpenSSH's programs (`-F`, the last one given,
and the file of an `Include` option) may set any of those commands: it is
`unknown`, "takes options from a file the guard does not read", as curl's
`-K` is, unless it is the null device or `none`, which read none. `sshfs`'s
`-F` and `Include` are read the same way. The options before the command are
read, and read again after the host, so a letter after the host that is the
remote command's own option is that command's. The log the `-E` option appends
to and the files the `UserKnownHostsFile` option names (which a host is added
to) are written files, judged where they land. A setting only known when it
runs may be an `Include` or a `UserKnownHostsFile`: the first is `unknown`,
the second a write to a file only known when it runs, as a `-E` only known
then is; one whose key is written out and is neither is neither. Each of these
is read joined to its option too (`ssh -F$X`, `-E$X`, `-oInclude=$X`, also for
`scp` and `sftp`): a word only known when it runs that starts as an option, a
dash and a letter or a digit (`-4F$X`: OpenSSH has the flags `-1`, `-2`, `-4`, `-6`
and scp `-3`), is one, with its value attached, not the host. PowerShell's `$env:NAME =
$null` removes the variable, and names no command.

A value only known when it runs (`GIT_SSH_COMMAND="$cmd" git fetch`,
`GIT_SSH_COMMAND="ssh -i $key" git fetch`, whose value the shell the
program starts reads again, `ssh -o "ProxyCommand=$x" host`) is `unknown`,
"runs a command only known when it runs"; an ssh setting only known when it
runs is one unless its key is written out and is none of those three. The
line sets a variable once and may run it at many programs (`export
GIT_SSH_COMMAND=…; git fetch; git fetch; …`), each a reading of the whole
value, so those readings share the budget of `npm_config_call`'s (the
longest line), each counted as 64 bytes at the least, since a short one is
a parse of its own; and one program is read with at most 64 values its
variables were given, the last given, found by following the values of the
variables that name a command only, at most 256 of them (each program asks
no more of the line than that, #429). Past any of these, the line is
unreadable, "runs the command a variable sets too many times to read".

## The limits of a line

The other limits, each read as unreadable past it, and each pinned by a test
that finds the edge by measuring it and asserts both sides (see Tests):

| Limit | Value | What it bounds |
| --- | --- | --- |
| Line length | 64 KiB | text parsed at all |
| Parse tree depth | 400 levels, the line's and every script it starts together | the walk, so the stack: a script is read while the walk of the line around it is on the stack, so its levels are counted on top of the ones above it (see below) |
| Levels above inline code | 100 | the reader of inline code walks a tree of its own, up to 400 levels, on top of the walk of the line: past 100 levels of the line and its scripts above it, the code is not read and the line is `unreadable`, `nests too deeply to read` |
| Shells in shells | 8 | `bash -c "sh -c '…'"` |
| Wrappers in front of a program | 15 | `sudo env nice … rm` |
| `find` inside `find -exec` | 16 | the walk, so the stack |
| `find -exec` work | 1 MiB | each level runs its program once per place it searches, so levels multiply; counted in the bytes built to hand on, `{}` replaced, because a count of arguments misses one that holds thousands of `{}` |
| Jobs `parallel` runs | 256 | each a line built from the command and a value of each source, judged one by one |
| Sources of values to `parallel` | 32 | each job holds a value of each `:::`, `::::` or `-a` |
| Values the variables of one program are given | 64 | each value a command the program may run (`GIT_PAGER`, `EDITOR`, `LESSOPEN`), read where the program runs; with the readings of what variables name counted against the longest line, 64 bytes at the least for each (see [A command a variable or an option names](#wrappers-and-scripts)) |
| Lines `parallel` builds | 64 KiB | the jobs' lines together are one script, read no further than the longest line, so built no further; a value put in at each of thousands of `{}` is megabytes otherwise |
| Brackets opened with none closed | 400 | counted before parsing, outside the literals below: `(` in every shell, `${` in a POSIX shell (where any other `{` may be a word) and `{`, `${` and `[` in PowerShell, each kind closed only by its own closer, all added up. Past the parse tree depth the line is unreadable whatever the grammar makes of it, and the grammars take long to find that out: cmd's time grows with the square of the depth, PowerShell's lexer reads on to the next `}` at every `${` (`${` repeated took 21 ms on one machine, stopped by the budget of what a lexer reads, and 3.4 s on a slower one), and the grammars recover from an error at each bracket (at the length limit, in POSIX `a${` 0.28 s, `${a` 0.26 s, `${` 0.17 s; in PowerShell `$a{` 0.9 s, `${a}{` 0.8 s, `$[` 0.1 s) |
| `&`, and `|`, in cmd | 400 of each (`&&` and `||` once) | counted before parsing, outside a string: cmd's grammar nests a chain a level for each, so past the parse tree depth the line is unreadable anyway, and for `&` it takes time that grows with the square of the chain to find that out (a chain of 7,280 commands took 1.6 s on one machine and 2.5 s on another) |
| Here-documents started on one line (POSIX) | 256 | counted before parsing, outside the literals below: bash's grammar holds each until the line ends (a backslash continues it) and takes time that grows with the square of how many; here-strings are not counted, and nor are here-documents that follow a command on lines of their own (`cat <<A\n` repeated costs the text and no more) |
| Pipes, `|` and not `||`, in one POSIX pipeline | 400 | counted before parsing, outside the literals below, double quotes and comments: bash's grammar takes time and memory that grow with the square of the stages of a pipeline that ends in an error (`a|` repeated to the length limit took 20 to 30 s, and `\||` repeated, which is the same pipeline, 4 GB), and a real pipeline of 401 commands is unreadable. A pipeline ends at `;`, `&`, `&&`, `||` and a line break that does not follow a `|`, each as an operator: a `;` or `&` after a backslash ends nothing, and a `|` right after an escaped one is a pipe and not the second of a `||` (`\||` is two pipes, an escaped one counted as `\|` always was, so `\;a|` and `\&a|` are pipelines too; the `&` after an escaped `|`, `<` or `>` is no redirect and ends the pipeline, and so does a line break after an even run of backslashes, which does not join the lines), so a script of 450 `grep x f | wc -l` reads; a list inside brackets or a compound command (`( … )`, `$( … )`, `{ … }`, `if … fi`, `while … done`, `case … esac`) ends one only back to where it opened, so the pipeline around it goes on (`a|if :;then :;fi|` repeated took 2.6 s); a `|` right after a separator, an error, goes on with the pipeline before it. A `|` in a double-quoted string is text (a table in a pull request's body) |
| Pipes, `|` and not `||`, in all of a POSIX line | 4,096 | counted before parsing, as the row above counts, over the whole line and the scripts it runs (`bash -c '…'`, each script's pipes added to the pipes of the scripts read before it), whatever pipelines they make, counted as the row above counts them but for a `|` a backslash escapes (a word to the grammar) and a here-document body past the lines that start with a backslash, which the grammar reads as code (text to it: a table, a log or a LaTeX file written through `cat > f <<'EOF'` is full of `|`; a line that may go on, or opens a quote, a group, a substitution or a here-document, makes all the body code, and a body of thousands of lines that start with a backslash, `\a|b|c`, took 2 to 5 s at the length limit): each stage is a command to judge, and the grammar takes about twice as long over a stage as over a command that ends in `;`, so pipelines each under 400 still took just over a quarter of a second at the length limit (`echo ` and `a|` three hundred times and `a;`, repeated, 0.29 s; `a|` twenty times and `a&`, repeated, 0.27 s; the same inside `bash -c '…'`, 0.29 s). Past 4,096 the line is `unreadable`, `chains too many commands to read`, as past 400 in one pipeline, and a line of exactly that many pipes, under the cap, takes under 0.2 s. The most pipes any everyday line has is five, and a script of 450 `grep x f | wc -l` has 450. PowerShell's pipes are not counted: its grammar is no slower over an error at the end of a pipeline than over a pipeline that ends well (`a|` repeated, 0.16 s, and `a|a;`, 0.2 s, at the length limit), and no pipeline of its own is slower than the commands of a line that has none (`a;` repeated, 0.24 s) |
| What the grammars' lexers read for a line | 4 MiB, and 32 times the text parsed | the lexer is handed the text 256 bytes at a time and asks again past each piece and whenever it goes back, so what it reads is counted to within a piece, without a clock; past the budget the parse is stopped and the line is `unreadable`, `takes too long to read`. The budget is the line's, shared by its nested scripts and inline code. A line people write is read once or twice over; a few real shapes a few hundred times over a short text (cmd's chain of 400 commands, its brackets 400 deep, a here-document after a long group), under a megabyte; the noise below reads gigabytes. No edge is measured for it, since what a lexer reads depends on the shape: `tests/timing.rs` times the noise it stops, and the limits tests check that the real shapes above still read |
| Recoveries from an error the POSIX and PowerShell grammars start for a line | 256 | counted from the grammar's log (each `resume version` it writes), without a clock, shared by the line's nested scripts; past it the parse is stopped and the line is `unreadable`, `takes too long to read`, and no later script of the line is parsed at all (a grammar starts its first recovery in full before the count is looked at, so `pwsh -c '1 2 1 2 1 2'; ` repeated paid for one at every script, 0.35 s), nor is one once either budget of what a lexer reads is spent. Each recovery tries every token the grammar knows as a missing one, with every reduction it allows: up to some tens of microseconds in PowerShell, whose grammar has hundreds of tokens and a dozen levels of expression. Noise that recovers at every token reads no more text, and takes no more steps of the parser, than a plain line, so no other count sees it: at the length limit, in a release build, PowerShell's `${a}` repeated took 0.6 s, `1 2 ` 0.6 s, `${a} ` 0.5 s, `$($a)` and `$a[0]` 0.45 s, `-a ` 0.4 s, `$a${a}` and `(echo) ` 0.4 s, `$a($a)` 0.35 s, `{` ten deep then closed 0.3 s, `()` 0.3 s, and POSIX `${a` ten deep then closed 0.2 s; each now stops in a few milliseconds. A line with any error is unreadable already, so past the count only the findings beside its errors are lost; a line people write recovers a few times, if at all. The log costs a line that reads the same 30 to 70 per cent more, so a parse is first run without it, for as many of the line's steps as are left of 32 progress reports (each report comes after 100 steps of the parser, `MAX_QUIET`): a text it reads whole in them with no error in the tree is read at the grammar's own speed, and started no recovery (a recovery leaves an error or a missing node in the tree); any other, one with an error or one longer than the steps, is read again from its start with the log, so what is counted is what the log of the whole parse says, and the edges above do not move. Without the log nothing sees a recovery, so those steps are what noise can cost before the log is kept: the noisiest measured (PowerShell's `1 2 ` and `$a${a}` repeated, about 0.4 ms for each 100 steps) now stops in 30 to 35 ms instead of 10, and the quiet run stops at the first report that says the parse is in error. cmd's grammar recovers in microseconds (thousands of recoveries take milliseconds) and is not counted: keeping its log would make every byte its lexer reads several times dearer, and its real shapes read hundreds of times their text |
| Characters the POSIX and PowerShell lexers move over for a line | 512 KiB, and 4 times the text parsed | counted from the same log, which writes an entry for each character a lexer moves over, again or for the first time; the log makes each character dearer, so these grammars are held to less than the budget above. Their real shapes move over a few times the text at most (a double-quoted `${` 400 deep, 160 KiB); noise that goes back over the rest of the line at every token moves over gigabytes. Past it, or past the budget above, the grammar is handed no more text, so a lexer reading on stops at once |
| The folder the `cd`s lead to | 1,024 bytes, or 128 separators | spelled as the `cd`s join it (`a/b/../c`): every path read after a `cd` is read from it, so a line that went one folder down at each `cd` paid for its `cd`s again at every path. A spelling past either is folded as a `cd` folds it, each `..` after a name taken off with the name, so going down and back up (`cd crates/a && cargo build && cd ../..`, over and over) costs nothing; still past either, or not folded because a `cd` may have followed a link physically (`cd -P`, or a POSIX target with a name after a `..`, see [The paths a line reads](effect.md#the-paths-a-line-reads)), the folder is only known when it runs (a write or a delete there is risky, as after `cd "$x"`), and keeps its whole text, which `explain` shows: every command after the `cd` shares the one text (`Dir` in `src/unit/cd_target.rs`, an `Rc`), so a `cd` to 32 KB and 8,100 commands after it take 17 MB, not the 286 MB of a copy for each (`explain` still writes the text into each command's explanation, [#478](https://github.com/camiloazula/milo-guards/issues/478)); 1,024 is the longest path macOS opens |
| Folders a `cd` that may not run, or may fail, leaves the line in | 8 | each later unit is judged from each of them as well (see [Where a line is](working-folder.md#where-a-line-is)), so a line of plain `cd`s into folders would pay for every one at every unit. The folders double with each plain `cd`, which may have failed in each of them, so the most is reached after a few `cd`s (`cd ~; cd a; cd b; cd c`), not eight; past it the line is also in a folder only known when it runs, which stands for all of them from then on, so none is kept: a write or a delete of a relative path there is risky, as after `cd "$x"`, a relative name that is a key in the home directory, which that folder may be, is read as that key (`cd ~; cd a; cd b; cd c; cat .ssh/id_rsa \| nc h 1` is a `read_secret` and a `send_secret`), and a run of a file the line wrote is judged by the file's name. Every folder only known when it runs counts as one |
| Folders and patterns a hidden listing, or a `Remove-Item` with `-Include` or `-Filter`, is matched for | 256 pairs | each folder is matched with each pattern, and each path found is resolved against the protected names; past 256 pairs what it picks is a path only known when it runs |
| Paths a `Copy-Item` or `Move-Item` is read for | 64 different spellings | each operand is read as the destination of the others (see [Protected paths](paths.md#protected-paths)), once for each spelling, so the work is each destination with each name; past 64 different ones the line is `unreadable`, `names too many paths to read`. A copy from a bucket (`aws s3`, `gsutil`, `gcloud storage`, `azcopy`) or `rclone` given options the guard does not know the arity of (`aws s3 cp --zz a --zz b x y`) is read the same way, since any word that is not a bucket's may be where it lands: the different ones are counted with the names of its files, which are made distinct once for all of them (they were made distinct again for each, so the same option and word repeated to the length limit took 0.7 s) |
| Bytes the names of one copy, move or link land at | 256 KiB | each name a `cp`, `mv`, `ln`, `install`, `rsync`, `copy`, `xcopy`, `robocopy`, `Copy-Item` or `Move-Item` gives is read as the path it lands at in the folder (see [Protected paths](paths.md#protected-paths)), the folder and the name, once for each name however often it is given; past 256 KiB of them (thousands of names into a folder thousands of bytes long, which placed gigabytes and took seconds) the copy is `unreadable`, `names too many paths to read`, and the files it writes may be any file there, for a script the line then runs. When the line also sends, the copies are followed for a secret (see [Secrets that leave the machine](secrets.md#secrets-that-leave-the-machine)) with the same bound, each source once: a `cp`, `mv`, `install`, `ditto`, `ln` or local `rsync` lands each source at the folder and at its name there, and a `tar` or `zip` each member at each archive it writes; past 256 KiB of those the command is not followed, and a send in the line is `unreadable`, `names too many paths to read`, since what it sends may be any file the command wrote. `rsync` is a sender itself, so `rsync` of thousands of names into a long folder was followed with nothing after it (2.5 s at the length limit) |

### What the counts skip

The literals the counts skip are text the shell reads as nothing but text,
so no command hides there: in a POSIX shell a single-quoted string (`'…'`,
`$'…'`), and the body of a here-document whose delimiter is quoted
(`<<'EOF'`, `<<"EOF"`, `<<\EOF`), or is a plain name (`<<EOF`) with no `$(`,
backquote or backslash in the body, and in either case whose first line that
is not blank does not start with a backslash and which ends at a line that is
the delimiter and nothing else; in cmd a string closed on its line
(`"a & b"`, not `^"…"`). The walk that finds them keeps track of double
quotes, escapes, comments and brackets: a command substitution (`$( … )`),
in double quotes or not, is walked as code up to the `)` that closes it, so a
quoted here-document in it is skipped too (`git commit -m "$(cat <<'EOF'
… EOF )"`), and a `<<` in arithmetic (`(( … ))`, `$(( … ))`, `$[ … ]`) is a
shift, which starts no here-document. Where it cannot be sure it stops
skipping for the rest of the text, so it can only count more: a backquote
inside double quotes (it holds quotes and backslashes of its own), a `case`
inside brackets (a pattern closes with a `)` that opened nothing), a quote or
a here-document that is not closed, a here-document delimiter with an
expansion (`<<$x`), and a quote in a comment, which starts nothing. A POSIX
double-quoted string is counted for `(` and here-documents, as before, and
not for pipes. So `printf '%s\n' 'a<<b' …` with 300 quoted `a<<b`, `echo ':( :(
…'` with 500 `:(`, and a C header written through `<<'EOF'` whose long macro
has 300 lines of `std::cout << x << \` are safe; the same header through an
unquoted `<<EOF` (whose body joins lines at each backslash) is counted, and
turned away past 256 `<<` on one joined line.

The last condition is the grammar's, not the shell's: the shell reads a body
that starts with a backslash as text, but tree-sitter-bash reads the lines a
body starts with as code while each starts with one (after any blank lines),
as the rest of the line the `<<` is on, a command line a line, with quotes
and substitutions that run over lines. The first line that starts with
anything else, and a later line that starts with a backslash, are body. So
such a body is counted as code, all of it (what a quote or a substitution
that runs over lines holds is code too, so the count does not tell where the
code stops): not only its pipes, which a body of `\||` repeated needs (it was
a pipeline of thousands of stages ending in an error, which took 270 MB and
0.23 s at 16 KiB and 4 GB at the length limit, with `cat`, `python3` or
`node` reading it, and the same words with no here-document), but its
brackets and its `<<` as well, as the count of each reads them. The line is
unreadable (`chains too many commands to read`, as the plain pipeline is,
or `nests too deeply to read`, or `starts too many here-documents to
read`). A LaTeX file written through `<<'EOF'` that starts with
`\documentclass` is a body of this kind: it is read whole, as before, unless
it holds more than 400 pipes in one pipeline, which a row that ends in `\\`
and a line break does not add to (the line break after an even run of
backslashes is a line break, so each row is a pipeline of its own), except a
row that starts with a `|`, which the count reads as going on with the
pipeline before it (150 rows of `|a|+|b \\` are unreadable). A line of this
kind that no count reaches is as before: the grammar's error makes it `cannot
be read in full`.

The body ends where the grammar ends it, not where the shell does: the
shell ends a body only at a line that is the delimiter and nothing else (for
`<<-`, after the tabs), and the grammar ends it at the first line that
*starts* with the delimiter (`EOF `, `EOF\r`, `EOF;`, `EOFX`), after the
blanks at the start of the line (its scanner skips a space, a tab, a vertical
tab, a form feed and a carriage return there, for every here-document and not
only for `<<-`: ` EOF`, `\tEOF `, `  EOF;`), and reads the rest of that line,
and all that follows, as code. Such a line, and what comes
after it, is counted as code whatever the delimiter's quoting and whatever
the body before it held (a pipeline of `a|` or `\||` after `EOF ` took 11 s
and 9 GB, or 4.9 s and 4.5 GB, at the length limit, and 14.6 s and 6.7 GB
after ` EOF `, 5.4 s and 4.5 GB after `  EOF ` of a `<<-`, 4.8 s and 4.5 GB
after `\tEOF ` of a `python3 <<'EOF'`; each takes a few milliseconds and 3 MB
now, at 16 and 64 KiB); the body before it is a literal as ever. The line is unreadable already when a count does not reach
it (a line only near the delimiter is), so what the count changes is the
reason and the cost of saying so.

### The depth of the parse tree

The parse tree depth bounds the walk, which recurses once for each level of
the tree, so what a level takes of the stack is kept small: each kind of
node a walk reads in a way of its own is read in a method of its own, so the
frame the walk recurses through holds the dispatch and no more. That holds in
a debug build, where every local takes room of its own, and in a release
build, where the optimizer would inline those methods back into the frame the
walk recurses through and make it bigger than before: each is marked
`#[inline(never)]`, as the other helpers the walk calls are. A deep tree that
is a long line rather than a nested one is not recursed through at all. The
POSIX grammar makes the left side of each `&&` and `||` a list of its own (`a
&& b && c` is `(a && b) && c`), so a chain is as deep as it is long, thousands
of levels at the length limit: the walk reads the lists on the left of a list
in a loop that holds each one on the heap. Each is still a level of the tree,
so a chain past the depth limit is unreadable, as before (`echo x && `
repeated reads 397 times, and not 398). An arithmetic assignment nests to the
right in the same way (`x = y = 1` is `x = (y = 1)`), and its operands are
read apart from the walk, for a `GLOBIGNORE` among them, so the depth limit
does not bound that read: it takes the chain apart in a loop, once for the
whole chain. A script a line starts (`sh -c '…'`, `eval '…'`, `trap '…' EXIT`,
the command a variable sets, `pwsh -c` and `iex`, `cmd /c`) is parsed and
walked while the walk of the line around it is still on the stack, and each
began at level 0, so the bound was 9 times 400 levels: eight shells in shells,
each 397 subshells deep, a line of 24 KB that read as `safe`, took 6.5 MiB of
stack in an optimized build and 9.2 MiB in a debug one (12.2 MiB at the
worst), and aborted a thread of 2 MiB. The line has one budget now: the walk
of a script starts at the level of the node that started it
(`Split::base` and `Split::at`), so the levels of the line and of every
script above add up to 400, and past them the line is `unreadable`, `nests
too deeply to read`, as a deep line always was. Inline code adds the reader's
own 400 levels to those of the line (390 subshells and Python 399 deep took
1,163 KiB in an optimized build and 2,122 KiB in a debug one, over the bars
below), so it is read only under 100 levels of the line, as above. The most
measured now, over every nesting construct of the three shells at the edge of
what reads, scripts in scripts to eight levels and inline code under the
levels it is read at, is 0.64 MiB in an optimized build and 1.73 MiB in a
debug one, and `tests/stack.rs` holds every reading (`judge`, `effect`,
`explain` and `locate`) to 1 MiB in an optimized build and 2 MiB in a debug
one. A walk that overflowed the stack would abort the process, which
no caller can catch: `tests/robust.rs` reads the longest `&&`, `||`, `;`, `|`
and `&` chains, the longest arithmetic assignments, lists in subshells as
deep as a line may hold them, and PowerShell's chains of members and of
operators, in every shell, on a thread with the 2 MiB stack a test thread
has.

Some questions the walk asks of a node are asked again of each link of a
chain, and each answer walked the rest of the chain: they are kept for the
line, by node id, so a chain is walked once. Whether the left side of an `||`
that ends the shell holds a negated `cd` (`! cd a || exit`) is kept for each
list down the left side of a chain, which is the whole chain before each `||`
(`cd a || exit || ` repeated to the length limit took a quarter of a second,
now 30 ms); whether a command read so far renames a builtin (`alias`,
`enable`, `disable`), which each such `||` asks of its `exit`, is noted as
each command is added, not read from every command so far (`cd a || exit; `
repeated took half a second, now 60 ms); whether an operand of `(( ))` is
in arithmetic is kept for each expression passed on the way up
(`((x=x=…=0))` 400 deep took 0.15 s, the
walk up asked again from each operand, each step of it a walk down from the
root, as tree-sitter finds a parent; now 5 ms). In PowerShell, whether a
chain of members, items and calls names a hook as text, reaches a member of
the session by a way the guard cannot name, or starts at
`$PSDefaultParameterValues` is kept for each link (and, for the session,
with whether the links above were obscure): every call in a chain asks it of
the chain before it, so `$PSDefaultParameterValues` followed by `.Add(1,
$b)` repeated took time that grew with the square of the chain up to the
depth a tree may have (67 ms at 4 KB, 0.2 s past it; now 11 ms and 105 ms at
the length limit, linear). An assignment in `for (( ))` whose value is the
next assignment (`for ((x=x=…=0;;))`, which the grammar reads as
assignments nested to the right) is a value only known when it runs, as
before, and is no longer walked whole for an expansion, nor kept as the text
of the rest of the chain, but as the name the next one sets: walked and
copied at each assignment, 8 KB of it took 1.4 s and 16 KB 5 s; now 60 ms at
the length limit. And the place a spelling lands at is kept for the line
(the drives the line makes are known before any path is placed, so a
spelling lands at one place for the whole line), up to 4,096 spellings of
1,024 bytes at most: a pattern is matched against every protected path,
startup file and secret below its folder, a tenth of a millisecond, so
PowerShell's `sc *a x;.\b;` repeated to the length limit placed `*a`
thousands of times, half a second. Patterns each their own are not repeats,
so matching one is cheaper too (see [core.md](../core.md)): a name without a
letter or digit the pattern holds is not matched at all, and a plain ASCII
pattern is matched without building its tokens. At the length limit, in a
release build, `sc *a0 x;.\b;sc *a1 x;.\b;…` took 0.5 s and now takes
0.13 s, the same with patterns of `?` and `-` alone 0.43 s and now 0.12 s,
and `sc *a x;.\b;` repeated 0.16 s, about what PowerShell's `$a = 1; `
repeated takes (0.19 s).

### The time the grammars take

The grammars themselves take time that grows with the square of the line on
some noise. Measured in a release build at 65,000 bytes (the longest line),
before the budget of what a lexer reads: in POSIX, `)` repeated took about 10
s, `)a` 9 s, `|` or `>` 4 to 5 s, `<` 3 s, `()` 9 s, `f() ` 1.1 s, `(echo) `
1.4 s, and here-documents with no command before the `<<` (`<<A\nA\n`,
`<<A;\n`, `<<A\n`) 2 to 5 s; in PowerShell `echo ` then `${` 17 s and `"${`
3.5 s; in cmd `@` 10 s, `()` 22 s, `(echo) ` 5 to 12 s, `cd x; echo y > NUL; `
1 s, and `echo ` then `$((1<<2)); echo ` 3 to 11 s. Each of these goes back
over the rest of the line at every token, so the budget stops it, and each
now comes back `unreadable` in tens of milliseconds; `tests/timing.rs` times
the POSIX and PowerShell ones, and `tests/lexer_budget.rs` holds the cmd
ones to the bytes their lexer is handed (see the tests below). `a|` repeated (20 to 30 s) did not read much and is stopped by the
count of pipes. Some code of the guard's own was slow on noise too, and is
not now: PowerShell's walk asked each child for the next one, which walks
the children again (`()` repeated took 24 s), and the POSIX walk read a long
word back to its start at each `(` (`()` repeated took most of a second).

Some of the grammars' work does not read the text again: recovering from
an error, which the POSIX and PowerShell grammars do at every token of some
noise, each recovery costing more than a plain token does by a hundredfold.
It is counted from the grammar's log (see the recoveries in the table above),
so it takes no clock; `tests/timing.rs` times the shapes measured, at the
length limit. Measured on a busy machine before the count, in a release
build at the length limit, as well as the ones in the table: in PowerShell
`<<A;\n` repeated 0.15 s and `echo ` then `$((1<<2)); echo ` 0.2 s, which the
count stops too. Keeping the log has a cost of its own (a log entry for
each character and each step, some tens of nanoseconds each): lines that
read the same as before are 30 to 70 per cent slower. Measured in a release
build at the length limit, the slowest of them went from 143 ms to 187 ms
(PowerShell `;>` repeated), from 126 ms to 185 ms (PowerShell `< `), from
94 ms to 158 ms (POSIX `>a`) and from about 105 ms to about 170 ms (`bun
exec` repeated, which starts a script at each): three quarters of the
250 ms the timing test then allowed, which left a busy machine no room. The
timing test now holds each of these shapes to how its time grows (the line
at the length limit against one a quarter as long), and only the shapes the
guard reads to a count to a fixed bound. tree-sitter 0.26 cannot log the
parser without its lexer, and nothing else it reports (the progress callback
says only where the parse is and whether every version of it is in error,
which noise that recovers at once never shows) sees a recovery, so no
cheaper count was found; instead a parse first runs without the log (see the
recoveries in the table above), and keeps it only for a text with an error
or longer than its first steps. Measured in a release build, a line people
write classifies as fast as it did before the log was kept: `git status &&
ls -la src | grep foo > out.txt` in 36 µs (47 µs with the log, 38 µs with
none), a PowerShell `Get-ChildItem … | Where-Object { … } | Select-Object
Name` in 62 µs (84, 65), ten `cargo test -p foo --release 2>&1 | tail -20;`
in 179 µs (270, 185), and twenty `Get-Item a; Set-Location b;` in 474 µs
(596, 477). A line longer than a few kilobytes still pays for the log, as
before, since nothing cheaper sees a recovery and the quiet steps cannot
grow without letting noise cost more before it is counted: `echo a b c |
sort; ` repeated to the length limit takes 51 ms (35 ms with no log),
PowerShell's `$a = 1; ` 184 ms (156 ms). These are examples of what was
measured, not every slow shape: a new measurement can find another, and the
list is not a promise that anything else is fast.

