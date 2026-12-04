//! What a program that runs something in another place is given to reach
//! this machine with: the host paths a container mounts (`docker run -v`,
//! `--mount`, a build's volumes and secrets, a service's mounts), what a
//! container is given that reaches the machine with no path (every privilege,
//! the processes or the network of the machine, a disk, a capability, a
//! confinement turned off), the files `docker cp` copies from and to, and the
//! configuration file `ssh` reads (`-F`), whose commands the guard does not
//! see; and the files OpenSSH's programs write.

use super::resources::{self, ENGINE_VALUES};
use super::Checker;
use crate::launch::{cargo_config_file, ssh_config_file, ssh_written_files};
use crate::path::{Access, Place};
use crate::unit::{may_split, option_start, written_option, Arg, Unit};
use crate::{Rule, Shell};
use std::collections::HashSet;

/// The short options of `docker run` (and of podman's and nerdctl's, and of
/// compose's `run`) that take a value, so that the letters of a value in a
/// cluster are not read as options. A letter that is no option of a program
/// only makes a word after it a value, which only makes the line riskier.
const RUN_VALUED: &str = "acehlmnpuvw";

/// The long options of `run` that take no value (docker's, podman's,
/// nerdctl's and compose's), the global ones their cobra command accepts
/// after `run` among them (`--remote`, `--syslog`, `--noout` and
/// `--transient-store` of podman, `--debug`, `--debug-full`, `--experimental`
/// and `--kube-hide-dupe` of nerdctl, docker's `--debug`, `--tls` and
/// `--tlsverify`). Any other takes the next word, whatever it
/// looks like (pflag gives an option that takes a value the next word even
/// when it starts with `-`): one that takes none would make the image its
/// value, and a `-v` after it the container's own.
const RUN_FLAGS: &[&str] = &[
    "build",
    "debug",
    "debug-full",
    "detach",
    "disable-content-trust",
    "env-host",
    "experimental",
    "help",
    "http-proxy",
    "init",
    "insecure-registry",
    "interactive",
    "kube-hide-dupe",
    "no-deps",
    "no-healthcheck",
    "no-hostname",
    "no-hosts",
    "no-TTY",
    "noout",
    "oom-kill-disable",
    "passwd",
    "privileged",
    "publish-all",
    "quiet",
    "quiet-pull",
    "read-only",
    "read-only-tmpfs",
    "remote",
    "remove-orphans",
    "replace",
    "rm",
    "rmi",
    "rootfs",
    "service-ports",
    "sig-proxy",
    "syslog",
    "tls",
    "tls-verify",
    "tlsverify",
    "transient-store",
    "tty",
    "unsetenv-all",
    "use-aliases",
    "use-api-socket",
    "with-registry-auth",
    "no-resolve-image",
];

/// The long options of `run` that a program may read with a value or without
/// one (`--pull` and `--systemd` of podman, nerdctl's `--unpack`, compose's
/// `--quiet-build`, which is a flag or takes a value by version): both
/// readings are judged, and a mount either finds is one.
const RUN_EITHER: &[&str] = &["pull", "quiet-build", "systemd", "unpack"];

/// What mounting the Docker socket is spelled as: what `--use-api-socket`
/// gives the container.
const API_SOCKET: &str = "/var/run/docker.sock:/var/run/docker.sock";

/// What a word of the options of a container's `run` gives to mount.
enum Given {
    /// The value of `-v` (`--volume`).
    Volume(Arg),
    /// The value of `--mount`.
    Mount(Arg),
    /// The value of `--secret`, whose `type=file` is a file of the machine.
    Secret(Arg),
    /// A word only known when it runs where the options are read, which may
    /// be any of them (`$OPTS`).
    Unread(Arg),
    /// The word where the image stands, after an option that makes it the
    /// root file system of the container (`--rootfs`): a path of the machine.
    Rootfs(Arg),
    /// An option that gives the container the machine without a path: what
    /// the container then is (`has every privilege of this machine`).
    Reach(&'static str, Arg),
    /// The value of `--device` (`SOURCE[:TARGET][:OPTIONS]`).
    Device(Arg),
}

/// What the line says the folder it is in is called, by shell: whether
/// `$PWD` (`%CD%`) is still the folder (the line sets no variable of that
/// name, and has not moved to a name that may hold code), and whether `pwd`
/// is the command that prints it (the line defines no function or alias of
/// that name).
#[derive(Clone, Copy)]
struct Folders {
    shell: Shell,
    variable: bool,
    command: bool,
}

impl Checker<'_> {
    /// A container that mounts a path of this machine (`docker run -v
    /// /:/host`) runs a command that reads and changes it, which the line
    /// does not show: a mount beyond the workspace, or one only known when
    /// it runs, is `unreadable`, as bubblewrap's binds are.
    pub(super) fn mounts(&mut self, unit: &Unit, key: &str) {
        let key = resources::read_as(key);
        let folders = self.folders(unit.shell);
        let given = if let Some(options) = run_options(key, &unit.args) {
            given_mounts(unit, options)
        } else if let Some(options) = scanned_options(key, &unit.args) {
            scanned_mounts(unit, options, build_options(key, &unit.args).is_some())
        } else {
            return;
        };
        let mut sources = Vec::new();
        for given in given {
            match given {
                Given::Reach(words, word) => {
                    self.add(
                        Rule::Unreadable,
                        format!("runs a command in a container that {words}"),
                        Some(&word),
                    );
                }
                Given::Device(value) => {
                    if let Some(words) = self.device_reach(unit, &value) {
                        self.add(
                            Rule::Unreadable,
                            format!("runs a command in a container that {words}"),
                            Some(&value),
                        );
                    }
                }
                Given::Volume(value) => sources.extend(volume_source(&value, folders)),
                Given::Mount(value) => sources.extend(mount_source(&value, folders, false)),
                Given::Secret(value) => sources.extend(mount_source(&value, folders, true)),
                Given::Unread(word) => sources.push(word),
                // `PATH[:O]`: the overlay the options after the path ask for.
                Given::Rootfs(word) => sources.push(match word.known() {
                    Some(text) => Arg::Known(first_field(text).to_string()),
                    None => word,
                }),
            }
        }
        for source in sources {
            if let Some(place) = self.beyond_workspace(unit, &source) {
                self.add(
                    Rule::Unreadable,
                    format!(
                        "runs a command in a container that mounts {}",
                        place.words()
                    ),
                    Some(&source),
                );
            }
        }
    }

