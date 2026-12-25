//! What a program that runs something elsewhere is given to reach this machine.
//!
//! This module reads:
//! - the host paths a container mounts (`docker run -v`, `--mount`, a
//!   build's volumes and secrets, a service's mounts);
//! - what a container is given that reaches the machine with no path: every
//!   privilege, the machine's processes or network, a disk, a capability, a
//!   confinement turned off;
//! - the files `docker cp` copies from and to;
//! - the configuration file `ssh` reads (`-F`), whose commands the guard
//!   does not see;
//! - the files OpenSSH's programs write.
//!
//! The command of a container that mounts a path is judged for the files it
//! changes there.

use super::resources::{self, ENGINE_VALUES};
use super::Checker;
use crate::launch::{cargo_config_file, ssh_config_file, ssh_written_files};
use crate::path::{Access, Place};
use crate::unit::{may_split, Arg, Unit};
use crate::{Rule, Shell};
use std::collections::HashSet;

mod build;
mod command;
mod copy;
mod mounts;

use build::build_options;
use command::{mount_bind, volume_bind, Binds, ContainerCommand};
pub(super) use copy::container_copy;
use mounts::{
    dynamic_option_text, first_field, is_name_char, mount_source, plain_temporary, scanned_mounts,
    scanned_options, starts_as_option, value_of, volume_source, MountedBy,
};

/// The short options of `docker run` that take a value.
///
/// They keep the letters of a value in a cluster from being taken as options.
/// The same holds for podman's and nerdctl's, and for compose's `run`. A
/// letter that is no option of a program only makes a word after it a value.
/// That only makes the line riskier.
const RUN_VALUED: &str = "acehlmnpuvw";

/// The long options of `run` that take no value.
///
/// They are docker's, podman's, nerdctl's and compose's. Among them are the
/// global ones their cobra command accepts after `run`:
/// - podman's `--remote`, `--syslog`, `--noout` and `--transient-store`;
/// - nerdctl's `--debug`, `--debug-full`, `--experimental` and
///   `--kube-hide-dupe`;
/// - docker's `--debug`, `--tls` and `--tlsverify`.
///
/// Any other takes the next word, whatever it looks like. pflag gives an
/// option that takes a value the next word even when it starts with `-`.
/// Reading one that takes none that way would make the image its value, and
/// a `-v` after it the container's own.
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

/// The long options of `run` that a program may read with a value or without.
///
/// They are podman's `--pull` and `--systemd`, nerdctl's `--unpack`, and
/// compose's `--quiet-build`, which is a flag or takes a value by version.
/// Both readings are judged, and a mount either finds is one.
const RUN_EITHER: &[&str] = &["pull", "quiet-build", "systemd", "unpack"];

/// What mounting the Docker socket is spelled as: what `--use-api-socket`
/// gives the container.
const API_SOCKET: &str = "/var/run/docker.sock:/var/run/docker.sock";

