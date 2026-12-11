//! The cloud CLIs and hosted platforms: aws, gcloud, firebase, nomad, `gh` and `glab`, gsutil and
//! an Azure deployment in complete mode.

use super::args::{command, flags, turned_on, words, written};
use super::stacks::or_else;
use super::values::{AWS_VALUES, GH_API_VALUES, GSUTIL_VALUES};
use super::verbs::cloud;
use super::Say::{Destroys, Safe, Unread};
use super::{destroys, Say};
use crate::detect::transfers::gcloud_track;
use crate::unit::{flagged, has_flag, unread_option, Arg, Flagged};
use crate::Shell;

pub(super) fn aws(args: &[Arg], shell: Shell) -> Say<'_> {
    let words = words(args, AWS_VALUES);
    let Some(service) = words.first() else {
        return Safe;
    };
    let Some(service_name) = service.known() else {
        return Unread(None);
    };
    let Some(command_word) = words.get(1) else {
        return Safe;
    };
    let Some(verb) = command_word.known() else {
        return Unread(None);
    };
    let target = words.get(2).copied();
    if rehearses(args) {
        return Safe;
    }
    match (service_name, verb) {
        ("s3", "rm") if has_flag(args, None, Some("recursive")) => {
            Destroys("deletes every object under a prefix", target)
        }
        ("s3", "rm") => Destroys("deletes objects from a bucket", target),
        ("s3", "rb") => Destroys("deletes a bucket", target),
        ("s3", "sync") => destroys(
            flagged(args, shell, None, Some("delete")),
            "deletes the objects the source does not have",
            target,
        ),
        (_, "terminate-instances") => Destroys("terminates EC2 instances", target),
        (_, verb)
            if verb.starts_with("delete-")
                || verb.starts_with("batch-delete-")
                || verb.starts_with("terminate-")
                || verb.starts_with("purge-")
                || matches!(
                    verb,
                    "delete"
                        | "schedule-key-deletion"
                        | "deregister-image"
                        | "close-account"
                        | "release-address"
                        | "release-hosts"
                ) =>
        {
            Destroys("deletes AWS resources", target)
        }
        _ => Safe,
    }
}

/// Whether an aws line only rehearses: `--dry-run` (`--dryrun` for `s3`),
/// unless a later `--no-dry-run` turns it off. The CLI reads the last of the
/// two.
fn rehearses(args: &[Arg]) -> bool {
    let mut on = false;
    for text in flags(args, &[]).into_iter().filter_map(Arg::known) {
        if text == "--no-dry-run" {
            on = false;
        } else if let Some(name) = text.strip_prefix("--") {
            if ["dry-run", "dryrun"].iter().any(|flag| {
                name == *flag || name.strip_prefix(flag).is_some_and(|r| r.starts_with('='))
            }) {
                on = true;
            }
        }
    }
    on
}

/// `gcloud`: a delete or destroy verb, `storage rm`, and `storage rsync`
/// with `--delete-unmatched-destination-objects`, which deletes what the
/// source does not have like `gsutil rsync -d`.
pub(super) fn gcloud<'a>(args: &'a [Arg], values: &[&str], shell: Shell) -> Say<'a> {
    // The release track in front of the group (`gcloud beta compute`) is
    // not one of the words read.
    let track = gcloud_track(
        "gcloud",
        words(args, values).first().and_then(|word| word.known()),
    );
    let said = cloud(
        args,
        values,
        6 + track,
        false,
        |before, word| {
            matches!(word, "delete" | "destroy" | "bulk-delete")
                || (before == Some("storage") && word == "rm")
        },
        &["delete-"],
        "deletes Google Cloud resources",
    );
    if !matches!(said, Safe) {
        return said;
    }
    let words = words(args, values);
    let storage_rsync = words
        .get(track)
        .is_some_and(|w| w.known() == Some("storage"))
        && words
            .get(track + 1)
            .is_some_and(|w| w.known() == Some("rsync"));
    if storage_rsync {
        let said = destroys(
            flagged(
                args,
                shell,
                None,
                Some("delete-unmatched-destination-objects"),
            ),
            "deletes the objects the source does not have",
            words.get(track + 2).copied(),
        );
        if !matches!(said, Safe) {
            return said;
        }
    }
    said
}

/// `firebase`: a `…:delete`, `…:remove` or `…:uninstall` command;
/// `database:set`, which replaces what is at a path (`/` is the whole
/// database); and `hosting:disable`, which takes a site offline.
pub(super) fn firebase<'a>(args: &'a [Arg], values: &[&str]) -> Say<'a> {
    or_else(
        cloud(
            args,
            values,
            1,
            true,
            |_, word| {
                word.ends_with(":delete")
                    || word.ends_with(":remove")
                    || word.ends_with(":uninstall")
            },
            &[],
            "deletes Firebase resources",
        ),
        || {
            let words = words(args, values);
            match words.first().and_then(|word| word.known()) {
                Some("database:set") => Destroys(
                    "replaces data in a Firebase database",
                    words.get(1).copied(),
                ),
                Some("hosting:disable") => Destroys("takes a Firebase site offline", None),
                _ => Safe,
            }
        },
    )
}

