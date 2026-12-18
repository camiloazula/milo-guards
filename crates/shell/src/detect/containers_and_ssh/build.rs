//! What a container build sends to the builder.
//!
//! It sends its context, its extra contexts and its secrets.

use super::mounts::{dynamic_option_text, starts_as_option, unknown_source, value_of};
use crate::detect::resources::{self, ENGINE_VALUES};
use crate::detect::Checker;
use crate::unit::{may_split, Arg, Unit};
use crate::{Rule, Shell};

impl Checker<'_> {
    /// Judges what a build sends to the builder.
    ///
    /// The builder may be a daemon on another machine (`DOCKER_HOST`), and it
    /// runs the steps of the file. The build sends the context folder (`docker
    /// build ~`), the file `-f` names as the Dockerfile, and the keys or the
    /// agent `--ssh` gives the build. The context and the file are judged as a
    /// mount of them is: `unreadable` beyond the workspace, or when dynamic.
    /// The `--ssh` option is judged as a mount of the SSH keys.
    pub(crate) fn judge_builds(&mut self, unit: &Unit, key: &str) {
        let Some(options) = build_options(resources::read_as(key), &unit.args) else {
            return;
        };
        let folders = self.own_folder_writes(unit.shell);
        for sent in sent_to_build(unit, options) {
            let (word, say): (Arg, &dyn Fn(&str) -> String) = match sent {
                Sent::Ssh(word) => {
                    self.add_finding(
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
            if let Some(place) = self.place_beyond_workspace(unit, &word) {
                self.add_finding(Rule::Unreadable, say(place.words()), Some(&word));
            }
        }
    }
}

/// Returns the arguments after `build` of a build:
///
/// - `docker build`, `docker buildx build`, `docker builder build` and `docker
///   image build`, also for `podman` and `nerdctl`
/// - `buildah`'s `build`, `bud` and `build-using-dockerfile`
///
/// It is `None` for any other command.
pub(super) fn build_options<'a>(key: &str, args: &'a [Arg]) -> Option<&'a [Arg]> {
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

/// The short options of a build that take a value.
///
/// They are `-t`, `-f`, `-v` and `-o` of docker's and nerdctl's, and `-c`
/// and `-m`. So the letters of a value in a cluster are not taken as
/// options, and the value is not the context.
const BUILD_VALUED_SHORT: &str = "cfmotv";

/// The long options of a build that take a value.
///
/// The value is their own next word or comes after `=`. The options are
/// docker's, buildx's, podman's and buildah's, and their values are
/// not the context. Any other option is taken as a flag, so a word after it is
/// an operand. One missed then makes its value a context the guard judges. It
/// never hides the context. An option that takes a value or none (`--pull`,
/// `--tls-verify`) is left out.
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
    /// Holds `--ssh`, the option that gives the build the keys or the agent.
    Ssh(Arg),
}

/// Returns what the options of a build send to the builder.
///
/// They are read as pflag reads them.
///
/// The options are read wherever they stand. The value of an option of
/// [`BUILD_VALUED_SHORT`] and [`BUILD_VALUED`] is the next word or the rest
/// of the word. Each other word is an operand, so a context. A word that is
/// a flag, or may be several words when it runs, is left to the mounts.
/// They read it as any option (see [`scanned_mounts`]).
fn sent_to_build(unit: &Unit, options: &[Arg]) -> Vec<Sent> {
    let mut sent = Vec::new();
    let mut at = 0;
    while let Some(arg) = options.get(at) {
        at += 1;
        let Some(text) = arg.known() else {
            sent.extend(unknown_sent(unit, arg));
            continue;
        };
        if text == "--" {
            sent.extend(options[at..].iter().cloned().map(Sent::Context));
            break;
        }
        if let Some(long) = text.strip_prefix("--") {
            at += long_sent(unit, options, at - 1, long, &mut sent);
            continue;
        }
        let Some(bundle) = text.strip_prefix('-').filter(|bundle| !bundle.is_empty()) else {
            sent.push(Sent::Context(arg.clone()));
            continue;
        };
        at += bundle_sent(unit, options, at - 1, bundle, &mut sent);
    }
    sent
}