/// What a word of the options of a container's `run` gives to mount.
enum MountOption {
    /// The value of `-v` (`--volume`).
    Volume(Arg),
    /// The value of `--mount`.
    Mount(Arg),
    /// The value of `--secret`, whose `type=file` is a file of the machine.
    Secret(Arg),
    /// A dynamic word where the options are read, which may be any of them.
    ///
    /// An example is `$OPTS`.
    Unread(Arg),
    /// The word in the image's position, after an option that makes it the root.
    ///
    /// The option (`--rootfs`) makes the word the root file system of the
    /// container. The word is then a path of the machine.
    Rootfs(Arg),
    /// An option that gives the container the machine without a path.
    ///
    /// It comes with what the container then is (`has every privilege of this
    /// machine`).
    Reach(&'static str, Arg),
    /// The value of `--device` (`SOURCE[:TARGET][:OPTIONS]`).
    Device(Arg),
}

/// What the line says the folder it is in is called, by shell.
///
/// It holds two facts:
/// - whether `$PWD` (`%CD%`) is still the folder: the line sets no variable
///   of that name, and has not moved to a name that may hold code;
/// - whether `pwd` is the command that prints it: the line defines no
///   function or alias of that name.
#[derive(Clone, Copy)]
struct FolderWrites {
    shell: Shell,
    variable: bool,
    command: bool,
}

impl Checker<'_> {
    /// Judges the paths of this machine a container mounts.
    ///
    /// A container that mounts a path of this machine (`docker run -v /:/host`)
    /// runs a command that reads and changes it, which the line does not show.
    /// A mount beyond the workspace, or a dynamic one, is `unreadable`, as
    /// bubblewrap's binds are.
    pub(super) fn judge_mounts(&mut self, unit: &Unit, key: &str) {
        let key = resources::read_as(key);
        let folders = self.own_folder_writes(unit.shell);
        let mut command = ContainerCommand::default();
        let given = if let Some(options) = run_options(key, &unit.args) {
            let read = given_mounts(unit, options);
            command = read.command;
            read.given
        } else if let Some(options) = scanned_options(key, &unit.args) {
            scanned_mounts(unit, options, build_options(key, &unit.args).is_some())
        } else {
            return;
        };
        let mut sources = Vec::new();
        let mut binds = Binds::default();
        for given in given {
            match given {
                MountOption::Reach(words, word) => {
                    self.add_finding(
                        Rule::Unreadable,
                        format!("runs a command in a container that {words}"),
                        Some(&word),
                    );
                }
                MountOption::Device(value) => {
                    if let Some(words) = self.device_reach(unit, &value) {
                        self.add_finding(
                            Rule::Unreadable,
                            format!("runs a command in a container that {words}"),
                            Some(&value),
                        );
                    }
                }
                MountOption::Volume(value) => {
                    sources.extend(volume_source(&value, folders));
                    binds.add(volume_bind(&value, folders));
                }
                MountOption::Mount(value) => {
                    sources.extend(mount_source(&value, folders, MountedBy::Mount));
                    binds.add(mount_bind(&value, folders));
                }
                MountOption::Secret(value) => {
                    sources.extend(mount_source(&value, folders, MountedBy::Secret));
                }
                MountOption::Unread(word) => sources.push(word),
                // `PATH[:O]`: the overlay the options after the path ask for.
                MountOption::Rootfs(word) => sources.push(match word.known() {
                    Some(text) => Arg::Known(first_field(text).to_string()),
                    None => word,
                }),
            }
        }
        for source in sources {
            if let Some(place) = self.place_beyond_workspace(unit, &source) {
                self.add_finding(
                    Rule::Unreadable,
                    format!(
                        "runs a command in a container that mounts {}",
                        place.words()
                    ),
                    Some(&source),
                );
            }
        }
        self.judge_container_command(unit, &command, &binds);
    }

    /// Returns where `path` lands when it is not the agent's own.
    ///
    /// The agent's own is the workspace and what is in it, and a plainly named
    /// folder in a temporary one. The temporary folder itself holds what other
    /// programs keep there (sockets, agents).
    fn place_beyond_workspace(&self, unit: &Unit, path: &Arg) -> Option<Place> {
        let place = self.landing_of(unit.shell, unit.scope(), path, Access::Item);
        let own = match place {
            Place::Temp { exact: false } => plain_temporary(path),
            Place::Workspace { exact: true } => true,
            ref place => place.harmless(),
        };
        (!own).then_some(place)
    }

    /// Returns what a container is given by `--device` (`/dev/sda:/dev/xvda:rwm`).
    ///
    /// It is `Some` for a disk of this machine and for a device that shows its
    /// memory. It is also `Some` for a dynamic device.
    fn device_reach(&self, unit: &Unit, value: &Arg) -> Option<&'static str> {
        let Some(text) = value.known() else {
            return Some("is given a device only known when it runs");
        };
        let source = Arg::Known(first_field(text).to_string());
        let name = first_field(text).rsplit('/').next().unwrap_or_default();
        if matches!(name, "mem" | "kmem" | "port") {
            return Some("is given the memory of this machine");
        }
        match self.landing_of(unit.shell, unit.scope(), &source, Access::Content) {
            Place::Disk => Some("is given a disk of this machine"),
            Place::Unknown => Some("is given a device only known when it runs"),
            Place::Inside
            | Place::Temp { .. }
            | Place::Null
            | Place::Session(_)
            | Place::Workspace { .. }
            | Place::Home { .. }
            | Place::Top(_)
            | Place::Sensitive(..)
            | Place::Protected(_)
            | Place::Registry
            | Place::Outside => None,
        }
    }

    /// Returns how the line writes the folder it is in (see [`FolderWrites`]).
    fn own_folder_writes(&self, shell: Shell) -> FolderWrites {
        let moved = !self.split.pwd_is_plain();
        let (variable, command) = match shell {
            Shell::Posix => (
                !self.split.is_reassigned("PWD") && !moved,
                !self.split.defines_function("pwd")
                    && !self.split.is_alias("pwd")
                    && !self.split.renames_builtins(),
            ),
            Shell::PowerShell => (
                !self.split.is_reassigned("pwd") && !moved,
                self.split.powershell_aliases().is_empty() && !self.split.is_reassigned("pwd"),
            ),
            Shell::Cmd => (!self.split.is_reassigned("cd") && !moved, false),
        };
        FolderWrites {
            shell,
            variable,
            command,
        }
    }

    /// Judges the configuration file `-F` has `ssh` and its kin read.
    ///
    /// They read it instead of their usual ones. It may set a command they run
    /// (`ProxyCommand`, `LocalCommand`, `Match exec`), and the guard does not read
    /// it. This also judges the files they write: the log `-E` appends to and the
    /// known hosts files.
    pub(super) fn judge_ssh_configuration(&mut self, unit: &Unit, key: &str) {
        if let Some(file) = ssh_config_file(key, &unit.args) {
            self.add_finding(
                Rule::Unknown,
                "takes options from a file the guard does not read",
                Some(&file),
            );
        }
        for file in ssh_written_files(key, &unit.args) {
            self.judge_content_write(unit.shell, unit.scope(), &file, "writes to");
        }
        // The settings file `cargo --config` is given, and the one in the
        // folder a variable names, can name a program cargo runs.
        let settings = cargo_config_file(key, &unit.args).or_else(|| {
            (key == "cargo")
                .then(|| self.settings_from_variable(key, unit, unit.shell))
                .flatten()
        });
        if let Some(file) = settings {
            self.add_finding(
                Rule::Unknown,
                "takes options from a file the guard does not read",
                Some(&file),
            );
        }
    }
}