/// `nomad`: a `delete` or `purge` among the first words, and a job stopped
/// with `-purge` (`nomad job stop -purge web`, or the older `nomad stop`),
/// which deletes it from the cluster.
pub(super) fn nomad<'a>(args: &'a [Arg], values: &[&str], shell: Shell) -> Say<'a> {
    or_else(
        cloud(
            args,
            values,
            3,
            false,
            |_, word| matches!(word, "delete" | "purge"),
            &[],
            "deletes Nomad objects",
        ),
        || {
            let words = words(args, values);
            let at = usize::from(words.first().and_then(|word| word.known()) == Some("job"));
            if words.get(at).and_then(|word| word.known()) == Some("stop") {
                destroys(
                    Flagged::of(turned_on(args, "purge"), unread_option(args, shell)),
                    "stops a Nomad job and deletes it",
                    words.get(at + 1).copied(),
                )
            } else {
                Safe
            }
        },
    )
}

/// `gh` and `glab`: a `delete` or `delete-*` after a group (`repo delete`,
/// `release delete-asset`), and an `api` call whose method is `DELETE`. An
/// alias is the CLI's own setting, so `alias delete` is safe.
pub(super) fn forge<'a>(
    args: &'a [Arg],
    values: &[&str],
    deletes: &'static str,
    api_deletes: &'static str,
    api_unread: &'static str,
) -> Say<'a> {
    let Some((group, rest)) = command(args, values) else {
        return Safe;
    };
    match group.known() {
        Some("alias") => Safe,
        Some("api") => api(rest, api_deletes, api_unread),
        _ => cloud(
            args,
            values,
            2,
            false,
            |_, word| word == "delete",
            &["delete-"],
            deletes,
        ),
    }
}

/// `gh api` and `glab api`: the method is the last `-X` or `--method`
/// given (`-X DELETE`, `--method=delete`, `-XDELETE`), in any case. One only
/// known when it runs may be `DELETE`.
fn api<'a>(args: &'a [Arg], deletes: &'static str, unread: &'static str) -> Say<'a> {
    let mut method = None;
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        at += 1;
        let text = written(arg);
        if arg.known() == Some("--") {
            break;
        }
        if matches!(arg.known(), Some("-X" | "--method")) {
            method = args.get(at).map(|value| value.known());
            at += 1;
        } else if let Some(value) = text
            .strip_prefix("--method=")
            .or_else(|| text.strip_prefix("-X"))
        {
            method = Some(arg.known().map(|_| value));
        } else if arg
            .known()
            .is_some_and(|known| GH_API_VALUES.contains(&known))
        {
            at += 1;
        }
    }
    let target = words(args, GH_API_VALUES).first().copied();
    match method {
        Some(Some(method)) if method.eq_ignore_ascii_case("delete") => Destroys(deletes, target),
        Some(None) => Unread(Some(unread)),
        _ => Safe,
    }
}

pub(super) fn gsutil(args: &[Arg], shell: Shell) -> Say<'_> {
    let Some((cmd, rest)) = command(args, GSUTIL_VALUES) else {
        return Safe;
    };
    let target = words(rest, &["-x", "-j", "-J", "-a"]).first().copied();
    match cmd.known() {
        Some("rm") => Destroys("deletes Cloud Storage objects", target),
        Some("rb") => Destroys("deletes a Cloud Storage bucket", target),
        Some("rsync") => destroys(
            flagged(rest, shell, Some('d'), None),
            "deletes the objects the source does not have",
            target,
        ),
        Some(_) => Safe,
        None => Unread(None),
    }
}

/// `az deployment group create --mode Complete` (also the older `az group
/// deployment create`): a deployment in complete mode deletes every resource
/// in the group its template does not list. `what-if` and `validate` only
/// show what it would do.
pub(super) fn complete_deployment<'a>(args: &'a [Arg], values: &[&str]) -> Say<'a> {
    let words = words(args, values);
    let names = |path: &[&str]| {
        words.len() >= path.len()
            && path
                .iter()
                .zip(&words)
                .all(|(name, word)| word.known() == Some(*name))
    };
    if !names(&["deployment", "group", "create"]) && !names(&["group", "deployment", "create"]) {
        return Safe;
    }
    let mut mode = None;
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        at += 1;
        let text = written(arg);
        if arg.known() == Some("--") {
            break;
        }
        if text == "--mode" {
            mode = args.get(at);
            at += 1;
        } else if text.starts_with("--mode=") {
            mode = Some(arg);
        } else if arg.known().is_some_and(|known| values.contains(&known)) {
            at += 1;
        }
    }
    let Some(mode) = mode else {
        return Safe;
    };
    match mode.known() {
        Some(text) => {
            let value = text.strip_prefix("--mode=").unwrap_or(text);
            if value.eq_ignore_ascii_case("complete") {
                Destroys(
                    "deletes the resources of a group its template does not list",
                    None,
                )
            } else {
                Safe
            }
        }
        None => Unread(Some("deploys in a mode only known when it runs")),
    }
}