    /// What a build sends to the builder, which may be a daemon on another
    /// machine (`DOCKER_HOST`) and which runs the steps of the file: the
    /// context folder (`docker build ~`), the file `-f` names as the
    /// Dockerfile, and the keys or the agent `--ssh` gives the build. The
    /// context and the file are judged as a mount of them is: `unreadable`
    /// beyond the workspace or when only known when it runs; `--ssh` as a
    /// mount of the SSH keys.
    pub(super) fn builds(&mut self, unit: &Unit, key: &str) {
        let Some(options) = build_options(resources::read_as(key), &unit.args) else {
            return;
        };
        let folders = self.folders(unit.shell);
        for sent in sent_to_build(unit, options) {
            let (word, say): (Arg, &dyn Fn(&str) -> String) = match sent {
                Sent::Ssh(word) => {
                    self.add(
                        Rule::Unreadable,
                        "gives a build your SSH keys".to_string(),
                        Some(&word),
                    );
                    continue;
                }
                Sent::Context(word) => (word, &|place| format!("builds an image from {place}")),
                Sent::Dockerfile(word) => (word, &|place| {
                    format!("builds an image with {place} as its Dockerfile")
                }),
            };
            // The folder the line is in, written as a variable or a command
            // substitution, is the workspace, as a mount's source is.
            let word = if word.known().is_none() {
                unknown_source(&word, folders)
            } else {
                word
            };
            if let Some(place) = self.beyond_workspace(unit, &word) {
                self.add(Rule::Unreadable, say(place.words()), Some(&word));
            }
        }
    }

    /// Where `path` lands when it is not the agent's own: the workspace and
    /// what is in it, and a plainly named folder in a temporary one. The
    /// temporary folder itself holds what other programs keep there (sockets,
    /// agents).
    fn beyond_workspace(&self, unit: &Unit, path: &Arg) -> Option<Place> {
        let place = self.place(unit.shell, unit.scope(), path, Access::Item);
        let own = match place {
            Place::Temp { exact: false } => plain_temporary(path),
            Place::Workspace { exact: true } => true,
            place => place.harmless(),
        };
        (!own).then_some(place)
    }

    /// What a container is given by `--device` (`/dev/sda:/dev/xvda:rwm`),
    /// when it is a disk of this machine, a device that shows its memory, or
    /// one only known when it runs.
    fn device_reach(&self, unit: &Unit, value: &Arg) -> Option<&'static str> {
        let Some(text) = value.known() else {
            return Some("is given a device only known when it runs");
        };
        let source = Arg::Known(first_field(text).to_string());
        let name = first_field(text).rsplit('/').next().unwrap_or_default();
        if matches!(name, "mem" | "kmem" | "port") {
            return Some("is given the memory of this machine");
        }
        match self.place(unit.shell, unit.scope(), &source, Access::Content) {
            Place::Disk => Some("is given a disk of this machine"),
            Place::Unknown => Some("is given a device only known when it runs"),
            _ => None,
        }
    }

    /// `docker cp`, `podman cp` and `nerdctl cp` (and the `container` and
    /// `compose` forms) copy a file of the container to where it is told on
    /// this machine: a write where it lands.
    pub(super) fn container_copy(&mut self, unit: &Unit, key: &str) {
        let (_, written) = container_copy(resources::read_as(key), &unit.args);
        for file in written {
            self.write(unit.shell, unit.scope(), &file, "writes to");
        }
    }

    /// How the line writes the folder it is in (see [`Folders`]).
    fn folders(&self, shell: Shell) -> Folders {
        let moved = !self.split.pwd_is_plain();
        let (variable, command) = match shell {
            Shell::Posix => (
                !self.split.reassigned("PWD") && !moved,
                !self.split.defines_function("pwd")
                    && !self.split.is_alias("pwd")
                    && !self.split.renames_builtins(),
            ),
            Shell::PowerShell => (
                !self.split.reassigned("pwd") && !moved,
                self.split.powershell_aliases.is_empty() && !self.split.reassigned("pwd"),
            ),
            Shell::Cmd => (!self.split.reassigned("cd") && !moved, false),
        };
        Folders {
            shell,
            variable,
            command,
        }
    }

    /// The configuration file `-F` has `ssh` and its kin read in place of
    /// their usual ones may set a command they run (`ProxyCommand`,
    /// `LocalCommand`, `Match exec`): a file the guard does not read. And the
    /// files they write: the log `-E` appends to and the known hosts files.
    pub(super) fn ssh_configuration(&mut self, unit: &Unit, key: &str) {
        if let Some(file) = ssh_config_file(key, &unit.args) {
            self.add(
                Rule::Unknown,
                "takes options from a file the guard does not read",
                Some(&file),
            );
        }
        for file in ssh_written_files(key, &unit.args) {
            self.write(unit.shell, unit.scope(), &file, "writes to");
        }
        // The settings file `cargo --config` is given, and the one in the
        // folder a variable names, can name a program cargo runs.
        let settings = cargo_config_file(key, &unit.args).or_else(|| {
            (key == "cargo")
                .then(|| self.settings_from_variable(key, unit, unit.shell))
                .flatten()
        });
        if let Some(file) = settings {
            self.add(
                Rule::Unknown,
                "takes options from a file the guard does not read",
                Some(&file),
            );
        }
    }
}

/// The arguments after `run` or `create` of a container program's line, its
/// options and then the image and the command: `docker run`, `docker
/// container create`, `docker compose run` and the compose programs' `run`.
fn run_options<'a>(key: &str, args: &'a [Arg]) -> Option<&'a [Arg]> {
    let compose = |args| {
        let (command, rest) = resources::command(args, resources::COMPOSE_VALUES)?;
        (command.known()? == "run").then_some(rest)
    };
    match key {
        "docker" | "podman" | "nerdctl" => {
            let (command, rest) = resources::command(args, ENGINE_VALUES)?;
            match command.known()? {
                "run" | "create" => Some(rest),
                "container" => {
                    let (sub, rest) = resources::command(rest, &[])?;
                    matches!(sub.known()?, "run" | "create").then_some(rest)
                }
                "service" => {
                    let (sub, rest) = resources::command(rest, &[])?;
                    (sub.known()? == "create").then_some(rest)
                }
                "compose" => compose(rest),
                _ => None,
            }
        }
        "buildah" => {
            let (command, rest) = resources::command(args, ENGINE_VALUES)?;
            matches!(command.known()?, "from" | "run").then_some(rest)
        }
        "docker-compose" | "podman-compose" => compose(args),
        _ => None,
    }
}

