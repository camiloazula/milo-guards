# Containers, clusters, infrastructure and the cloud

Part of [the shell guard's design](../shell.md).

Contents:

- [Containers](#containers)
- [Mounts](#mounts)
- [Builds, host access and copies](#builds-host-access-and-copies)
- [Clusters](#clusters)
- [Infrastructure](#infrastructure)
- [Cloud](#cloud)
- [The clouds' PowerShell modules](#the-clouds-powershell-modules)
- [Verbs that destroy under another name](#verbs-that-destroy-under-another-name)
- [Words only known when they run, and what is not read](#words-only-known-when-they-run-and-what-is-not-read)

`destroy_resources` is for what a delete verb removes that is not a path:
containers and their volumes, cluster objects, an infrastructure stack, a
hosted repository or site, and what a cloud CLI or an object store deletes.
`docker volume rm pgdata` names no file the guard looks at. The rule reads the
program, its global options, its command and sub-command like the git rules do,
and the few options that change what a command does. Listing, describing,
creating and building are safe (`kubectl get`, `terraform plan`, `aws s3 ls`,
`docker build`).

One rule, one meaning: a local target (a `kind` or `minikube` cluster, a
container on the local daemon) is as risky as a remote one, since the line
cannot tell, and the reason says what it deletes, not where.

## Containers

**Containers** (`docker`, `podman`, `nerdctl`, `docker-compose`,
`podman-compose`, and the programs that take docker's commands under another
name: `podman-remote`, `finch` and `nerdctl.lima`). `system prune`, `container
prune`, `network prune`, `volume rm` and `volume prune`, `image prune -a`,
`stack rm`, `service rm`, `secret rm`, `config rm`, `node rm`, `swarm leave
--force` (or `-f`; not `--force=false`), `compose down -v` and `compose rm -v`,
and podman's `system reset`, `pod prune`, `machine rm`, `machine reset`, `kube
down` and `kube play --down` (or `play kube --down`, its older name) destroy;
so do `docker-machine rm` and `colima delete`, which delete a virtual machine
with its containers. compose's own `--dry-run`, on either side of its command,
runs nothing (`docker compose --dry-run down -v`); `--dry-run=false` and one
after `--` do not count. A `--filter` takes a value, so `docker system prune
--filter until=24h` names no target. `rm` is read by what it takes: one named
container is safe, forced or not (`docker rm -f web`); several forced at once,
a choice made when the line runs (`$(docker ps -aq)`, a pipe's input, a
variable that expands to several words, a wildcard the shell expands, what
`find -exec docker rm -f {} +` finds), podman's `rm -a` and `--filter`, and
`-v` (the container's volumes) are not. A wildcard (`docker rm -f *`, `web-?`)
is every name it matches in a POSIX shell and in PowerShell, which expands one
for a program on Linux and macOS; cmd hands it to the program as it is. The
guard reads an argument as the program gets it, its quotes gone, so a quoted
wildcard (`docker rm -f '*'`, `"web-*"`) counts as several too, though docker
is handed the pattern and expands nothing: the riskier reading. A `{}` of `find
-exec` stands for every name the search finds, so a container or image removed
through one is several at once. Which variables expand to several words depends
on the shell: in a POSIX shell an unquoted one, and a quoted one holding an
array (`"$@"`, `"${ids[@]}"`, one word per element) or the names of the
variables that start with a prefix (`"${!p@}"`, but not `"${!p*}"`), but not
`"$name"`, nor a quoted variable after a plain head (`app-"$ENV"` is one word,
`app-$ENV` may be several); in PowerShell any variable except `$env:` and a
splat (`@ids`), since an array handed to a program is one argument per element,
but not a quoted `"$ids"`; in cmd a `%IDS%` or `!IDS!`, quoted or not, which
is expanded as text before the program splits its command line. A POSIX word also splits when an unquoted `$` follows a
quoted head (`"$a"$b`) and when it holds an unquoted brace list or sequence
(`web{1,2}`, `{web,db}`, `web{1..3}`); a brace list in a word the parser has
already unquoted counts as bare. A command in a loop or a function body runs
again with other values, so any operand there that holds an expansion is every
item, whatever the variable is called and however it was set (`id="$c"`,
`name=$(…)`, `$1` after a `shift`, `%%i`): `for c in $(docker ps -aq); do
id="$c"; docker rm -f "$id"; done`, `docker ps -aq | while read -r l; do docker
rm -f "${l%% *}"; done`, `f() { docker rm -f "$1"; }`. Loops are `for`,
`select`, `while` and `until` and function bodies in a POSIX shell; `foreach`,
`for`, `while`, `do` and `function` and the block of `ForEach-Object` (`%`) and
`Where-Object` in PowerShell (`docker ps -aq | % { $c = $_; docker rm -f "$c"
}`); `for … do` in cmd (`for /f "delims=" %%i in ('docker ps -aq') do docker rm
-f "%%i"`, also behind `@` and in a `do (set id=%%i& …)` group). Outside a
loop, a quoted variable that a `for` or a `read` sets is still every item. So
`for c in web db; do docker rm -f "$c"; done` is risky too, as several forced
at once, while `id=web; docker rm -f "$id"` is one value and `docker rm -f
"$id"; for c in a b; do echo "$c"; done` is safe. So `docker rm -f "$name"` is
safe and `docker rm -f $ids` in PowerShell is not. Images are rebuilt or pulled
again, so `rmi` and `image rm` of the images they name, forced or not, and a
`image prune` without `-a` are safe, as are `network rm` and `builder prune`;
`rmi` and `image rm` are read like `rm` otherwise: several forced at once,
`-a`, and images chosen when the line runs (`docker rmi -f $(docker images
-aq)`) destroy. The global options of each program that take a value (`-H`,
`--context`, `-n`) are skipped to find the command.

## Mounts

A container that mounts a path of the machine (the volume and mount options
of `docker`, `podman` and `nerdctl`, for `run`, `create`, `container run` and
compose's `run`) runs a command on the files there that the line does not
show. A source beyond the workspace, one only known when it runs, and one the
folder the line is in does not hold is `unreadable`, "runs a command in a
container that mounts" the place, as bubblewrap's binds are. The folder the
line is in (as a variable, a command substitution or cmd's variable) is the
workspace, alone or with a path written out after it, unless the line sets
that variable, defines or aliases `pwd`, or the rest holds an expansion or a
step up: a POSIX shell's variables and commands are in the case they are
written in, PowerShell's and cmd's in any. A path in the workspace, a plainly
named folder in a temporary one, a named volume and a mount of the container's
own (an anonymous volume, a volume type, a memory file system) are not a mount
of the machine; the temporary folder itself and what other programs keep in it
(the sockets and folders of the display, terminal and agents, a name that
starts with a dot) are. The options are read as pflag reads them, up to the
image: a long option the guard does not know takes the next word, as does any
option that takes a value, whatever the word looks like, a value attached with
an equals sign is read as one given in the next word, and a word after the
image is the container's command's own. A word before the image that is only
known when it runs, and may be options, is a path only known when it runs. A
word that is one option with an expansion in quotes in it is not several: it
is read by the option's name and the value written with it, which is only
known when the line runs (and a `--mount` value attached to its option goes
through the same reading as one after a space), and the words after it are
read on, so a volume option after it is still a mount. A word that starts as
an option and is not read as one, where a letter of a cluster only known when
it runs may be a volume option, is a path only known when it runs. `--mount`
is read as docker reads it, as CSV with its names and type in any case, and a
volume told to bind a device mounts it. In PowerShell an unquoted comma list
is one word for a program, and so is a variable, a colon and more with no
space between them.

A `--mount` value only known when it runs is the workspace only when its one
source is the folder the line is in and no other field holds an expansion: any
field may add a source of its own, and docker takes the last, so an expansion
in the target or in a flag's value leaves the mount a path only known when it
runs, as does a second source. The shell's own quote around the whole value is
not a CSV quote. The value is read from the word as it is written, and the
shell takes a quote or an escape out before docker reads the CSV, so one in
the value (of the shell's, or cmd's caret) may spell a field of its own, a
second source: only one pair of double quotes around all of the source's own
value is left, and in PowerShell and cmd the backslash of its path, not at its
end. Any other leaves the mount a path only known when it runs. A source of a
bind that holds a quote (a Windows backslash and a quote is one) is a path
only known when it runs too.
The options that take no value are those of docker, podman, nerdctl and
compose that are flags (the run's cleanup and init flags, the TLS, proxy and
registry flags and the like), with the global ones their commands accept after
`run` (podman's, nerdctl's and docker's remote, debug, syslog, experimental and
TLS flags); any other takes the next word, so one missed would make a later
volume option its value.
`--use-api-socket` mounts the Docker socket, `--rootfs` makes the word where
the image stands the path of the container's root file system, a mount of it,
and what may take a value or not (the pull, systemd and unpack options,
compose's quiet build) is read both ways, a mount either finds being one.

The mounts of the commands that have no image to stop at are read wherever
they stand among the options: `build` (`docker`, `docker buildx`, `podman`,
`nerdctl`, and `buildah`'s `build` and `bud`), `pod create` and `service
update` (`--mount-add`), and a file a build is given as a secret (`--secret
id=k,src=PATH`) is a mount of that path. `service create`, and `buildah`'s
`from` and `run`, are read as `run` is, up to the image or the container.

## Builds, host access and copies

A build sends what it is given to the builder, a daemon that may be on another
machine (`DOCKER_HOST`), and runs the steps of its file there (`docker build`,
`docker buildx build` (also `buildx b`), `docker builder build` and `docker
image build`, also of `podman` and `nerdctl`, and `buildah`'s `build`, `bud`
and `build-using-dockerfile`). Its context, the word after the options, is
judged as a mount of that folder is, with the reason "builds an image from" and
the place (`your home directory`, `your SSH keys`, `the root of the disk`, `a
folder holding the workspace`, `a path outside the workspace`, `a path only
known when it runs`): a context in the workspace, a URL (`https://…`, `git@…`)
and `-` are not a mount of the machine, and the home directory, a folder that
holds keys (`docker build ~/.ssh`), a folder holding the workspace, the root of
the disk, any other path beyond the workspace and one only known when it runs
are `unreadable`. The folder the line is in, written as a variable or a
command substitution (`"$(pwd)"`, `$(pwd)`, `$PWD`, with a path written out
after it), is the workspace, as a mount's source is. `-f` (`--file`) names the
Dockerfile, sent as it is: one beyond the workspace is `unreadable`, "builds an
image with" the place "as its Dockerfile", as `docker run -v` of that file is.
`--ssh`, with any value or none (`--ssh="$X"` too), gives the build the keys or
the agent of the machine, and is `unreadable`, "gives a build your SSH keys".
The options are read wherever they stand: the long options that take a value
(`--tag`, `--build-arg`, `--platform`, `--iidfile`, `--output` and the rest of
the list in the code, of docker's, buildx's, podman's, buildah's and nerdctl's
builds) and the short ones (`-t`, `-f`, `-o`, `-v`, `-c` and `-m`) take the next
word or the rest of theirs, and any other option is a flag, so that one the
guard does not know can only make a value a context it judges, never hide the
context. A value that may be several words when it runs (`-t $T`) may be
options or the context, and is a path only known when it runs. A cluster that
holds `v` has the mounts' reading, its value being a volume's, not the
context. A word that starts as an option and is only known when it runs is
read as any option by the mounts, except `--ssh` and `--file` written so. A
secret given as a file (`--secret id=k,src=PATH`, `source=` too) is a mount of
it, as above, and so is one that says `type=file`, docker's own name for a file
secret (`--secret id=k,type=file,src=~/.ssh/id_rsa`; no `--mount` has that
type, so there it is none of the types read); `--secret id=k,env=X`,
`type=env` and a file of the workspace are not
([#422](https://github.com/camiloazula/milo-guards/issues/422)).
`--build-context NAME=PATH` (also `--build-context=NAME=PATH`, repeated, and
podman's, buildah's and nerdctl's) sends a second folder, which the Dockerfile
reads with `COPY --from=NAME`, and its path is judged as the context is, with
the same reason: `--build-context keys=~/.ssh` "builds an image from your SSH
keys", `keys=/` from the root of the disk. A URL (`https://…`, `git@…`,
`github.com/…`), `docker-image://…`, `oci-layout://…` and a value with no `=`
are not a folder of the machine and stay safe; a path only known when it runs
is judged as a context is (and a value only known when it runs with no `=` in
it, which may be the whole of `NAME=PATH`, is a path only known when it runs).

A container that reaches the machine with no path to mount runs a command on
it too, and is `unreadable` for what it is given: `--privileged` ("has every
privilege of this machine"); `--pid`, `--ipc`, `--uts`, `--userns`,
`--cgroupns` and `--network` (`--net`) given `host` ("shares the processes,
the memory, the names, the users, the control groups, the network of this
machine"), and one given a value only known when it runs; `--device` of a disk,
of `/dev/mem`, `/dev/kmem` or `/dev/port`, or of one only known when it runs;
`--device-cgroup-rule`; `--cap-add` of `ALL`, `SYS_ADMIN`, `SYS_MODULE`,
`SYS_PTRACE`, `SYS_RAWIO`, `SYS_BOOT`, `DAC_READ_SEARCH`, `DAC_OVERRIDE`,
`MKNOD`, `MAC_ADMIN`, `MAC_OVERRIDE`, `BPF`, `PERFMON` or `SYSLOG` (with or
without `CAP_`, in any case, in a comma list), or one only known when it runs;
and `--security-opt` that turns the confinement off (`unconfined`,
`label=disable`, `label=type:spc_t`, `unmask`) or one only known when it runs.
A device that only discards (`/dev/null`) and the other capabilities
(`NET_ADMIN`, `NET_BIND_SERVICE`) are not.

`docker cp` (also `podman`, `nerdctl`, `container cp` and `compose cp`) copies
between a container and this machine: its operand with a colon after a name
that is no path (`web:/etc/passwd`) is the container's. What it copies out
lands on this machine and is judged as any write is; what it copies in is
read, so a key there is `read_secret`. `-` is the input or the output of a
tar. An operand only known when it runs may be either.

## Clusters

**Clusters.** `kubectl` and `oc`: `delete` of anything, with the reason naming
a namespace, `--all` or `-A`; `drain`; `scale --replicas=0`; `replace --force`;
`apply --prune`; `apply --force`, which deletes an object it cannot patch and
creates it again (`--force-conflicts` is not it, and a Go boolean the last of
which is known to be off, `--force=false`, is off). `--dry-run=client` and
`=server` only rehearse and are safe, the last one written counting, before the
command or after it (kubectl reads its command's flags on either side, and one
it does not take there runs nothing). A replica count is read as Go reads an
integer (`0`, `00`, `0x0`, `0b0`, `0o0`, `0_0`, with a sign, are all zero); one
that is not a plain decimal and not a zero, or only known when it runs, is
`unknown`. `kubectl` is also read behind `microk8s`, `k3s`, `k0s` (also as `k0s
kc`) and `minikube kubectl --`, and as `kubecolor` (which colours its output)
and `microk8s.kubectl`. `oc adm drain` is kubectl's `drain`, and `oc adm prune`
deletes old images, builds or deployments once `--confirm` is on (without it
the command only lists them). `helm uninstall` (also `delete`, `del`, `un`, and
as `helm3`, `microk8s helm`, `microk8s helm3`, `microk8s.helm` and
`microk8s.helm3`) unless `--dry-run` (not `--dry-run=false`, and not a value
only known when it runs, `--dry-run=$DRY`); `helmfile destroy` (also `delete`);
`kind delete cluster`, `minikube delete`, `minikube node delete` and `k3d
cluster delete` (also `node` and `registry`). The tools that deploy to a
cluster: `argocd` (`delete`, `rm` and `delete-resource` among the first words),
`flux delete` and `flux uninstall`, `nomad` (`delete` or `purge` among the
first words, and `job stop -purge`, which deletes the job), `skaffold delete`
and `tilt down`.

## Infrastructure

**Infrastructure.** `terraform` and `tofu`: `destroy` and `apply -destroy` (a
Go flag, so `-destroy`, `--destroy` and `-destroy=true`, not `-destroy=false`;
any `-destroy` turned on before `--` counts, even with a `=false` after it,
since a value option may have taken that word), and `apply -replace=ADDRESS`
(also `-replace ADDRESS`), which destroys what it names to create it again;
`plan -destroy` and `plan -replace` are safe. `state rm` (unless `-dry-run`)
and `workspace delete` destroy too: what leaves the state is no longer managed,
and a workspace's state goes with it. terraform puts the words of
`TF_CLI_ARGS`, and of `TF_CLI_ARGS_apply` for `apply`, in front of its
command's own, so the values the line gives them where terraform runs are read
as arguments of `apply`: a prefix assignment (`TF_CLI_ARGS=-destroy terraform
apply`), `env TF_CLI_ARGS=…` and `sudo TF_CLI_ARGS=…`, and an assignment or
`export` earlier in the line, which may set a variable that is already
exported. An append (`NAME+=x`) to a variable a program reads as arguments or a
command (`TF_CLI_ARGS`, `GIT_SSH_COMMAND`, `PAGER`) is joined to each value
the line gave it since it last surely gave it one, the newest eight distinct
ones (the values before that one are not what the variable holds; the values of
other variables between are looked through at sixty-four for each value the
line noted, so a line of appends is read in linear time, and past that there
are more, and the append is also only known when it runs), so what the two make
is read, and a value it makes past 256 bytes is only known when it runs, so a line of appends does not make values as long as the
line; the append to one path a variable
holds is only known when it runs, and so is the append to a command line the
line did not give in full (`unknown`; what is appended is still read as a
command line). Each value is noted with whether the line surely gave it (not in
a branch, a subshell, a function body, a loop, after `&&` or `||`, or as a
command's own, or by a declaration or a statement that may fail): when none of
the values the variable holds is, the append may be to what the environment gave
it, so the appended text alone is one more value of it, and a command line
before it is one the guard cannot read. The values an append that surely runs
makes are the ones the line surely gives from then on: the next append is
joined to them and to none before. A declaration that may fail sets
nothing the line can count on: `local` outside a function (bash and dash refuse
it; in a function body the line is not sure of anything), `export`, `declare`,
`typeset` and `readonly` given an option the guard does not know (it knows `-n`
of `export`, `-a`, `-A`, `-g`, `-i`, `-l`, `-r`, `-t`, `-u` and `-x` of `declare`
and `typeset` and `+i`, `+l`, `+t`, `+u` and `+x`, `-a` and `-A` of `readonly`;
not `-f`, `-F` or `-p`, which name or print instead of setting), or a word only
known when it runs that is no assignment, which may be an option, read up to the
first name. A statement whose redirect may fail is not run (the shell does not run
a group, a command or a declaration whose redirect fails), so what it gives a
variable is not surely what the variable holds after it. Only three redirects are relied on not to fail: a close (`>&-`, `<&-`, `3>&-`,
`0<&-`), a here-document or a here-string, and a file redirect (`>`, `>>`,
`>|`, `<`, `&>`, `&>>`) to exactly `/dev/null`, each on a descriptor 0 to 9 or
none. Every other one may: a file (it may not exist, or not be one the line
may open, `/dev/stdout` and `/dev/stderr` included), a word only known when it
runs, a descriptor above 9 or a `{name}` the shell picks, and every copy of a
descriptor (`>&2`, `2>&1`, `<&3`, `9>&8`), since the line does not track which
descriptors are open: an `exec` may have closed one (`exec >&-`) or failed to
open one (`exec 3</nonexistent`), and bash goes on after a failed `exec`
redirect. A variable the line made read-only (`readonly`, `declare -r`,
`typeset -r`, and `local`) keeps what it held when an assignment after it
fails, so the value that assignment gives is one more the variable may hold,
and the value it held stays one it may hold; a name only known when it runs
may be any of them. A variable the line gave an attribute that changes the
value it is given (`declare -l` and `-u` the case of its letters, `-i` the
number it is made, `-A` the array, `-n` the name it stands for) holds, from
the declaration on, the value it is assigned and one more: its letters in the
other case, for `-l` and `-u`, and a value only known when it runs for the
others, so the value as written is never lost. A word of the declaration only
known when it runs may be any variable, and one before the names the options
of them; it takes no value away either. `unset`, `export -n`, `declare +x`
and `env -u` take `ZIPOPT` and `ZIP` out of what `zip` is given, which leaves
`zip` to read the other: what either holds is only known when it runs, and the
target of a `declare -n` is a variable that may be assigned through its
name, so what it holds is one more value only known when it runs; so is the
variable a plain name is assigned to a nameref (`declare -n R; R=ZIPOPT`). A prefix assignment in front of a special
builtin (`:`, `.`, `eval`, `exec`, `export`, `set`, `trap`, `unset` and the
rest of POSIX's) outlives the command in a POSIX shell, so it is also one more
value the variable may hold after it. `mapfile` and
`readarray` run the callback `-C` names (in a bundle, joined or as the next
word) as a command, with arguments only known when it runs, as the hooks of
`aria2c` are run. An `export TF_CLI_ARGS` (also `declare -x` and `typeset -x`) of a
name the line gave no value it reads is a value only known when it runs, since
`read`, `mapfile` or `printf -v` may have set it. Those three set such a variable
themselves, also behind `builtin` and `command`: what `read` and `mapfile` put
in it is only known when it runs, and what `printf -v` puts in it is what it
prints when its format is plain text, `%s` and `%%` and every word it is given
is known, and only known when it runs otherwise (and always when the format
repeated for the words it has no place for would be longer than the longest
line); a name only known when it runs may be any variable. Other ways to set a
variable to what only the running shell knows are read as `read` is: bash's
`wait -p NAME` (the process id of a job; `-p` is found in a bundle of options,
`-fp NAME`, and with its name stuck to it, `-pNAME`, and only among the
options, so `wait -- -p NAME` waits), `coproc NAME { … }` (the descriptors of
the coprocess; `coproc NAME cmd` runs a program called `NAME`, and a bare
`coproc` sets `COPROC`, which nothing reads), `exec {NAME}>file` and any
command's `{NAME}` stuck to a redirect (the descriptor it opens), an
arithmetic assignment or count (`((NAME=1))`, `((NAME++))`, `$((NAME=1))`,
`let NAME=1`, which reads each word as `(( … ))` does, and sets nothing for
one that is no arithmetic, as `let GLOBIGNORE=` does not), and zsh's `print
-v NAME` and `zparseopts` (the array `-a` and `-A` name and each `=NAME` of a
spec); a word of `wait`, `print`'s options or `zparseopts` that is only known
when it runs may name any. Every `NAME` is the variable `read NAME` would set,
so `wait -p LD_PRELOAD; ls` is `unknown`, "loads a library into the program",
and `wait -p pid; echo $pid` and `exec {fd}>out.log` are safe. `[[ … ]]` reads
the operands of `-eq`, `-ne`, `-lt`, `-le`, `-gt` and `-ge` as arithmetic, so
`[[ NAME=1 -eq 1 ]]` and `[[ a[NAME=1] -lt 1 ]]` set `NAME`: the guard does not
look for the name, and the line is `unknown`, "may set a variable in a test's
arithmetic", when an operand that is no arithmetic expansion (read where it
stands) holds `=`, `++` or `--`. `[[ x =~ re ]]` sets `BASH_REMATCH`, which
nothing reads. `printf` sets a
variable as bash reads its options: only the words before the format are
options, `--` ends them, `-v NAME` and `-vNAME` set the variable (the last of
them), and any other word that starts with `-` before the format is an invalid
option, so `printf` sets nothing; a word before the format that is only known
when it runs may be `-v` (`printf "$o" NAME %s x` with `o=-v`), so the line is
`unknown` ("sets a variable only known when it runs") when a name and a format
follow it and the name is only known when it runs or one the guard keeps the
value of; the element of an array (`NAME[1]`), for
`printf -v`, `read` and `mapfile`, is not surely the variable, which may hold
what it did. `builtin` takes a `--` before the name of the builtin it runs, as
`command` takes its options. Git for Windows' `env.exe` is read as `env` is in cmd and
PowerShell, and the variables of the table a PowerShell `Start-Process
-Environment` is given are read as the started program's own, `NODE_OPTIONS`
among them for node, a runner that starts it (`npm`, `npx`, `pnpm`, `yarn`,
`corepack`), a shell (`cmd`, `powershell`, `pwsh`, `bash`, `sh` and the other
shells, by name or by path, with or without `.exe`), a wrapper that runs the
program after it (`env`, `wsl`, `timeout`, `xargs` and the others the guard
reads) and a program only known when it runs; any other program starts nothing
the guard reads, and `Start-Process notepad -Environment @{ NODE_OPTIONS = … }`
is read as `notepad` alone. PowerShell's
`$env:TF_CLI_ARGS = '…'` and cmd's `set TF_CLI_ARGS=…` and `set
"TF_CLI_ARGS=…"` are read the same, their names in any case, as Windows reads
them; `Set-Item` or `New-Item` of `env:` (a wildcard name too),
`[Environment]::SetEnvironmentVariable`, `+=` and `set /p` give a value only
known when it runs. Such a value makes `apply` `unknown`, unless a known value
beside it destroys, which it does whatever the other holds; `TF_CLI_ARGS_plan`
does not reach `apply`. `terragrunt` the same (`-replace` and `TF_CLI_ARGS`
included, since terraform gets its arguments and its environment), each command
read like terraform reads it (`terragrunt state rm x`, `workspace delete`),
also behind `run-all` and `run --all --`: the command is terragrunt's own word
after `run-all`, `run` or `exec`, or else the first word after `--` (or
`terraform` behind `exec --`), the options that take a value
(`--queue-include-dir`, `--parallelism`) skipped. `pulumi destroy` (also `down`
and `dn`, unless `--preview-only`, a Go-style flag that `--preview-only=false`
or a value only known when it runs turns off), `pulumi stack rm` and `pulumi
state delete`; `cdk destroy`, `cdktf destroy`, `sst remove`, `serverless
remove` (also `sls`), `vagrant destroy`, `sam delete`.

## Cloud

**Cloud.** Each CLI has a table of delete verbs in `detect/resources/`, with
the options before the command that take a value, so a new CLI is a few lines.
`aws`: `s3 rm` (the reason says when it is `--recursive`), `s3 rb`, `s3 sync
--delete`, `terminate-*`, `delete-*`, `batch-delete-*`, `purge-*`,
`schedule-key-deletion`, `deregister-image`, `close-account`,
`release-address`, `release-hosts`; `--dry-run` and `s3`'s `--dryrun` make it
safe, unless a later `--no-dry-run` turns it off (the CLI takes the last).
`gcloud` (a `delete`, `delete-*`, `bulk-delete` or `destroy` among the first
words, which do not count a release track (`alpha`, `beta`, `preview`) in
front of the group, `storage rm`, and `storage rsync` with
`--delete-unmatched-destination-objects`, which `gsutil rsync -d` and `aws s3
sync --delete` match), `gsutil rm`, `rb` and `rsync -d`, `az` (`delete`,
`delete-*`, `purge`, `storage remove`), `doctl` (`delete`, `delete-*`, `d`,
`rm`), `flyctl` and `fly` (`destroy`, `delete`, `rm` and `remove` under any
word, so `m rm`, `vol rm` and `apps rm` are read too), `vercel` (`remove`,
`rm`, `del`, also `env rm`, `project rm` and `blob store rm`), `heroku`
(`apps:destroy`, `addons:destroy`, `pg:backups:delete`), `wrangler` (`delete`
at any depth, `kv:namespace delete`), `firebase` (`…:delete`, `…:remove` and
`…:uninstall`, as in `database:remove` and `ext:uninstall`; `database:set`,
which replaces what is at a path, and `hosting:disable`), `hcloud` (`delete`,
and `rebuild`, which wipes a server's disk), `scw`, `oci` (`delete`,
`bulk-delete`, `terminate`), `eksctl` and `kops` (`delete`), `openstack`
(`delete`, `purge`), `linode-cli` (`delete`, and `obj rm` and `rb`), `exo`
(`delete`, `del`, `rm`), `ibmcloud` (`delete`, `rm`, and verbs that end in
`-delete` or `-rm`, as in `service-instance-delete`), `amplify delete` and
`amplify env remove`, `azd down`, `eb terminate`, `multipass delete` and
`purge`, and `consul` (`kv delete` and every other `delete`). A verb that makes
or sets one thing (`create`, `new`, `put`, `set`, `*-create`, `create-*`) takes
a name after it, never a verb: `argocd app create delete`, `consul kv put
delete x` and `ibmcloud resource service-instance-create delete-me` are safe.
Repositories and sites: `gh` and `glab` (`delete` and `delete-*` after a group:
`repo delete`, `release delete`, `release delete-asset`, but not `alias
delete`, which removes the CLI's own shortcut; and `api` with `-X DELETE` or
`--method DELETE`, in any case, also `--method=DELETE` and `-XDELETE`, the last
one given counting, and `unknown` with a method only known when it runs),
`netlify` (`…:delete` and `…:unset`), `supabase` (`delete`). Object stores:
`rclone` (`purge`, `delete`, `deletefile`, `cleanup`), `s3cmd` (`rb`, `del`,
`rm`) and MinIO's `mc` (`rb`, `rm`; also as `mcli`, its name where `mc` is
Midnight Commander), each safe with `--dry-run` (and rclone's and s3cmd's
`-n`), the last one given counting.

## The clouds' PowerShell modules

**The clouds' PowerShell modules.** In PowerShell, a `Remove-` cmdlet whose
noun starts with a cloud module's prefix deletes in that cloud: `Az` (with
`AzureRM`, `Azure` and `AzureAD`) for Azure; every service prefix of the AWS
Tools (`EC2`, `S3`, `RDS`, `IAM`, `CFN`, `KS`, `QLDB`, `SC`, `CA`, `CS` and the
rest, taken from AWS Tools 5.0.327 with the services earlier versions shipped,
and listed in `detect/resources/cmdlet_tables.rs`) for AWS; `Gc` (`Gce`, `Gcs`, `GcSql`,
`Gcd`), `Gke` and `Bq` for Google Cloud; and `Mg` (Microsoft Graph), `Entra`
and `Msol` for Microsoft Entra and Microsoft 365. So `Remove-AzResourceGroup
-Name rg -Force`, `Remove-AzVM`, `Remove-EC2Instance`, `Remove-S3Bucket
-DeleteBucketContent`, `Remove-GcsBucket`, `Remove-BqDataset` and
`Remove-MgUser` are `destroy_resources`, whatever their parameters, as a
pipeline's last stage (`Get-AzResourceGroup | Remove-AzResourceGroup -Force`),
in a block (`ForEach-Object { … }`, `foreach`, `Invoke-Command`), behind a
module's qualifier (`Az.Resources\Remove-AzResourceGroup`) and in `pwsh -c`
from another shell. A resource group, a bucket or an account is several
resources at once, and the line cannot tell a scratch one from one that
matters, so no named target makes it safe. The name is read in any case, as
PowerShell reads it, so a noun of another module that starts like a prefix is
told apart by name (`Remove-SmbShare`, `Remove-DscConfigurationDocument`,
`Remove-RDSessionCollection`, `Remove-OrganizationRelationship`,
`Remove-LocalUser`, `Remove-ADComputer`, `Remove-CDDrive`,
`Remove-RsCatalogItem`), unless a longer AWS prefix starts it too, and the
cmdlets that only change what this machine is signed in to
(`Remove-AzContext`, `Remove-AzAccount`, `Remove-AzureRmAccount`) stay safe,
as do listing and creating (`Get-AzVM`, `Get-S3Bucket`, `New-AzResourceGroup`).
`-WhatIf` does not make one safe: a quoted `'-WhatIf'` is a value, and the
guard reads the two as the same word.

Other verbs of those modules destroy too, and are `destroy_resources` the
same way. A `Clear-` or `Reset-` cmdlet of Azure, Google Cloud or Microsoft
Entra and Microsoft 365 wipes what a resource holds or sets it back
(`Clear-AzRedisCache` flushes a cache, `Reset-AzRedisCache` reboots it,
`Reset-AzBatchComputeNode` reimages a node, `Reset-GcSqlSslConfig` deletes an
instance's client certificates, `Clear-MgDeviceManagementManagedDevice` and
`Clear-MgBetaDeviceManagementManagedDevice` wipe a device,
`Reset-MgUserAuthenticationMethodPassword` and
`Reset-EntraStrongAuthenticationMethodByUpn` reset a way to sign in), except
for the nouns of those modules, read whole, that only set a setting back,
flush a cache of responses, reset a counter, reboot a gateway or take a
reaction or a presence off (`Clear-AzCdnEndpointContent`,
`Reset-AzVirtualNetworkGateway`, `Reset-AzureADMSLifeCycleGroup`,
`Clear-MgChatMessageReaction`, `Clear-MgUserPresence`,
`Reset-EntraLifeCycleGroup`). A setting that watches a database is not one of
them: the cmdlets that remove a server's, database's, workspace's or pool's
auditing, threat protection or vulnerability assessment settings, or a rule
baseline tuned by hand, destroy as `Remove-AzSqlServerAudit` does
(`Reset-AzSynapseSqlAuditSetting`,
`Reset-AzSynapseSqlAdvancedThreatProtectionSetting`,
`Clear-AzSqlServerVulnerabilityAssessmentSetting`,
`Clear-AzSqlDatabaseVulnerabilityAssessmentRuleBaseline`). The lists are checked against the Az 16.5.0
reference, Google's module and Microsoft Graph's command metadata, and a noun
of those prefixes no list names stays risky, since its prefix is its cloud's.
AWS's prefixes are short and other modules' nouns start like them
(SharePoint's `Clear-SPLogLevel` like `SP`), and most of AWS's `Reset-`
cmdlets set one attribute back, so an AWS `Clear-` or `Reset-` is read by
its whole name, from the AWS Tools v5 cmdlet reference and the API operation
each calls: the ones that wipe data (`Clear-SQSQueue` purges a queue,
`Clear-EVBConnection` takes a connection's stored authorization off,
`Reset-NEPTGGraph` empties a graph, `Reset-RDSDBCluster` backtracks a
database, `Reset-WKSWorkspace` rebuilds a workspace), a credential
(`Reset-DSUserPassword`, `Reset-IAMServiceSpecificCredential`) or a set of
values tuned by hand (`Reset-RDSDBParameterGroup`, `Reset-ACTLandingZone`)
destroy, and the rest stay safe (`Reset-EC2ImageAttribute`,
`Reset-EC2EbsDefaultKmsKeyId`, `Reset-SSMServiceSetting`,
`Clear-AGStageCache`, `Reset-CBProjectCache`, `Clear-SPLogLevel`). A new AWS
cmdlet of those verbs is safe until it is listed. An `Unregister-` cmdlet of
AWS is one of its deregister or disassociate verbs (`Unregister-EC2Image`,
`Unregister-ECSTaskDefinition`, `Unregister-ELB2Target`), and one of Azure
takes a provider or a server off a subscription
(`Unregister-AzResourceProvider`); Google's and Microsoft Graph's modules have
none. A `Disable-` cmdlet is one when its noun names a key or a backup: it
ends in `Key` or `Keys`, or holds `Backup` or `Retention` (`Disable-KMSKey`,
`Disable-AzRecoveryServicesBackupProtection`,
`Disable-AzStorageDeleteRetentionPolicy`); `Disable-KMSKeyRotation` is not.
AWS also destroys under other verbs, each cmdlet read by its name:
`Stop-EC2Instance` with `-Terminate` (by any prefix of the name, in any case;
`-Terminate:$false` or `:0` is off, a value only known when it runs and a
splat may turn it on, and the finding then says it may); every `Stop-` cmdlet
AWS's terminate operations are named (`Stop-EBEnvironment`,
`Stop-EMRJobFlow`, `Stop-ASInstanceInAutoScalingGroup`,
`Stop-SWFWorkflowExecution`, `Stop-BATServiceJob`, `Stop-EDRSRecoveryInstance`,
`Stop-SSMSession` and the rest); `Close-ORGAccount`, which closes an account;
the deletes AWS names with another verb (`Uninstall-SWFWorkflowType`,
`Dismount-FSXAndDeleteS3AccessPoint`, `Unlock-BAKRecoveryPoint`,
`Start-TFRRemoteDelete`, `New-PERSDataDeletionJob`, the batch deletes
`New-BCMPCDeleteBillScenarioCommitmentModification`,
`New-BCMPCDeleteBillScenarioUsageModification` and
`New-BCMPCDeleteWorkloadEstimateUsage`, `Set-SMDeleteClusterNode`,
`Group-CHMVODeletePhoneNumber`, `Start-EBEnvironmentRebuild` and
`Invoke-NEPTFastReset`); and `Request-KMSKeyDeletion`, which schedules a key's
deletion. A `Stop-` that cancels stays safe (`Stop-KMSKeyDeletion`,
`Stop-SSMCommand`, `Stop-CFNUpdateStack`). `Stop-EC2Instance` without
`-Terminate` stops instances and stays safe, also with a variable as an
argument (`-InstanceId $id`), whose value is a value whatever it holds; so do
`Stop-AzVM` and `Get-EC2Image`.
PowerShell also binds a parameter the line does not write from
`$PSDefaultParameterValues`. A key written out that names the switch is
given to the cmdlet as written (see [What cannot be read is
risky](unknown-values.md#what-cannot-be-read-is-risky)): `'*:Terminate' = $true` terminates,
and `= $false` does not. On a line that sets it in any other way (a key with
a wildcard in its parameter, `'Stop-EC2Instance:T*'`, a key only known when
it runs, or `Set-Variable` by the variable's name or a name only known when
it runs), a key may reach `Stop-EC2Instance:Terminate`, so a
`Stop-EC2Instance` that does not name the switch may terminate, and the
finding says so. A default set before the line (in a profile) is not the
line's. Nor does the guard read the properties of objects piped to the
cmdlet, which the AWS Tools bind by property name: the current AWS Tools
(v4 and v5) have no `-Terminate` on `Stop-EC2Instance` at all, and reading
every piped one as a terminate would flag `Get-EC2Instance |
Stop-EC2Instance`. Exchange's cmdlets for mobile devices (`ActiveSyncDevice`,
which starts like the AWS prefix `act`, and its newer name `MobileDevice`)
destroy off the machine too: `Clear-ActiveSyncDevice` and
`Clear-MobileDevice` wipe the phone, and a `Remove-` one takes a device or a
rule for devices off the organization; listing them stays safe. A program
whose name has an extension (`clear-cache.cmd`) is found on the path, and is
no module's cmdlet. The cmdlets that only change the module's
settings on this machine stay safe (`Clear-AzContext`, `Clear-AzDefault`,
`Clear-AzConfig`, `Disable-AzContextAutosave`, and AWS's own `AWS` noun:
`Clear-AWSCredential`, `Clear-AWSHistory`), and so do other modules' cmdlets
of these verbs whose noun starts like a prefix (`Clear-Content`, which is
judged as a write, `Clear-PcsvDeviceLog`,
`Reset-ComputerMachinePassword`, `Reset-ADServiceAccountPassword`,
`Unregister-ScheduledTask`, `Unregister-ScheduledJob`,
`Unregister-SecretVault`, `Disable-ScheduledTask`, `Disable-MMAgent`).

## Verbs that destroy under another name

A family of delete verbs read by its prefix (`delete-*` for `gcloud`, `az`
and `doctl`, `purge-*` for `az`) is a verb only where a verb can be: after a
verb that takes operands (`deploy`, `create`) such a word is the name of what
that verb makes, so `gcloud functions deploy delete-user` and `doctl compute
droplet create delete-me` are safe, and so are `gcloud functions call
delete-user` and `gcloud sql instances patch delete-db` (also after
`cancel`, `pause` and `resume`). A whole delete verb is still read there
(`gcloud deploy targets delete t`, `gcloud logging logs delete x`), since
some of those verbs are also groups. `run` is a group in gcloud
(`gcloud run services delete`), so a name after it is still read as a verb:
`gcloud scheduler jobs run delete-old` is a false alarm.

Some verbs destroy under another name. Scaling a service to nothing takes
it down as a delete would: `fly scale count 0` (also `web=0` for a process
group), `heroku ps:scale web=0` (also `scale` and `dyno:scale`, with a size
after `:`), `aws ecs update-service --desired-count 0`, `aws autoscaling
set-desired-capacity --desired-capacity 0` and `update-auto-scaling-group`
with a `--desired-capacity` or `--max-size` of 0, `az vmss scale
--new-capacity 0`, `az aks scale` and `az aks nodepool scale --node-count 0`,
`gcloud compute instance-groups managed resize --size 0` and `gcloud
container clusters resize --num-nodes 0` (also behind `alpha`, `beta` and
`preview`),
and `eksctl scale nodegroup --nodes 0` (also `-N`, `--nodes-max` and `-M`).
These name no target, since what they scale is named by an option of each
command's own (`--service`, `-n`). `fly scale count` reads its counts from
its operands, not from the values of its options (`--max-per-region 0`).
A count is read as kubectl's is; one only known when it runs (`web=$N`), or
a heroku decrease (`web-1`), which may leave none, is `unknown`. `az
deployment group create --mode Complete` (also the older `az group
deployment create`, any case) deletes every resource of the group its
template does not list; a mode only known when it runs is `unknown`, and
`what-if` only shows it.

A rehearsal flag (`--dry-run`, `--preview-only`) or `--help` is read only
before `--` and not as the value of an option that takes a value, since pflag
and Go's flag package hand that option the next word even when it starts with
`-` (`kubectl delete ns prod --cache-dir --dry-run=server` still deletes). It
counts only with a value known to say yes: a value only known when it runs may
be `false`, so `helm uninstall api --dry-run=$DRY` is risky, and so is
PowerShell's `--dry-run=$false`.

## Words only known when they run, and what is not read

A command word only known when it runs (`docker $cmd`, `kubectl "$@"`, `aws
s3 $verb`, `gcloud projects $verb prod`, `kind delete $what`, `terragrunt
run-all $cmd`) is `unknown`: the line may be any of the above. For the cloud
CLIs that read a verb at any depth, a word behind a verb that only reads,
creates, copies, runs or changes one thing (`gcloud compute instances describe
$vm`, `get-`, `add-`, `create-`, `update-`, `set-` and `list-` verbs, `put`,
`submit`, `access`, `use`, `link`, `cp`, `mv`, `rsync`, `upload`, `download`,
`publish`, `connect`, `activate`, `build`, `pull`, `promote`, `redeploy`,
`tail`, `dev`, `execute`, `authenticate`, `invoke`) is that verb's operand, so
it stays safe. So is the word after a heroku `topic:command`, which is a leaf
verb too (`heroku config:set $(cat .env)` is safe). A word that is a group in
a CLI that reads it (`gcloud run`, `gcloud projects`) is not one of them: the
word after it is still a verb. A word that is an assignment (`FOO=$BAR`) is
never read as a verb. The options of each CLI that take a value are
listed, and a boolean flag is never in a list: a flag listed by mistake eats
the command word after it (`cdk --json destroy`).

Not read, so the caller has to account for them: a verb that deletes under
another name (`kubectl patch` removing finalizers, `terraform apply` of a plan
that destroys, `terraform taint`, `aws s3 mv`, `rclone sync`, which deletes at
the destination what the source lacks, and a cloud module's cmdlet of another
verb, `Unregister-EC2Image` or `Stop-EC2Instance -Terminate`); a program run
on another machine (`ssh host docker system prune`, `docker exec c rm -rf /`,
`kubectl exec p -- rm -rf /`); a command a tool reads from a file or its
environment (`TF_CLI_ARGS` set before the line, or exported by `set -a` and
then set by `read`, a `kubectl` plugin, a shell alias); a `gh api graphql`
mutation that deletes; and a resource named like a whole delete verb behind a
verb that does not make or set it (`gcloud functions deploy delete` reads as a
delete, because the guard cannot tell the verb from a name that follows).

