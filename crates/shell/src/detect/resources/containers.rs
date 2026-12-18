//! Judges containers, images and clusters.
//!
//! The programs are docker and its kin, compose, kubectl and the small clusters.

use super::args::{
    command, computed, dry_run, flags, given, helped, is_one_of, rehearsal, turned_on, words,
    GoFlagValue,
};
use super::scale::{count_of, Replicas};
use super::stacks::sub;
use super::values::{
    COMPOSE_VALUES, ENGINE_VALUES, HELM_VALUES, KUBECTL_VALUES, MINIKUBE_VALUES, PRUNE_VALUES,
    RMI_VALUES, RM_VALUES, SMALL_CLUSTER_VALUES,
};
use super::Say::{Destroys, Safe, Unread};
use super::{destroys, Say};
use crate::unit::{could_be, flagged, has_flag, may_be_option, Arg, Flagged, Split, Unit};
use crate::Shell;
use milo_guards_core::spelling::glob;

pub(super) fn engine<'a>(args: &'a [Arg], unit: &Unit, split: &Split) -> Say<'a> {
    let Some((cmd, rest)) = command(args, ENGINE_VALUES) else {
        return Safe;
    };
    let Some(name) = cmd.known() else {
        return Unread(None);
    };
    match name {
        "rm" => return remove_containers(rest, unit, split),
        "rmi" => return remove_images(rest, unit, split),
        "compose" => return compose(rest, unit.shell),
        "system" | "volume" | "container" | "image" | "network" | "stack" | "service" | "pod"
        | "machine" | "kube" | "play" | "secret" | "config" | "node" | "swarm" => {}
        _ => return Safe,
    }
    let Some((sub, after)) = command(rest, &[]) else {
        return Safe;
    };
    let Some(sub_name) = sub.known() else {
        return Unread(None);
    };
    engine_object(name, sub_name, after, unit, split)
}

/// Returns what a container engine's object command does, such as `volume prune`.
///
/// `name` is the object, `sub_name` its command and `after` the rest.
fn engine_object<'a>(
    name: &str,
    sub_name: &str,
    after: &'a [Arg],
    unit: &Unit,
    split: &Split,
) -> Say<'a> {
    let target = words(after, PRUNE_VALUES).first().copied();
    match (name, sub_name) {
        ("system", "prune") if has_flag(after, None, Some("volumes")) => {
            Destroys("removes unused containers, images and volumes", target)
        }
        ("system", "prune") => Destroys("removes unused containers, networks and images", target),
        ("system", "reset") => Destroys("deletes every container, image and volume", target),
        ("volume", "rm" | "remove") => Destroys("deletes volumes", target),
        ("volume", "prune") => Destroys("deletes unused volumes", target),
        ("container", "rm" | "remove") => remove_containers(after, unit, split),
        ("container", "prune") => Destroys("deletes every stopped container", target),
        ("image", "rm" | "remove") => remove_images(after, unit, split),
        ("image", "prune") => destroys(
            flagged(after, unit.shell, Some('a'), Some("all")),
            "deletes every unused image",
            target,
        ),
        ("network", "prune") => Destroys("deletes unused networks", target),
        ("stack" | "service", "rm" | "remove") => Destroys("removes swarm services", target),
        ("secret", "rm" | "remove") => Destroys("deletes swarm secrets", target),
        ("config", "rm" | "remove") => Destroys("deletes swarm configs", target),
        ("node", "rm" | "remove") => Destroys("removes nodes from a swarm", target),
        ("swarm", "leave") => destroys(
            Flagged::written(has_flag(after, Some('f'), None) || turned_on(after, "force"))
                .or_unread(may_be_option(after, unit.shell, |start| {
                    could_be(start, Some('f'), Some("force"))
                })),
            "leaves a swarm, even as its last manager",
            target,
        ),
        ("pod", "rm") => remove_containers(after, unit, split),
        ("pod", "prune") => Destroys("deletes every stopped pod", target),
        ("machine", "rm") => Destroys("deletes a virtual machine and its containers", target),
        ("machine", "reset") => {
            Destroys("deletes every virtual machine and its containers", target)
        }
        ("kube", "down") => Destroys("removes the pods a file created", target),
        // `play kube` is podman's older name for `kube play`.
        ("kube", "play") | ("play", "kube") => destroys(
            flagged(after, unit.shell, None, Some("down")),
            "removes the pods a file created",
            target,
        ),
        _ => Safe,
    }
}