/// What the options of a `run` (`options`, which start after the command and
/// are the unit's own words) give to mount, read as pflag reads them: up to
/// the image, which is the first word that is no option, a value of an option
/// being the next word whatever it looks like, and every word after the image
/// the container's command's own. An option that may take a value or none
/// ([`RUN_EITHER`]) is read both ways, so each place the options may go on
/// from is read once.
fn given_mounts(unit: &Unit, options: &[Arg]) -> Vec<Given> {
    let mut given = Vec::new();
    // Where the options are read from, and whether `--rootfs` came before.
    let mut ahead = vec![(0, false)];
    let mut seen = HashSet::new();
    while let Some((mut at, mut rootfs)) = ahead.pop() {
        while seen.insert((at, rootfs)) {
            let Some(arg) = options.get(at) else { break };
            // The option the word is, as it is written. A word only known when
            // it runs that is one word, an option with an expansion in quotes
            // in it (`--env="A=$B"`, `-u"$(id -u)"`), is read by its name and
            // the value written with it, which is only known when it runs.
            let kept = arg.known().is_none();
            let option = arg
                .known()
                .or_else(|| spelled_option(arg, unit.shell).filter(|_| !rootfs));
            let Some(text) = option else {
                // A word only known when it runs, where an option or the
                // image stands, may be several options and the image, or no
                // more than the image: with a word after it, it may be
                // options, and as the image after `--rootfs` it is the path.
                // One that starts as an option and is not read as one may be
                // any.
                if rootfs {
                    given.push(Given::Rootfs(arg.clone()));
                } else if (at + 1 < options.len() && may_split(arg, unit.shell))
                    || starts_as_option(arg, unit.shell)
                {
                    given.push(Given::Unread(arg.clone()));
                }
                break;
            };
            if text == "--" {
                // The word after it is the image.
                if let (true, Some(image)) = (rootfs, options.get(at + 1)) {
                    given.push(Given::Rootfs(image.clone()));
                }
                break;
            }
            if text.len() < 2 || !text.starts_with('-') {
                if rootfs {
                    given.push(Given::Rootfs(arg.clone()));
                }
                break;
            }
            if let Some(long) = text.strip_prefix("--") {
                let (name, attached) = long
                    .split_once('=')
                    .map_or((long, None), |(name, value)| (name, Some(value)));
                // Its name is not all written, or it takes no value written
                // with it: any option.
                if kept && (attached.is_none() || !name.chars().all(is_name_char)) {
                    given.push(Given::Unread(arg.clone()));
                    break;
                }
                // A boolean is on unless it is given `false`.
                let on = attached.is_none_or(|value| !value.eq_ignore_ascii_case("false"));
                match (name, attached) {
                    ("rootfs", _) => rootfs = rootfs || on,
                    ("use-api-socket", _) if on => {
                        given.push(Given::Volume(Arg::Known(API_SOCKET.to_string())));
                    }
                    ("privileged", _) if on => {
                        given.push(Given::Reach(
                            "has every privilege of this machine",
                            arg.clone(),
                        ));
                    }
                    _ => {}
                }
                if attached.is_none() && RUN_FLAGS.contains(&name) {
                    at += 1;
                    continue;
                }
                if attached.is_none() && RUN_EITHER.contains(&name) {
                    ahead.push((at + 1, rootfs));
                }
                let (value, used) = value_of(unit, options, at, attached.map(str::to_string));
                match (name, value) {
                    ("volume", Some(value)) => given.push(Given::Volume(value)),
                    ("mount", Some(value)) => given.push(Given::Mount(value)),
                    ("device", Some(value)) => given.push(Given::Device(value)),
                    (name, Some(value)) => {
                        if let Some(words) = reach(name, &value) {
                            given.push(Given::Reach(words, value));
                        }
                    }
                    _ => {}
                }
                at += used;
                continue;
            }
            let bundle = &text[1..];
            let mut used = 1;
            let mut unread = false;
            for (index, letter) in bundle.char_indices() {
                if !RUN_VALUED.contains(letter) {
                    // What a letter is when the word runs is not written
                    // past a quote or an expansion: it may be any option.
                    if kept && !letter.is_ascii_alphanumeric() {
                        given.push(Given::Unread(arg.clone()));
                        unread = true;
                        break;
                    }
                    continue;
                }
                // The rest of the cluster is the value, after one `=` (`-v=/:/h`
                // is `/:/h`); at its end, the next word.
                let rest = &bundle[index + letter.len_utf8()..];
                let attached = (!rest.is_empty()).then(|| rest.strip_prefix('=').unwrap_or(rest));
                let (value, words) = value_of(unit, options, at, attached.map(str::to_string));
                used = words;
                if let (true, Some(value)) = (letter == 'v', value) {
                    given.push(Given::Volume(value));
                }
                break;
            }
            if unread {
                break;
            }
            at += used;
        }
    }
    given
}

/// What an option of `run` with the value it is given makes the container
/// that reaches this machine with no path: it shares a namespace of it
/// (`--pid host`, and the network, memory, names, users and control groups),
/// it is given a capability that reaches it (`--cap-add SYS_ADMIN`, `ALL`) or
/// devices (`--device-cgroup-rule`), or its confinement is off (`--security-opt
/// seccomp=unconfined`). A value only known when it runs may be any of them.
fn reach(name: &str, value: &Arg) -> Option<&'static str> {
    let shared = match name {
        "pid" => "shares the processes of this machine",
        "ipc" => "shares the memory of this machine",
        "uts" => "shares the names of this machine",
        "userns" => "shares the users of this machine",
        "cgroupns" => "shares the control groups of this machine",
        "network" | "net" => "shares the network of this machine",
        "device-cgroup-rule" => return Some("is given devices of this machine"),
        "cap-add" => {
            return match value.known() {
                Some(text) => text
                    .split(',')
                    .any(|capability| {
                        let capability = capability.trim().to_ascii_uppercase();
                        let capability = capability.strip_prefix("CAP_").unwrap_or(&capability);
                        REACHING_CAPABILITIES.contains(&capability)
                    })
                    .then_some("is given a capability that reaches this machine"),
                None => Some("is given a capability only known when it runs"),
            };
        }
        "security-opt" => {
            return match value.known() {
                Some(text) => {
                    let text = text.to_ascii_lowercase();
                    (text.contains("unconfined")
                        || text.starts_with("label=disable")
                        || text.starts_with("label:disable")
                        || text.starts_with("label=type:spc_t")
                        || text.starts_with("label:type:spc_t")
                        || text.starts_with("unmask"))
                    .then_some("has its confinement turned off")
                }
                None => Some("has a confinement only known when it runs"),
            };
        }
        _ => return None,
    };
    match value.known() {
        Some("host") => Some(shared),
        Some(_) => None,
        None => Some("shares a part of this machine that is only known when it runs"),
    }
}

/// The capabilities that give a container a way to the machine: all of them,
/// those over the system, its modules, its processes, its devices and its
/// files' permissions (`CAP_` taken off).
const REACHING_CAPABILITIES: &[&str] = &[
    "ALL",
    "SYS_ADMIN",
    "SYS_MODULE",
    "SYS_PTRACE",
    "SYS_RAWIO",
    "SYS_BOOT",
    "DAC_READ_SEARCH",
    "DAC_OVERRIDE",
    "MKNOD",
    "MAC_ADMIN",
    "MAC_OVERRIDE",
    "BPF",
    "PERFMON",
    "SYSLOG",
];

