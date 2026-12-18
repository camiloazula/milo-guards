//! Infrastructure stacks: terraform, terragrunt and pulumi.

use super::args::{command, flags, is_one_of, rehearsal, turned_on, walk, words, written};
use super::values::{PULUMI_VALUES, TERRAGRUNT_VALUES};
use super::Say;
use super::Say::{Destroys, May, Safe, Unread};
use crate::unit::{unread_option, Arg, Unit};

const TERRAFORM_DESTROYS: &str = "destroys the infrastructure a configuration manages";

pub(super) fn terraform<'a>(args: &'a [Arg], unit: &Unit) -> Say<'a> {
    match command(args, &[]) {
        Some((cmd, rest)) => terraform_command(cmd, rest, unit),
        None => Safe,
    }
}

/// Returns a terraform command, `cmd`, with the arguments after it.
fn terraform_command<'a>(cmd: &Arg, rest: &'a [Arg], unit: &Unit) -> Say<'a> {
    match cmd.known() {
        Some("destroy") => Destroys(TERRAFORM_DESTROYS, None),
        Some("apply") => apply(rest, unit),
        // What leaves the state is no longer managed, and a workspace's
        // state is gone with it.
        Some("state") if !rehearsal(rest, &[], "dry-run") => sub(
            rest,
            &[],
            &["rm"],
            "removes resources from the Terraform state",
        ),
        Some("workspace") => sub(rest, &[], &["delete"], "deletes a Terraform workspace"),
        Some(_) => Safe,
        None => Unread(None),
    }
}

/// Judges `terraform apply` with `rest` after it, and its arguments from variables.
///
/// The line gives it arguments in `TF_CLI_ARGS` and `TF_CLI_ARGS_apply`.
/// Terraform puts those in front of its own. The option `-destroy` destroys
/// everything. `-replace=ADDRESS` destroys what it names to create it again.
/// A dynamic value of those variables may be either.
fn apply<'a>(rest: &[Arg], unit: &Unit) -> Say<'a> {
    let TfCliArgs { mut args, unread } = tf_cli_args(unit, "apply");
    args.extend_from_slice(rest);
    if turned_on(&args, "destroy") {
        Destroys(TERRAFORM_DESTROYS, None)
    } else if replaces(&args) {
        Destroys("destroys resources to create them again", None)
    } else if unread_option(rest, unit.shell) {
        May(TERRAFORM_DESTROYS, None)
    } else if unread {
        Unread(Some(
            "runs terraform apply with arguments only known when it runs",
        ))
    } else {
        Safe
    }
}

/// The arguments terraform reads from its variables, and whether one is dynamic.
struct TfCliArgs {
    /// The arguments of the values that are known.
    args: Vec<Arg>,
    /// Whether one of the values is dynamic.
    ///
    /// The known ones are read all the same. One that destroys does so
    /// whatever the other holds.
    unread: bool,
}

/// Returns the arguments terraform's `command` reads from its variables.
///
/// The variables are `TF_CLI_ARGS` and `TF_CLI_ARGS_<command>`, as the line
/// sets them where the unit runs. They are split at spaces as terraform
/// splits them, with quotes taken off.
fn tf_cli_args(unit: &Unit, command: &str) -> TfCliArgs {
    let mut found = Vec::new();
    let mut unread = false;
    for (name, value) in unit.argument_variables.iter() {
        let applies = name == "TF_CLI_ARGS" || name.strip_prefix("TF_CLI_ARGS_") == Some(command);
        if !applies {
            continue;
        }
        let Some(text) = value.known() else {
            unread = true;
            continue;
        };
        found.extend(
            text.split_whitespace()
                .map(|word| Arg::Known(word.replace(['"', '\''], ""))),
        );
    }
    TfCliArgs {
        args: found,
        unread,
    }
}