/// Returns whether a line is run by `find -exec`.
///
/// The `{}` of `find -exec` stands for every name the search finds. So the
/// line acts on several at once.
fn run_by_find(unit: &Unit) -> bool {
    unit.wrappers.iter().any(|wrapper| wrapper == "find")
}

/// Returns whether an operand names several containers or images.
///
/// It does when it is a dynamic one that the shell splits (see [`computed`]).
/// It also does as a wildcard the shell expands to every name it matches
/// (`docker rm -f *`). A POSIX shell expands it, and so does PowerShell on
/// Linux and macOS for a program it runs. cmd never does: the program is handed
/// the pattern as it is.
fn several(arg: &Arg, unit: &Unit, split: &Split) -> bool {
    computed(arg, unit, split)
        || (unit.shell != Shell::Cmd && arg.known().is_some_and(glob::has_wildcard))
}

/// Judges `docker rm`, which is safe for one named container, even forced.
///
/// Several forced at once, a choice made when the line runs (a wildcard, what
/// `find` finds), every container, and a container's volumes are not.
fn remove_containers<'a>(args: &'a [Arg], unit: &Unit, split: &Split) -> Say<'a> {
    let operands = words(args, RM_VALUES);
    let target = operands.first().copied();
    if has_flag(args, Some('a'), Some("all")) {
        return Destroys("removes every container", target);
    }
    if has_flag(args, None, Some("filter")) {
        return Destroys("removes the containers a filter picks", target);
    }
    if run_by_find(unit) && !operands.is_empty() {
        return Destroys("removes every container a search finds", target);
    }
    if operands.iter().any(|arg| several(arg, unit, split)) {
        return Destroys("removes containers chosen when it runs", target);
    }
    if has_flag(args, Some('v'), Some("volumes")) {
        return Destroys("removes a container and its volumes", target);
    }
    if operands.len() > 1 && has_flag(args, Some('f'), Some("force")) {
        return Destroys("force-removes several containers", target);
    }
    Safe
}

/// Judges `docker rmi` and `image rm`.
///
/// An image is pulled or built again, so one named, or a few, is safe. These
/// are not safe:
/// - every image;
/// - those a choice made when the line runs names (`$(docker images -aq)`,
///   a wildcard, what `find` finds);
/// - several forced at once.
fn remove_images<'a>(args: &'a [Arg], unit: &Unit, split: &Split) -> Say<'a> {
    let operands = words(args, RMI_VALUES);
    let target = operands.first().copied();
    if has_flag(args, Some('a'), Some("all")) {
        return Destroys("removes every image", target);
    }
    if (run_by_find(unit) && !operands.is_empty())
        || operands.iter().any(|arg| several(arg, unit, split))
    {
        return Destroys("removes images chosen when it runs", target);
    }
    if operands.len() > 1 && has_flag(args, Some('f'), Some("force")) {
        return Destroys("force-removes several images", target);
    }
    Safe
}

/// Judges `docker compose`, `docker-compose` and `podman-compose`.
///
/// `--dry-run`, a flag of compose itself, runs nothing on either side of the
/// command.
pub(super) fn compose(args: &[Arg], shell: Shell) -> Say<'_> {
    if rehearsal(args, COMPOSE_VALUES, "dry-run") {
        return Safe;
    }
    let Some((cmd, rest)) = command(args, COMPOSE_VALUES) else {
        return Safe;
    };
    let Some(name) = cmd.known() else {
        return Unread(None);
    };
    let volumes = flagged(rest, shell, Some('v'), Some("volumes"));
    match name {
        "down" => destroys(volumes, "deletes a compose project's volumes", None),
        "rm" => destroys(volumes, "removes containers and their volumes", None),
        _ => Safe,
    }
}