/// The arguments after `build` of a build: `docker build`, `docker buildx
/// build`, `docker builder build` and `docker image build` (also `podman` and
/// `nerdctl`), and `buildah`'s `build`, `bud` and `build-using-dockerfile`.
/// `None` for any other command.
fn build_options<'a>(key: &str, args: &'a [Arg]) -> Option<&'a [Arg]> {
    match key {
        "docker" | "podman" | "nerdctl" => {
            let (command, rest) = resources::command(args, ENGINE_VALUES)?;
            match command.known()? {
                "build" => Some(rest),
                "buildx" | "builder" | "image" => {
                    let (sub, rest) = resources::command(rest, &["--builder"])?;
                    // `docker buildx b` is `docker buildx build`.
                    let build = sub.known()? == "build"
                        || (command.known()? == "buildx" && sub.known()? == "b");
                    build.then_some(rest)
                }
                _ => None,
            }
        }
        "buildah" => {
            let (command, rest) = resources::command(args, ENGINE_VALUES)?;
            matches!(command.known()?, "build" | "bud" | "build-using-dockerfile").then_some(rest)
        }
        _ => None,
    }
}

/// The options of the commands that mount and have no image or container
/// before a command of their own, which are read wherever they stand: a
/// build (see [`build_options`]), `pod create` and `service update`. `None`
/// for any other command.
fn scanned_options<'a>(key: &str, args: &'a [Arg]) -> Option<&'a [Arg]> {
    if let Some(options) = build_options(key, args) {
        return Some(options);
    }
    if !matches!(key, "docker" | "podman" | "nerdctl") {
        return None;
    }
    let (command, rest) = resources::command(args, ENGINE_VALUES)?;
    match command.known()? {
        "pod" => {
            let (sub, rest) = resources::command(rest, &[])?;
            (sub.known()? == "create").then_some(rest)
        }
        "service" => {
            let (sub, rest) = resources::command(rest, &[])?;
            (sub.known()? == "update").then_some(rest)
        }
        _ => None,
    }
}

/// What the options of a command read wherever they stand give to mount: the
/// value of `-v` and `--volume`, `--mount` and `--mount-add`, and the source
/// of a file a build is given as a secret (`--secret id=k,src=PATH`), read as
/// a mount is. A word only known when it runs that may be options, or that
/// starts as one, may be any of them; in a `build`, one that does not start
/// as an option, and `--ssh` and `--file` written with an expansion, are read
/// by [`sent_to_build`] as what the build is sent.
fn scanned_mounts(unit: &Unit, options: &[Arg], build: bool) -> Vec<Given> {
    let mut given = Vec::new();
    let mut at = 0;
    while let Some(arg) = options.get(at) {
        at += 1;
        let Some(text) = arg.known() else {
            let sent = build
                && (!starts_as_option(arg, unit.shell)
                    || spelled_long(arg, unit.shell)
                        .is_some_and(|(name, _)| matches!(name, "ssh" | "file")));
            if !sent && (may_split(arg, unit.shell) || starts_as_option(arg, unit.shell)) {
                given.push(Given::Unread(arg.clone()));
            }
            continue;
        };
        if text == "--" {
            break;
        }
        if let Some(long) = text.strip_prefix("--") {
            let (name, attached) = long
                .split_once('=')
                .map_or((long, None), |(name, value)| (name, Some(value)));
            if matches!(name, "volume" | "mount" | "mount-add" | "secret") {
                let (value, used) = value_of(unit, options, at - 1, attached.map(str::to_string));
                at += used - 1;
                match (name, value) {
                    ("volume", Some(value)) => given.push(Given::Volume(value)),
                    ("secret", Some(value)) => given.push(Given::Secret(value)),
                    (_, Some(value)) => given.push(Given::Mount(value)),
                    _ => {}
                }
            }
            continue;
        }
        let Some(bundle) = text.strip_prefix('-').filter(|bundle| !bundle.is_empty()) else {
            continue;
        };
        if let Some(index) = bundle.find('v') {
            let rest = &bundle[index + 1..];
            let attached = (!rest.is_empty()).then(|| rest.strip_prefix('=').unwrap_or(rest));
            let (value, used) = value_of(unit, options, at - 1, attached.map(str::to_string));
            at += used - 1;
            given.extend(value.map(Given::Volume));
        }
    }
    given
}

/// The short options of a build that take a value (`-t`, `-f`, `-v`, `-o` of
/// docker's and nerdctl's, `-c` and `-m`), so that the letters of a value in
/// a cluster are not read as options and the value is not the context.
const BUILD_VALUED_SHORT: &str = "cfmotv";

/// The long options of a build that take a value as their own word or after
/// `=` (docker's, buildx's, podman's and buildah's), which are not the
/// context. Any other option is read as a flag: a word after it is an operand,
/// so one missed makes its value a context the guard judges, never hides the
/// context. An option that takes a value or none (`--pull`, `--tls-verify`)
/// is left out.
const BUILD_VALUED: &[&str] = &[
    "add-host",
    "allow",
    "annotation",
    "arch",
    "attest",
    "authfile",
    "build-arg",
    "build-arg-file",
    "build-context",
    "builder",
    "buildkit-host",
    "cache-from",
    "cache-to",
    "cache-ttl",
    "call",
    "cap-add",
    "cap-drop",
    "cert-dir",
    "cgroup-parent",
    "cgroupns",
    "compression-format",
    "compression-level",
    "cpp-flag",
    "cpu-period",
    "cpu-quota",
    "cpu-shares",
    "cpuset-cpus",
    "cpuset-mems",
    "creds",
    "cw",
    "decryption-key",
    "device",
    "dns",
    "dns-option",
    "dns-search",
    "env",
    "file",
    "format",
    "from",
    "group-add",
    "hooks-dir",
    "ignorefile",
    "iidfile",
    "iidfile-raw",
    "ipc",
    "isolation",
    "jobs",
    "label",
    "layer-label",
    "logfile",
    "manifest",
    "memory",
    "memory-swap",
    "metadata-file",
    "mount",
    "network",
    "no-cache-filter",
    "os",
    "os-feature",
    "os-version",
    "output",
    "pid",
    "platform",
    "policy",
    "progress",
    "provenance",
    "resource",
    "retry",
    "retry-delay",
    "runtime",
    "runtime-flag",
    "sbom",
    "sbom-image-output",
    "sbom-image-purl-output",
    "sbom-merge-strategy",
    "sbom-output",
    "sbom-purl-output",
    "sbom-scanner-command",
    "sbom-scanner-image",
    "secret",
    "security-opt",
    "shm-size",
    "sign-by",
    "source-date-epoch",
    "source-policy-file",
    "ssh",
    "tag",
    "target",
    "timestamp",
    "ulimit",
    "unsetannotation",
    "unsetenv",
    "unsetlabel",
    "userns",
    "userns-gid-map",
    "userns-gid-map-group",
    "userns-uid-map",
    "userns-uid-map-user",
    "uts",
    "variant",
    "volume",
];