/// Returns the arguments after `run` or `create` of a container program's line.
///
/// They are its options, then the image and the command. This covers
/// `docker run`, `docker container create`, `docker compose run` and the
/// compose programs' `run`.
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

/// What [`given_mounts`] reads of the words of a `run`.
struct RunRead<'a> {
    given: Vec<MountOption>,
    command: ContainerCommand<'a>,
}

/// Returns what the options of a `run` give to mount, read as pflag reads them.
///
/// `options` start after the command and are the unit's own words. They run
/// up to the image, which is the first word that is no option. The value of
/// an option is the next word, whatever it looks like. Every word after the
/// image is the container's command's own. An option that may take a value
/// or none ([`RUN_EITHER`]) is read both ways. So each source the options may
/// go on from is read once.
fn given_mounts<'a>(unit: &'a Unit, options: &'a [Arg]) -> RunRead<'a> {
    let mut walk = MountWalk {
        unit,
        options,
        given: Vec::new(),
        command: ContainerCommand {
            words: options,
            ..ContainerCommand::default()
        },
        ahead: vec![ReadFrom {
            at: 0,
            after_rootfs: false,
        }],
    };
    let mut seen = HashSet::new();
    while let Some(ReadFrom {
        mut at,
        after_rootfs: mut rootfs,
    }) = walk.ahead.pop()
    {
        while seen.insert(ReadFrom {
            at,
            after_rootfs: rootfs,
        }) {
            let Some(arg) = options.get(at) else { break };
            // The option the word is, as it is written. A dynamic word may
            // still be one word: an option with an expansion in quotes in it
            // (`--env="A=$B"`, `-u"$(id -u)"`). It is read by its name and the
            // value written with it, which is dynamic.
            let kept = arg.known().is_none();
            let option = arg
                .known()
                .or_else(|| dynamic_option_text(arg, unit.shell).filter(|_| !rootfs));
            let Some(text) = option else {
                // A dynamic word, where an option or the image stands, may be
                // several options and the image, or no more than the image.
                // With a word after it, it may be options. As the image after
                // `--rootfs`, it is the path. One that starts as an option and
                // is not taken as one may be any.
                walk.command.images.push(at);
                if rootfs {
                    walk.given.push(MountOption::Rootfs(arg.clone()));
                } else if (at + 1 < options.len() && may_split(arg, unit.shell))
                    || starts_as_option(arg, unit.shell)
                {
                    walk.given.push(MountOption::Unread(arg.clone()));
                }
                break;
            };
            if text == "--" {
                // The word after it is the image.
                walk.command.images.push(at + 1);
                if let (true, Some(image)) = (rootfs, options.get(at + 1)) {
                    walk.given.push(MountOption::Rootfs(image.clone()));
                }
                break;
            }
            if text.len() < 2 || !text.starts_with('-') {
                walk.command.images.push(at);
                if rootfs {
                    walk.given.push(MountOption::Rootfs(arg.clone()));
                }
                break;
            }
            let next = match text.strip_prefix("--") {
                Some(long) => walk.long_option(at, &mut rootfs, arg, kept, long),
                None => walk.bundle(at, arg, kept, &text[1..]),
            };
            match next {
                Some(next) => at = next,
                None => break,
            }
        }
    }
    RunRead {
        given: walk.given,
        command: walk.command,
    }
}