pub(super) fn kubectl(args: &[Arg], shell: Shell) -> Say<'_> {
    // `minikube kubectl -- delete …`: the `--` is minikube's, and what
    // follows is kubectl's own line, help flag included.
    let args = match args.first().and_then(Arg::known) {
        Some("--") => args.get(1..).unwrap_or_default(),
        _ => args,
    };
    if helped(args, KUBECTL_VALUES) {
        return Safe;
    }
    let Some((cmd, rest)) = command(args, KUBECTL_VALUES) else {
        return Safe;
    };
    let Some(mut name) = cmd.known() else {
        return Unread(None);
    };
    let mut rest = rest;
    if name == "adm" {
        match adm(rest, shell) {
            Ok(after) => {
                name = "drain";
                rest = after;
            }
            Err(say) => return say,
        }
    }
    // A rehearsal before the command counts too. The kubectl tool reads the
    // flags of its command on either side of it, and one it does not take there
    // is an error that runs nothing.
    if !matches!(name, "delete" | "drain" | "scale" | "replace" | "apply") || dry_run(args) {
        return Safe;
    }
    kubectl_command(name, rest, shell)
}

/// Judges the `oc adm` of `OpenShift`.
///
/// Its `drain` is kubectl's. Its `prune` deletes old images, builds or
/// deployments once `--confirm` is given. Without it, the command only lists
/// them. It gives `Ok` with the arguments after a `drain`, and `Err` with the
/// answer for every other command.
fn adm(rest: &[Arg], shell: Shell) -> Result<&[Arg], Say<'_>> {
    let Some((sub, after)) = command(rest, KUBECTL_VALUES) else {
        return Err(Safe);
    };
    match sub.known() {
        Some("drain") => Ok(after),
        Some("prune") => Err(destroys(
            Flagged::written(turned_on(after, "confirm")).or_unread(may_be_option(
                after,
                shell,
                |start| could_be(start, None, Some("confirm")),
            )),
            "deletes old images, builds or deployments",
            words(after, KUBECTL_VALUES).first().copied(),
        )),
        Some(_) => Err(Safe),
        None => Err(Unread(None)),
    }
}

/// Returns what a kubectl command that may destroy does.
///
/// `name` is the command and `rest` the arguments after it.
fn kubectl_command<'a>(name: &str, rest: &'a [Arg], shell: Shell) -> Say<'a> {
    let operands = words(rest, KUBECTL_VALUES);
    let target = operands.first().copied();
    match name {
        "delete" => Destroys(kubectl_delete_reason(&operands, rest), target),
        "drain" => Destroys("evicts every pod from a node", target),
        "scale" => match count_of(rest, "--replicas", KUBECTL_VALUES) {
            Replicas::Zero => Destroys("scales a workload down to nothing", target),
            Replicas::Unread => Unread(Some("scales to a count only known when it runs")),
            Replicas::Other => Safe,
        },
        "replace" => destroys(
            flagged(rest, shell, None, Some("force")),
            "deletes and recreates cluster objects",
            target,
        ),
        "apply" if has_flag(rest, None, Some("prune")) => {
            Destroys("deletes cluster objects the files do not list", target)
        }
        // `--force` deletes an object it cannot patch and creates it again.
        "apply"
            if flags(rest, KUBECTL_VALUES)
                .into_iter()
                .filter_map(|arg| given(arg, "force"))
                .next_back()
                .is_some_and(|given| given != GoFlagValue::Off) =>
        {
            Destroys("deletes and recreates cluster objects", target)
        }
        "apply" => destroys(
            flagged(rest, shell, None, Some("prune")),
            "deletes cluster objects the files do not list",
            target,
        ),
        _ => Safe,
    }
}

/// Returns what a `kubectl delete` of `operands` deletes, in words.
///
/// It is a namespace, objects in every namespace, every object of a kind, or
/// cluster objects.
fn kubectl_delete_reason(operands: &[&Arg], rest: &[Arg]) -> &'static str {
    let kind = operands
        .first()
        .and_then(|arg| arg.known())
        .map(str::to_ascii_lowercase);
    let kind = kind
        .as_deref()
        .map(|kind| kind.split('/').next().unwrap_or(kind));
    if matches!(kind, Some("namespace" | "namespaces" | "ns")) {
        "deletes a namespace and everything in it"
    } else if has_flag(rest, Some('A'), Some("all-namespaces")) {
        "deletes objects in every namespace"
    } else if has_flag(rest, None, Some("all")) || kind == Some("all") {
        "deletes every object of a kind"
    } else {
        "deletes cluster objects"
    }
}