/// What a build sends to the builder.
enum Sent {
    /// A word where the context stands (a folder, a URL or `-`).
    Context(Arg),
    /// The value of `-f` (`--file`): the file sent as the Dockerfile.
    Dockerfile(Arg),
    /// `--ssh`, the option that gives the build the keys or the agent.
    Ssh(Arg),
}

/// What the options of a build send to the builder, read as pflag reads
/// them: wherever the options stand, the value of an option of
/// [`BUILD_VALUED_SHORT`] and [`BUILD_VALUED`] being the next word or the
/// rest of the word, and each other word an operand, so a context. A word
/// that is a flag or may be several words when it runs is left to the mounts,
/// which read it as any option (see [`scanned_mounts`]).
fn sent_to_build(unit: &Unit, options: &[Arg]) -> Vec<Sent> {
    let mut sent = Vec::new();
    let mut at = 0;
    while let Some(arg) = options.get(at) {
        at += 1;
        let Some(text) = arg.known() else {
            // `--ssh="$X"` and `--file="$F"`: the option and the value written
            // with it. Any other option written so is a mount's to read.
            match spelled_long(arg, unit.shell) {
                Some(("ssh", _)) => sent.push(Sent::Ssh(arg.clone())),
                Some(("file", Some(value))) => {
                    sent.push(Sent::Dockerfile(Arg::Unknown(value.to_string())));
                }
                Some(_) => {}
                None if starts_as_option(arg, unit.shell) => {}
                None => sent.push(Sent::Context(arg.clone())),
            }
            continue;
        };
        if text == "--" {
            sent.extend(options[at..].iter().cloned().map(Sent::Context));
            break;
        }
        if let Some(long) = text.strip_prefix("--") {
            let (name, attached) = long
                .split_once('=')
                .map_or((long, None), |(name, value)| (name, Some(value)));
            if name == "ssh" {
                sent.push(Sent::Ssh(arg.clone()));
            }
            if BUILD_VALUED.contains(&name) {
                let (value, used) = value_of(unit, options, at - 1, attached.map(str::to_string));
                at += used - 1;
                match (name, value) {
                    ("file", Some(value)) => sent.push(Sent::Dockerfile(value)),
                    ("build-context", Some(value)) => sent.extend(build_context(value)),
                    // A value that may be several words when it runs may be
                    // options too, any of them: read as a context is.
                    // (The mounts read their own.)
                    ("volume" | "mount" | "secret" | "ssh", _) | (_, None) => {}
                    (_, Some(value)) => sent.extend(split_value(unit, value)),
                }
            }
            continue;
        }
        let Some(bundle) = text.strip_prefix('-').filter(|bundle| !bundle.is_empty()) else {
            sent.push(Sent::Context(arg.clone()));
            continue;
        };
        // `-v` first, as the mounts read a cluster: its value is theirs.
        let valued = bundle
            .char_indices()
            .find(|(_, letter)| *letter == 'v')
            .or_else(|| {
                bundle
                    .char_indices()
                    .find(|(_, letter)| BUILD_VALUED_SHORT.contains(*letter))
            });
        if let Some((index, letter)) = valued {
            let rest = &bundle[index + letter.len_utf8()..];
            let attached = (!rest.is_empty()).then(|| rest.strip_prefix('=').unwrap_or(rest));
            let (value, used) = value_of(unit, options, at - 1, attached.map(str::to_string));
            at += used - 1;
            match (letter, value) {
                ('f', Some(value)) => sent.push(Sent::Dockerfile(value)),
                ('v', _) | (_, None) => {}
                (_, Some(value)) => sent.extend(split_value(unit, value)),
            }
        }
    }
    sent
}

/// The folder `--build-context NAME=PATH` sends as a second context, judged
/// as the context is (a URL, `docker-image://` and `oci-layout://` are no
/// folder of the machine, as the context's are not). A value only known when
/// it runs with no `=` in it may be the whole of `NAME=PATH`, so any path.
fn build_context(value: Arg) -> Option<Sent> {
    let Some((_, path)) = value.text().split_once('=') else {
        return value.known().is_none().then_some(Sent::Context(value));
    };
    let path = path.to_string();
    Some(Sent::Context(if value.known().is_some() {
        Arg::Known(path)
    } else {
        Arg::Unknown(path)
    }))
}

/// The value of a build's option as a context when it may be several words
/// when it runs (`--tag $T`), any of which may be options or the context.
fn split_value(unit: &Unit, value: Arg) -> Option<Sent> {
    (value.known().is_none() && may_split(&value, unit.shell)).then_some(Sent::Context(value))
}

/// The name of the long option a word only known when it runs spells, and the
/// value written with it, as it is written (`--ssh="$X"`).
fn spelled_long(arg: &Arg, shell: Shell) -> Option<(&str, Option<&str>)> {
    let long = spelled_option(arg, shell)?.strip_prefix("--")?;
    Some(
        long.split_once('=')
            .map_or((long, None), |(name, value)| (name, Some(value))),
    )
}

/// The commands of `docker`, `podman` and `nerdctl` that copy a file between
/// a container and this machine, whose operands come after the command:
/// `cp`, `container cp` and `compose cp`.
fn copy_operands<'a>(key: &str, args: &'a [Arg]) -> Option<&'a [Arg]> {
    if !matches!(key, "docker" | "podman" | "nerdctl") {
        return None;
    }
    let (command, rest) = resources::command(args, ENGINE_VALUES)?;
    match command.known()? {
        "cp" => Some(rest),
        "container" => {
            let (sub, rest) = resources::command(rest, &[])?;
            (sub.known()? == "cp").then_some(rest)
        }
        "compose" => {
            let (sub, rest) = resources::command(rest, resources::COMPOSE_VALUES)?;
            (sub.known()? == "cp").then_some(rest)
        }
        _ => None,
    }
}

/// Whether `arg`, an operand of `cp`, names a file of a container
/// (`CONTAINER:PATH`) as the engine reads it: a word with a colon after a
/// name, which is no path (no separator before the colon, and not a path of
/// its own that starts with a dot or a root).
fn in_container(arg: &Arg) -> bool {
    arg.known().is_some_and(|text| {
        !text.starts_with(['/', '\\', '.'])
            && text
                .find(':')
                .is_some_and(|colon| colon > 0 && !text[..colon].contains(['/', '\\']))
    })
}