/// Returns what the dynamic word `arg` sends to the builder.
///
/// `--ssh="$X"` and `--file="$F"` are the option and the value written with
/// it. Any other option written so is a mount's to read.
fn unknown_sent(unit: &Unit, arg: &Arg) -> Option<Sent> {
    match dynamic_long_option(arg, unit.shell) {
        Some(("ssh", _)) => Some(Sent::Ssh(arg.clone())),
        Some(("file", Some(value))) => Some(Sent::Dockerfile(Arg::Unknown(value.to_string()))),
        Some(_) => None,
        None if starts_as_option(arg, unit.shell) => None,
        None => Some(Sent::Context(arg.clone())),
    }
}

/// Adds to `sent` what the long option `long` sends.
///
/// `long` has its `--` taken off, and it is the word at `at` of `options`.
/// This gives how many words after it its value took.
fn long_sent(unit: &Unit, options: &[Arg], at: usize, long: &str, sent: &mut Vec<Sent>) -> usize {
    let (name, attached) = long
        .split_once('=')
        .map_or((long, None), |(name, value)| (name, Some(value)));
    if name == "ssh" {
        sent.push(Sent::Ssh(options[at].clone()));
    }
    if !BUILD_VALUED.contains(&name) {
        return 0;
    }
    let (value, used) = value_of(unit, options, at, attached.map(str::to_string));
    match (name, value) {
        ("file", Some(value)) => sent.push(Sent::Dockerfile(value)),
        ("build-context", Some(value)) => sent.extend(build_context(value)),
        // A value that may be several words when it runs may be
        // options too, any of them: read as a context is.
        // (The mounts read their own.)
        ("volume" | "mount" | "secret" | "ssh", _) | (_, None) => {}
        (_, Some(value)) => sent.extend(split_value(unit, value)),
    }
    used - 1
}

/// Adds to `sent` what the bundle of short options `bundle` sends.
///
/// `bundle` has its `-` taken off, and it is the word at `at` of `options`.
/// This gives how many words after it its value took.
fn bundle_sent(
    unit: &Unit,
    options: &[Arg],
    at: usize,
    bundle: &str,
    sent: &mut Vec<Sent>,
) -> usize {
    // `-v` first, as the mounts read a cluster: its value is theirs.
    let value_letter = bundle
        .char_indices()
        .find(|(_, letter)| *letter == 'v')
        .or_else(|| {
            bundle
                .char_indices()
                .find(|(_, letter)| BUILD_VALUED_SHORT.contains(*letter))
        });
    let Some((index, letter)) = value_letter else {
        return 0;
    };
    let rest = &bundle[index + letter.len_utf8()..];
    let attached = (!rest.is_empty()).then(|| rest.strip_prefix('=').unwrap_or(rest));
    let (value, used) = value_of(unit, options, at, attached.map(str::to_string));
    match (letter, value) {
        ('f', Some(value)) => sent.push(Sent::Dockerfile(value)),
        ('v', _) | (_, None) => {}
        (_, Some(value)) => sent.extend(split_value(unit, value)),
    }
    used - 1
}

/// Returns the folder `--build-context NAME=PATH` sends as a second context.
///
/// It is judged as the context is. A URL, `docker-image://` and
/// `oci-layout://` are no folder of the machine, as the context's are not. A
/// dynamic value with no `=` in it may be the whole of `NAME=PATH`, so any
/// path.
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

/// Returns the value of a build's option as a context.
///
/// It is read so when it may be several words.
///
/// An example is `--tag $T`. Once it runs, any of its words may be options
/// or the context.
fn split_value(unit: &Unit, value: Arg) -> Option<Sent> {
    (value.known().is_none() && may_split(&value, unit.shell)).then_some(Sent::Context(value))
}

/// Returns the long option a dynamic word spells, and the value with it.
///
/// The value is as it is written (`--ssh="$X"`).
pub(super) fn dynamic_long_option(arg: &Arg, shell: Shell) -> Option<(&str, Option<&str>)> {
    let long = dynamic_option_text(arg, shell)?.strip_prefix("--")?;
    Some(
        long.split_once('=')
            .map_or((long, None), |(name, value)| (name, Some(value))),
    )
}