/// Returns whether `-replace` is given before `--`.
///
/// It is a Go flag that takes an address: `-replace=ADDRESS`,
/// `-replace ADDRESS` or `--replace=…`.
fn replaces(args: &[Arg]) -> bool {
    flags(args, &[]).into_iter().any(|arg| {
        let text = written(arg);
        let text = text.strip_prefix("--").or_else(|| text.strip_prefix('-'));
        text.is_some_and(|name| name == "replace" || name.starts_with("replace="))
    })
}

/// Returns a command whose next word says what it does (`terraform state rm`).
///
/// One of `names` destroys what follows it, and another known word is safe. A
/// dynamic word may be any of them.
pub(super) fn sub<'a>(
    rest: &'a [Arg],
    values: &[&str],
    names: &[&str],
    reason: &'static str,
) -> Say<'a> {
    let what = words(rest, values);
    match what.first().map(|word| word.known()) {
        Some(Some(text)) if names.contains(&text) => Destroys(reason, what.get(1).copied()),
        Some(None) => Unread(None),
        _ => Safe,
    }
}

/// Returns the first answer, unless it is safe: then the second.
pub(super) fn or_else<'a>(said: Say<'a>, next: impl FnOnce() -> Say<'a>) -> Say<'a> {
    match said {
        Safe => next(),
        said => said,
    }
}

/// Returns what terragrunt does: terraform's commands, also run over every module.
///
/// Examples are `run-all destroy`, `run --all -- state rm x` and the old
/// `destroy-all`. `run-all`, `run` and `exec` come before the command. The
/// command is read like terraform reads it: terragrunt's own word, or else
/// the first word after a `--`, which is handed to terraform (or to the
/// program `exec` runs). A `-destroy` given to terragrunt counts for the
/// `apply` it runs. terraform gets terragrunt's own arguments and its
/// environment.
pub(super) fn terragrunt<'a>(args: &'a [Arg], unit: &Unit) -> Say<'a> {
    let (own, passed) = match walk(args, TERRAGRUNT_VALUES).1 {
        Some(at) => (
            args.get(..at).unwrap_or_default(),
            args.get(at + 1..).unwrap_or_default(),
        ),
        None => (args, &[][..]),
    };
    let destroy = turned_on(args, "destroy");
    let mut rest = own;
    while let Some((word, after)) = command(rest, TERRAGRUNT_VALUES) {
        match word.known() {
            None => return Unread(None),
            Some("run-all" | "run" | "hcl" | "exec") => rest = after,
            Some(_) => return terragrunt_command(word, after, own, destroy, unit),
        }
    }
    match command(passed, &[]) {
        Some((word, after)) => terragrunt_command(word, after, own, destroy, unit),
        None => Safe,
    }
}

/// Returns the command terragrunt runs, `word`, with the arguments after it.
///
/// `own` are terragrunt's own arguments, before any `--`.
fn terragrunt_command<'a>(
    word: &Arg,
    after: &'a [Arg],
    own: &[Arg],
    destroy: bool,
    unit: &Unit,
) -> Say<'a> {
    match word.known() {
        Some("destroy-all") => Destroys(TERRAFORM_DESTROYS, None),
        Some("apply") if destroy => Destroys(TERRAFORM_DESTROYS, None),
        Some("apply") => apply(&[own, after].concat(), unit),
        // `exec -- terraform destroy`.
        Some("terraform" | "tofu") => terraform(after, unit),
        _ => terraform_command(word, after, unit),
    }
}

pub(super) fn pulumi(args: &[Arg]) -> Say<'_> {
    let Some((cmd, rest)) = command(args, PULUMI_VALUES) else {
        return Safe;
    };
    match cmd.known() {
        Some("destroy" | "down" | "dn") if !rehearsal(rest, PULUMI_VALUES, "preview-only") => {
            Destroys("destroys the resources of a Pulumi stack", None)
        }
        Some("state") => sub(
            rest,
            PULUMI_VALUES,
            &["delete"],
            "removes resources from a Pulumi stack's state",
        ),
        Some("stack") => {
            let what = words(rest, PULUMI_VALUES);
            if is_one_of(what.first().copied(), &["rm", "remove"]) {
                Destroys("deletes a Pulumi stack", None)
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