/// The files of this machine a container copy reads, and the ones it writes,
/// as `(read, written)`: the operand after the container's file is where it
/// lands, and the operand before it is read to go in. `-` (the input or the
/// output of a tar) is no file. A word only known when it runs may be either
/// of the container's or this machine's.
pub(super) fn container_copy(key: &str, args: &[Arg]) -> (Vec<Arg>, Vec<Arg>) {
    let Some(rest) = copy_operands(key, args) else {
        return (Vec::new(), Vec::new());
    };
    let operands = crate::unit::operands(rest, &["--index"]);
    let (Some(from), Some(to)) = (operands.first(), operands.last()) else {
        return (Vec::new(), Vec::new());
    };
    if operands.len() < 2 {
        return (Vec::new(), Vec::new());
    }
    let local = |arg: &&Arg| arg.known() != Some("-");
    let (mut read, mut written) = (Vec::new(), Vec::new());
    match (in_container(from), in_container(to)) {
        (true, false) => written.extend(Some(*to).filter(local)),
        (false, true) => read.extend(Some(*from).filter(local)),
        (false, false) => {
            // A word only known when it runs may be the container's.
            if from.known().is_some() {
                read.extend(Some(*from).filter(local).filter(|_| to.known().is_none()));
            } else {
                written.extend(Some(*to).filter(local).filter(|_| from.known().is_none()));
            }
        }
        (true, true) => {}
    }
    (
        read.into_iter().cloned().collect(),
        written.into_iter().cloned().collect(),
    )
}

/// A character of an option's name.
fn is_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_')
}

/// The text of a word only known when it runs that is one word and an
/// option, as it is written (see [`written_option`]): `None` for a word that
/// may be several (see [`may_split`]) and for one that is not written so.
fn spelled_option(arg: &Arg, shell: Shell) -> Option<&str> {
    written_option(arg).filter(|_| !may_split(arg, shell))
}

/// Whether a word only known when it runs starts as an option, with the
/// dash a quote or an escape may hide.
fn starts_as_option(arg: &Arg, shell: Shell) -> bool {
    option_start(arg, shell).is_some_and(|start| start.starts_with('-'))
}

/// The value of the option at `at`: `attached` when it is written with the
/// word (after the `=` of `--volume=`, or the rest of a cluster), else the
/// next word; and how many words the option and its value take. In
/// PowerShell, a comma list with no quotes (`--mount type=bind,src=C:\,dst=/h`)
/// is one word for a native program, joined by commas.
fn value_of(
    unit: &Unit,
    options: &[Arg],
    at: usize,
    attached: Option<String>,
) -> (Option<Arg>, usize) {
    let start = if attached.is_some() { at } else { at + 1 };
    let Some(word) = options.get(start) else {
        return (None, 1);
    };
    // The words of the comma list the value starts, when it is one.
    let list: Vec<&Arg> = (unit.shell == Shell::PowerShell)
        .then(|| unit.list(word))
        .flatten()
        .unwrap_or_else(|| vec![word]);
    let used = start - at + list.len();
    let known = list.iter().all(|item| item.known().is_some());
    let mut parts: Vec<String> = list.iter().map(|item| item.text().to_string()).collect();
    match (attached, parts.first_mut()) {
        // What follows the `=` or the letter replaces the option's own text.
        (Some(text), Some(first)) => *first = text,
        (None, _) if list.len() == 1 => return (Some(word.clone()), used),
        _ => {}
    }
    (Some(joined(&parts, known)), used)
}

/// The words of a comma list as the one word a native program is given.
fn joined(parts: &[String], known: bool) -> Arg {
    let text = parts.join(",");
    if known {
        Arg::Known(text)
    } else {
        Arg::Unknown(text)
    }
}

/// The path of this machine that the value of `-v` (`SOURCE:TARGET[:OPTIONS]`)
/// mounts. A value with no target is a volume of the container's own, and a
/// source that is a plain name is a named volume. A value only known when it
/// runs may be any path.
fn volume_source(value: &Arg, folders: Folders) -> Option<Arg> {
    let Some(text) = value.known() else {
        return Some(unknown_source(value, folders));
    };
    let source = first_field(text);
    (source.len() < text.len() && is_path(source)).then(|| Arg::Known(source.to_string()))
}