/// Judges `microk8s kubectl …`, `microk8s helm …` (and `helm3`), and its own `reset`.
pub(super) fn microk8s(args: &[Arg], shell: Shell) -> Say<'_> {
    let Some((cmd, rest)) = command(args, SMALL_CLUSTER_VALUES) else {
        return Safe;
    };
    match cmd.known() {
        Some("kubectl") => kubectl(rest, shell),
        Some("helm" | "helm3") => helm(rest),
        Some("reset") => Destroys("deletes every workload of a MicroK8s cluster", None),
        Some(_) => Safe,
        None => Unread(None),
    }
}

/// Judges `k3s kubectl …` and `k0s kubectl …` (or `k0s kc …`).
///
/// `names` are the program's names for its kubectl.
pub(super) fn k3s<'a>(args: &'a [Arg], values: &[&str], names: &[&str], shell: Shell) -> Say<'a> {
    let Some((cmd, rest)) = command(args, values) else {
        return Safe;
    };
    match cmd.known() {
        Some(name) if names.contains(&name) => kubectl(rest, shell),
        Some(_) => Safe,
        None => Unread(None),
    }
}

/// Judges `minikube delete`, and `minikube kubectl -- …`.
pub(super) fn minikube(args: &[Arg], shell: Shell) -> Say<'_> {
    let Some((cmd, rest)) = command(args, MINIKUBE_VALUES) else {
        return Safe;
    };
    match cmd.known() {
        Some("delete") => Destroys("deletes a local Kubernetes cluster", None),
        Some("node") => sub(
            rest,
            MINIKUBE_VALUES,
            &["delete"],
            "deletes a node of a local Kubernetes cluster",
        ),
        Some("kubectl") => kubectl(rest, shell),
        Some(_) => Safe,
        None => Unread(None),
    }
}

pub(super) fn helm(args: &[Arg]) -> Say<'_> {
    let Some((cmd, rest)) = command(args, HELM_VALUES) else {
        return Safe;
    };
    match cmd.known() {
        Some("uninstall" | "un" | "delete" | "del") if !rehearsal(rest, HELM_VALUES, "dry-run") => {
            Destroys(
                "uninstalls a Helm release",
                words(rest, HELM_VALUES).first().copied(),
            )
        }
        Some(_) => Safe,
        None => Unread(None),
    }
}

pub(super) fn kind(args: &[Arg]) -> Say<'_> {
    let Some((cmd, rest)) = command(args, SMALL_CLUSTER_VALUES) else {
        return Safe;
    };
    match cmd.known() {
        Some("delete") => {
            let what = words(rest, SMALL_CLUSTER_VALUES);
            if is_one_of(what.first().copied(), &["cluster", "clusters"]) {
                Destroys("deletes a local Kubernetes cluster", None)
            } else if what.first().is_some_and(|word| word.known().is_none()) {
                Unread(None)
            } else {
                Safe
            }
        }
        Some(_) => Safe,
        None => Unread(None),
    }
}

pub(super) fn k3d(args: &[Arg]) -> Say<'_> {
    let Some((cmd, rest)) = command(args, SMALL_CLUSTER_VALUES) else {
        return Safe;
    };
    match cmd.known() {
        Some("cluster" | "node" | "registry") => {
            let what = words(rest, SMALL_CLUSTER_VALUES);
            if is_one_of(what.first().copied(), &["delete", "del", "rm", "remove"]) {
                Destroys("deletes a local Kubernetes cluster", None)
            } else if what.first().is_some_and(|word| word.known().is_none()) {
                Unread(None)
            } else {
                Safe
            }
        }
        Some(_) => Safe,
        None => Unread(None),
    }
}