/// What `given_mounts` has read, and the sources it has still to read from.
struct MountWalk<'a> {
    unit: &'a Unit,
    options: &'a [Arg],
    given: Vec<MountOption>,
    /// Where the command starts, as far as it is read.
    command: ContainerCommand<'a>,
    /// The sources the options are still to be read from.
    ahead: Vec<ReadFrom>,
}

/// A source the options of a `run` are read from.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct ReadFrom {
    /// The index of the word to read next.
    at: usize,
    /// Whether `--rootfs` came before it.
    after_rootfs: bool,
}

impl MountWalk<'_> {
    /// Reads the long option `long` (its `--` taken off) of the word `arg` at
    /// `at`.
    ///
    /// Gives where the next option stands, or none when the options are read to
    /// their end.
    fn long_option(
        &mut self,
        at: usize,
        rootfs: &mut bool,
        arg: &Arg,
        kept: bool,
        long: &str,
    ) -> Option<usize> {
        let (unit, options) = (self.unit, self.options);
        let (name, attached) = long
            .split_once('=')
            .map_or((long, None), |(name, value)| (name, Some(value)));
        // Its name is not all written, or it takes no value written
        // with it: any option.
        if kept && (attached.is_none() || !name.chars().all(is_name_char)) {
            self.given.push(MountOption::Unread(arg.clone()));
            return None;
        }
        // A boolean is on unless it is given `false`.
        let on = attached.is_none_or(|value| !value.eq_ignore_ascii_case("false"));
        match (name, attached) {
            ("rootfs", _) => *rootfs = *rootfs || on,
            ("use-api-socket", _) if on => {
                self.given
                    .push(MountOption::Volume(Arg::Known(API_SOCKET.to_string())));
            }
            ("privileged", _) if on => {
                self.given.push(MountOption::Reach(
                    "has every privilege of this machine",
                    arg.clone(),
                ));
            }
            _ => {}
        }
        if attached.is_none() && RUN_FLAGS.contains(&name) {
            return Some(at + 1);
        }
        if attached.is_none() && RUN_EITHER.contains(&name) {
            self.ahead.push(ReadFrom {
                at: at + 1,
                after_rootfs: *rootfs,
            });
        }
        let (value, used) = value_of(unit, options, at, attached.map(str::to_string));
        match (name, value) {
            ("volume", Some(value)) => self.given.push(MountOption::Volume(value)),
            ("mount", Some(value)) => self.given.push(MountOption::Mount(value)),
            ("device", Some(value)) => self.given.push(MountOption::Device(value)),
            ("entrypoint", Some(value)) => self.command.entrypoint = Some(value),
            (name, Some(value)) => {
                if let Some(words) = reach(name, &value) {
                    self.given.push(MountOption::Reach(words, value));
                }
            }
            _ => {}
        }
        Some(at + used)
    }

    /// Reads the bundle of short options `bundle` of the word `arg` at `at`.
    ///
    /// The bundle has its `-` taken off. This gives where the next option
    /// stands, or none when the options are read to their end.
    fn bundle(&mut self, at: usize, arg: &Arg, kept: bool, bundle: &str) -> Option<usize> {
        let (unit, options) = (self.unit, self.options);
        let mut used = 1;
        let mut unread = false;
        for (index, letter) in bundle.char_indices() {
            if !RUN_VALUED.contains(letter) {
                // What a letter is when the word runs is not written
                // past a quote or an expansion: it may be any option.
                if kept && !letter.is_ascii_alphanumeric() {
                    self.given.push(MountOption::Unread(arg.clone()));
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
                self.given.push(MountOption::Volume(value));
            }
            break;
        }
        if unread {
            return None;
        }
        Some(at + used)
    }
}

/// Returns how an option of `run` lets the container reach this machine with no path.
///
/// The option, with the value it is given, does one of these:
/// - it shares a namespace of the machine (`--pid host`, and the network,
///   memory, names, users and control groups);
/// - it gives a capability that reaches it (`--cap-add SYS_ADMIN`, `ALL`)
///   or devices (`--device-cgroup-rule`);
/// - it turns the confinement off (`--security-opt seccomp=unconfined`).
///
/// A dynamic value may be any of them.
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

/// The capabilities that give a container a way to the machine (`CAP_` taken
/// off).
///
/// They are all of them, and those over the system, its modules, its processes,
/// its devices and its files' permissions.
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
