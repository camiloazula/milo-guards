# Containers, clusters, infrastructure and the cloud

Part of [the shell guard's design](../shell.md).

This page is about `destroy_resources`: deletes of things that are not paths.
It covers containers, clusters, infrastructure stacks, hosted repositories and sites, and the clouds.
It also covers what a container may reach on this machine: its mounts, its builds and its privileges.
Listing, describing, creating and building are safe.

## Read this first

This page is long: it is the reference for the rule `destroy_resources`.
Each row says whether a newcomer reads the section in the first hour, or keeps it as reference for a change that touches its subject.

| Section | What it holds | Read |
| --- | --- | --- |
| [What the rule covers](#what-the-rule-covers) | What `destroy_resources` finds, and what stays safe | First hour |
| [Containers](#containers) | The container programs, and their commands that destroy | First hour |
| [Mounts](#mounts) | What a container may reach of this machine through a mount | Reference |
| [Builds, host access and copies](#builds-host-access-and-copies) | What a build sends, access to the host, and copies | Reference |
| [Clusters](#clusters) | kubectl, oc, helm and the tools that deploy to a cluster | Reference |
| [Infrastructure](#infrastructure) | terraform, tofu, terragrunt, and the values that change what `apply` does | Reference |
| [Cloud](#cloud) | The cloud CLIs, hosted repositories and sites, and object stores | Reference |
| [The clouds' PowerShell modules](#the-clouds-powershell-modules) | The cmdlets of the clouds that remove, clear, reset or disable | Reference |
| [Verbs that destroy under another name](#verbs-that-destroy-under-another-name) | Scaling to nothing, complete deployments and rehearsal flags | Reference |
| [Dynamic words, and what is not read](#dynamic-words-and-what-is-not-read) | Dynamic command words, and what the rule does not read | Reference |

## What the rule covers

`destroy_resources` is for what a delete verb removes that is not a path:

- containers and their volumes;
- cluster objects;
- an infrastructure stack;
- a hosted repository or site;
- what a cloud CLI or an object store deletes.

`docker volume rm pgdata` names no file the guard looks at.
The rule reads the program, its global options, its command and sub-command, like the git rules do.
It also reads the few options that change what a command does.
Listing, describing, creating and building are safe (`kubectl get`, `terraform plan`, `aws s3 ls`, `docker build`).

One rule has one meaning.
A local target (a `kind` or `minikube` cluster, a container on the local daemon) is as risky as a remote one, since the line cannot tell.
The reason says what it deletes, not where.

## Containers

### The programs

The container programs are `docker`, `podman`, `nerdctl`, `docker-compose` and `podman-compose`.
Some programs take docker's commands under another name: `podman-remote`, `finch` and `nerdctl.lima`.

### Commands that destroy

These commands destroy:

- `system prune`, `container prune`, `network prune`;
- `volume rm` and `volume prune`;
- `image prune -a`;
- `stack rm`, `service rm`, `secret rm`, `config rm`, `node rm`;
- `swarm leave --force` (or `-f`; not `--force=false`);
- `compose down -v` and `compose rm -v`;
- podman's `system reset`, `pod prune`, `machine rm`, `machine reset`, `kube down`, and `kube play --down` (or `play kube --down`, its older name);
- `docker-machine rm` and `colima delete`, which delete a virtual machine with its containers.

The own `--dry-run` of compose, on either side of its command, runs nothing (`docker compose --dry-run down -v`).
A `--dry-run=false`, and one after `--`, do not count.
A `--filter` takes a value, so `docker system prune --filter until=24h` names no target.

### `rm`: one container or several

`rm` is read by what it takes.
One named container is safe, forced or not (`docker rm -f web`).
These are not safe:

- several forced at once;
- a choice made when the line runs. Such a choice is `$(docker ps -aq)`, a pipe's input, or a variable that expands to several words. It is also a wildcard the shell expands, or what `find -exec docker rm -f {} +` finds;
- podman's `rm -a` and `--filter`;
- `-v`, which removes the container's volumes.

A wildcard (`docker rm -f *`, `web-?`) is every name it matches in a POSIX shell.
It is the same in PowerShell, which expands one for a program on Linux and macOS.
cmd hands it to the program as it is.
The guard reads an argument as the program gets it, its quotes gone.
So a quoted wildcard (`docker rm -f '*'`, `"web-*"`) counts as several too.
Docker is handed the pattern and expands nothing, but this is the riskier reading.

A `{}` of `find -exec` stands for every name the search finds.
So a container or image removed through one is several at once.

### Variables that expand to several words

Which variables expand to several words depends on the shell:

| Shell | Several words | One word |
| --- | --- | --- |
| POSIX | an unquoted variable; a quoted one holding an array (`"$@"`, `"${ids[@]}"`, one word per element); the names of the variables that start with a prefix (`"${!p@}"`) | `"$name"`; `"${!p*}"`; a quoted variable after a plain head (`app-"$ENV"` is one word, `app-$ENV` may be several) |
| PowerShell | any variable except `$env:`, and a splat (`@ids`), since an array handed to a program is one argument per element | a quoted `"$ids"` |
| cmd | a `%IDS%` or `!IDS!`, quoted or not, which is expanded as text before the program splits its command line | |

A POSIX word also splits in two more cases:

- when an unquoted `$` follows a quoted head (`"$a"$b`);
- when it holds an unquoted brace list or sequence (`web{1,2}`, `{web,db}`, `web{1..3}`).

A brace list in a word the parser has already unquoted counts as bare.

### Loops and function bodies

A command in a loop or a function body runs again with other values.
So any operand there that holds an expansion is every item.
That holds whatever the variable is called and however it was set (`id="$c"`, `name=$(…)`, `$1` after a `shift`, `%%i`).
Examples:

- `for c in $(docker ps -aq); do id="$c"; docker rm -f "$id"; done`;
- `docker ps -aq | while read -r l; do docker rm -f "${l%% *}"; done`;
- `f() { docker rm -f "$1"; }`.

The loops are these:

| Shell | Loops and bodies |
| --- | --- |
| POSIX | `for`, `select`, `while` and `until`, and function bodies |
| PowerShell | `foreach`, `for`, `while`, `do` and `function`, and the block of `ForEach-Object` (`%`) and `Where-Object` (`docker ps -aq \| % { $c = $_; docker rm -f "$c" }`) |
| cmd | `for … do` (`for /f "delims=" %%i in ('docker ps -aq') do docker rm -f "%%i"`), also behind `@` and in a `do (set id=%%i& …)` group |

Outside a loop, a quoted variable that a `for` or a `read` sets is still every item.
So `for c in web db; do docker rm -f "$c"; done` is risky too, as several forced at once.
But `id=web; docker rm -f "$id"` is one value.
And `docker rm -f "$id"; for c in a b; do echo "$c"; done` is safe.
So `docker rm -f "$name"` is safe, and `docker rm -f $ids` in PowerShell is not.

### Images

Images are rebuilt or pulled again.
So these are safe:

- `rmi` and `image rm` of the images they name, forced or not;
- an `image prune` without `-a`;
- `network rm` and `builder prune`.

Otherwise `rmi` and `image rm` are read like `rm`.
These destroy: several forced at once, `-a`, and images chosen when the line runs (`docker rmi -f $(docker images -aq)`).

The global options of each program that take a value (`-H`, `--context`, `-n`) are skipped to find the command.

## Mounts

### What counts as a mount of the machine

A container may mount a path of the machine.
Such a mount is the volume and mount options of `docker`, `podman` and `nerdctl`, for `run`, `create`, `container run` and compose's `run`.
Such a container runs a command on the files there.
The line shows only part of what that command does, so the mount stays `unreadable`.
What it does show is [judged too](#the-containers-command).

These sources are `unreadable`, "runs a command in a container that mounts" the place, as bubblewrap's binds are:

- a source beyond the workspace;
- a dynamic source;
- a source that the folder the line is in does not hold.

The folder the line is in is the workspace, alone or with a path written out after it.
A path after it is that path in the workspace: `$(pwd)/.git` is the repository's history.
It may be written as a variable, a command substitution or cmd's variable.
That holds unless one of these is true:

- the line sets that variable;
- the line defines or aliases `pwd`;
- the rest holds an expansion or a step up.

A POSIX shell's variables and commands are matched in the case they are written in.
PowerShell's and cmd's are matched in any case.

These are not a mount of the machine:

- a path in the workspace;
- a plainly named folder in a temporary one;
- a named volume;
- a mount of the container's own: an anonymous volume, a volume type, a memory file system.

These are a mount of the machine:

- the temporary folder itself;
- what other programs keep in it: the sockets and folders of the display, terminal and agents, and a name that starts with a dot.

### The container's command

The command is the words after the image, or the program `--entrypoint` names with them.
An argument at or below a mount's target is read as the path of this machine it is.
The longest target wins, and a target is matched whole part by whole part.
The command is then judged by the file rules, with those arguments and its options.
So `docker run -v ~:/h alpine rm -rf /h` is a `delete` of your home directory.

Every argument keeps its place, so each option keeps its value.
The path may also follow `=` (`of=/h/x`, `--directory=/h`) or a short option (`-C/h`).
An absolute path no mount reaches is the container's own, and so is a relative word.
So is an argument under a read-only mount (`:ro`, `readonly`), podman's overlay (`:O`) or a volume of the container's own.
The rules judge the command with a stand-in for such a path, and what they find about it is dropped.
The files of `sed` are read as paths, and its script is not.
A command with no argument under a mount is not judged.

A recursive delete above a mount's target deletes what is mounted there.
So `docker run -v ~:/a/b alpine rm -rf /a` is a `delete` of your home directory.
The deletes read so are `rm -r` and `find … -delete`.
One that stays off the mounts (`--one-file-system`, `-xdev`) or that prunes (`-prune`) is not read so.

Each argument under a mount takes a copy of the source.
So the mapped bytes are bounded, and past the bound the command is `unreadable`, "names too many paths to read".

These are not read:

- a script handed to a shell (`sh -c 'rm -rf /h'`);
- a path relative to the container's folder (`-w /h … rm -rf .`);
- what a program of the command starts (`find /h -exec rm {} +`);
- what a wrapper in the container runs (`env rm`, `busybox rm`, `timeout 5 rm`);
- a glob that matches a mount's target (`rm -rf /h*`);
- an abbreviated long option in a delete above a mount (`rm --rec /`).

### How the options are read

The options are read as pflag reads them, up to the image:

- a long option the guard does not know takes the next word;
- any option that takes a value takes the next word, whatever the word looks like;
- a value attached with an equals sign is read as one given in the next word;
- a word after the image is the own word of the container's command.

A word before the image that is dynamic, and may be options, is a dynamic path.

A word may be one option with an expansion in quotes in it.
It is not several words.
It is read by the option's name and the value written with it, which is dynamic.
A `--mount` value attached to its option goes through the same reading as one after a space.
The words after it are read on, so a volume option after it is still a mount.

A word may start as an option and not be read as one.
If a letter of a dynamic cluster may be a volume option, the word is a dynamic path.

`--mount` is read as docker reads it: as CSV, with its names and type in any case.
A volume told to bind a device mounts it.
In PowerShell an unquoted comma list is one word for a program.
So is a variable, a colon and more with no space between them.

### A dynamic `--mount` value

A dynamic `--mount` value is the workspace only in one case.
Its one source must be the folder the line is in, and no other field may hold an expansion.
Any field may add a source of its own, and docker takes the last.
So an expansion in the target, or in a flag's value, leaves the mount a dynamic path.
So does a second source.

The shell's own quote around the whole value is not a CSV quote.
The value is read from the word as it is written.
The shell takes a quote or an escape out before docker reads the CSV.
So one in the value may spell a field of its own, a second source.
That holds for the shell's quotes and escapes, and for cmd's caret.
Only two forms are left:

- one pair of double quotes around all of the source's own value;
- in PowerShell and cmd, the backslash of its path, not at its end.

Any other leaves the mount a dynamic path.
A source of a bind that holds a quote is a dynamic path too.
A Windows backslash and a quote is one.

### Options that take no value

The options that take no value are the flags of docker, podman, nerdctl and compose.
Examples are the run's cleanup and init flags, and the TLS, proxy and registry flags.
The global flags that their commands accept after `run` count too.
Those are the remote, debug, syslog, experimental and TLS flags of podman, nerdctl and docker.
Any other option takes the next word.
So a flag missed would make a later volume option its value.

Some options need care:

- `--use-api-socket` mounts the Docker socket.
- `--rootfs` makes the word where the image stands the path of the container's root file system, a mount of it.
- What may take a value or not is read both ways, and a mount either reading finds is one. That covers the pull, systemd and unpack options, and compose's quiet build.

### Commands with no image

Some commands have no image to stop at.
Their mounts are read wherever they stand among the options:

- `build`: of `docker`, `docker buildx`, `podman`, `nerdctl`, and `buildah`'s `build` and `bud`;
- `pod create`;
- `service update` (`--mount-add`).

A file a build is given as a secret (`--secret id=k,src=PATH`) is a mount of that path.
The commands `service create`, and `buildah`'s `from` and `run`, are read as `run` is, up to the image or the container.

## Builds, host access and copies

### What a build sends

A build sends what it is given to the builder.
The builder is a daemon that may be on another machine (`DOCKER_HOST`).
It runs the steps of the build's file there.
The builds are these:

- `docker build`, `docker buildx build` (also `buildx b`), `docker builder build` and `docker image build`;
- the same of `podman` and `nerdctl`;
- `buildah`'s `build`, `bud` and `build-using-dockerfile`.

### The context

The context of a build is the word after the options.
It is judged as a mount of that folder is, with the reason "builds an image from" and the place.
The place is one of these:

- `your home directory`;
- `your SSH keys`;
- `the root of the disk`;
- `a folder holding the workspace`;
- `a path outside the workspace`;
- `a path only known when it runs`.

These contexts are not a mount of the machine:

- a context in the workspace;
- a URL (`https://…`, `git@…`);
- `-`.

These are `unreadable`:

- the home directory;
- a folder that holds keys (`docker build ~/.ssh`);
- a folder holding the workspace;
- the root of the disk;
- any other path beyond the workspace;
- a dynamic path.

The folder the line is in is the workspace, as a mount's source is.
That holds when it is written as a variable or a command substitution (`"$(pwd)"`, `$(pwd)`, `$PWD`), with a path written out after it or not.

### The Dockerfile and SSH

`-f` (`--file`) names the Dockerfile, sent as it is.
One beyond the workspace is `unreadable`, "builds an image with" the place "as its Dockerfile".
That matches `docker run -v` of that file.

`--ssh` gives the build the keys or the agent of the machine.
With any value or none (`--ssh="$X"` too), it is `unreadable`, "gives a build your SSH keys".

### How a build's options are read

The options are read wherever they stand.
The long options that take a value take the next word or the rest of theirs.
They are `--tag`, `--build-arg`, `--platform`, `--iidfile`, `--output` and the rest of the list in the code.
The list covers the builds of docker, buildx, podman, buildah and nerdctl.
The short ones that do the same are `-t`, `-f`, `-o`, `-v`, `-c` and `-m`.
Any other option is a flag.
So an option the guard does not know can only make a value a context it judges, never hide the context.

A value that may be several words when it runs (`-t $T`) may be options or the context.
So it is a dynamic path.
A cluster that holds `v` has the mounts' reading: its value is a volume's, not the context.
A word that starts as an option and is dynamic is read as any option by the mounts.
The exceptions are `--ssh` and `--file` written so.

### Secrets

A secret given as a file is a mount of it, as above.
Such a mount is `--secret id=k,src=PATH`, and `source=` too.
So is one that says `type=file`, the own name of docker for a file secret (`--secret id=k,type=file,src=~/.ssh/id_rsa`).
No `--mount` has that type, so there it is none of the types read.
These are not mounts: `--secret id=k,env=X`, `type=env`, and a file of the workspace ([#422](https://github.com/camiloazula/milo-guards/issues/422)).

### Build contexts

`--build-context NAME=PATH` sends a second folder.
The Dockerfile reads it with `COPY --from=NAME`.
The forms are `--build-context=NAME=PATH`, repeated, and the same of podman, buildah and nerdctl.
Its path is judged as the context is, with the same reason.
So `--build-context keys=~/.ssh` "builds an image from your SSH keys", and `keys=/` from the root of the disk.

These are not a folder of the machine and stay safe:

- a URL (`https://…`, `git@…`, `github.com/…`);
- `docker-image://…` and `oci-layout://…`;
- a value with no `=`.

A dynamic path is judged as a context is.
A dynamic value with no `=` in it may be the whole of `NAME=PATH`.
So it is a dynamic path.

### Host access

A container may reach the machine with no path to mount.
It runs a command on the machine too.
It is `unreadable` for what it is given:

| Option | When it is `unreadable` | Reason |
| --- | --- | --- |
| `--privileged` | always | "has every privilege of this machine" |
| `--pid`, `--ipc`, `--uts`, `--userns`, `--cgroupns`, `--network` (`--net`) | given `host`, or a dynamic value | "shares the processes, the memory, the names, the users, the control groups, the network of this machine" |
| `--device` | a disk, `/dev/mem`, `/dev/kmem` or `/dev/port`, or a dynamic one | |
| `--device-cgroup-rule` | always | |
| `--cap-add` | `ALL`, `SYS_ADMIN`, `SYS_MODULE`, `SYS_PTRACE`, `SYS_RAWIO`, `SYS_BOOT`, `DAC_READ_SEARCH`, `DAC_OVERRIDE`, `MKNOD`, `MAC_ADMIN`, `MAC_OVERRIDE`, `BPF`, `PERFMON` or `SYSLOG`, or a dynamic one | |
| `--security-opt` | one that turns the confinement off (`unconfined`, `label=disable`, `label=type:spc_t`, `unmask`), or a dynamic one | |

A capability counts with or without `CAP_`, in any case, and in a comma list.
These are not risky: a device that only discards (`/dev/null`), and the other capabilities (`NET_ADMIN`, `NET_BIND_SERVICE`).

### Copies

`docker cp` copies between a container and this machine.
So do the same of `podman` and `nerdctl`, `container cp` and `compose cp`.
An operand with a colon after a name that is no path (`web:/etc/passwd`) is the container's.

- What it copies out lands on this machine, and is judged as any write is.
- What it copies in is read, so a key there is `read_secret`.
- `-` is the input or the output of a tar.
- A dynamic operand may be either.

## Clusters

### kubectl and oc

`kubectl` and `oc` destroy with these commands:

- `delete` of anything, with the reason naming a namespace, `--all` or `-A`;
- `drain`;
- `scale --replicas=0`;
- `replace --force`;
- `apply --prune`;
- `apply --force`, which deletes an object it cannot patch and creates it again.

`--force-conflicts` is not `--force`.
A Go boolean is off when the last one is known to be off (`--force=false`).

`--dry-run=client` and `=server` only rehearse, and are safe.
The last one written counts, before the command or after it.
kubectl reads its command's flags on either side, and one it does not take there runs nothing.

A replica count is read as Go reads an integer.
So `0`, `00`, `0x0`, `0b0`, `0o0` and `0_0`, with a sign, are all zero.
A count that is not a plain decimal and not a zero is `unknown`.
So is a dynamic one.

`kubectl` is also read under other names:

- behind `microk8s`, `k3s`, `k0s` (also as `k0s kc`) and `minikube kubectl --`;
- as `kubecolor`, which colours its output;
- as `microk8s.kubectl`.

`oc adm drain` is kubectl's `drain`.
`oc adm prune` deletes old images, builds or deployments once `--confirm` is on.
Without it the command only lists them.

### helm and the cluster tools

`helm uninstall` destroys unless `--dry-run` is given.
That `--dry-run` must not be `--dry-run=false`, nor a dynamic value (`--dry-run=$DRY`).
`helm uninstall` has other forms:

- `delete`, `del` and `un`;
- as `helm3`, `microk8s helm`, `microk8s helm3`, `microk8s.helm` and `microk8s.helm3`.

These destroy too:

- `helmfile destroy` (also `delete`);
- `kind delete cluster`;
- `minikube delete` and `minikube node delete`;
- `k3d cluster delete` (also `node` and `registry`).

### Tools that deploy to a cluster

- `argocd`: `delete`, `rm` and `delete-resource` among the first words.
- `flux delete` and `flux uninstall`.
- `nomad`: `delete` or `purge` among the first words, and `job stop -purge`, which deletes the job.
- `skaffold delete` and `tilt down`.

## Infrastructure

### terraform and tofu

`terraform` and `tofu` destroy with these commands:

- `destroy`;
- `apply -destroy`;
- `apply -replace=ADDRESS` (also `-replace ADDRESS`), which destroys what it names to create it again;
- `state rm`, unless `-dry-run`. What leaves the state is no longer managed;
- `workspace delete`. A workspace's state goes with it.

`-destroy` is a Go flag.
So `-destroy`, `--destroy` and `-destroy=true` count, and `-destroy=false` does not.
Any `-destroy` turned on before `--` counts, even with a `=false` after it.
It counts so since a value option may have taken that word.
`plan -destroy` and `plan -replace` are safe.

### Arguments from the environment

terraform puts the words of `TF_CLI_ARGS` in front of its command's own.
It does the same with `TF_CLI_ARGS_apply` for `apply`.
So the values the line gives them where terraform runs are read as arguments of `apply`.
The line may give them in these ways:

- a prefix assignment (`TF_CLI_ARGS=-destroy terraform apply`);
- `env TF_CLI_ARGS=…` and `sudo TF_CLI_ARGS=…`;
- an assignment or `export` earlier in the line, which may set a variable that is already exported.

The rest of this section is how the guard follows such variables along the line.
It applies to every variable a program reads as arguments or a command, such as `TF_CLI_ARGS`, `GIT_SSH_COMMAND` and `PAGER`.

### Appends

An append (`NAME+=x`) to such a variable is joined to each value the line gave it.
That counts back to the last time the line surely gave it one.
The guard keeps the newest eight distinct values.
The values before that one are not what the variable holds.
So what the two make is read.

The cost is bounded:

- The values of other variables in between are looked through at sixty-four for each value the line noted. So a line of appends is read in linear time.
- Past that there are more values, and the append is also dynamic.
- A value an append makes past 256 bytes is dynamic. So a line of appends does not make values as long as the line.

Two appends are dynamic:

- the append to one path a variable holds;
- the append to a command line the line did not give in full (`unknown`). What is appended is still read as a command line.

### Values the line surely gives

Each value is noted with whether the line surely gave it.
A value is not sure in these places:

- in a branch, a subshell, a function body or a loop;
- after `&&` or `||`;
- as a command's own;
- by a declaration or a statement that may fail.

When none of the values the variable holds is sure, the append may be to what the environment gave it.
So the appended text alone is one more value of it.
And a command line before it is one the guard cannot read.

The values an append that surely runs makes are the ones the line surely gives from then on.
The next append is joined to them, and to none before.

### Declarations that may fail

A declaration that may fail sets nothing the line can count on.
These may fail:

- `local` outside a function. bash and dash refuse it. In a function body the line is not sure of anything;
- `export`, `declare`, `typeset` and `readonly` given an option the guard does not know;
- a dynamic word that is no assignment, which may be an option. It is read up to the first name.

The guard knows these options:

| Builtin | Options it knows |
| --- | --- |
| `export` | `-n` |
| `declare` and `typeset` | `-a`, `-A`, `-g`, `-i`, `-l`, `-r`, `-t`, `-u`, `-x`, and `+i`, `+l`, `+t`, `+u`, `+x` |
| `readonly` | `-a` and `-A` |

It does not count `-f`, `-F` or `-p`, which name or print instead of setting.

### Redirects that may fail

A statement whose redirect may fail is not run.
The shell does not run a group, a command or a declaration whose redirect fails.
So what such a statement gives a variable is not surely what the variable holds after it.

Only three redirects are relied on not to fail:

- a close (`>&-`, `<&-`, `3>&-`, `0<&-`);
- a here-document or a here-string;
- a file redirect (`>`, `>>`, `>|`, `<`, `&>`, `&>>`) to exactly `/dev/null`.

Each must be on a descriptor 0 to 9, or none.

Every other redirect may fail:

- a file. It may not exist, or not be one the line may open, `/dev/stdout` and `/dev/stderr` included;
- a dynamic word;
- a descriptor above 9, or a `{name}` the shell picks;
- every copy of a descriptor (`>&2`, `2>&1`, `<&3`, `9>&8`).

A copy may fail since the line does not track which descriptors are open.
An `exec` may have closed one (`exec >&-`) or failed to open one (`exec 3</nonexistent`).
And bash goes on after a failed `exec` redirect.

### Read-only variables and attributes

A variable the line made read-only keeps what it held when an assignment after it fails.
That covers `readonly`, `declare -r`, `typeset -r` and `local`.
So the value that assignment gives is one more the variable may hold.
And the value it held stays one it may hold.
A dynamic name may be any of them.

An attribute may change the value a variable is given:

- `declare -l` and `-u` change the case of its letters;
- `-i` changes the number it is made;
- `-A` makes it an array;
- `-n` changes the name it stands for.

From the declaration on, such a variable holds the value it is assigned and one more.
For `-l` and `-u`, the one more is its letters in the other case.
For the others it is a dynamic value.
So the value as written is never lost.

A dynamic word of the declaration may be any variable.
One before the names may be the options of them.
It takes no value away either.

### Unset and namerefs

`unset`, `export -n`, `declare +x` and `env -u` can take `ZIPOPT` and `ZIP` out of what `zip` is given.
That leaves `zip` to read the other.
So what either holds is dynamic.

The target of a `declare -n` is a variable that may be assigned through its name.
So what it holds is one more dynamic value.
So is the variable a plain name is assigned to a nameref (`declare -n R; R=ZIPOPT`).

### Special builtins

A prefix assignment in front of a special builtin outlives the command in a POSIX shell.
The special builtins are `:`, `.`, `eval`, `exec`, `export`, `set`, `trap`, `unset` and the rest of POSIX's.
So the value is also one more the variable may hold after it.

### Variables set from what the shell reads

`mapfile` and `readarray` run the callback `-C` names as a command.
The name may come in a bundle, joined, or as the next word.
The callback gets dynamic arguments, as the hooks of `aria2c` are run.

An `export TF_CLI_ARGS` of a name the line gave no value it reads is a dynamic value.
The same holds for `declare -x` and `typeset -x`.
The value is dynamic since `read`, `mapfile` or `printf -v` may have set it.

Those three set such a variable themselves, also behind `builtin` and `command`:

- What `read` and `mapfile` put in it is dynamic.
- What `printf -v` puts in it is what it prints, when its format is plain text, `%s` and `%%`, and every word it is given is known.
- Otherwise what `printf -v` puts in it is dynamic.
- It is always dynamic when the format, repeated for the words it has no place for, would be longer than the longest line.

A dynamic name may be any variable.

### Other ways the running shell sets a variable

Other ways to set a variable to what only the running shell knows are read as `read` is:

- bash's `wait -p NAME`, the process id of a job. The `-p` is found in a bundle of options (`-fp NAME`), with its name stuck to it (`-pNAME`), and only among the options. So `wait -- -p NAME` waits;
- `coproc NAME { … }`, the descriptors of the coprocess. But `coproc NAME cmd` runs a program called `NAME`. And a bare `coproc` sets `COPROC`, which nothing reads;
- `exec {NAME}>file`, and any command's `{NAME}` stuck to a redirect: the descriptor it opens;
- an arithmetic assignment or count: `((NAME=1))`, `((NAME++))`, `$((NAME=1))`;
- `let NAME=1`. It reads each word as `(( … ))` does, and sets nothing for one that is no arithmetic, as `let GLOBIGNORE=` does not;
- zsh's `print -v NAME`;
- zsh's `zparseopts`: the array `-a` and `-A` name, and each `=NAME` of a spec.

A word of `wait`, `print`'s options or `zparseopts` that is dynamic may name any variable.

Every `NAME` is the variable `read NAME` would set.
So `wait -p LD_PRELOAD; ls` is `unknown`, "loads a library into the program".
And `wait -p pid; echo $pid` and `exec {fd}>out.log` are safe.

### Arithmetic in tests

`[[ … ]]` reads the operands of `-eq`, `-ne`, `-lt`, `-le`, `-gt` and `-ge` as arithmetic.
So `[[ NAME=1 -eq 1 ]]` and `[[ a[NAME=1] -lt 1 ]]` set `NAME`.
The guard does not look for the name.
The line is `unknown`, "may set a variable in a test's arithmetic", when such an operand holds `=`, `++` or `--`.
That counts an operand that is no arithmetic expansion; an expansion is read where it stands.
`[[ x =~ re ]]` sets `BASH_REMATCH`, which nothing reads.

### printf

`printf` sets a variable as bash reads its options:

- only the words before the format are options;
- `--` ends them;
- `-v NAME` and `-vNAME` set the variable, the last of them;
- any other word that starts with `-` before the format is an invalid option, so `printf` sets nothing.

A word before the format that is dynamic may be `-v`.
An example is `printf "$o" NAME %s x` with `o=-v`.
So the line is `unknown`, "sets a variable only known when it runs", in one case.
The case is when a name and a format follow it, and the name is dynamic or is one the guard keeps the value of.

For `printf -v`, `read` and `mapfile`, the element of an array (`NAME[1]`) is not surely the variable.
The variable may hold what it did.
`builtin` takes a `--` before the name of the builtin it runs, as `command` takes its options.

### Windows: env.exe, Start-Process, `$env:` and `set`

Git for Windows' `env.exe` is read as `env` is, in cmd and PowerShell.

A PowerShell `Start-Process -Environment` is given a table of variables.
They are read as the own variables of the started program, `NODE_OPTIONS` among them, for these programs:

- node;
- a runner that starts it: `npm`, `npx`, `pnpm`, `yarn`, `corepack`;
- a shell: `cmd`, `powershell`, `pwsh`, `bash`, `sh` and the other shells, by name or by path, with or without `.exe`;
- a wrapper that runs the program after it: `env`, `wsl`, `timeout`, `xargs` and the others the guard reads;
- a dynamic program.

Any other program starts nothing the guard reads.
So `Start-Process notepad -Environment @{ NODE_OPTIONS = … }` is read as `notepad` alone.

PowerShell's `$env:TF_CLI_ARGS = '…'` is read the same.
So are cmd's `set TF_CLI_ARGS=…` and `set "TF_CLI_ARGS=…"`.
Their names are matched in any case, as Windows reads them.

These give a dynamic value:

- `Set-Item` or `New-Item` of `env:`, a wildcard name too;
- `[Environment]::SetEnvironmentVariable`;
- `+=`;
- `set /p`.

### What such a value does to `apply`

A dynamic value makes `apply` `unknown`.
The exception is a known value beside it that destroys.
That one destroys whatever the other holds.
`TF_CLI_ARGS_plan` does not reach `apply`.

### terragrunt

`terragrunt` is read the same, `-replace` and `TF_CLI_ARGS` included.
The same reading holds since terraform gets its arguments and its environment.
Each command is read like terraform reads it (`terragrunt state rm x`, `workspace delete`).
That holds also behind `run-all` and `run --all --`.

The command is the own word of terragrunt after `run-all`, `run` or `exec`.
Or else it is the first word after `--`, or `terraform` behind `exec --`.
The options that take a value are skipped (`--queue-include-dir`, `--parallelism`).

### Other stacks

- `pulumi destroy` (also `down` and `dn`), unless `--preview-only`. Such a destroy flag is a Go-style flag that `--preview-only=false` or a dynamic value turns off.
- `pulumi stack rm` and `pulumi state delete`.
- `cdk destroy` and `cdktf destroy`.
- `sst remove`.
- `serverless remove` (also `sls`).
- `vagrant destroy`.
- `sam delete`.

## Cloud

### The cloud CLIs

Each CLI has a table of delete verbs in `detect/resources/`.
The table also lists the options before the command that take a value.
So a new CLI is a few lines.

| CLI | What destroys |
| --- | --- |
| `aws` | `s3 rm` (the reason says when it is `--recursive`), `s3 rb`, `s3 sync --delete`, `terminate-*`, `delete-*`, `batch-delete-*`, `purge-*`, `schedule-key-deletion`, `deregister-image`, `close-account`, `release-address`, `release-hosts` |
| `gcloud` | a `delete`, `delete-*`, `bulk-delete` or `destroy` among the first words; `storage rm`; `storage rsync` with `--delete-unmatched-destination-objects` |
| `gsutil` | `gsutil rm`, `rb` and `rsync -d` |
| `az` | `delete`, `delete-*`, `purge`, `storage remove` |
| `doctl` | `delete`, `delete-*`, `d`, `rm` |
| `flyctl` and `fly` | `destroy`, `delete`, `rm` and `remove` under any word, so `m rm`, `vol rm` and `apps rm` are read too |
| `vercel` | `remove`, `rm`, `del`, also `env rm`, `project rm` and `blob store rm` |
| `heroku` | `apps:destroy`, `addons:destroy`, `pg:backups:delete` |
| `wrangler` | `delete` at any depth, `kv:namespace delete` |
| `firebase` | `…:delete`, `…:remove` and `…:uninstall`, as in `database:remove` and `ext:uninstall`; `database:set`, which replaces what is at a path; `hosting:disable` |
| `hcloud` | `delete`, and `rebuild`, which wipes a server's disk |
| `scw` | its delete verbs |
| `oci` | `delete`, `bulk-delete`, `terminate` |
| `eksctl` and `kops` | `delete` |
| `openstack` | `delete`, `purge` |
| `linode-cli` | `delete`, and `obj rm` and `rb` |
| `exo` | `delete`, `del`, `rm` |
| `ibmcloud` | `delete`, `rm`, and verbs that end in `-delete` or `-rm`, as in `service-instance-delete` |
| `amplify` | `amplify delete` and `amplify env remove` |
| `azd` | `azd down` |
| `eb` | `eb terminate` |
| `multipass` | `multipass delete` and `purge` |
| `consul` | `kv delete` and every other `delete` |

Notes on the table:

- For `aws`, `--dry-run` and the `--dryrun` of `s3` make a command safe. A later `--no-dry-run` turns it off, since the CLI takes the last.
- For `gcloud`, the first words do not count a release track (`alpha`, `beta`, `preview`) in front of the group.
- `gsutil rsync -d` and `aws s3 sync --delete` match the `storage rsync` option of `gcloud`.

### A verb that makes or sets one thing

A verb that makes or sets one thing takes a name after it, never a verb.
Those verbs are `create`, `new`, `put`, `set`, `*-create` and `create-*`.
So `argocd app create delete`, `consul kv put delete x` and `ibmcloud resource service-instance-create delete-me` are safe.

### Repositories and sites

- `gh` and `glab`: `delete` and `delete-*` after a group (`repo delete`, `release delete`, `release delete-asset`). Not `alias delete`, which removes the own shortcut of the CLI.
- `gh` and `glab` `api` with a DELETE method: `-X DELETE` or `--method DELETE`, in any case. Also `--method=DELETE` and `-XDELETE`. The last one given counts. A dynamic method is `unknown`.
- `netlify`: `…:delete` and `…:unset`.
- `supabase`: `delete`.

### Object stores

- `rclone`: `purge`, `delete`, `deletefile`, `cleanup`.
- `s3cmd`: `rb`, `del`, `rm`.
- MinIO's `mc`: `rb`, `rm`. Also as `mcli`, its name where `mc` is Midnight Commander.

Each is safe with `--dry-run`, and rclone's and s3cmd's `-n`.
The last one given counts.

## The clouds' PowerShell modules

### `Remove-` cmdlets

In PowerShell, a `Remove-` cmdlet whose noun starts with a cloud module's prefix deletes in that cloud.
The prefixes are these:

| Cloud | Prefixes |
| --- | --- |
| Azure | `Az`, with `AzureRM`, `Azure` and `AzureAD` |
| AWS | every service prefix of the AWS Tools: `EC2`, `S3`, `RDS`, `IAM`, `CFN`, `KS`, `QLDB`, `SC`, `CA`, `CS` and the rest |
| Google Cloud | `Gc` (`Gce`, `Gcs`, `GcSql`, `Gcd`), `Gke` and `Bq` |
| Microsoft Entra and Microsoft 365 | `Mg` (Microsoft Graph), `Entra` and `Msol` |

The AWS prefixes are taken from AWS Tools 5.0.327, with the services earlier versions shipped.
They are listed in `detect/resources/cmdlet_tables.rs`.

So these are `destroy_resources`, whatever their parameters:

- `Remove-AzResourceGroup -Name rg -Force` and `Remove-AzVM`;
- `Remove-EC2Instance` and `Remove-S3Bucket -DeleteBucketContent`;
- `Remove-GcsBucket` and `Remove-BqDataset`;
- `Remove-MgUser`.

They are read in these places:

- as a pipeline's last stage (`Get-AzResourceGroup | Remove-AzResourceGroup -Force`);
- in a block (`ForEach-Object { … }`, `foreach`, `Invoke-Command`);
- behind a module's qualifier (`Az.Resources\Remove-AzResourceGroup`);
- in `pwsh -c` from another shell.

A resource group, a bucket or an account is several resources at once.
The line cannot tell a scratch one from one that matters.
So no named target makes it safe.

The name is read in any case, as PowerShell reads it.
So a noun of another module that starts like a prefix is told apart by name.
Examples are `Remove-SmbShare`, `Remove-DscConfigurationDocument`, `Remove-RDSessionCollection` and `Remove-OrganizationRelationship`.
More are `Remove-LocalUser`, `Remove-ADComputer`, `Remove-CDDrive` and `Remove-RsCatalogItem`.
That holds unless a longer AWS prefix starts it too.

Some cmdlets only change what this machine is signed in to.
They stay safe: `Remove-AzContext`, `Remove-AzAccount`, `Remove-AzureRmAccount`.
So do listing and creating (`Get-AzVM`, `Get-S3Bucket`, `New-AzResourceGroup`).

`-WhatIf` does not make one safe.
A quoted `'-WhatIf'` is a value, and the guard reads the two as the same word.

### `Clear-` and `Reset-` of Azure, Google Cloud and Microsoft

Other verbs of those modules destroy too, and are `destroy_resources` the same way.
A `Clear-` or `Reset-` cmdlet of Azure, Google Cloud, or Microsoft Entra and Microsoft 365 wipes what a resource holds, or sets it back.
Examples:

| Cmdlet | What it does |
| --- | --- |
| `Clear-AzRedisCache` | flushes a cache |
| `Reset-AzRedisCache` | reboots it |
| `Reset-AzBatchComputeNode` | reimages a node |
| `Reset-GcSqlSslConfig` | deletes an instance's client certificates |
| `Clear-MgDeviceManagementManagedDevice`, `Clear-MgBetaDeviceManagementManagedDevice` | wipe a device |
| `Reset-MgUserAuthenticationMethodPassword`, `Reset-EntraStrongAuthenticationMethodByUpn` | reset a way to sign in |

Some nouns of those modules, read whole, are left out.
They only set a setting back, flush a cache of responses, reset a counter, reboot a gateway, or take a reaction or a presence off.
Examples are `Clear-AzCdnEndpointContent`, `Reset-AzVirtualNetworkGateway` and `Reset-AzureADMSLifeCycleGroup`.
More are `Clear-MgChatMessageReaction`, `Clear-MgUserPresence` and `Reset-EntraLifeCycleGroup`.

A setting that watches a database is not one of them.
Some cmdlets remove auditing, threat protection or vulnerability assessment settings.
They act on a server, a database, a workspace or a pool.
Others remove a rule baseline tuned by hand.
These destroy as `Remove-AzSqlServerAudit` does:

- `Reset-AzSynapseSqlAuditSetting`;
- `Reset-AzSynapseSqlAdvancedThreatProtectionSetting`;
- `Clear-AzSqlServerVulnerabilityAssessmentSetting`;
- `Clear-AzSqlDatabaseVulnerabilityAssessmentRuleBaseline`.

The lists are checked against three sources:

- the Az 16.5.0 reference;
- Google's module;
- the command metadata of Microsoft Graph.

A noun of those prefixes that no list names stays risky, since its prefix is its cloud's.

### `Clear-` and `Reset-` of AWS

AWS's prefixes are short, and other modules' nouns start like them.
For example, SharePoint's `Clear-SPLogLevel` starts like `SP`.
And most of AWS's `Reset-` cmdlets set one attribute back.
So an AWS `Clear-` or `Reset-` is read by its whole name.
The names come from the AWS Tools v5 cmdlet reference and the API operation each calls.

These destroy:

- the ones that wipe data: `Clear-SQSQueue` purges a queue, `Clear-EVBConnection` takes a connection's stored authorization off, `Reset-NEPTGGraph` empties a graph, `Reset-RDSDBCluster` backtracks a database, `Reset-WKSWorkspace` rebuilds a workspace;
- the ones that reset a credential: `Reset-DSUserPassword`, `Reset-IAMServiceSpecificCredential`;
- the ones that reset a set of values tuned by hand: `Reset-RDSDBParameterGroup`, `Reset-ACTLandingZone`.

The rest stay safe.
Examples are `Reset-EC2ImageAttribute`, `Reset-EC2EbsDefaultKmsKeyId`, `Reset-SSMServiceSetting`, `Clear-AGStageCache`, `Reset-CBProjectCache` and `Clear-SPLogLevel`.
A new AWS cmdlet of those verbs is safe until it is listed.

### `Unregister-` and `Disable-`

An `Unregister-` cmdlet of AWS is one of its deregister or disassociate verbs.
Examples are `Unregister-EC2Image`, `Unregister-ECSTaskDefinition` and `Unregister-ELB2Target`.
One of Azure takes a provider or a server off a subscription (`Unregister-AzResourceProvider`).
Google's and Microsoft Graph's modules have none.

A `Disable-` cmdlet is one when its noun names a key or a backup.
Such a noun is a noun that ends in `Key` or `Keys`, or holds `Backup` or `Retention`.
Examples are `Disable-KMSKey`, `Disable-AzRecoveryServicesBackupProtection` and `Disable-AzStorageDeleteRetentionPolicy`.
`Disable-KMSKeyRotation` is not one.

### Other AWS verbs that destroy

AWS also destroys under other verbs, each cmdlet read by its name:

- `Stop-EC2Instance` with `-Terminate`. The switch is read by any prefix of its name, in any case. `-Terminate:$false` or `:0` is off. A dynamic value, and a splat, may turn it on, and the finding then says it may.
- Every `Stop-` cmdlet named for one of AWS's terminate operations. Examples are `Stop-EBEnvironment`, `Stop-EMRJobFlow`, `Stop-ASInstanceInAutoScalingGroup`, `Stop-SWFWorkflowExecution`, `Stop-BATServiceJob`, `Stop-EDRSRecoveryInstance` and `Stop-SSMSession`, and the rest.
- `Close-ORGAccount`, which closes an account.
- The deletes AWS names with another verb, listed below.
- `Request-KMSKeyDeletion`, which schedules a key's deletion.

The deletes AWS names with another verb are these:

- `Uninstall-SWFWorkflowType`;
- `Dismount-FSXAndDeleteS3AccessPoint`;
- `Unlock-BAKRecoveryPoint`;
- `Start-TFRRemoteDelete`;
- `New-PERSDataDeletionJob`;
- the batch deletes `New-BCMPCDeleteBillScenarioCommitmentModification`, `New-BCMPCDeleteBillScenarioUsageModification` and `New-BCMPCDeleteWorkloadEstimateUsage`;
- `Set-SMDeleteClusterNode`;
- `Group-CHMVODeletePhoneNumber`;
- `Start-EBEnvironmentRebuild`;
- `Invoke-NEPTFastReset`.

A `Stop-` that cancels stays safe (`Stop-KMSKeyDeletion`, `Stop-SSMCommand`, `Stop-CFNUpdateStack`).
`Stop-EC2Instance` without `-Terminate` stops instances, and stays safe.
That holds also with a variable as an argument (`-InstanceId $id`), whose value is a value whatever it holds.
`Stop-AzVM` and `Get-EC2Image` stay safe too.

### Default parameter values and piped objects

PowerShell also binds a parameter the line does not write from `$PSDefaultParameterValues`.
A key written out that names the switch is given to the cmdlet as written (see [What cannot be read is risky](unknown-values.md#what-cannot-be-read-is-risky)).
So `'*:Terminate' = $true` terminates, and `= $false` does not.

A line may set the table in another way.
Such a way is a key with a wildcard in its parameter (`'Stop-EC2Instance:T*'`), or a dynamic key.
It is also `Set-Variable` by the variable's name, or by a dynamic name.
Then a key may reach `Stop-EC2Instance:Terminate`.
So a `Stop-EC2Instance` that does not name the switch may terminate, and the finding says so.
A default set before the line, in a profile, is not the line's.

Nor does the guard read the properties of objects piped to the cmdlet.
The AWS Tools bind those by property name.
But the current AWS Tools (v4 and v5) have no `-Terminate` on `Stop-EC2Instance` at all.
And reading every piped one as a terminate would flag `Get-EC2Instance | Stop-EC2Instance`.

### Exchange's mobile devices

Exchange's cmdlets for mobile devices destroy off the machine too.
Their nouns are `ActiveSyncDevice`, which starts like the AWS prefix `act`, and its newer name `MobileDevice`.

- `Clear-ActiveSyncDevice` and `Clear-MobileDevice` wipe the phone.
- A `Remove-` one takes a device, or a rule for devices, off the organization.
- Listing them stays safe.

### What stays safe

A program whose name has an extension (`clear-cache.cmd`) is found on the path, and is no module's cmdlet.

The cmdlets that only change the module's settings on this machine stay safe:

- `Clear-AzContext`, `Clear-AzDefault`, `Clear-AzConfig` and `Disable-AzContextAutosave`;
- AWS's own `AWS` noun: `Clear-AWSCredential`, `Clear-AWSHistory`.

Other modules' cmdlets of these verbs whose noun starts like a prefix stay safe too:

- `Clear-Content`, which is judged as a write;
- `Clear-PcsvDeviceLog`;
- `Reset-ComputerMachinePassword` and `Reset-ADServiceAccountPassword`;
- `Unregister-ScheduledTask`, `Unregister-ScheduledJob` and `Unregister-SecretVault`;
- `Disable-ScheduledTask` and `Disable-MMAgent`.

## Verbs that destroy under another name

### A verb family where a name stands

Some delete verbs are read as a family, by their prefix.
They are `delete-*` for `gcloud`, `az` and `doctl`, and `purge-*` for `az`.
Such a word is a verb only where a verb can be.
After a verb that takes operands (`deploy`, `create`), such a word is the name of what that verb makes.
So these are safe:

- `gcloud functions deploy delete-user`;
- `doctl compute droplet create delete-me`;
- `gcloud functions call delete-user`;
- `gcloud sql instances patch delete-db`, also after `cancel`, `pause` and `resume`.

A whole delete verb is still read there (`gcloud deploy targets delete t`, `gcloud logging logs delete x`).
The verb is read since some of those verbs are also groups.
The word `run` is a group in gcloud (`gcloud run services delete`), so a name after it is still read as a verb.
So `gcloud scheduler jobs run delete-old` is a false alarm.

### Scaling to nothing

Some verbs destroy under another name.
Scaling a service to nothing takes it down as a delete would:

- `fly scale count 0`, also `web=0` for a process group;
- `heroku ps:scale web=0`, also `scale` and `dyno:scale`, with a size after `:`;
- `aws ecs update-service --desired-count 0`;
- `aws autoscaling set-desired-capacity --desired-capacity 0`;
- `aws autoscaling update-auto-scaling-group` with a `--desired-capacity` or `--max-size` of 0;
- `az vmss scale --new-capacity 0`;
- `az aks scale` and `az aks nodepool scale --node-count 0`;
- `gcloud compute instance-groups managed resize --size 0`, also behind `alpha`, `beta` and `preview`;
- `gcloud container clusters resize --num-nodes 0`, also behind `alpha`, `beta` and `preview`;
- `eksctl scale nodegroup --nodes 0`, also `-N`, `--nodes-max` and `-M`.

These name no target.
What they scale is named by an option of each command's own (`--service`, `-n`).
The command `fly scale count` reads its counts from its operands, not from the values of its options (`--max-per-region 0`).

A count is read as kubectl's is.
These are `unknown`: a dynamic count (`web=$N`), and a heroku decrease (`web-1`), which may leave none.

### Complete deployments

`az deployment group create --mode Complete` deletes every resource of the group its template does not list.
So does the older `az group deployment create`, in any case.
A dynamic mode is `unknown`.
`what-if` only shows it.

### Rehearsal flags

A rehearsal flag (`--dry-run`, `--preview-only`) or `--help` is read only before `--`.
It is not read as the value of an option that takes a value.
The pflag package and Go's flag package hand that option the next word, even when it starts with `-`.
So `kubectl delete ns prod --cache-dir --dry-run=server` still deletes.

The flag counts only with a value known to say yes.
A dynamic value may be `false`.
So `helm uninstall api --dry-run=$DRY` is risky, and so is PowerShell's `--dry-run=$false`.

## Dynamic words, and what is not read

### Dynamic command words

A dynamic command word is `unknown`, since the line may be any of the above.
Examples are `docker $cmd`, `kubectl "$@"`, `aws s3 $verb`, `gcloud projects $verb prod`, `kind delete $what` and `terragrunt run-all $cmd`.

Some cloud CLIs read a verb at any depth.
For them, a word behind a verb that only reads, creates, copies, runs or changes one thing is that verb's operand.
So it stays safe, as in `gcloud compute instances describe $vm`.
These verbs count:

- the `get-`, `add-`, `create-`, `update-`, `set-` and `list-` verbs;
- `put`, `submit`, `access`, `use`, `link`;
- `cp`, `mv`, `rsync`, `upload`, `download`;
- `publish`, `connect`, `activate`, `build`, `pull`, `promote`, `redeploy`;
- `tail`, `dev`, `execute`, `authenticate`, `invoke`.

So is the word after a heroku `topic:command`, which is a leaf verb too.
So `heroku config:set $(cat .env)` is safe.

A word that is a group in a CLI that reads it (`gcloud run`, `gcloud projects`) is not one of them.
The word after it is still a verb.
A word that is an assignment (`FOO=$BAR`) is never read as a verb.

The options of each CLI that take a value are listed.
A boolean flag is never in a list.
A flag listed by mistake would eat the command word after it (`cdk --json destroy`).

### What is not read

These are not read, so the caller has to account for them:

- A verb that deletes under another name:
  - `kubectl patch` removing finalizers;
  - `terraform apply` of a plan that destroys, and `terraform taint`;
  - `aws s3 mv`;
  - `rclone sync`, which deletes at the destination what the source lacks;
  - a cloud module's cmdlet of another verb, `Unregister-EC2Image` or `Stop-EC2Instance -Terminate`.
- A program run on another machine (`ssh host docker system prune`, `docker exec c rm -rf /`, `kubectl exec p -- rm -rf /`).
  A delete of files `ssh` runs there is read, as [`delete`](databases.md#a-delete-ssh-runs-on-another-machine).
- A command a tool reads from a file or its environment:
  - `TF_CLI_ARGS` set before the line, or exported by `set -a` and then set by `read`;
  - a `kubectl` plugin;
  - a shell alias.
- A `gh api graphql` mutation that deletes.
- A resource named like a whole delete verb behind a verb that does not make or set it. So `gcloud functions deploy delete` reads as a delete, because the guard cannot tell the verb from a name that follows.
