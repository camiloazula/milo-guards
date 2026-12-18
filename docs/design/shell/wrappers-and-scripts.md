# Wrappers and scripts

Part of [the shell guard's design](../shell.md).

This page covers commands that run other commands. The guard takes a
wrapper off (`sudo rm` is `rm`) and judges the program it runs. It also
reads the scripts a line hands to a shell, the commands a variable or an
option names, and the limits past which a line is unreadable.

## Read this first

This page is long: it is the reference for commands that run other commands.
Each row says whether a newcomer reads the section in the first hour, or keeps it as reference for a change that touches its subject.

| Section | What it holds | Read |
| --- | --- | --- |
| [Wrappers that come off](#wrappers-that-come-off) | `sudo`, `env`, `xargs`, `Start-Process`, and the words that run the command after them | First hour |
| [Package runners](#package-runners) | `npx`, `uvx` and the other runners, with their own options skipped | Reference |
| [bun and deno](#bun-and-deno) | Two interpreters whose inline code is read | Reference |
| [Words that start a command of their own](#words-that-start-a-command-of-their-own) | `coproc`, assignments, `time`, groups and negations | Reference |
| [Brace lists and sequences among arguments](#brace-lists-and-sequences-among-arguments) | How many words a brace list makes, and where it is cut | Reference |
| [Tools that run their arguments as a command](#tools-that-run-their-arguments-as-a-command) | Tracers, launchers, Nix, `wsl` and other runners | Reference |
| [The files a wrapper writes its own output to](#the-files-a-wrapper-writes-its-own-output-to) | Files a wrapper writes beside the command it runs | Reference |
| [What fish keeps for later shells](#what-fish-keeps-for-later-shells) | Files of fish's configuration folder a line writes | Reference |
| [parallel, env -S and the scripts they hand on](#parallel-env--s-and-the-scripts-they-hand-on) | Commands built from values, and the scripts handed on | Reference |
| [Shells and interpreters started from cmd](#shells-and-interpreters-started-from-cmd) | What a cmd line starts, read with the same tables | Reference |
| [Scripts handed to a shell](#scripts-handed-to-a-shell) | A script handed to a shell, split again in its own grammar | First hour |
| [A command a variable or an option names](#a-command-a-variable-or-an-option-names) | Variables and options that name a program to run | Reference |
| [The limits of a line](#the-limits-of-a-line) | The bounds past which a line is unreadable | First hour |

## Wrappers that come off

Wrappers come off: `sudo`, `env`, `nice`, `timeout`, `xargs`, `find -exec`,
`Start-Process`, `start`.

- `sudo rm` is `rm`, run as root.
- The `NAME=value` words sudo takes after its options set the program's
  environment: `sudo FOO=1 rm` is `rm`.
- A wrapper's option that starts the program in another folder (`env -C`,
  `start /d`, `Start-Process -WorkingDirectory`) is followed. See
  [Where a line is](working-folder.md#where-a-line-is).

`Start-Process` reads its parameters as the cmdlet does. Each parameter
that takes a value takes the next argument, whatever it is: `-WindowStyle
Hidden`, `-Credential`, `-WorkingDirectory`, `-Verb`, `-RedirectStandardInput`,
`-ArgumentList '-c x'`. So none is left where the program is read. The
strings of `-ArgumentList` are joined into one command line. The program
splits it as it does after `--%`, so `Start-Process psql -ArgumentList '-c
"DROP TABLE t"'` is `drop_data`. `-RedirectStandardOutput` and
`-RedirectStandardError` write their file, as a redirect does.

The words that run the command after them in a POSIX shell come off too:

- `command` and `builtin`;
- zsh's precommand modifiers `noglob`, `nocorrect` and `-`. They take no
  options, so `noglob -- rm` runs a program named `--`;
- `coproc`.

Some options of `xargs` have a value attached that is only known when it
runs: `xargs --max-args="$N" rm`, `--max-a=$N`, `-n$N`, `-0P$(nproc)`. Such
an option is one word of `xargs`'s own, so the program after it is still
read (`xargs_valued`). Other options leave the program unknown:

- an option whose value says what `xargs` puts each word in place of, or
  where it reads the words from (`--replace=$R`, `-I$R`, `--arg-file=$F`);
- an option whose name is only known when it runs.

`busybox` runs the program it names. So do the multi-call firewall
programs `xtables-nft-multi`, `xtables-legacy-multi` and `xtables-multi`:
`xtables-nft-multi iptables -F` is `iptables -F`. They also take their own
names for the program:

| Name | Program |
| --- | --- |
| `main4` | `iptables` |
| `main6` | `ip6tables` |
| `restore4`, `restore6` | `iptables-restore`, `ip6tables-restore` |
| `save4`, `save6` | their `-save` |

`nsenter` runs the program after its options in another process's
namespaces: `nsenter -t 1 -a systemctl stop sshd` is `systemctl stop sshd`.
Its options are read as follows:

- `-t`, `-N`, `-S` and `-G` take a value. So do `--target`,
  `--net-socket`, `--setuid`, `--setgid`, and a prefix that names one alone.
- The namespace options, `-r`, `-w` and `-W` take a value only in the same
  word (`-m/proc/1/ns/mnt`, `-W/srv`).
- `-w`, `-W` and `-r` (`--wd`, `--wdns`, `--root`) start the program in a
  folder of that process's. So does entering its mount namespace (`-m`,
  `--mount`, `-a`, `--all`), since the kernel then moves the program to
  that namespace's root. Where it runs is then only known when it does:
  `nsenter -t 1 -m rm -rf etc` deletes a path only known when it runs.

`Start-Process` joins its argument list into one command line, with spaces.
The list is `-ArgumentList`, `-Args`, or the words after the program. The
program splits the line as Windows programs do:

- spaces separate words outside `"…"`;
- `""` in a quote is a quote;
- backslashes count only before a `"`.

So `-ArgumentList '-c "DROP TABLE t"'` hands `psql` the two words `-c` and
`DROP TABLE t`. The words no longer show that a value was quoted. So the
word after `-ArgumentList` is its value, whatever it starts with. A word
that starts with `-` and holds a space is the list given by position
(`Start-Process psql '-c …'`), not a parameter. A literal array of strings
(`-ArgumentList @('-c', 'DROP TABLE t')`) is its items, as a comma list is.
The parameter `-RedirectStandardInput FILE` (`-RSI`) redirects the file onto the program's
input, as `psql < FILE` does. The file of each redirect is not an argument
of the program.

## Package runners

**Package runners** come off too, with each runner's own options skipped:

- `npx`, `npm exec`;
- `pnpm dlx` (also `pnpx` and `pnx`, its aliases), `pnpm exec`;
- `yarn dlx`, `yarn exec`;
- `bunx`, `bun x`, `deno x`, `dx`;
- `uvx`, `uv tool run`, `uv run`, `pipx run`;
- `gem exec`, which installs the gem first, as `npx` installs a package.

The program the runner names is judged. That a runner may download the
package is not a finding of its own. That is the guard's policy for `npx`,
and `gem exec` follows it. A version after the package is taken off
(`npx rimraf@5`). Where the runner names the package apart from the program
(`npx -p pkg prog`, `uvx --from pkg prog`), the program is the one after
the options.

An option that takes a value is skipped with its value. A missed one would
turn its value into the program. So each table is the runner's own list,
not a guess:

| Runner | Options that take a value |
| --- | --- |
| npm | Every setting of its config definitions that is not a boolean, with its shorthands (`npm -C dir`, `npx --editor vim`, `npm exec --logs-dir x`). |
| pnpm | Its own string and number settings, `exec`'s `--resume-from`, `dlx`'s `--allow-build`, and npm's settings, which it reads too. |
| yarn | The options of `yarn --help` that name a folder, a host, a number or a type. |
| bun | The `--option=<val>` options of `bun --help` that also take the next word. Not `-c`, `--config` and `--inspect`, whose value only follows `=`. |
| deno | Its option definitions that take one value. |
| uv | `uv run --help`, and the hidden options real uv still takes a value for (`--python-preference`, `--python-fetch`, `--max-recursion-depth`). |
| pipx | `pipx run --help`. `--fetch-missing-python` is a flag. |

npm's options are read as npm reads them:

- An unambiguous start of a name is the option: `--ed vim`.
- `npm exec` takes a `true` or `false` after a boolean.
- `npx` first puts its own `--` before the program. So a word it took for
  a value that npm did not is the program.

bun takes the first word that does not start with a dash as its subcommand.
It does so before any option reads a value:

- `bun -c rimraf a` runs `rimraf`;
- `bun -F x echo` runs `bunx echo`;
- `bun --title repl` opens the REPL.

So that word is read too. When it is `x`, `run`, `exec`, `repl` or a delete
tool, both readings are judged and the riskier one counts. The two share
the wrappers a line may have. A line makes at most 32 such forks, and past
that it is unreadable. So a line that forks at every `bun` is too wrapped,
like any other, and not slow.

`npm exec` and `npm x` take the first `--` for themselves, before the
program or after it: `npm exec sh -- -c 'cmd'` runs `sh -c 'cmd'`. But
`npx` hands the `--` on.

Some runners run a shell command:

- `npx -c` and `npm exec -c`;
- `pnpm -c exec`, where the option may stand before `exec` too;
- `yarn exec`, whose arguments are a script.

npm's `-c` is found as npm reads it, among every option before the program,
also before `exec`:

- at the end of a bundle: `npx -yc 'cmd'`;
- spelt `--c`;
- with its value after `=`: `npx -c='cmd'`;
- before the subcommand: `npm -c 'cmd' exec`.

A bundle of any length is read to its end, never given up on as the
program. Each command is read as a script. Where the line is for Windows it
is read in cmd, since npm and pnpm start the system shell there, and
PowerShell's own grammar does not apply. Elsewhere it is read in POSIX.

`yarn` (also `yarn run`) and `bun` (also `bun run`) start a delete tool by
its name (`yarn run rimraf dist`).

`pnpm NAME` runs the project's script NAME. With no script by that name it
runs the program (pnpm: "will execute the command as a shell script"). So
it is read as `pnpm exec NAME`, unless NAME is one of these:

- a command of pnpm, or its alias;
- an npm command pnpm passes on: `pnpm rm lodash` removes a dependency.

`recursive`, `multi` and `m` are pnpm's own spellings of `-r`. So `pnpm
recursive exec rm -rf ~` is read as `pnpm -r exec rm -rf ~`. Some examples:

- `pnpm sh -c 'rm -rf ~'` and `pnpm find ~ -delete` are read like the
  program;
- `pnpm rimraf dist` is a delete tool;
- an unknown script name (`pnpm lint`, `pnpm dev`, `pnpm build`) is safe.

`bun run name` also starts any program on the path when it is no script:
`bun run rm -rf x` deletes. A word after `bun run` and its options that is
no file is judged as the program. No file means no folder in it and no
extension. So `bun run build` is safe as an unknown name, and `bun run sh
-c 'rm -rf ~'` is read like `sh -c`. Bare `bun name` runs only the
project's scripts and bins, so only a delete tool is read there.

Some delete tools come as packages: `rimraf`, `del` and `del-cli`,
`premove`, `rmrf`. They delete their operands, judged as `rm` judges them.
`bunx rimraf /` and `pnpm dlx rimraf ~` are `Delete`, and `npx rimraf dist`
is safe. Only `del` and `del-cli` have a dry run, and only `--dry-run` is
read as one. `del -n ~` deletes, as far as the guard knows.

What a runner starts is a program, never a builtin of the shell. So `npx cd
src` does not move the rest of the line to `src`.

A runner's table lists the options that take a value. Any other option may
be a flag or may take the word after it. A table can miss an option, and a
runner may read an option it does not document. So the program is any word
the options may leave first, and each is judged:

- `pipx run --index x rimraf ~` is `Delete`, whether `--index` takes `x` or
  not;
- `uvx --isolated ruff check .` is safe both ways.

A word that starts with a dash is never such a value. The same holds in
front of the runner's subcommand. Say the word after the options is no
subcommand, but the word after an unlisted option is. Then that option takes
the word: `micromamba --log-level info run rm -rf ~`, `poetry --opt x run
…`, `yarn --opt x workspace web exec …`.

This holds for the runners whose options are a list: `bunx`, `bun x`,
`uvx`, `uv`, `pipx`, `yarn`, `deno x`, `dx` and the environment runners
below. The options of npm and pnpm are read by their own parsers. The
readings share the 32 forks a line may make, past which it is unreadable.

The runners of a project's environment start the command after `run`, as
`uv run` does. They skip their own options before and after `run`:

| Runner | Options that take a value, and notes |
| --- | --- |
| `poetry run` | `-C`, `-P` |
| `pdm run` | `-p`, `-c`, `-L`, `--venv` |
| `hatch run` | `-e`, `-p`, `--data-dir`, …. Also `hatch env run [options] [--] CMD`. |
| `conda run`, `mamba run`, `micromamba run` | `-n`, `-p`, `--cwd`, `-r`, `--log-level`, … |
| `pixi run` | `-e`, `--manifest-path`, … |
| `pixi exec` | Read as `uvx` is (`-s`, `-c`, `-p`, …). |
| `pipenv run` | `--python`, `--pypi-mirror` |
| `rye run` | `--pyproject` |
| `volta run` | `--node`, `--npm`, `--pnpm`, `--yarn`, `--env` |

`hatch run` also takes off the matrix variables in front of the command
(`+py=3.12` and `-py=3.10`) and an environment in front of it. So `hatch
run +py=3.12 test:rm -rf ~` runs `rm`.

`mise exec` (also `mise x`) runs the command after its `--`. The words
before the `--` are tools: `mise exec node@20 -- rm -rf ~`. `-c`
(`--command`) runs a shell line. Its value is the next word or joined to it
(`-c'cmd'`, `-c=cmd`, `--command=cmd`).

`corepack` in front of a package manager starts it, read as the manager is:
`corepack pnpm@9 dlx rimraf ~`, `corepack npx …`. Its other commands, such
as `corepack enable`, are its own business.

yarn runs commands in workspaces:

- `yarn workspace NAME CMD…` runs `yarn CMD…`;
- `yarn workspaces foreach [options] CMD…` runs it in each workspace;
- yarn 1's `yarn workspaces run NAME` runs `yarn run NAME`.

So the first two are read as `yarn CMD…` (`yarn workspace web exec rm -rf
~`), and the third as `yarn run NAME`.

`yarn NAME` and `yarn run NAME`, where NAME is no command of yarn, run the
project's script of that name, or else its program. So with words after
NAME they are read as that program, as `pnpm NAME` is: `yarn cdk destroy`,
`yarn rimraf dist`. `yarn cdk synth` is safe. A name alone is the project's
script, not read as a program. So `yarn format` in cmd and `yarn shutdown`
are safe. A delete tool alone (`yarn rimraf`) is still read as the tool.
`node` is no command of yarn, so `yarn node -e 'code'` is `node -e 'code'`.

`npm explore PKG -- CMD` (also without `--`) runs CMD as a line of the
system shell. The command `deno task --eval 'cmd'` runs its words as a line of deno's
own shell, read as POSIX.

Packages that run a command are read the same way, whether a runner starts
them or not:

- `shx` runs a command of the `shelljs` package by its name: `shx rm -rf ~`
  is `rm -rf ~`.
- `cross-env` runs the command after its `NAME=value` words, each of which
  it sets, as `env` does.
- `dotenv` runs the command after its options or `--`.
- `cross-env-shell` runs its words after the assignments as a shell line.
- `concurrently` runs each of its arguments and its `--teardown`, with its
  shortcuts spelt out: `npm:dev` is `npm run dev`.
- `npm-run-all`, `run-s` and `run-p` run each of their arguments.

For the last two, each line is read and the riskiest counts. A word after
an option they do not list is read as a line too.

With `-P` (`--passthrough-arguments`), the words after concurrently's `--`
are no lines. They fill in the placeholders of its lines:

- `{1}` is the first;
- `{@}` is each;
- `{*}` is all of them as one.

Each is quoted for the shell as concurrently quotes it, and a `~` stays as
it is. So `concurrently -P 'rm -rf {1}' -- ~` runs `rm -rf ~`.

`npm-run-all` runs `npm run` with each argument. A name alone (`format`,
`reboot`) or a first word with a wildcard (`watch:*`) names the project's
scripts, and is read as `npm run NAME`. A line with words after its first
(`'rimraf ~'`) is also read as the program it names.

A package that installs its program under another name is judged as that
program:

| Package | Program |
| --- | --- |
| `aws-cdk` | `cdk` |
| `cdktf-cli` | `cdktf` |
| `firebase-tools` | `firebase` |
| `awscli` | `aws` |
| `azure-cli` | `az` |
| `dotenv-cli` | `dotenv` |
| `npm-run-all2` | `npm-run-all` |

So `npx -y aws-cdk@2 destroy --all` is `destroy_resources`. A Python runner
(`uvx`, `uv`, `pipx`) takes a version specifier or extras off the package,
as `@version` is taken off for npm: `uvx rimraf==1.0 ~`, `pipx run
'black[jupyter]'`.

`npx` and `npm exec` may run the `npm_config_call` the line sets, in place
of a program. npm reads the name in any case, so `NPM_CONFIG_CALL` counts
too. It is read as `-c` is. The line may set it in any of these ways:

- a prefix assignment;
- `env`;
- an assignment or `export` earlier in the line;
- PowerShell's `$env:`;
- cmd's `set`.

A value only known when it runs is `unknown`. Every value the line gives it
is a command that may run, so each is read. That includes one set in a
branch, a subshell or a function body, or in front of the runner, as well as
the one before it. Past eight values, the command is only known when it
runs.

The line sets the value once and may run it many times (`npx; npx; …`).
Each run is a reading of the whole value. So those readings are bounded by
the longest line (64 KiB), as they would be had the line written the
command out each time. Past it, the line is unreadable.

`bun run -e`, `--eval`, `-p` and `--print` are `bun -e` and the rest. The
code may be joined to the option (`--eval='code'`). Their code is read as
such but not read whole, since `bun run` loads `.env` first.

## bun and deno

`bun` and `deno` are interpreters. Their inline code is read and judged
like the code of `node -e` (see [Inline code](inline-code.md#inline-code)).
That code is given in these ways:

- `bun -e`, `--eval`, `-p`, `--print`;
- the same in a bundle (`bun -pe 'code'`), or with the code attached (`bun
  -e'code'`);
- `deno eval`.

In cmd and PowerShell lines the code is not read, and comes back as
`Unknown`.

Some forms run code the guard does not read. They are `Unknown`, or
`RunDownloaded` after a download:

- `bun repl`, `deno repl` and a bare `deno`;
- a script read from the input: `bun run -`, `deno run -`, `uv run -`.

In cmd and PowerShell lines a REPL reads its input only when it is handed
one. That is something piped into it (`echo x | deno`) or a file redirected
onto it (`deno < x.js`). In cmd lines the same holds for a script read from
the input (`type x.js | bun run -`, `bun run - < x.js`).

The options before the subcommand are skipped with their values: `bun -d
x:1 -e 'code'` is still inline code. The command `bun exec 'script'` runs a
shell script, read as POSIX like `sh -c`.

`bun run file`, `deno run file` and `bun file` are judged like `node file`.
So a script the same line writes is not read. This holds after options too
(`bun --hot run file`), and after deno's `watch`, which is `run --hmr`. The
same goes for `uv run file.py` and `uv run --script file`, since `uv` runs
Python on the file, like `python file`.

`deno run npm:pkg` runs the package's program like a runner. So do `deno
watch npm:pkg` and `deno npm:pkg`, since deno's default subcommand is
`run`. An npm package is judged by the program it runs, as `npx` judges one.

A script deno fetches from the network is code no line shows. That is a URL
of `http:` or `https:` (its scheme in any case), or a package of the `jsr:`
registry. So `deno run https://…`, `deno https://…`, `deno watch https://…`
and `deno run -A jsr:@x/y` are `run_downloaded`, in every shell.

A script or a subcommand only known when it runs (`deno run $F`, `bun $F`)
is `unknown`.

Other deno commands load modules too:

- `deno serve` runs its module as `deno run` does.
- `deno test` and `deno bench` run every module they are given.
- A module deno loads before the script is judged the same way: `--preload`,
  `--import`, `--require`, and the files of `deno repl --eval-file`.
- An import map it fetches (`--import-map https://…`) is judged the same
  way, since it may point any import anywhere.

Code in a `data:` URL is on the line but not read: `deno run
'data:application/javascript,…'`, `--preload data:…`. It is `unknown`,
`runs an encoded script that cannot be read`.

`deno x` and `dx` are package runners, like `bun x`.

In cmd lines `bun`, `deno` and `dx` are read as in the other shells.
Examples are `bun x rimraf C:\`, `bun run rimraf C:\`, `deno run npm:rimraf
C:\`, `dx rimraf C:\`, and the POSIX script of `bun exec "rm -rf ~"`. Two
things differ in cmd:

- A script from the input that nothing is handed to is not read.
- Inline code is `Unknown`. That holds also when the code cannot be told,
  as with a loader in front of `-e` (`bun --import r.js -e "$X"`).

`deno -v` and `deno --help=full` only print. The options of `deno` that
take their value only after `=` (`--reload`, `--env-file`) do not take the
next word.

## Words that start a command of their own

`coproc` is read as the shells read it:

- A simple command takes no name, so the first word is the program:
  `coproc NAME cat` runs `NAME`.
- A group may take a name: `coproc NAME { … }`.

The program is the first word past the name. The walk steps over the `{`
words that open the group, `NAME=value` words and `!`, as it does without
`coproc`. So `coproc { { rm -rf ~; }; }` is read through both groups, and
these judge the `rm`:

- `coproc FOO=1 rm -rf ~`;
- `coproc { ! rm -rf ~; }`;
- `coproc NAME { FOO=1 rm -rf ~; }`.

A redirect in front of the command gives the command its words back, as any
redirect does (see [Splitting](splitting.md#splitting)). So `coproc {
2>/dev/null rm -rf ~; }` and `coproc > out rm -rf ~` are `Delete`.

The grammar reads the `}` that closes such a group as a command of its own.
The shell runs nothing for it. So for each `{` a `coproc` opened in the same
script, the walk takes off one bare `}` with no arguments, and it is no
unit. So `coproc { ls *.txt; }` and `coproc NAME { ls; }` only read, as
`coproc cat` does. A quoted `'}'` is still a program.

The same holds for a group after the other words that start a command of
their own. The grammar reads those words as programs. So `time { ls; }`, `!
{ ls; }` and zsh's `repeat 3 { ls; }` only read too.

A group may start its commands on the next line (`coproc NAME {`, a newline,
`ls`). That leaves the `coproc` with nothing to run on its own line. It is
no unit either, and the lines after it are read as they stand.

The grammar has no `coproc`, so three forms are not read, and are risky:

- A loop, conditional, `case` or function after it, or inside its group
  (`coproc while …; do …; done`, `coproc NAME { for …; do …; done; }`). The
  grammar cuts it into pieces whose body hides behind the program `do`:
  `Unreadable`.
- A `{` stuck to a word (`coproc {rm -rf ~;}`). zsh runs it as a group, but
  the grammar reads `{rm` as a program of that name: `Unreadable`.
- A group that never closes in its script (`coproc {`, `coproc { ls }`,
  `coproc { ls; '}'`). bash does not run it as written: `Unreadable`.

The other words that start a command of their own are read the same way.
The grammar does not read a group or a negation after them either.

bash's and zsh's `time` (after its `-p`) runs the command after it. It steps
over `{`, `!` and `NAME=value` words. So `time { rm -rf ~; }`, `time ! rm
-rf ~` and `time FOO=1 rm -rf ~` judge the `rm`.

### Which words are assignments

A word has the shape of an assignment by how it is written, as the shell
reads it, not by the value it makes. The shape is a name that is not quoted
or escaped, an optional `+`, then `=`. So `'X'=v`, `"X"=v`, `X\=v` and
`{X,Y}=v` are no assignment: the shell takes each for the program.

The walk that reads a command marks each argument as an assignment or not.
It decides from the written word, and keeps the answer in the unit's
`arg_marks`. The marks go with the arguments when a wrapper is taken off. A
word is stepped over only when it is an assignment. So at any depth, these
read the word as the program:

- `not not 'X'=/bin/rm -rf ~`;
- `time ! time 'X'=…`;
- `coproc NAME { 'X'=…; }`.

A program that is a path is judged where it lands (`Delete`). A program that
is no path (`time 'X'=1 cmd`) is `unknown`.

### When `time` is a program

`time`, `!`, `not` and the like are programs of that name, not the shell's
words, after any wrapper that is not itself a word of the shell. Such
wrappers are `command time X=/bin/rm -rf ~`, `env`, `nohup`, `sudo`, `nice`,
`timeout`, `xargs`, `stdbuf`, `flock`, `taskset`, `strace`, `chroot`,
`unbuffer`, `watch`, `find -exec`, and so any program. There the words step
over nothing, and the first word is the program. So `X=/bin/rm` is `Delete`
and `X=1` is `unknown`.

`time` is also the program of that name in these cases:

- written as a path: `/usr/bin/time X=/../bin/rm -rf ~`, `./time`;
- in another case: `TIME`;
- quoted or escaped: `'time'`, `"time"`, `\time`, `ti\me`. The shell finds
  a reserved word only unquoted.
- after another `time` that is the program: `/usr/bin/time time X=…`;
- in the script of dash or ash, which have no `time` word: `dash -c`, `ash
  -c`, `busybox ash -c`.

There its first word after its options is the program, as `execvp` finds
it. `X=/../bin/rm` is judged where it lands, as `./x/../bin/rm` is, and
`X=1` is `unknown`.

A `time` written bare is the shell's word, which steps over assignments.
That holds in a line, in `bash -c`, `zsh -c` or `ksh -c`, and in what
`eval` and `trap` run there. So `time X=1 make` is safe.

`sh` is dash on Debian and Ubuntu. It is bash on macOS, Fedora, Arch and
openSUSE, and bash keeps the word in POSIX mode. So what is handed to a `sh`
is read both ways, and the line takes the findings of each:

- `sh -c 'time X=/bin/true rm -rf ~'` is `Delete`, since bash steps over the
  assignment.
- `sh -c 'time X=/../bin/rm -rf ~'` is `Delete` too, since dash runs the
  path.
- `sh -c 'time X=1 make'` is `unknown`, since dash runs a program named
  `X=1`.

The same holds for these:

- `posh`, which comes from pdksh, which has the word;
- `watch`, which hands its text to `sh -c`;
- the programs that run a line through `sh -c`: `git submodule foreach`,
  `git rebase -x`, `npx -c`, `npm exec -c`, a package runner's shell mode,
  `mise exec -c`.

A script that does not name `time` is read once. A shell the line starts
inside any of them reads its own: `sh -c "bash -c 'time X=1 make'"`.

The shell's own words step over assignments after one another. They are
`time`, `!`, a group's `{`, `coproc`, zsh's `repeat` and `do`, and fish's
`begin`, `and`, `or` and `not`. fish's `command` and `builtin` are not among
them.

In fish's commands, a word is an assignment only as fish takes it: a name of
letters, digits and `_` directly followed by `=`. So `NAME+=v` and
`NAME[i]=v` are the program. A name with an escape in it (`\x58=v`) is
spelled with a backslash (`\X=v`), which is no assignment to the grammar
either.

### Assignments only known when they run

A word whose value is only known when it runs (`X=$(f)`, `X="$y"`, `X=$y`)
is stepped over as well. The line is `unknown` for the variable, since the
command may be given it for the shell or the program to read: `time
RUBYOPT=$X ruby x.rb`. And `time X=$(echo 1) rm -rf ~` is `Delete` besides.

A value of `NODE_OPTIONS`, `PYTHONPATH`, `ZIPOPT` and `ZIP` given so, or
appended to (`NAME+=…`), is handed to the command as a value only known when
it runs.

`env` steps over such a word too, and the line is `unknown` for it. `env
X=$(f) rm -rf ~` is `Delete` besides, and `env PATH=$PATH:/x make` is
`unknown`.

### Groups, negations and `repeat`

After `!` the grammar reads a group's `{` as a program. Wherever `{` or `!`
is a program, the command after it is what runs: `! { rm -rf ~; }` is
`Delete`.

zsh's `repeat N` runs a command N times. It runs one of these:

- the command or group after its count: `repeat 3 rm -rf ~`, `repeat 3 {
  rm -rf ~; }`;
- the list after `do`: `repeat 3 do rm -rf ~; done`.

It is read as a loop (see "Function bodies and loops" below).

The grammar cuts some forms up as it does after `coproc`. These are
`Unreadable`:

- a loop, a conditional or a function after any of these words: `time for
  …`, `! while …`;
- a `{` stuck to a word: `time {rm -rf ~;}`, `! {rm -rf ~;}`.

So a program named `while`, `if`, `for`, or any word that opens such a
command, is `Unreadable` wherever it stands. So is a program that starts
with a `{`.

So is a program named `do`, `then`, `elif` or `else`. That is the body of a
loop or a conditional that the grammar cut off from the words that open it.
The one exception is right after a `repeat` that stands alone. zsh skips the
separators after `repeat`'s count. So `repeat 3; do rm -rf ~; done`, on one
line or on three, runs the `rm` three times. The grammar reads `repeat 3`
and a program named `do`. The walk reads the `do` as the `repeat`'s list,
so the line is `Delete`. `repeat 3; do ls; done` is safe.

## Brace lists and sequences among arguments

A brace list or a sequence expression among a program's arguments is read
as the words it makes. bash, zsh and ksh spell it out before the program
runs. A list can make an option and its value out of one word. So the words
the rules read are the ones the program is handed: `sudo {-u,root} rm -rf ~`
is `sudo -u root rm -rf ~`. That holds for every program, interpreter and
wrapper alike.

The line is read both ways: as written, and as the words the list makes.
The line's findings are every finding of either, each said once. Both
readings count for these reasons:

- dash and ash spell nothing out, so the line as written is what they run;
- `sh` may be either kind of shell;
- the line as written is what the guard reads anyway, and none of its
  findings is lost.

A second reading is made when spelling out changes a word of the command.
The units of both readings are judged as any are. So `effect` and `explain`
hold both, and `locate` places the findings of both.

Some programs change how the shell reads the rest of the line. They are
read as written only. A bare list in one is `Unknown`, `holds a brace list
the guard does not spell out`. These programs are:

- the ones that set options or the folder: `shopt`, `set`, `setopt`,
  `unsetopt`, `emulate`, `cd`, `pushd`, `popd`, `chdir`;
- the ones that set variables, names and builtins: `export`, `declare`,
  `typeset`, `local`, `readonly`, `read`, `mapfile`, `readarray`, `printf
  -v`, `let`, `unset`, `alias`, `unalias`, `hash`, `enable`;
- `eval`, which reads its words again as code.

The program is the one the command runs once its wrappers are off. It is
never a word among its arguments, so `bash {-c,…} cd` is read as any `bash`.

The words are made where the line is walked, from the word as written. So
some words are no list:

- what is quoted or escaped: `'{a,b}'`, `\{a,b}`;
- a brace with no comma or sequence in it: `{a}`, `{}`, `${x,,}`.

The words after the file of a redirect (`cmd 2>/dev/null {a,b}`) are spelt
out too.

Each word made is read as a plain word is, with its tilde and its quoting.
`~+` is `$PWD`. An empty word the line quotes (`{'',}`) is an argument, and
one it does not quote is none. A part only known when the line runs makes
that word a template, as a string with an expansion in it is. Such parts are
`{a,$x}`, `{a,$(cmd)}`, a substitution in backticks, and `<(…)`. `$HOME`,
`$PWD` and `$TMPDIR` are the places they name, unless the line sets them.

### How many words a list may make

The guard bounds the words lists make, so that lists that make hundreds of
words, many times over, are read in the time the same bytes of plain words
take. The bounds are:

- a command: as many words as one of its length can hold, counting a word
  as a byte and a space, and 256 at least;
- the line: 256 KiB;
- a word: at most 12 lists and 256 words.

A word past one of these bounds, or a word zsh reads another way, is read
as each element of each of its lists alone. Every other list is then a `*`
or nothing. This needs the word to have at most 64 lists and 1 KiB. It keeps
an option or a secret among the words read:

- `id_rsa{,{1..300}}` is `id_rsa` and `id_rsa*`;
- `{{1..300},-x}` is `*` and `-x`.

Those words lose their order and what goes with what. So the command has
the `Unknown` finding as well. A word of one list or one sequence does not,
since its elements alone are its words. These words are paid for from the
line's bytes, and from as many words as its length holds, like the others.
So a line of long words of many lists is read in the time of the same bytes
of plain words.

Some words cannot be read so either. They are longer, have more lists, or
have nothing left to be paid with. A form zsh (`{a-z}`) or ksh93
(`{1..3%d}`) reads as words the guard does not model is the same. Such a
word is only known when it runs, as `$x` is, and the command has the same
`Unknown` finding.

A reading with the words of a list moves the line nowhere it would not move
as written. One exception: a command left with no words, which autocd would
take for a folder, leaves the line in a folder only known when it runs.
`ls {,}` is `ls`.

### Words the grammar cuts in two

The grammar cuts the words of a list in two where the pieces touch. That
happens at a substitution in backticks inside the list, and at an escape
after its `{`. The walk joins the pieces again, also after the file of a
redirect.

The grammar also cuts in two a word that holds a variable, more text, then a
second variable and more text. It cuts at the `$` of the second variable.
The first piece ends in that bare `$`. The next node touches it and starts
with the variable's name. The walk reads the pieces as one word, a template
whose second variable is a part only known when it runs. It reads a word
with one variable the same way. This holds for these words, each with its
range over all of the word:

- an argument;
- a redirect's file;
- the value of a variable a command sets;
- a here-string's word.

It holds for a command's name too. There the grammar leaves the name as the
rest of the word that a prefix assignment's value or a redirect's file
starts. So the program is the first word after it:

- The words that come first and read as assignments are unknown.
- A command left with no program is the no-op builtin.
- A redirect that follows may hold words after its file, which the grammar
  takes for more files of it. Then the first of them that is no assignment
  is the program, and the rest are its arguments. An assignment among them
  is not read as one, so the line is unknown.

A piece that does not start with a name makes the word one only known when
it runs. A name only partly known in a folder that holds keys is a name in
that folder, as one wholly unknown is.

### Escaped blanks

The grammar may cut a word apart at an escaped blank after a quote, and
drop the blank. Those pieces are not joined. Instead, the walk looks for two
nodes of a command with `\` and a blank between them. The nodes are its
program, arguments, redirects and the words after one. The check is one pass
over the gaps, with no model of quotes. A match makes the command `Unknown`,
`has a word the guard reads as two`, with or without a brace. A line
continuation is no blank.

A `\` right after the end of a node makes the command `Unknown` the same
way. A word is never over before a `\`. The grammar ends the word there, or
lexes what follows an escaped blank and a `#` as a comment. This check reads
the words of a command and of its redirects, of a `for`, of a `case`, and
of a declaration.

A comment may start right after `\` and a blank, whose backslash is not
itself escaped. Anywhere in the tree, that makes the line `Unknown` the same
way. In the shell a `\` and a blank never end a word. So the `#` is no
comment, and what follows it runs: `X='a'\ # ; …`, `{ ls; } > 'a'\ # ; …`.
The same check reads these parts of a statement:

- redirects;
- an assignment, an array, an `unset`;
- a `case` item, a test and an expansion.

A `\`, a carriage return and a line feed are the control-character rule's.
The grammar reads a line continuation. A shell reads the escaped carriage
return and a line feed that ends the command. So the line is `Unreadable`.

`set --` is given its parameters as it is.

The words keep the place of the word they were made from. So a finding about
one covers the part of the line that holds the list, not a target.

PowerShell and cmd spell no braces out, and are not read so.

### A list where the program stands

The program after a wrapper is the word the shell makes of it. The wrapper
may be given it among its arguments: `command {rm,-rf,~}`, `sudo r{m,x} -rf
~`, `command r{m..m} -rf ~`. Then it is one of the words above, and the
command is judged as spelt out.

A brace list or a sequence expression may stand where the program itself
stands: `r{m,x} -rf ~`, `r{m..m} -rf ~`, `{1..3}`, `{a..c}`, `{1..9..2}`. It
is spelt out into words, and the first is the program. That is
`Unreadable`, `runs a program a brace list names, which cannot be read`,
behind a wrapper or not. `{rm,-rf,~}` alone is a line the grammar cannot
parse.

The check reads the word as the shell has it after quotes are taken out. So
a quoted list (`'{rm,-rf,~}'`), which the shell does not spell out, is
`Unreadable` too.

A word with an unquoted wildcard (`./* -rf /`, `?? -rf /`, `[r]m`) names the
first file it matches. So the program is only known when it runs: `Unknown`,
as for `$CMD`. A quoted one (`'*' -h`) is the name as written.

Behind a wrapper (`env ./* -rf /`), the guard no longer knows whether the
word was quoted. It reads a wildcard as one either way. That holds behind
zsh's `noglob` too (`noglob ./*`), which keeps the shell from expanding it.

A `[` alone is a name, as the program `[` is.

## Tools that run their arguments as a command

**Tools that run their arguments as a command** come off as `sudo` does.
Each comes off with the options it reads, and with which of them take a
value. Options are read as `getopt` reads them: in a bundle (`strace -fo log
rm`), or attached.

### Tracers and runners

- `strace` takes a value for `-o`, `-e`, `-p`, `-s`, `--detach-on` and its
  other options that take one.
- `ltrace` takes a value for `-o`, `-e`, `-l`, `-p` and the rest. They are
  read as `getopt_long` reads them, so a long one may be a shorter start of
  its name.
- `ssh-agent`, `chronic` and `script` run the command after their options.

`script -c` (`--command`) runs a shell line, wherever it stands, as
util-linux reads it. Otherwise the words after the file it records to are
the command, as on the BSDs and macOS. Its `-p` plays a recording back and
runs nothing. Its `-F` takes a value on FreeBSD (`-F pipe`) and none on
macOS. So both readings are judged and the riskier counts.

### launchctl, limactl and lima

- `launchctl asuser UID` and `launchctl bsexec PID` run the words after
  them.
- `launchctl submit … -- cmd` starts the command as a job. With `-p`, it
  starts the program `-p` names, given the words after `--`.

`limactl shell [OPTIONS] INSTANCE [--] CMD…` runs the words after the
instance in the machine `INSTANCE`. So `limactl shell default rm -rf ~` is
`delete`. Its options and `limactl`'s own end at the instance. One `--`
right after the instance is taken off.

`lima` is `limactl shell --instance default`. `limactl shell`'s options may
stand first, and a `--` ends them.

Lima quotes each word into a line for the machine's shell. But it leaves the
leading words with a `=` as assignments, their names unquoted. So
`NAME=value` words are taken off, as `sudo` takes them. A leading word whose
name is not a name (`'x;rm -rf ~;y=1'`) makes the line read as the shell
reads it.

`--workdir DIR` (or `--workdir=DIR`) starts the command in `DIR`, read as a
POSIX path. Without it, Lima runs `cd` to the folder the line is in. When
that folder is not shared with the machine, it runs `cd` to the home
directory. So the command is read from both. `limactl shell default rm -rf
build` is `delete`, as it then deletes `~/build`. With no command, lima
opens a shell.

### Nix

`nix run INSTALLABLE -- ARGS` runs the package's program. The program is
named by the attribute after `#`:

- `nixpkgs#hello` runs `hello`;
- `nixpkgs#bash -- -c '…'` reads the script.

A package sets which of its programs runs. That need not be its name, and
may be one that runs its arguments. So the words after `--` are also read
as a command, and the riskier reading counts. With no installable (`nix run
-- ARGS`, the flake of the folder it is in), they are read as one.

`nix shell INSTALLABLES… -c CMD…` and `nix develop [INSTALLABLE] -c CMD…`
(`--command`) run every word after `-c` as the command. The options may
stand anywhere before it. Without `-c` they open a shell. `nix env shell` is
`nix shell`'s newer name, and `nix dev-shell` is `nix develop`'s old one.
They are read the same.

`nix-shell` runs the shell line that `--run` or `--command` gives, in bash.
The last of them counts, as Nix keeps the last. So `nix-shell -p hello --run
'rm -rf ~'` is `delete`, and `nix-shell --run "$CMD"` is `unknown`. Without
one it opens a shell.

`nix-shell` also has a shebang mode. Given a script whose first lines are
`#!` and `#! nix-shell`, as its first word, it runs that script. The words
after it are the script's. The first word may be a file other than a Nix
expression. That runs code the guard does not read: `unknown`, beside the
reading of the words as nix-shell's own (`nix-shell ./x.sh`, `nix-shell
"$f"`). These first words are not such a file:

- an option;
- a `.nix` file;
- a folder such as `.`, or one that ends in `/`;
- a `<nixpkgs>` path;
- a URL, or a `channel:` or `flake:` name, which Nix fetches as it does a
  URL.

So `nix-shell shell.nix` is Safe.

Nix takes any of its settings as an option, so a known table is read:

- `-I`, `-j`, `--arg NAME VALUE`, `--option NAME VALUE`;
- a setting turned off, `--no-NAME`, or added to, `--extra-NAME VALUE`;
- bundled short letters, `-vvL`, `-j4`, as Nix splits them.

### Runners that load secrets

Some runners load secrets into the command's environment first:

- `aws-vault exec PROFILE [--] cmd`;
- `doppler run`, `op run`, `infisical run`;
- `direnv exec DIR cmd`;
- `dotenv` (dotenv-cli), where `-e`, `-v`, `-p` and `-c` take a value.

`doppler run --command` and `infisical run --command` run a shell line:
POSIX on a POSIX line, cmd on Windows. From cmd, `doppler run`, `op run` and
`infisical run` are read as from POSIX and PowerShell. So `doppler
run -- rd /s /q C:\Users\me` is `delete`.

### sem

GNU parallel's `sem` (`parallel --semaphore`) runs its command once. It is
read as `parallel` reads a job (below), with no value. Its options are
`parallel`'s. A command it is given as one word is a shell line: `sem 'rm
-rf ~'`. It reads no input for values. `sem --wait` runs nothing.

`parallel` is `sem` too with `--semaphore`. So it is with an option that
starts semaphore mode as `--semaphore` does: `--id`, `--semaphorename`,
`--st`, `--semaphoretimeout`, `--bg`, `--wait`, and `--fg` without
`--tmux`.

### Windows' console hosts and runners

These are read from any shell.

- `conhost`: its options compare without case, with a handle such as `0x4`
  among them, and `--` ends them.
- Windows Terminal's `wt`: each `new-tab`/`nt` and `split-pane`/`sp`, and
  the command written with neither, runs the command line after its
  options. It runs in the folder `-d`/`--startingDirectory` names. A `;`
  word sets the commands apart, and each is judged. The subcommands that
  only move the focus or a pane run none.
- Sysinternals' `psexec` and `PsExec64`, and their kin `paexec`: the program
  comes after a `\\COMPUTER` or `@FILE`, and after the options. Options
  start with `-` or `/`, in any case. `-w DIR` is the folder. `-i` takes a
  session only when a number follows. They run the program through a
  service they install, so as an administrator: `elevated`.
- `gsudo`: its own options, with `-i`/`--integrity`, `-u`/`--user` and
  `--loglevel` taking a value.
- NirSoft's `nircmd` and `nircmdc`: `exec SHOW PROGRAM…`, `exec2 SHOW FOLDER
  PROGRAM…`, `elevate` and `runassystem` run a program. Its `execmd …` runs
  a line of cmd. Its `elevatecmd …` and `cmdwait MS …` run a command of its
  own.
- `pcalua -a PROGRAM -c ARGS -d FOLDER`: the program and its arguments are
  read as a line of cmd, and `-c` runs to pcalua's next option. A library it
  is given (`-a x.dll`) is `unknown`, "runs code from a library".
- `rundll32`'s functions that start the program after them: shell32's
  `ShellExec_RunDLL`, url's `FileProtocolHandler`, zipfldr's
  `RouteTheCall`. Any other function of `rundll32` is native code the guard
  does not read: `unknown`, "runs code from a library". The exception is
  `user32.dll,LockWorkStation`, which PowerShell hands on as two words.
- Windows' own `sudo` reads as `sudo` does.

`mshta` runs what it is given:

- a file on this machine's disk: the workspace's own application, as a
  script file is;
- a file on another machine (`http:`, `https:`, `ftp:`, a share): a script
  it downloads, `run_downloaded`;
- any other scheme (`vbscript:`, `javascript:`, `about:`, `file:`, `res:`,
  `mhtml:`): code the guard does not read, `unknown`.

nircmd's own commands have findings of their own:

- `regdelkey`, `regdelval` and `regsetval` change the registry;
- `filldelete` deletes a file;
- `exitwin` shuts the computer down.

PowerShell's `Invoke-WmiMethod` and `Invoke-CimMethod` of `Create` on
`Win32_Process` start the command line they are given. So does `wmic
process call create`. They are `unknown`, "starts a program through WMI".

### zsh's emulate

zsh's builtin `emulate MODE -c ARG` runs `ARG` in that mode. The `-c` may
stand alone or among the other flags (`-Lc`), and past each `-o` and `+o`
with its value. The `ARG` is a script, so `emulate sh -c 'rm -rf ~'` is
`delete`.

### Runners on POSIX systems

These are read on POSIX systems, from any shell but cmd:

| Program | What it runs |
| --- | --- |
| `toybox` | its applet, as `busybox` does |
| `tsp` (task-spooler), `nq` | the command after their options, later. An option of `tsp` that acts on the queue (`-l`, `-t`, `-k` and the like) runs none. |
| `dbus-launch`, `dbus-run-session`, `xvfb-run`, `tini`, `dumb-init` | the command, on a bus, a display or as an init |
| `runuser` | `-c` a shell line, as `su -c`, also among the words after `--`, which it hands the shell. With `-u`, the command after the options. |
| `sg GROUP [-c] CMD` | a shell line. Words a shell reads back as they are are the program and its arguments. |
| `setpriv`, `numactl`, `cgexec`, `gosu`, `su-exec` | the command, as another user or with other limits |
| `capsh` | the words after `--`, handed to bash, or to the shell `--shell=` names. `==` runs capsh again. |
| runit's `chpst` | the command. `-C DIR` starts it in `DIR`. `-/ ROOT` starts it in a file system rooted elsewhere, read as bubblewrap's is. |
| daemontools' `setuidgid`, `envuidgid`, `envdir`, `softlimit`, `setlock`, `pgrphack` | the command, as another user or with other limits |
| `flatpak-spawn` | the command. `--directory` is the folder. |
| `distrobox enter … -- CMD`, `toolbox run CMD` | the command, in a container that shares the home directory |

The terminal emulators run a command too: `xterm`, `uxterm`, `urxvt`,
`rxvt`, `st`, `alacritty`, `konsole`, `gnome-terminal`, `mate-terminal`,
`xfce4-terminal`, `terminator`, `tilix`, `lxterminal`, `sakura`,
`qterminal`, `terminology`, `x-terminal-emulator`, `kgx`, `ptyxis`,
`cool-retro-term`, `guake`, `eterm`, `aterm`.

- After `-x`, `--execute` or `--`, they run the words as a program.
- After `-e`, `--command`, `--exec` or `--execute-command`, terminals
  differ. xterm and alacritty take the words, while gnome-terminal and
  xfce4-terminal take a line. So the words and the one word as a line are
  both judged.

### Code the line does not show

- `fc` without `-l` runs commands of the shell's history again, or edits
  and runs them. So do zsh's and ksh's `r`, and PowerShell's
  `Invoke-History` (`r`, `ihy`). They are `unknown`, "runs commands from the
  shell's history". `fc.exe`, Windows' file compare, is no builtin.
- A library that `LD_PRELOAD`, `LD_AUDIT` or macOS's
  `DYLD_INSERT_LIBRARIES` names is loaded into every program the line
  starts. It may be set in front of the program, with `env`, or exported. It
  is `unknown`, "loads a library into the program", but not for a builtin
  that starts no program. An empty value loads none. A search path
  (`LD_LIBRARY_PATH`) is not such a library.
- `history -w FILE` and `history -a FILE` write the file.
- `sudo -e` (`--edit`) and `sudoedit` edit their operands as root, each a
  write ("edits"). They run the editor their variables name, not a program
  the operands name.

### Options of launchers with a table of their own

Some launchers read a table of their own options:

- `nix run`, `nix shell`, `nix develop`, `nix-shell`;
- `limactl shell`, `doppler run`, `sem`;
- `conhost`, `wt`, `psexec`, `gsudo`, `tsp`, `nq`, `dbus-launch`,
  `dbus-run-session`, `runuser`, `setpriv`, `numactl`, `cgexec`,
  `dumb-init`, `flatpak-spawn`, `toolbox run`.

An option such a launcher does not know may take the word after it as its
value. Then where the command starts, or what it is, is not known. That is
`Unreadable`, `runs a command after an option that cannot be read`:

- `nix develop --frobnicate x -c ls`;
- `limactl shell --frobnicate default ls`;
- `doppler run --frobnicate x rm -rf ~`;
- `conhost --frobnicate cmd /c rd /s /q C:\Users\me`.

An unknown option before the subcommand is read the same way, when a
subcommand that runs a command follows it. The option may take the word:
`nix --frobnicate x develop -c ls`, `limactl --frobnicate shell …`,
`doppler --frobnicate x run …`. Otherwise the program is judged itself
(`nix --frobnicate build`).

A word only known when it runs may be such an option, `-c`, `--run`, or the
subcommand itself. So it is `Unreadable` too, `runs a command after a word
only known when it runs`, in these places:

- Among the options and installables of `nix shell`, `nix develop`, `nix
  run` (unless `--` follows it) or `nix-shell`, with a word after it.
  Examples: `nix develop "$c" rm ~/.bashrc`, `nix-shell "$o" 'rm
  ~/.bashrc'`.
- Where the subcommand of `nix` stands, when `-c`, `--command` or `--`
  follows: `nix "$sub" nixpkgs#hello -c rm …`.
- Where the subcommand of `limactl` stands, when `shell` follows: `limactl
  "$x" shell …`.
- Where the subcommand of `doppler` stands, when `run` or `--` follows:
  `doppler "$x" run -- rm …`.

A lone such word at the end, or one before none of those, leaves the
program judged itself.

### wsl

`wsl` runs its words as a line in the Linux shell of a distribution, from
any shell of Windows. It runs the words after its options, or every word
after `--`, read in the POSIX grammar.

- The options `-d`, `-u`, `--cd`, `--shell-type` and `--distribution-id`
  take a value.
- A `~` among the options starts in the home directory, as `--cd ~` does.
- The option `-e` (`--exec`) runs the words after it as a program and its
  arguments, with no shell.
- Any other option (`--list`, `--install`, `--shutdown`) manages WSL and
  runs nothing.

Windows hands `wsl` one command line, which it passes on to the shell as it
is. Whether the line it is started from quotes an argument with a space is
not on the line. So both are read and the riskier counts:

- `wsl pwsh -c "Remove-Item C:\Windows -Recurse"` runs `Remove-Item` as one
  script;
- `wsl 'rm -rf ~'` may run `rm -rf ~`.

The shell starts in the folder `--cd` names, read as a Linux path. `~` is
the home directory. An absolute Windows path is where WSL mounts it:
`C:\Windows` is `/mnt/c/Windows`. So `wsl --cd C:\Windows rm -rf System32`
is `delete`.

## The files a wrapper writes its own output to

**The files a wrapper writes its own output to**, beside the command it
runs, are written as a redirect writes them:

- They are judged by where they land, from the folder the wrapper runs in.
- A file only known when it runs is not known.
- A file the line writes and then runs is a script nobody read. See "A
  script a line writes and then runs" under [What cannot be read is
  risky](unknown-values.md#what-cannot-be-read-is-risky).

So `strace -o /etc/passwd ls` is `overwrite`. `time -o ~/.bashrc ls` is
`overwrite`, `writes to a shell startup file`. `strace -o trace.log ls` is
Safe.

Only the wrapper's own options are read, before the command it runs. So
`strace ls -o /etc/passwd` gives `ls` its `-o`. Every one is judged, not
only the last, which is the one the program keeps.

- `strace -o FILE` writes `FILE`, also in a bundle (`-fo FILE`) or attached
  (`-oFILE`). So does `--output FILE` (or `--output=FILE`). With `-ff`
  strace writes `FILE.PID` beside `FILE`, and the guard judges `FILE`, in
  the same folder.
- A strace `FILE` that starts with `|` or `!` is a command strace pipes its
  output to, which a shell runs. It is read as a POSIX line of its own:
  `strace -o '|rm -rf ~' ls` is `delete`. One only known when it runs is
  `unknown`.
- `ltrace -o FILE` and `--output FILE`, which may be shortened (`--out=`).
- `time -o FILE` and `--output FILE`, GNU's, which may be shortened
  (`--out`). `-a` and `--append` add to the file, which is a write too. The
  BSDs' and macOS's `time` take `-o` as well.
- `script FILE`, the file it records to. See below.
- `fish -o FILE` and `fish -p FILE`. See below.

bash's and zsh's own `time` takes no `-o`. But a POSIX shell without one
runs the program, so the option is read whichever runs. The options are
read as GNU `time` reads them for what it runs too. So `time -ao log rm -rf
~` and `time --out log rm -rf ~` judge the `rm`. Homebrew installs GNU
`time` as `gtime`. It is read the same, though always as a program and
never a shell's word. `gtime rm -rf ~` is `delete`, and `gtime -o ~/.bashrc
ls` is `overwrite`.

`script` writes the file it records to. That is the first word after its
options, after `-c` too. When there is none, it is `typescript` in the
folder it runs in, so `cd /etc && script` is `overwrite`. Its `-p` plays
the file back, which only reads it. The `-p` counts as a flag letter, as in
`-dp`.
It does not count as a `p` in an option's value, as in `-cpwd` or
`-Bperf.log`, nor as the value in `-c -p`.

`script` also writes the files of these options, wherever they stand, as
util-linux reads its options:

- util-linux's `-B`, `-I`, `-O` and `-T`, also as `--log-io`, `--log-in`,
  `--log-out`, `--log-timing`, any of them shortened;
- `-t`, whose file is attached on util-linux and is a time on the BSDs. It
  is read as a file either way.
- `--timing=FILE`;
- FreeBSD's `-F pipe`. Both readings of `-F` are taken, so the file of
  either is judged.

fish writes its debug output and its profiles: `fish -o FILE`
(`--debug-output`), `fish -p FILE` (`--profile`) and `--profile-startup
FILE`. They are read in these forms:

- attached: `-pFILE`, `--profile=FILE`;
- in a bundle: `-ip FILE`;
- a long option by any prefix of its name that no other starts with;
- among the options before the first operand, where `getopt` stops.

A file in the workspace is Safe, as for `strace -o`. But `fish -p ~/.bashrc
-c true` is `overwrite`, `writes to a shell startup file`. `fish -p
profile.txt -c true` is Safe. The commands fish runs are judged as usual.

## What fish keeps for later shells

**What fish keeps for later shells** is a write of a file of its
configuration folder. So core's places say what it is: a startup file, as
`echo x > ~/.config/fish/fish_variables` is.

These commands are read at the top of a line as in `fish -c '…'`. A caller
whose agent runs fish hands over the lines it runs as POSIX ones. They are
fish's own, so they are not read in code known to be another shell's:
`zsh -c`, `bash -c`, `sh -c`, `dash -c`, `ksh -c`, csh and tcsh. The guard
sets `split.other_shell` where it reads what such a shell is given.

Inside such a shell, `fish -c` is fish's again. So is what a program that
runs the user's own shell is given there: `script -c`, `su -c` and
`parallel`. So `bash -c 'script -c "set -U x 1"'` is a write, as the user's
shell may be fish (`launch::read::option_readers::runs_users_shell`).

`zsh -c 'set -U x'` and `bash -c 'alias -s txt=vim'` are Safe. At the top of
a line, where the shell is not known, `set -U` is read as fish's, since
zsh's `set -U` is rare. The `alias` command is read by its form: see below.

- `set` with a universal scope and a variable name writes
  `~/.config/fish/fish_variables`. It sets or erases a universal variable,
  which every later fish reads: `set -U fish_user_paths /tmp/evil
  $fish_user_paths`, `set -xU EDITOR vim`, `set -eU x`. The scope is `-U`,
  `--universal`, or a start of it that no other option starts with. It may
  stand alone or in a bundle, with `-x`, `-a`, `-e` and the rest.
- `set` with no name lists the variables, and `-q`, `-S`, `-n` and `-h`
  read. None of these is a write.
- `set`'s options are read as fish's `set` reads them, up to the first
  operand or a `--`. So `set -- -U x` sets the positional parameters of
  bash, and `set -l x -U` sets a variable to `-U`. The `set -u`, `-e` and
  `-x` of bash are no universal scope.
- A `set` with no scope may find the variable already universal. Then it
  changes it where it is, which the guard cannot see. That is a limit, as
  the environment a variable was inherited with is for the same `set`.
- `funcsave NAME…` writes `~/.config/fish/functions/NAME.fish` for each
  name. With `-d DIR` (`--directory`) it writes `DIR/NAME.fish`.
- `funced --save` (`-s`) and `alias --save` (`-s`) write the same file for
  the function they make. For `alias NAME=BODY` and `alias NAME BODY`, that
  is the name only.
- zsh's `alias -s txt=vim` defines a suffix alias and saves nothing. So
  where the shell is not known, `alias -s` is fish's save only in two cases.
  One is when it is `--save`, or a start of it, which no other shell has.
  The other is when an operand has no `=` (`alias -s ll 'ls -l'`). When every
  operand is `NAME=BODY` (`alias -s txt=vim`, `alias -s md=code pdf=open`),
  it is zsh's and Safe. In `fish -c`, `alias -s ll='ls -l'` is a save.
- For these saves, a name only known when it runs is any file of the folder
  (`functions/*.fish`). A folder only known when it runs makes a file only
  known when it runs. Their options are read as `argparse` reads them, among
  the operands too. None of them writes without a name, or with `-h`. What a
  saved alias runs is judged where it is called, as an alias of the line
  is.
- `abbr` that adds, erases or renames is a write of `fish_variables` too.
  That is `-a`, `-e`, `--rename`, and a name and an expansion with no
  option. It is no write with `-g` (`--global`), or when it lists, shows or
  queries (`-l`, `-s`, `-q`, `-h`, or no name). A name alone (`abbr foo`)
  adds nothing either.
- `abbr -a` kept the abbreviation in a universal variable before fish 3.6,
  and does not from 3.6 on. The guard cannot tell which fish runs the line.
  So, as for an `&` in a word, it takes the riskier reading. A fish from 3.6
  on is asked about an `abbr` that saves nothing.
- `fish_add_path PATH…` saves `fish_user_paths` as a universal variable,
  unless a scope says otherwise. So it is a write of `fish_variables` with no
  scope, with `-U` (`--universal`), or with an option that only orders it
  (`-a`, `-p`, `-m`, `-v`). Its `-g` (`--global`) and `-P` (`--path`) keep
  it to the session. Its `-n` and `-h` change nothing, and with no path
  there is nothing to add.
- `fish_add_path`'s options are read among the operands, as `argparse`
  does, and the last scope wins. `fish_add_path -U -g x` is Safe, and `-g
  -U` is not. An option only known when it runs (`-$scope`) may be a scope,
  and is a write.
- `fish_config prompt save [NAME]` writes `functions/fish_prompt.fish`. It
  may also write `fish_right_prompt.fish` and `fish_mode_prompt.fish`, but
  one finding for the folder is enough. `fish_config theme save [NAME]` is a
  write of `fish_variables`.
- Any other subcommand of `fish_config` (`prompt choose`, `theme show`,
  `browse`, none) writes nothing. A `save` only known when it runs
  (`fish_config prompt $x`) may be one. A first word only known when it runs
  before a `save` (`fish_config $sub save`) may be `prompt` or `theme`, so
  both writes are said.
- The folder is `~/.config/fish`. fish reads `XDG_CONFIG_HOME` to move it,
  and the guard reads no environment. A line that sets it for the command
  (`XDG_CONFIG_HOME=/x fish -c 'set -U …'`) is not followed either. The
  variables a line sets for a program are kept only for the files that
  program reads, a short list that is not fish's. A value is not carried
  into the commands the program is given. The answer is the one for
  `~/.config/fish`, a startup file. That is a deliberate limit, on the risky
  side: what the line writes is never judged safe for it.
- `effect` is `changes` for each of these, as it is for `strace -o`. A write
  is a change whatever it lands on.

## parallel, env -S and the scripts they hand on

GNU **`parallel`** runs a command once for each value. Its words are its
options, the command, then the values. The values come after `:::`, or are
the files after `::::` or `-a`. With neither, they come from its input.

Each job is a line its shell runs. The line is the command's words joined
with spaces. Each value is put in, quoted, where a replacement string
stands, or after the words when none does. The replacement strings are `{}`
or the `-I` string, `{.}`, `{/}`, `{//}`, `{/.}`, `{#}`, `{%}`, and `{1}` to
name a source.

Every job is judged, each source's values in turn. One more line is judged
too: one that gives the command every value at once, since the jobs run
together. So `parallel docker rm -f ::: web db` removes several containers.

A word with a space splits when the words are joined. `-q` quotes each word
instead, with its values put in before it is quoted. So a value stays one
word with the text around it: `parallel -q sh -c 'make -C {}' ::: crates/*`.
The guard reads a word after the program that way too (`parallel sh -c 'rm
-rf {}' ::: ~`), and the riskier reading counts. The option `--trim` takes
the spaces off the sides of each value it names before the value is put in.

With no command, each value is a line of its own. Lines read from the input
are its input, run as a shell runs it. A command of plain words fed its
input is read as `xargs` reads it: `ls ~ | parallel rm -rf`.

With values from `:::`, `::::` or `-a`, `parallel` hands its own input to
the job. That input is a pipe or a file redirected onto `parallel`. A job
may run what it reads there when its program is one of these:

- a shell (or `powershell`) or an interpreter, read with its own words as
  reading what to run from its input;
- a program that cannot be read.

Then the line reads the input as a shell or an interpreter reads its input,
beside the jobs. `echo 'rm -rf ~' | parallel sh ::: a` is `run_input`.
These stay Safe:

- `echo x | parallel echo ::: a`;
- `echo x | parallel sh -c 'echo {}' ::: a`;
- `echo x | parallel sh build.sh ::: a`;
- `echo x | parallel python3 x.py ::: a`.

The program is the job's first word as its shell splits it. A program a
replacement string makes is each value. A value read from a file, or only
known when it runs, may be any program. A word after the program that holds
a replacement string, or is only known when it runs, may be any word too. It
is read both as `-` and as a word only known when it runs. So `echo x |
parallel sh {} ::: -s` is `run_input`. A value only known when it runs, or
read from the input or a file, stands in a line as `"$1"`.

The line is `Unreadable` in these cases:

- past 256 jobs or 32 sources;
- for jobs whose lines together are longer than the longest line (64 KiB),
  which is as far as they are built;
- for a replacement string that is empty or longer than 64 bytes;
- for a `{= … =}` expression (Perl);
- for a numbered string where several values go to a job: `-n`, `-N`,
  `-L`, `-X`, `-m`, `--link`, `:::+`;
- for an option that changes how values are split, named or separated:
  `--colsep`, `--csv`, `--header`, `--plus`, `--rpl`, `--arg-sep`, the
  `--…replace` options;
- for an option the guard does not know. A long one may be shortened to an
  unambiguous start, as `parallel` reads it.

`env -S` splits its string into words that are `env`'s own arguments
again, with the arguments after it: `env -S 'rm -rf' ~`. GNU env puts them
back among its arguments. So they may hold its options and assignments as
well as the command: `env -S'-i X=1 rm -rf ~'`. The guard reads `env` again
with them in the string's place.

The string may be attached (`env -S'rm -rf ~'`, `env -iS'…'`).
`--split-string=` and a shorter start of the long name (`--split=…`, `--s`)
are the same. The string is split as `env` splits it, with its own escapes
too: `\_` for a space, `\c` to end it. How a `${NAME}` in it, and a string
`env` refuses, are read is under [Where a line
is](working-folder.md#where-a-line-is).

`xargs` or `parallel` may hand a script to a shell: `xargs -n1 sh -c
'docker rm -f "$1"' _`. The script runs once for each item read, as a loop
body runs, so it is judged as one. Its `$1` and `$@` name a different value
each time, only known when it runs.

## Shells and interpreters started from cmd

A cmd line reads the shells and interpreters it starts with the same tables
as the other shells:

- A POSIX shell has its script split in the POSIX grammar: `bash -c "rm -rf
  /"`, `sh`, `zsh` and the rest. It is found by its name or its path, as
  `C:\msys64\usr\bin\bash.exe`.
- A shell with no script reads its input (`RunInput`), as `cmd` does.
- A shell's `--version` or `--help` prints and runs nothing, in every shell.

A shell may be handed an input of its own: a file redirected onto it, or
something piped into it. It hands that input on to what its script runs. So
`cmd /c python < x.py` and `type x.py | cmd /c python` run `x.py`. That is
`Unknown`, as `python < x.py` is. An interpreter in cmd reads its input
when it is handed one (see [Inline code](inline-code.md#inline-code)).

A handle copied onto the input hands it an input the line does not show, as
a file does. The cmd shell reads `N<&M` and `N>&M` alike, as a copy of handle `M` into
handle `N`. An `N` not written is 0 for `<&` and 1 for `>&`. So:

- `python 0<&3`, `python <&3` and `python 0>&3` are `Unknown`;
- `cmd 0<&3` is `RunInput`;
- `python 0<&0`, `python 2>&1` and `python >&3` are handed no new input.

Every input redirect of a command counts, whatever its order. cmd applies
redirects left to right, and the last one for handle 0 wins. So in `python <
x.py < NUL` python reads nothing. But the guard still reads `x.py` as an
input given on purpose. It errs on the risky side rather than track which
redirect wins. The null device holds nothing to read, so `python < NUL` is
handed no input. `python < NUL < x.py` and `python < x.py < NUL` are.

cmd does not split a program's arguments. It hands every program it starts
the text after its name as written. The carets outside quotes are taken off,
and the variables are put in. The program splits the text. cmd's own
built-in commands are the exception.

So a program started from a cmd line is given the words the C runtime makes
of that text (see [Splitting](splitting.md#splitting)). A quote does not end
a word, and `\"` is a quote. So `bash -c "echo \"hi\"; rm -rf ~"` hands bash
`echo "hi"; rm -rf ~`, a `Delete`. cmd's own quotes would give `echo \hi\;
rm -rf ~`.

A runner or a wrapper splits its text the same way and hands on the words it
made: `uv run`, `npx`, `pnpm dlx`, `npm exec`, `wsl`, `git submodule
foreach`. And `start` hands the program it starts the text after its title.

A word that holds a variable only known when it runs keeps its quotes. But
cmd puts the value in before the program splits the text. So a value that
holds a `"` ends them. `docker rm -f "%IDS%"` may name several containers,
and `git push "%F%" origin main` may hand git `--force`. See [Values only
known when they run](unknown-values.md#values-only-known-when-they-run).

A shell built on Cygwin or MSYS2 also reads single quotes. A script that
opens one and does not close it in the C runtime's word is unreadable as
POSIX, and so risky.

`cmd` itself is given the text as it is, quotes and all. cmd's rule for the
quotes around the command after `/c` applies (see Splitting). So `cmd /c
bash -c "rm -rf ~"` runs `bash -c "rm -rf ~"`, not `bash -c rm -rf ~`.

A PowerShell or POSIX line that starts `cmd` hands it one command line made
of its words. cmd reads that line by the same rules.

- PowerShell puts a word that holds white space outside the quotes between
  double quotes. It leaves the quotes in the word as they are. It does so for
  `cmd.exe` in every mode of passing arguments.
- A POSIX shell on Windows (Cygwin, MSYS2) quotes a word with white space or
  a quote in it. It puts a `\` before each quote, as the C runtime reads
  them.

So `cmd /c bash -c "rm -rf ~"` from PowerShell or a POSIX shell runs `bash
-c "rm -rf ~"` too. A word only known when it runs stays one where it
stands.

## Scripts handed to a shell

A script handed to a shell is split again, in its own grammar. Such scripts
are:

- `bash -c`, `eval`, `cmd /c`, `powershell -Command`, `Invoke-Expression`;
- the command `git submodule foreach` runs in each submodule (see Git tags
  and submodules);
- the commands an archiver runs through a shell besides packing (see
  Commands an archiver runs);
- the value of each `NAME=VALUE` a POSIX `alias` defines. That is what a use
  of the name runs, in this shell. It is read as a function's body is (see
  the function bodies in [Actions that run
  later](run-later.md#actions-that-run-later)).

A script may be written as one ANSI-C word: `bash -c $'echo hi\nrm -rf ~'`,
`eval $'…'`, `trap $'…' EXIT`. It is the text its escapes make, as bash and
zsh hand it on. The shell it is handed to then reads that text, so a `~` in
it is the home directory. It stays a script only known when it runs in two
cases:

- where the line is read as dash's, ash's, csh's, tcsh's or fish's, which
  read `$'` otherwise;
- for a word only partly ANSI-C: `$'a'"$b"`.

Nested scripts have two limits:

- a depth limit;
- a budget for the text of all the nested scripts read for one line, a few
  times the longest line.

The guard reads some cmd commands again as statements of their own: `ver &&
if …`, `i^f`, `call call`, a line with the `'VBS` marker. Each counts against
the same budget. Past either limit, the line is unreadable.

## A command a variable or an option names

**A command a variable or an option names** is run by the program, beside
what the program does itself. It is read as a line of the shell the program
hands it to, and judged by every rule, as `rsync -e` and `man -P` are.

- git runs every such command through `sh`, on Windows too, since Git for
  Windows ships one.
- The POSIX tools ported to Windows do the same: rsync, less, man and the
  rest.
- The others (`ssh`, `gh`, `aws`, `kubectl`, `bat`, `svn`, `hg`, `rg`) run
  it through the system's shell: `sh` on a POSIX line, cmd on a Windows one.

A value that names a program run with no shell is read as a line of that
one word.

### Variables

The variables may be set in front of the program, or with any of these:

- `env`;
- `export`, also a plain assignment exported later: `X=…; export X`;
- PowerShell's `$env:`;
- cmd's `set`, the name in any case there, as Windows reads it.

| Program | Variables that name a command |
| --- | --- |
| git | `GIT_SSH_COMMAND`, `GIT_SSH` (a program), `GIT_PAGER`, `PAGER`, `GIT_EDITOR`, `GIT_SEQUENCE_EDITOR`, `VISUAL`, `EDITOR`, `GIT_EXTERNAL_DIFF`, `GIT_ASKPASS`, `SSH_ASKPASS`, `GIT_PROXY_COMMAND` |
| rsync | `RSYNC_RSH`, `RSYNC_CONNECT_PROG` |
| less | `LESSOPEN`, `LESSCLOSE`: the line after the `\|`, `\|\|` or `-` that say how less reads it |
| man | `MANPAGER`, `PAGER`, `BROWSER` |
| `crontab`, `vipw`, `vigr` | `VISUAL`, `EDITOR` |
| `visudo`, `sudoedit` | `VISUAL`, `EDITOR`, `SUDO_EDITOR` |
| systemd's tools (`journalctl`, `loginctl`, `busctl` and the rest) | `SYSTEMD_PAGER`, `PAGER` |
| `systemctl` | also `SYSTEMD_EDITOR`, `EDITOR`, `VISUAL` |
| OpenSSH's programs, `ssh-add` | `SSH_ASKPASS` |
| `gh` | `GH_PAGER`, `PAGER`, `GH_EDITOR`, `VISUAL`, `EDITOR`, `GH_BROWSER`, `BROWSER` |
| `aws` | `AWS_PAGER`, `PAGER` |
| `kubectl` | `KUBE_EDITOR`, `EDITOR` |
| `bat` | `BAT_PAGER`, `PAGER` |
| `svn` | `SVN_EDITOR`, `VISUAL`, `EDITOR`, `SVN_SSH` |
| `hg` | `HGEDITOR`, `VISUAL`, `EDITOR`, `HGMERGE`, `PAGER` |

`psql`'s variables (`PAGER`, `EDITOR` and the rest) are under [Data in a
database](databases.md#data-in-a-database). They are read on Windows lines
too.

An empty value names no command. These variables name no command:

- a variable that names a file of settings: `GIT_CONFIG_GLOBAL`;
- one that names a folder of programs: `GIT_EXEC_PATH`;
- one that holds the program's own options: `LESS`, `MANOPT`,
  `TAR_OPTIONS`;
- a variable a program reads only when a person presses a key: less's `v`
  and its `EDITOR`.

The files of config git reads are judged by where they are, not as a
command. See [Values only known when they
run](unknown-values.md#values-only-known-when-they-run).

### Options

| Program | Options that name a command |
| --- | --- |
| `ssh`, `scp`, `sftp`, `autossh`, `ssh-copy-id` | OpenSSH's `-o` settings `ProxyCommand`, `LocalCommand` and `KnownHostsCommand` |
| `sshfs` | the same settings among `sshfs -o`'s comma-separated options, and its `ssh_command` |
| `scp`, `sftp` | `scp -S` and `sftp -S` (a program), `sftp -D` |
| `mosh` | `--ssh` |
| git | `rebase -x` (`--exec`), `bisect run`, `grep -O` (`--open-files-in-pager`), `difftool -x` (`--extcmd`), `clone -u` |
| git | the `--upload-pack` of `clone`, `fetch`, `pull`, `ls-remote` and `archive`; the `--receive-pack` of `push` and `send-pack` |
| git | `send-email`'s `--sendmail-cmd`, `--to-cmd`, `--cc-cmd`, `--header-cmd`, and a `--smtp-server` that is a program's path |
| GNU `sort` | `--compress-program` |
| `less` | started with `+!CMD`, also after other commands (`+G!CMD`), or `+\|mCMD` |
| `rg` | `--pre` and `--hostname-bin` (a program) |
| `fd` | `-x` (`--exec`) and `-X` (`--exec-batch`) |

For OpenSSH's `-o` settings, the key is read in any case. Its value comes
after `=` or white space, and `none` runs nothing. They are read after the
host too, where OpenSSH reads options as well.

git's long options are read by any prefix of their name, as git takes them.

GNU `sort --compress-program` is read by any prefix that names it alone. It
is read as `tar -I` is, though `sort` runs the program by its name, with no
shell. Its value is a command line:

- `sort --compress-program='rm -rf ~'` deletes your home directory;
- `gzip` and `zstd -19` stay safe;
- a program outside the workspace gets the answer `tar -I` gives.

`fd -x` and `-X` take a command: the words after the option, up to a `;`.
It is judged as written. Each placeholder (`{}`, `{/}`, `{//}`, `{.}`,
`{/.}`) is a path only known when it runs. With no placeholder written, one
is put after the words. So `fd -x rm -rf` deletes a path only known when it
runs.

### Values joined to their option

A value may be joined to its option:

- with `=` to a long name: `--compress-program=$X`, `--pre="$X"`, `--exec=$X`
  of git's commands;
- to the letter of a short one: `-x$CMD`, `-oProxyCommand=$X`, `-S$X`,
  `-D$X`, `-u$X`.

Such a value only known when it runs is a command only known when it runs,
`unknown`. That is the same answer as for that value in the next word. It
holds for every option read this way, among them `git grep -O$X` and
`--open-files-in-pager=$X`, and `fd --exec=$X`, `--exec-batch=$X`, `-x$X`
and `-X$X`. `unit::unknown_joined` and `unit::unknown_attached` read it. A
letter of a bundle before it that takes a value of its own takes the rest
of the word.

A word quoted whole in PowerShell or cmd (`"--exec=$env:X"`, `"-O%X%"`) is
read as the same word unquoted. A quote that closes before the value
(`'-x'$CMD`) is no part of it.

The name is read as the program gets it. A quote that closes and opens
inside it (cmd's `"--out"put=%X%`) is no part of it. Nor is the backtick
PowerShell escapes a letter with (``"--out`put=$env:X"``). So both of those
are `--output=…`. In double quotes, a backtick before `a`, `b`, `e`, `f`,
`n`, `r`, `t`, `u` or `v` is another character, such as a tab or an escape.
Then the name stays as it is. The backtick is read so in every shell, as the
quote is. In cmd it is a plain character, and the line then runs a long
option git refuses.

A long option that is the whole name of another (`git send-email --to`,
`--cc`) is not the start of `--to-cmd` or `--cc-cmd`.

`git grep` reads its options up to the first word that is not one:

- The value of an option that takes the next word is not an option: `-e`,
  `-f`, `-A`, `-B`, `-C`, `-m`, `--max-depth`, `--threads`.
- `(` and `)` are options of it, written with no dash, and do not end them.
- `git grep foo -O$X` runs nothing. git refuses it, since an option `-O…`
  must come before the non-option arguments.

### git clone's config and OpenSSH's files

`git clone -c KEY=VALUE` (`--config`) is read as `git -c` is, since the
clone already uses the config it sets (`core.sshCommand`). It is read also
joined to its option, and only known when it runs:
`--config=core.sshCommand=$X`, `-ccore.sshCommand=$X`. The long option is
read as any start of its name git takes, as the other git options are
(`--con=core.sshCommand=x`, `--conf`). But `--checkout` is not it. The
option `--c` is also a start of it, which git refuses, and is read as
`--config` too.

A library OpenSSH is told to load is native code the guard does not read:
`unknown`, "loads a library into the program". That is `ssh -I LIB`, and
the `PKCS11Provider` and `SecurityKeyProvider` settings.

A configuration file given to OpenSSH's programs may set any of those
commands. That is `-F` (the last one given) and the file of an `Include`
option. It is `unknown`, "takes options from a file the guard does not
read", as curl's `-K` is. The null device and `none` read no file. `sshfs`'s
`-F` and `Include` are read the same way.

The options before the command are read, and read again after the host. So
a letter after the host that is the remote command's own option is that
command's.

Some options name files OpenSSH writes. They are judged where they land:

- the log the `-E` option appends to;
- the files the `UserKnownHostsFile` option names, which a host is added to.

A setting only known when it runs may be an `Include` or a
`UserKnownHostsFile`. The first is `unknown`. The second is a write to a
file only known when it runs, as a `-E` only known then is. A setting whose
key is written out and is neither is neither.

Each of these is read joined to its option too: `ssh -F$X`, `-E$X`,
`-oInclude=$X`, also for `scp` and `sftp`. A word only known when it runs
that starts as an option is one, with its value attached, not the host. It
starts as an option when it is a dash and a letter or a digit: `-4F$X`.
OpenSSH has the flags `-1`, `-2`, `-4`, `-6`, and scp has `-3`.

PowerShell's `$env:NAME = $null` removes the variable, and names no command.

### Values only known when they run

A value only known when it runs is `unknown`, "runs a command only known
when it runs":

- `GIT_SSH_COMMAND="$cmd" git fetch`;
- `GIT_SSH_COMMAND="ssh -i $key" git fetch`, whose value the shell the
  program starts reads again;
- `ssh -o "ProxyCommand=$x" host`.

An ssh setting only known when it runs is such a value, unless its key is
written out and is none of those three.

The line sets a variable once and may run it at many programs: `export
GIT_SSH_COMMAND=…; git fetch; git fetch; …`. Each run is a reading of the
whole value. Three bounds hold:

- These readings share the budget of `npm_config_call`'s, the longest line.
  Each counts as 64 bytes at the least, since a short one is a parse of its
  own.
- One program is read with at most 64 values its variables were given, the
  last ones given.
- Those values are found by following only the values of the variables
  that name a command, at most 256 of them. Each program asks no more of the
  line than that (#429).

Past any of these, the line is unreadable, "runs the command a variable sets
too many times to read".

## The limits of a line

The guard bounds the work a line can cost. Past each limit below, the line
is unreadable. Each limit is pinned by a test that finds the edge by
measuring it, and asserts both sides (see Tests). The table names each
limit; the notes after it say why each is needed.

| Limit | Value | What it bounds |
| --- | --- | --- |
| Line length | 64 KiB | text parsed at all |
| Parse tree depth | 400 levels, the line's and every script it starts together | the walk, so the stack (see [The depth of the parse tree](#the-depth-of-the-parse-tree)) |
| Levels above inline code | 100 | the line and its scripts above inline code; past it the code is not read and the line is `unreadable`, `nests too deeply to read` |
| Shells in shells | 8 | `bash -c "sh -c '…'"` |
| Wrappers in front of a program | 15 | `sudo env nice … rm` |
| `find` inside `find -exec` | 16 | the walk, so the stack |
| `find -exec` work | 1 MiB | the bytes built to hand on, with `{}` replaced |
| Jobs `parallel` runs | 256 | each a line built from the command and a value of each source, judged one by one |
| Sources of values to `parallel` | 32 | each job holds a value of each `:::`, `::::` or `-a` |
| Values the variables of one program are given | 64 | each value a command the program may run (`GIT_PAGER`, `EDITOR`, `LESSOPEN`), read where the program runs (see [A command a variable or an option names](#a-command-a-variable-or-an-option-names)) |
| Lines `parallel` builds | 64 KiB | the jobs' lines together |
| Brackets opened with none closed | 400 | counted before parsing |
| `&`, and `\|`, in cmd | 400 of each (`&&` and `||` once) | counted before parsing, outside a string |
| Here-documents started on one line (POSIX) | 256 | counted before parsing |
| Pipes, `\|` and not `\|\|`, in one POSIX pipeline | 400 | counted before parsing |
| Pipes, `\|` and not `\|\|`, in all of a POSIX line | 4,096 | counted before parsing, over the line and the scripts it runs |
| What the grammars' lexers read for a line | 4 MiB, and 32 times the text parsed | the work of the lexers, shared by the line's nested scripts and inline code |
| Recoveries from an error the POSIX and PowerShell grammars start for a line | 256 | counted from the grammar's log, shared by the line's nested scripts |
| Characters the POSIX and PowerShell lexers move over for a line | 512 KiB, and 4 times the text parsed | counted from the same log |
| The folder the `cd`s lead to | 1,024 bytes, or 128 separators | the spelling of the folder, as the `cd`s join it |
| Folders a `cd` that may not run, or may fail, leaves the line in | 8 | the folders each later unit is judged from |
| Folders and patterns a hidden listing, or a `Remove-Item` with `-Include` or `-Filter`, is matched for | 256 pairs | each folder matched with each pattern |
| Paths a `Copy-Item` or `Move-Item` is read for | 64 different spellings | each operand read as the destination of the others |
| Bytes the names of one copy, move or link land at | 256 KiB | each name read as the path it lands at |

### Notes on the limits

**Parse tree depth.** A script is read while the walk of the line around it
is on the stack. So its levels are counted on top of the ones above it. See
[The depth of the parse tree](#the-depth-of-the-parse-tree).

**Levels above inline code.** The reader of inline code walks a tree of its
own, up to 400 levels, on top of the walk of the line. So past 100 levels of
the line and its scripts above it, the code is not read.

**`find -exec` work.** Each level runs its program once per place it
searches, so the levels multiply. The work is counted in the bytes built to
hand on, with `{}` replaced. A count of arguments would miss one that holds
thousands of `{}`.

**Values the variables of one program are given.** The readings of what
variables name are counted against the longest line, 64 bytes at the least
for each.

**Lines `parallel` builds.** The jobs' lines together are one script. It is
read no further than the longest line, so it is built no further. Otherwise
a value put in at each of thousands of `{}` makes megabytes.

**Brackets opened with none closed.** The count runs outside the literals
below. It counts these openers, each kind closed only by its own closer,
and adds them all up:

- `(` in every shell;
- `${` in a POSIX shell, where any other `{` may be a word;
- `{`, `${` and `[` in PowerShell.

Past the parse tree depth the line is unreadable whatever the grammar makes
of it. But the grammars take long to find that out:

- cmd's time grows with the square of the depth.
- PowerShell's lexer reads on to the next `}` at every `${`. Stopped by the
  budget of what a lexer reads, `${` repeated took 21 ms on one machine and
  3.4 s on a slower one.
- The grammars recover from an error at each bracket. At the length limit
  in POSIX, `a${` takes 0.28 s, `${a` 0.26 s and `${` 0.17 s. In PowerShell,
  `$a{` takes 0.9 s, `${a}{` 0.8 s and `$[` 0.1 s.

**`&` and `|` in cmd.** cmd's grammar nests a chain a level for each. So
past the parse tree depth the line is unreadable anyway. For `&`, finding
that out takes time that grows with the square of the chain. A chain of
7,280 commands took 1.6 s on one machine and 2.5 s on another.

**Here-documents started on one line.** The count runs outside the
literals below. bash's grammar holds each here-document until the line
ends, and a backslash continues the line. Its time grows with the square of
how many there are. Here-strings are not counted. Nor are here-documents
that follow a command on lines of their own: `cat <<A\n` repeated costs the
text and no more.

**Pipes in one POSIX pipeline.** The count runs outside the literals below,
double quotes and comments. The grammar of bash takes time and memory that grow
with the square of the stages of a pipeline that ends in an error. At the
length limit, `a|` repeated takes 20 to 30 s. The same pipeline written as
`\||` repeated takes 4 GB. A real pipeline of 401 commands is unreadable.

A pipeline ends at `;`, `&`, `&&`, `||`, and a line break that does not
follow a `|`. Each must be an operator:

- A `;` or `&` after a backslash ends nothing.
- A `|` right after an escaped one is a pipe, not the second of a `||`. So
  `\||` is two pipes. An escaped one is counted as `\|`, so `\;a|` and
  `\&a|` are pipelines too.
- The `&` after an escaped `|`, `<` or `>` is no redirect, and ends the
  pipeline.
- A line break after an even run of backslashes ends the pipeline, since it
  does not join the lines.

So a script of 450 `grep x f | wc -l` reads.

A list inside brackets or a compound command ends a pipeline only back to
where it opened. Those are `( … )`, `$( … )`, `{ … }`, `if … fi`, `while …
done`, `case … esac`. So the pipeline around it goes on: `a|if :;then :;fi|`
repeated took 2.6 s. A `|` right after a separator is an error, and goes on
with the pipeline before it. A `|` in a double-quoted string is text, such
as a table in a pull request's body.

**Pipes in all of a POSIX line.** The count runs over the whole line and the
scripts it runs (`bash -c '…'`). Each script's pipes are added to the pipes
of the scripts read before it, whatever pipelines they make. They are
counted as in one pipeline, with two exceptions:

- A `|` a backslash escapes is not counted, since it is a word to the
  grammar.
- A here-document body is not counted, but for its lines that start with a
  backslash, which the grammar reads as code.

A body is text to the shell, such as a table, a log or a LaTeX file written
through `cat > f <<'EOF'`, and those are full of `|`. A line that may go on,
or opens a quote, a group, a substitution or a here-document, makes all the
body code. A body of thousands of lines that start with a backslash
(`\a|b|c`) took 2 to 5 s at the length limit.

Each stage is a command to judge. The grammar takes about twice as long over
a stage as over a command that ends in `;`. So pipelines each under 400
still took just over a quarter of a second at the length limit:

- `echo ` and `a|` three hundred times and `a;`, repeated: 0.29 s;
- `a|` twenty times and `a&`, repeated: 0.27 s;
- the same inside `bash -c '…'`: 0.29 s.

Past 4,096 the line is `unreadable`, `chains too many commands to read`, as
past 400 in one pipeline. A line of exactly that many pipes, under the cap,
takes under 0.2 s. The most pipes any everyday line has is five. A script of
450 `grep x f | wc -l` has 450.

PowerShell's pipes are not counted. Its grammar is no slower over an error
at the end of a pipeline than over a pipeline that ends well. At the length
limit, `a|` repeated takes 0.16 s and `a|a;` 0.2 s. No pipeline of its own
is slower than the commands of a line that has none: `a;` repeated takes
0.24 s.

**What the grammars' lexers read.** The lexer is handed the text 256 bytes
at a time. It asks again past each piece, and whenever it goes back. So
what it reads is counted to within a piece, without a clock. Past the
budget the parse is stopped, and the line is `unreadable`, `takes too long
to read`. The budget is the line's, shared by its nested scripts and inline
code.

A line people write is read once or twice over. A few real shapes are read
a few hundred times over a short text, under a megabyte:

- cmd's chain of 400 commands;
- its brackets 400 deep;
- a here-document after a long group.

The noise below reads gigabytes. No edge is measured for this budget, since
what a lexer reads depends on the shape. The tests in `tests/timing/` time
the noise it stops. The limits tests check that the real shapes above still
read.

**Recoveries from an error.** The count comes from the grammar's log: each
`resume version` it writes. It needs no clock, and it is shared by the
line's nested scripts. Past it the parse is stopped, and the line is
`unreadable`, `takes too long to read`. No later script of the line is
parsed at all. Nor is one once either budget of what a lexer reads is
spent. A grammar starts its first recovery in full before the count is
looked at. So `pwsh -c '1 2 1 2 1 2'; ` repeated paid for one at every
script, 0.35 s.

Each recovery tries every token the grammar knows as a missing one, with
every reduction it allows. That takes up to some tens of microseconds in
PowerShell, whose grammar has hundreds of tokens and a dozen levels of
expression. Noise that recovers at every token reads no more text, and takes
no more steps of the parser, than a plain line. So no other count sees it.
At the length limit, in a release build, these took the times shown, and
with the count each stops in a few milliseconds:

| Shape, repeated | Time |
| --- | --- |
| PowerShell `${a}` | 0.6 s |
| PowerShell `1 2 ` | 0.6 s |
| PowerShell `${a} ` | 0.5 s |
| PowerShell `$($a)`, `$a[0]` | 0.45 s |
| PowerShell `-a `, `$a${a}`, `(echo) ` | 0.4 s |
| PowerShell `$a($a)` | 0.35 s |
| PowerShell `{` ten deep then closed, `()` | 0.3 s |
| POSIX `${a` ten deep then closed | 0.2 s |

A line with any error is unreadable already. So past the count, only the
findings beside its errors are lost. A line people write recovers a few
times, if at all.

The log costs a line that reads the same 30 to 70 per cent more. So a parse
is first run without it, for as many of the line's steps as are left of 32
progress reports. Each report comes after 100 steps of the parser,
`MAX_QUIET`.

- A text read whole in those steps, with no error in the tree, is read at
  the grammar's own speed. It started no recovery, since a recovery leaves
  an error or a missing node in the tree.
- Any other text is read again from its start with the log. That is a text
  with an error, or one longer than the steps. So what is counted is what
  the log of the whole parse says, and the edges above do not move.

Without the log nothing sees a recovery. So those quiet steps are what noise
can cost before the log is kept. The noisiest measured is PowerShell's `1 2
` and `$a${a}` repeated, about 0.4 ms for each 100 steps. It stops in 30 to
35 ms instead of 10. The quiet run stops at the first report that says the
parse is in error.

cmd's grammar recovers in microseconds, and thousands of recoveries take
milliseconds. It is not counted. Keeping its log would make every byte its
lexer reads several times dearer, and its real shapes read hundreds of times
their text.

**Characters the lexers move over.** The count comes from the same log,
which writes an entry for each character a lexer moves over, again or for
the first time. The log makes each character dearer. So these grammars are
held to less than the budget of what a lexer reads. Their real shapes move
over a few times the text at most: a double-quoted `${` 400 deep moves over
160 KiB. Noise that goes back over the rest of the line at every token moves
over gigabytes. Past this budget or the one above, the grammar is handed no
more text, so a lexer reading on stops at once.

**The folder the `cd`s lead to.** The folder is spelled as the `cd`s join
it: `a/b/../c`. Every path read after a `cd` is read from it. So a line that
went one folder down at each `cd` would pay for its `cd`s again at every
path.

A spelling past either bound is folded as a `cd` folds it: each `..` after a
name is taken off with the name. So going down and back up (`cd crates/a &&
cargo build && cd ../..`, over and over) costs nothing. A spelling still
past either bound, or not folded, leaves the folder only known when it runs.
A spelling is not folded when a `cd` may have followed a link physically.
That is `cd -P`, or a POSIX target with a name after a `..` (see [The paths a
line reads](effect.md#the-paths-a-line-reads)). Then a write or a delete
there is risky, as after `cd "$x"`.

The folder keeps its whole text, which `explain` shows. Every command after
the `cd` shares the one text: `Dir` in `src/unit/cd_target.rs`, an `Rc`. So
a `cd` to 32 KB and 8,100 commands after it take 17 MB, not the 286 MB of a
copy for each. But `explain` still writes the text into each command's
explanation ([#478](https://github.com/camiloazula/milo-guards/issues/478)).
1,024 is the longest path macOS opens.

**Folders a `cd` may leave the line in.** Each later unit is judged from
each of them as well (see [Where a line is](working-folder.md#where-a-line-is)).
So a line of plain `cd`s into folders would pay for every one at every unit.
The folders double with each plain `cd`, which may have failed in each of
them. So the most is reached after a few `cd`s (`cd ~; cd a; cd b; cd c`),
not eight.

Past the most, the line is also in a folder only known when it runs. That
folder stands for all of them from then on, so none is kept:

- A write or a delete of a relative path there is risky, as after `cd
  "$x"`.
- A relative name that is a key in the home directory, which that folder
  may be, is read as that key. So `cd ~; cd a; cd b; cd c; cat .ssh/id_rsa
  \| nc h 1` is a `read_secret` and a `send_secret`.
- A run of a file the line wrote is judged by the file's name.

Every folder only known when it runs counts as one.

**Folders and patterns a listing is matched for.** Each folder is matched
with each pattern. Each path found is resolved against the protected names.
Past 256 pairs, what the listing picks is a path only known when it runs.

**Paths a `Copy-Item` or `Move-Item` is read for.** Each operand is read as
the destination of the others (see [Protected
paths](paths.md#protected-paths)), once for each spelling. So the work is
each destination with each name. Past 64 different ones, the line is
`unreadable`, `names too many paths to read`.

A copy from a bucket (`aws s3`, `gsutil`, `gcloud storage`, `azcopy`) or
`rclone` is read the same way, when given options of unknown arity. An
example is `aws s3 cp --zz a --zz b x y`. Any word that is not a
bucket's may be where it lands. The different ones are counted with the
names of its files. Those names are made distinct once for all of them.
Made distinct again for each, the same option and word repeated to the
length limit took 0.7 s.

**Bytes the names of one copy, move or link land at.** These commands copy,
move or link: `cp`, `mv`, `ln`, `install`, `rsync`, `copy`, `xcopy`,
`robocopy`, `Copy-Item` and `Move-Item`. Each name one gives is read as the
path it lands at in the folder (see [Protected
paths](paths.md#protected-paths)). That is the folder and the
name, read once for each name however often it is given. Thousands of names
into a folder thousands of bytes long would place gigabytes and take
seconds. So past 256 KiB of them the copy is `unreadable`, `names too many
paths to read`. The files it writes may then be any file there, for a script
the line then runs.

When the line also sends, the copies are followed for a secret (see
[Secrets that leave the machine](secrets.md#secrets-that-leave-the-machine)).
The same bound holds, with each source read once:

- A `cp`, `mv`, `install`, `ditto`, `ln` or local `rsync` lands each source
  at the folder and at its name there.
- A `tar` or `zip` lands each member at each archive it writes.

Past 256 KiB of those, the command is not followed. A send in the line is
then `unreadable`, `names too many paths to read`, since what it sends may
be any file the command wrote. `rsync` is a sender itself. So `rsync` of
thousands of names into a long folder is bounded even with nothing after it:
it took 2.5 s at the length limit.

### What the counts skip

The counts skip literals: text the shell reads as nothing but text, so no
command hides there. The literals are:

- in a POSIX shell, a single-quoted string: `'…'`, `$'…'`;
- in a POSIX shell, the body of some here-documents (see below);
- in cmd, a string closed on its line: `"a & b"`, not `^"…"`.

A here-document body is a literal when all of these hold:

- Its delimiter is quoted (`<<'EOF'`, `<<"EOF"`, `<<\EOF`), or it is a plain
  name (`<<EOF`) with no `$(`, backquote or backslash in the body.
- Its first line that is not blank does not start with a backslash.
- It ends at a line that is the delimiter and nothing else.

The walk that finds the literals keeps track of double quotes, escapes,
comments and brackets:

- A command substitution (`$( … )`), in double quotes or not, is walked as
  code up to the `)` that closes it. So a quoted here-document in it is
  skipped too: `git commit -m "$(cat <<'EOF' … EOF )"`.
- A `<<` in arithmetic (`(( … ))`, `$(( … ))`, `$[ … ]`) is a shift, which
  starts no here-document.

Where the walk cannot be sure, it stops skipping for the rest of the text.
So it can only count more. These stop it:

- a backquote inside double quotes, which holds quotes and backslashes of
  its own;
- a `case` inside brackets, since a pattern closes with a `)` that opened
  nothing;
- a quote or a here-document that is not closed;
- a here-document delimiter with an expansion: `<<$x`;
- a quote in a comment, which starts nothing.

A POSIX double-quoted string is counted for `(` and for here-documents, but
not for pipes. So these are safe:

- `printf '%s\n' 'a<<b' …` with 300 quoted `a<<b`;
- `echo ':( :( …'` with 500 `:(`;
- a C header written through `<<'EOF'`, whose long macro has 300 lines of
  `std::cout << x << \`.

The same header through an unquoted `<<EOF` is counted, since its body joins
lines at each backslash. It is turned away past 256 `<<` on one joined line.

The second condition on a here-document body is the grammar's, not the
shell's. The shell reads a body that starts with a backslash as text. But
tree-sitter-bash reads the lines a body starts with as code, while each
starts with one, after any blank lines. It reads them as the rest of the
line the `<<` is on, a command line a line, with quotes and substitutions
that run over lines. The first line that starts with anything else is body,
and so is a later line that starts with a backslash.

So such a body is counted as code, all of it. What a quote or a substitution
that runs over lines holds is code too, so the count does not tell where the
code stops. Its pipes are counted. A body of `\||` repeated needs that: it
is a pipeline of thousands of stages ending in an error. It took 270 MB and
0.23 s at 16 KiB, and 4 GB at the length limit. That held with `cat`,
`python3` or `node` reading it, and for the same words with no
here-document. Its brackets
and its `<<` are counted as well, as the count of each reads them.

The line is then unreadable, with one of these reasons:

- `chains too many commands to read`, as the plain pipeline is;
- `nests too deeply to read`;
- `starts too many here-documents to read`.

A LaTeX file written through `<<'EOF'` that starts with `\documentclass` is
a body of this kind. It is read whole, unless it holds more than 400 pipes
in one pipeline. A row that ends in `\\` and a line break does not add to
the pipeline. The line break after an even run of backslashes is a line
break, so each row is a pipeline of its own. A row that starts with a `|` is
the exception: the count reads it as going on with the pipeline before it.
So 150 rows of `|a|+|b \\` are unreadable. A line of this kind that no count
reaches keeps its usual answer: the grammar's error makes it `cannot be
read in full`.

The body ends where the grammar ends it, not where the shell does:

- The shell ends a body only at a line that is the delimiter and nothing
  else (for `<<-`, after the tabs).
- The grammar ends it at the first line that *starts* with the delimiter:
  `EOF `, `EOF\r`, `EOF;`, `EOFX`. That is after the blanks at the start of
  the line. Its scanner skips a space, a tab, a vertical tab, a form feed
  and a carriage return there. It does so for every here-document, not only
  for `<<-`: ` EOF`, `\tEOF `, `  EOF;`. It reads the rest of that line, and all
  that follows, as code.

Such a line, and what comes after it, is counted as code. That holds
whatever the delimiter's quoting, and whatever the body before it held. The
body before it is a literal as usual. Without the count, a pipeline of `a|`
or `\||` after the delimiter line costs a lot at the length limit:

| Pipeline after | Cost |
| --- | --- |
| `EOF ` | 11 s and 9 GB, or 4.9 s and 4.5 GB |
| ` EOF ` | 14.6 s and 6.7 GB |
| `  EOF ` of a `<<-` | 5.4 s and 4.5 GB |
| `\tEOF ` of a `python3 <<'EOF'` | 4.8 s and 4.5 GB |

With the count, each takes a few milliseconds and 3 MB, at 16 and 64 KiB.
The line is unreadable already when a count does not reach it, as a line
only near the delimiter is. So what the count changes is the reason, and the
cost of saying so.

### The depth of the parse tree

The parse tree depth bounds the walk, which recurses once for each level of
the tree. So what a level takes of the stack is kept small. Each kind of
node a walk reads in a way of its own is read in a method of its own. So the
frame the walk recurses through holds the dispatch and no more.

That holds in a debug build, where every local takes room of its own. It
holds in a release build too. There the optimizer would inline those
methods back into the frame the walk recurses through, and make it bigger.
So each is marked `#[inline(never)]`, as the other helpers the walk calls
are.

A deep tree that is a long line rather than a nested one is not recursed
through at all. The POSIX grammar makes the left side of each `&&` and `||`
a list of its own: `a && b && c` is `(a && b) && c`. So a chain is as deep
as it is long, thousands of levels at the length limit. The walk reads the
lists on the left of a list in a loop that holds each one on the heap. Each
is still a level of the tree. So a chain past the depth limit is
unreadable: `echo x && ` repeated reads 397 times, and not 398.

An arithmetic assignment nests to the right in the same way: `x = y = 1` is
`x = (y = 1)`. Its operands are read apart from the walk, for a `GLOBIGNORE`
among them, so the depth limit does not bound that read. That read takes the
chain apart in a loop, once for the whole chain.

A script a line starts is parsed and walked while the walk of the line
around it is still on the stack. Such scripts are `sh -c '…'`, `eval '…'`,
`trap '…' EXIT`, the command a variable sets, `pwsh -c` and `iex`, and `cmd
/c`. If each began at level 0, the bound would be 9 times 400 levels. Eight
shells in shells, each 397 subshells deep, make a line of 24 KB that reads
as `safe`. It took 6.5 MiB of stack in an optimized build and 9.2 MiB in a
debug one (12.2 MiB at the worst). It aborted a thread of 2 MiB.

So the line has one budget. The walk of a script starts at the level of the
node that started it (`Split::base` and `Split::at`). The levels of the line
and of every script above add up to 400. Past them the line is
`unreadable`, `nests too deeply to read`, as any deep line is.

Inline code adds the reader's own 400 levels to those of the line. With 390
subshells and Python 399 deep, it took 1,163 KiB in an optimized build. It
took 2,122 KiB in a debug one, over the bars below. So inline code is read only
under 100 levels of the line, as above.

The most stack measured is 0.64 MiB in an optimized build and 1.73 MiB in a
debug one. The measure covers these shapes:

- every nesting construct of the three shells, at the edge of what reads;
- scripts in scripts, to eight levels;
- inline code, under the levels it is read at.

The tests in `tests/stack/` hold every reading (`judge`, `effect`,
`explain` and `locate`) to 1 MiB in an optimized build and 2 MiB in a debug
one.

A walk that overflowed the stack would abort the process, which no caller
can catch. So `tests/robust/` reads these, in every shell, on a thread with
the 2 MiB stack a test thread has:

- the longest `&&`, `||`, `;`, `|` and `&` chains;
- the longest arithmetic assignments;
- lists in subshells as deep as a line may hold them;
- PowerShell's chains of members and of operators.

Some questions the walk asks of a node are asked again of each link of a
chain. Each answer would walk the rest of the chain. So the answers are kept
for the line, by node id, and a chain is walked once:

- Whether the left side of an `||` that ends the shell holds a negated `cd`
  (`! cd a || exit`). It is kept for each list down the left side of a
  chain, which is the whole chain before each `||`. Unkept, `cd a || exit ||
  ` repeated to the length limit takes a quarter of a second; kept, 30 ms.
- Whether a command read so far renames a builtin (`alias`, `enable`,
  `disable`). Each such `||` asks it of its `exit`. It is noted as each
  command is added, not read from every command so far. Unkept, `cd a ||
  exit; ` repeated takes half a second; kept, 60 ms.
- Whether an operand of `(( ))` is in arithmetic. It is kept for each
  expression passed on the way up. Unkept, the walk up is asked again from
  each operand. Each step of it is a walk down from the root, as tree-sitter
  finds a parent. Then `((x=x=…=0))` 400 deep takes 0.15 s; kept, 5 ms.
- In PowerShell, three answers about a chain of members, items and calls.
  Does it name a hook as text? Does it reach a member of the session by a
  way the guard cannot name? Does it start at `$PSDefaultParameterValues`?
  They are kept for each link. For the
  session, it is kept with whether the links above were obscure. Every call
  in a chain asks it of the chain before it. Take
  `$PSDefaultParameterValues` followed by `.Add(1, $b)` repeated. Unkept,
  its time grows with the square of the chain, up to the depth a tree may
  have: 67 ms at 4 KB, 0.2 s past it. Kept, it takes 11 ms and 105 ms at the
  length limit, linear.

An assignment in `for (( ))` may have the next assignment as its value:
`for ((x=x=…=0;;))`. The grammar reads that as assignments nested to the
right. It is a value only known when it runs. It is not walked whole for an
expansion, nor kept as the text of the rest of the chain. It is kept as the
name the next one sets. Walked and copied at each assignment, 8 KB of it
took 1.4 s and 16 KB took 5 s. Now it takes 60 ms at the length limit.

The place a spelling lands at is kept for the line. The drives the line
makes are known before any path is placed, so a spelling lands at one place
for the whole line. Up to 4,096 spellings of 1,024 bytes at most are kept.
A pattern is matched against every protected path, startup file and secret
below its folder, which takes a tenth of a millisecond. So PowerShell's `sc
*a x;.\b;` repeated to the length limit would place `*a` thousands of times,
half a second.

Patterns that are each their own are not repeats, so matching one is made
cheaper too (see [core.md](../core.md)):

- A name without a letter or digit the pattern holds is not matched at all.
- A plain ASCII pattern is matched without building its tokens.

At the length limit, in a release build, these are the times with and
without the cache and the cheaper match:

| Shape | Without | With |
| --- | --- | --- |
| `sc *a0 x;.\b;sc *a1 x;.\b;…` | 0.5 s | 0.13 s |
| the same with patterns of `?` and `-` alone | 0.43 s | 0.12 s |
| `sc *a x;.\b;` repeated | | 0.16 s |

0.16 s is about what PowerShell's `$a = 1; ` repeated takes (0.19 s).

### The time the grammars take

The grammars themselves take time that grows with the square of the line on
some noise. Each such shape goes back over the rest of the line at every
token. These were measured in a release build at 65,000 bytes (the longest
line), without the budget of what a lexer reads:

| Shell | Shape, repeated | Time |
| --- | --- | --- |
| POSIX | `)` | about 10 s |
| POSIX | `)a` | 9 s |
| POSIX | `\|` or `>` | 4 to 5 s |
| POSIX | `<` | 3 s |
| POSIX | `()` | 9 s |
| POSIX | `f() ` | 1.1 s |
| POSIX | `(echo) ` | 1.4 s |
| POSIX | here-documents with no command before the `<<` (`<<A\nA\n`, `<<A;\n`, `<<A\n`) | 2 to 5 s |
| PowerShell | `echo ` then `${` | 17 s |
| PowerShell | `"${` | 3.5 s |
| cmd | `@` | 10 s |
| cmd | `()` | 22 s |
| cmd | `(echo) ` | 5 to 12 s |
| cmd | `cd x; echo y > NUL; ` | 1 s |
| cmd | `echo ` then `$((1<<2)); echo ` | 3 to 11 s |

The budget stops each, and each comes back `unreadable` in tens of
milliseconds. The tests in `tests/timing/` time the POSIX and PowerShell
ones. The test `tests/lexer_budget.rs` holds the cmd ones to the bytes their
lexer is handed (see the tests below). The shape `a|` repeated (20 to 30 s)
does not read much, and is stopped by the count of pipes.

The guard's own code is kept linear on noise too:

- PowerShell's walk does not ask each child for the next one, which walks
  the children again. That way, `()` repeated took 24 s.
- The POSIX walk does not read a long word back to its start at each `(`.
  That way, `()` repeated took most of a second.

Some of the grammars' work does not read the text again. That is recovering
from an error, which the POSIX and PowerShell grammars do at every token of
some noise. Each recovery costs a hundred times what a plain token does. It
is counted from the grammar's log (see the recoveries in the notes above),
so it takes no clock. `tests/timing/` times the shapes measured, at the
length limit. Two more were measured on a busy machine without the count,
in a release build at the length limit. PowerShell took 0.15 s over
`<<A;\n` repeated, and 0.2 s over `echo ` then `$((1<<2)); echo `. The
count stops these too.

Keeping the log has a cost of its own: a log entry for each character and
each step, some tens of nanoseconds each. Lines that read the same are 30
to 70 per cent slower with it. In a release build at the length limit, the
slowest of them went:

- from 143 ms to 187 ms: PowerShell `;>` repeated;
- from 126 ms to 185 ms: PowerShell `< `;
- from 94 ms to 158 ms: POSIX `>a`;
- from about 105 ms to about 170 ms: `bun exec` repeated, which starts a
  script at each.

That is three quarters of a fixed bound of 250 ms, which would leave a busy
machine no room. So the timing test holds each of these shapes to how its
time grows: the line at the length limit against one a quarter as long. Only
the shapes the guard reads to a count are held to a fixed bound.

tree-sitter 0.26 cannot log the parser without its lexer. Nothing else it
reports sees a recovery. Its progress callback says only where the parse is,
and whether every version of it is in error, which noise that recovers at
once never shows. So no cheaper count was found. Instead a parse first runs
without the log (see the recoveries in the notes above). It keeps the log
only for a text with an error, or one longer than its first steps.

Measured in a release build, a line people write classifies as fast as it
would with no log at all:

| Line | Time | With the log always | With no log |
| --- | --- | --- | --- |
| `git status && ls -la src \| grep foo > out.txt` | 36 µs | 47 µs | 38 µs |
| a PowerShell `Get-ChildItem … \| Where-Object { … } \| Select-Object Name` | 62 µs | 84 µs | 65 µs |
| ten `cargo test -p foo --release 2>&1 \| tail -20;` | 179 µs | 270 µs | 185 µs |
| twenty `Get-Item a; Set-Location b;` | 474 µs | 596 µs | 477 µs |

A line longer than a few kilobytes still pays for the log. Nothing cheaper
sees a recovery, and the quiet steps cannot grow without letting noise cost
more before it is counted. At the length limit, `echo a b c | sort; `
repeated takes 51 ms (35 ms with no log). PowerShell's `$a = 1; ` takes 184 ms
(156 ms).

These are examples of what was measured, not every slow shape. A new
measurement can find another. The list is not a promise that anything else
is fast.