/// The path of this machine that the value of `--mount` (`type=bind,
/// source=PATH,target=PATH`) mounts: a bind (or a glob, podman's), or a mount
/// given no type, from a source that is a path; or a volume of the local
/// driver that is told to bind a path (`volume-opt=device=PATH`). The value
/// is read as docker reads it, as CSV with the names and the type in any
/// case. A `--secret` (`secret`) is a file of the machine too when it says
/// `type=file`, docker's own name for one, which no `--mount` has.
fn mount_source(value: &Arg, folders: Folders, secret: bool) -> Option<Arg> {
    let Some(text) = value.known() else {
        return Some(unknown_mount(value, folders));
    };
    let mut kind = String::new();
    let mut source = None;
    let mut device = None;
    let mut volume_type = None;
    let mut options = String::new();
    for field in csv_fields(text) {
        let (name, setting) = field.split_once('=').unwrap_or((field.as_str(), ""));
        let setting = setting.trim();
        match name.trim().to_ascii_lowercase().as_str() {
            "type" => kind = setting.to_ascii_lowercase(),
            "source" | "src" => source = Some(setting.to_string()),
            "volume-opt" => {
                let (option, given) = setting.split_once('=').unwrap_or((setting, ""));
                match option.trim().to_ascii_lowercase().as_str() {
                    "device" => device = Some(given.trim().to_string()),
                    "type" => volume_type = Some(given.trim().to_ascii_lowercase()),
                    "o" => options = given.to_ascii_lowercase(),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    if matches!(kind.as_str(), "" | "bind" | "glob") || (secret && kind == "file") {
        if let Some(source) = source {
            // A quote left in a source (a Windows `\"` is one) is no name of a
            // path the guard can place.
            if source.contains('"') {
                return Some(Arg::Unknown(source));
            }
            if is_path(&source) {
                return Some(Arg::Known(source));
            }
        }
    }
    // A local volume of type none, bound to a device, is a bind of it.
    if matches!(kind.as_str(), "" | "volume") {
        let binds = options
            .split(',')
            .any(|option| option.trim().ends_with("bind"))
            || volume_type
                .as_deref()
                .is_none_or(|kind| matches!(kind, "none" | "bind" | "rbind"));
        return device
            .filter(|device| binds && is_path(device))
            .map(Arg::Known);
    }
    None
}

/// The source of a `--mount` whose value is only known when it runs
/// (`type=bind,source="$(pwd)",target=/app`): the workspace when its one
/// source is the folder the line is in and no other field holds an expansion
/// (any of them may add a source of its own, and docker takes the last), and
/// any path only known when it runs otherwise. The value is read from the
/// word as it is written, so it is only read when nothing in it is a quote or
/// an escape that the shell or the program takes out before CSV reads it
/// ([`plain_mount`]).
fn unknown_mount(value: &Arg, folders: Folders) -> Arg {
    // The word's own quotes are the shell's, not CSV's.
    let text = value.text();
    let text = ['"', '\'']
        .iter()
        .find_map(|quote| {
            text.strip_prefix(*quote)
                .and_then(|inner| inner.strip_suffix(*quote))
                .filter(|inner| !inner.contains(*quote))
        })
        .unwrap_or(text);
    if !plain_mount(text, folders.shell) {
        return value.clone();
    }
    let mut sources = Vec::new();
    for field in csv_fields(text) {
        let name = field
            .split_once('=')
            .map_or(field.as_str(), |(name, _)| name);
        if matches!(name.trim().to_ascii_lowercase().as_str(), "source" | "src") {
            let setting = field.split_once('=').map_or("", |(_, setting)| setting);
            sources.push(setting.trim().trim_matches(['"', '\'']).to_string());
        } else if holds_expansion(&field, folders.shell) {
            return value.clone();
        }
    }
    match sources.as_slice() {
        [source] => match unknown_source(&Arg::Unknown(source.clone()), folders) {
            workspace @ Arg::Known(_) => workspace,
            _ => value.clone(),
        },
        _ => value.clone(),
    }
}

/// Whether the written value of a `--mount`, as the word is spelt, is what CSV
/// reads: a quote or a backslash in it (`"dst=/h,src"=/`, `'src=/'`, `src\=/`,
/// `s\rc=/`, `sr''c=/`), and cmd's `^`, is taken out by the shell, or is part
/// of the line the program reads its own way, so the CSV it is given is not
/// the text. Only the source's own value may hold them: one pair of double
/// quotes around all of it (`src="$(pwd)"`), and in PowerShell and cmd the
/// backslash of a path, but not at its end, where it would escape a quote.
fn plain_mount(text: &str, shell: Shell) -> bool {
    let odd = |c: char| matches!(c, '"' | '\'' | '\\') || (shell == Shell::Cmd && c == '^');
    text.split(',').all(|piece| {
        if !piece.contains(odd) {
            return true;
        }
        let Some((name, setting)) = piece.split_once('=') else {
            return false;
        };
        if !matches!(name.trim().to_ascii_lowercase().as_str(), "source" | "src") {
            return false;
        }
        let setting = setting.trim();
        let inner = setting
            .strip_prefix('"')
            .and_then(|inner| inner.strip_suffix('"'))
            .unwrap_or(setting);
        !inner.contains(['"', '\''])
            && (shell != Shell::Posix || !inner.contains('\\'))
            && !inner.ends_with('\\')
    })
}

/// Whether a field of a mount may hold an expansion: a variable or a command
/// in any shell, cmd's `%` and `!`, and PowerShell's parenthesis.
fn holds_expansion(field: &str, shell: Shell) -> bool {
    field.contains(['$', '`', '%', '!']) || (shell == Shell::PowerShell && field.contains('('))
}

/// The fields of one line of CSV, as Go's `encoding/csv` reads them: a field
/// that starts with a quote ends at the next one that is not doubled; a quote
/// anywhere else is kept.
fn csv_fields(text: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut start = true;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted => {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    quoted = false;
                }
            }
            _ if quoted => field.push(c),
            ',' => {
                fields.push(std::mem::take(&mut field));
                start = true;
                continue;
            }
            '"' if start => quoted = true,
            _ => field.push(c),
        }
        start = false;
    }
    fields.push(field);
    fields
}

/// The source of a mount whose value is only known when it runs: the folder
/// the line is in when it starts with that (`$PWD`, `$(pwd)`) and no more
/// than a path written out after it, which is the workspace's, otherwise a
/// path only known when it runs.
fn unknown_source(value: &Arg, folders: Folders) -> Arg {
    let text = value.text();
    // A source written in quotes (`"$PWD":/app`) ends before the colon.
    let source = first_field(text.trim_start_matches(['"', '\''])).trim_end_matches(['"', '\'']);
    match folders.rest(source) {
        Some(rest)
            if (rest.is_empty() || rest.starts_with(['/', '\\']))
                && !rest.contains("..")
                && !rest.contains(['$', '`', '%', '!']) =>
        {
            Arg::Known(".".to_string())
        }
        _ => value.clone(),
    }
}

impl Folders {
    /// What follows the folder the line is in, when `source` starts with it.
    /// A POSIX shell's names are in the case they are written in; PowerShell
    /// and cmd read them in any, and cmd's `^` is an escape that is not there
    /// when the line runs.
    fn rest(self, source: &str) -> Option<String> {
        let (text, forms): (String, &[(&str, bool)]) = match self.shell {
            Shell::Posix => (
                source.to_string(),
                &[
                    ("$PWD", self.variable),
                    ("${PWD}", self.variable),
                    ("~+", self.variable),
                    ("$(pwd)", self.command),
                    ("`pwd`", self.command),
                ],
            ),
            Shell::PowerShell => (
                source.to_ascii_lowercase(),
                &[
                    ("$pwd", self.variable),
                    ("${pwd}", self.variable),
                    ("$(pwd)", self.command),
                ],
            ),
            Shell::Cmd => (
                source.to_ascii_lowercase().replace('^', ""),
                &[("%cd%", self.variable)],
            ),
        };
        forms
            .iter()
            .find_map(|(form, on)| text.strip_prefix(form).filter(|_| *on))
            .map(str::to_string)
    }
}

/// Whether a path found below a temporary folder is a plainly named one the
/// agent made (`/tmp/build`), not one of what other programs keep there: the
/// sockets of the display, the terminal multiplexer, the SSH, GPG and
/// keyring agents and the session bus, a name that starts with a dot, or a
/// pattern.
fn plain_temporary(source: &Arg) -> bool {
    let Some(text) = source.known() else {
        return false;
    };
    text.split(['/', '\\'])
        .filter(|part| !matches!(*part, "" | "." | ".."))
        .all(|part| {
            let part = part.to_ascii_lowercase();
            !part.starts_with('.')
                && !part.contains(['*', '?', '['])
                && ![
                    "tmux", "ssh", "gpg", "keyring", "dbus", "systemd", "snap", "agent",
                ]
                .iter()
                .any(|name| part.starts_with(name))
        })
}

/// The part of a `-v` value before the target: a drive letter and its colon
/// are part of the source (`C:\x:/target`).
fn first_field(text: &str) -> &str {
    let drive = text.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && text
            .get(1..3)
            .is_some_and(|rest| matches!(rest, ":\\" | ":/"));
    let from = if drive { 2 } else { 0 };
    let end = text[from..].find(':').map_or(text.len(), |at| from + at);
    &text[..end]
}

/// Whether a mount's source is a path of this machine: a name is a volume.
fn is_path(source: &str) -> bool {
    source.starts_with(['/', '\\', '~', '.'])
        || source
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphabetic)
            && source
                .get(1..3)
                .is_some_and(|rest| matches!(rest, ":\\" | ":/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const POSIX: Folders = Folders {
        shell: Shell::Posix,
        variable: true,
        command: true,
    };

    #[test]
    fn a_volume_source_is_a_path_of_the_machine_or_a_name() {
        let known = |text: &str| volume_source(&Arg::Known(text.to_string()), POSIX);
        assert_eq!(known("/:/h"), Some(Arg::Known("/".to_string())));
        assert_eq!(known("~:/h:ro"), Some(Arg::Known("~".to_string())));
        assert_eq!(known("C:\\x:/h"), Some(Arg::Known("C:\\x".to_string())));
        assert_eq!(known("data:/h"), None);
        assert_eq!(known("/data"), None);
        assert_eq!(known("C:/x"), None);
    }

    #[test]
    fn a_mount_source_is_the_source_of_a_bind() {
        let known = |text: &str| mount_source(&Arg::Known(text.to_string()), POSIX, false);
        assert_eq!(
            known("type=bind,source=/etc,target=/h"),
            Some(Arg::Known("/etc".to_string()))
        );
        assert_eq!(
            known("src=/etc,dst=/h"),
            Some(Arg::Known("/etc".to_string()))
        );
        assert_eq!(
            known("TYPE=BIND,Source=/etc,target=/h"),
            Some(Arg::Known("/etc".to_string()))
        );
        assert_eq!(
            known("type=bind,\"source=/etc\",target=/h"),
            Some(Arg::Known("/etc".to_string()))
        );
        assert_eq!(known("type=volume,source=/etc,target=/h"), None);
        assert_eq!(known("type=bind,source=data,target=/h"), None);
        assert_eq!(known("type=tmpfs,target=/h"), None);
    }

    #[test]
    fn a_local_volume_told_to_bind_a_device_mounts_it() {
        let known = |text: &str| mount_source(&Arg::Known(text.to_string()), POSIX, false);
        let bind = "type=volume,dst=/h,volume-opt=type=none,volume-opt=o=bind,volume-opt=device=/";
        assert_eq!(known(bind), Some(Arg::Known("/".to_string())));
        assert_eq!(
            known("type=volume,dst=/h,volume-opt=device=/srv,volume-opt=o=bind"),
            Some(Arg::Known("/srv".to_string()))
        );
        assert_eq!(
            known("type=volume,dst=/h,volume-opt=type=nfs,volume-opt=device=/srv"),
            None
        );
        assert_eq!(known("type=volume,source=data,target=/h"), None);
    }

    #[test]
    fn a_mount_source_that_holds_a_quote_is_only_known_when_it_runs() {
        let mount = |text: &str| mount_source(&Arg::Known(text.to_string()), POSIX, false);
        assert_eq!(
            mount("type=bind,src=C:\" alpine,dst=/h"),
            Some(Arg::Unknown("C:\" alpine".to_string()))
        );
        assert_eq!(mount("type=volume,src=a\"b,dst=/h"), None);
    }

    #[test]
    fn a_mount_is_read_only_where_the_shell_leaves_its_text_as_written() {
        for text in [
            "type=bind,src=$(pwd),dst=/h",
            "type=bind,src=\"$(pwd)\",dst=/h",
            "type=bind,src=\"$(pwd)/src\",dst=/h,readonly",
        ] {
            assert!(plain_mount(text, Shell::Posix), "{text}");
        }
        for text in [
            "type=bind,src=$(pwd),\"dst=/h,src=/\"",
            "type=bind,src=$(pwd),dst=/h,'src=/'",
            "type=bind,src=$(pwd),dst=/h,src\\=/",
            "type=bind,src=$(pwd),dst=/h,s\\rc=/",
            "type=bind,src=$(pwd),dst=/h,sr''c=/",
            "type=bind,src=\"$(pwd)\\x\",dst=/h",
            "type=bind,src=\"$(pwd)\"x,dst=/h",
        ] {
            assert!(!plain_mount(text, Shell::Posix), "{text}");
        }
        assert!(plain_mount("src=%CD%\\x,dst=/h", Shell::Cmd));
        assert!(!plain_mount("src=%CD%,dst=/h,s^rc=C:\\", Shell::Cmd));
        assert!(!plain_mount("src=%CD%\\,dst=/h", Shell::Cmd));
        assert!(plain_mount("src=$PWD\\x,dst=/h", Shell::PowerShell));
    }

    #[test]
    fn a_csv_field_may_be_quoted() {
        assert_eq!(csv_fields("a,b"), ["a", "b"]);
        assert_eq!(csv_fields("a,\"b,c\",d"), ["a", "b,c", "d"]);
        assert_eq!(csv_fields("\"a\"\"b\""), ["a\"b"]);
        assert_eq!(csv_fields("a\"b,c"), ["a\"b", "c"]);
        assert_eq!(csv_fields(""), [""]);
    }

    #[test]
    fn the_folder_the_line_is_in_is_the_workspace_with_nothing_unread_after_it() {
        let unknown = |text: &str| {
            unknown_source(
                &Arg::Unknown(text.to_string()),
                Folders {
                    shell: Shell::Posix,
                    variable: true,
                    command: true,
                },
            )
        };
        assert_eq!(unknown("$(pwd)"), Arg::Known(".".to_string()));
        assert_eq!(unknown("$(pwd)/src:/h"), Arg::Known(".".to_string()));
        assert_eq!(unknown("\"$(pwd)\":/h"), Arg::Known(".".to_string()));
        assert_eq!(unknown("$(pwd)/$X"), Arg::Unknown("$(pwd)/$X".to_string()));
        assert_eq!(unknown("$(pwd)/.."), Arg::Unknown("$(pwd)/..".to_string()));
        assert_eq!(unknown("$(PWD)"), Arg::Unknown("$(PWD)".to_string()));
        assert_eq!(unknown("$pwd"), Arg::Unknown("$pwd".to_string()));
    }

    #[test]
    fn a_name_in_a_temporary_folder_is_plain_unless_other_programs_keep_it() {
        let plain = |text: &str| plain_temporary(&Arg::Known(text.to_string()));
        assert!(plain("/tmp/build"));
        assert!(plain("/tmp/build/out"));
        assert!(!plain("/tmp/.X11-unix"));
        assert!(!plain("/tmp/tmux-1000/default"));
        assert!(!plain("/tmp/ssh-AbCd/agent.1"));
        assert!(!plain("/tmp/*"));
        assert!(!plain("C:\\Users\\me\\AppData\\Local\\Temp\\.x"));
    }
}
