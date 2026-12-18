//! The rule about resources the guard sees no path for.
//!
//! These are containers and their volumes, cluster objects, infrastructure
//! stacks, hosted repositories and sites. They also include what a cloud CLI, a
//! cloud's PowerShell cmdlet or an object store deletes.
//!
//! Each program is read like git is: the program, its global options, its
//! command and sub-command, and the few options that change what a command
//! does (`-v`, `--all`, `--dry-run`). Listing, creating and describing are
//! safe; what is left is a table of delete verbs for each CLI.

use super::hedged;
use super::Checker;
use crate::unit::{Arg, Flagged, Unit};
use crate::{Rule, Shell};

mod args;
mod clouds;
mod cmdlet_tables;
mod cmdlets;
mod containers;
mod scale;
mod specs;
mod stacks;
mod values;
mod verbs;

pub(super) use args::{command, words};
use args::{helped, rehearsed};
use clouds::{aws, complete_deployment, firebase, forge, gcloud, gsutil, nomad};
use cmdlets::{cloud_cmdlet, has_extension};
use containers::{compose, engine, helm, k3d, k3s, kind, kubectl, microk8s, minikube};
use scale::{fly_scale, heroku_scale, scaled};
use specs::{
    AMPLIFY, ARGOCD, AZ, CONSUL, DOCTL, EKSCTL, EXO, FLUX, FLYCTL, HCLOUD, HCLOUD_REBUILD, HEROKU,
    IBMCLOUD, KOPS, LINODE_CLI, NETLIFY, OCI, OPENSTACK, SCW, SUPABASE, VERCEL, WRANGLER,
};
use stacks::{or_else, pulumi, terraform, terragrunt};
use values::{values_of, K0S_VALUES};
pub(super) use values::{
    COMPOSE_VALUES, ENGINE_VALUES, HEROKU_VALUES, KUBECTL_VALUES, SUPABASE_VALUES,
};
use verbs::first_word;

/// What a program's line says.
enum Say<'a> {
    /// Nothing that destroys.
    Safe,
    /// A reason a prompt can show, and the thing it acts on.
    Destroys(&'static str, Option<&'a Arg>),
    /// As `Destroys`, when only a dynamic argument may turn the option on.
    ///
    /// The argument may be the option that destroys (see [`hedged`]).
    May(&'static str, Option<&'a Arg>),
    /// The command is dynamic.
    ///
    /// `None` is the usual reason ("runs a docker command only known when it
    /// runs"), and `Some` holds its own.
    Unread(Option<&'static str>),
}

use Say::{Destroys, May, Safe, Unread};

/// Returns what an option that destroys says, by how it is given.
///
/// It is `Destroys` for an option written out, and `May` for one a dynamic
/// argument may be. It is `Safe` without it.
fn destroys<'a>(flagged: Flagged, reason: &'static str, target: Option<&'a Arg>) -> Say<'a> {
    match flagged {
        Flagged::Written => Destroys(reason, target),
        Flagged::Unread => May(reason, target),
        Flagged::Absent => Safe,
    }
}

impl Say<'_> {
    /// Returns what `self` says, or what `next` says when that is more.
    ///
    /// A line that destroys outweighs a dynamic one, and a dynamic one outweighs
    /// a safe one.
    fn or_else(self, next: impl FnOnce() -> Self) -> Self {
        match self {
            Destroys(..) => self,
            May(..) => match next() {
                said @ Destroys(..) => said,
                _ => self,
            },
            Unread(_) => match next() {
                said @ (Destroys(..) | May(..)) => said,
                _ => self,
            },
            Safe => next(),
        }
    }
}

impl Checker<'_> {
    /// Judges containers, clusters, infrastructure stacks and cloud resources.
    #[allow(clippy::too_many_lines, reason = "a table of programs, one arm each")]
    pub(super) fn judge_resources(&mut self, unit: &Unit, key: &str) {
        if unit.shell == Shell::PowerShell && !has_extension(unit) {
            if let Some((flagged, reason)) =
                cloud_cmdlet(key, &unit.args, self.split.sets_defaults())
            {
                match flagged {
                    Flagged::Written => self.add_finding(Rule::DestroyResources, reason, None),
                    Flagged::Unread => {
                        self.add_finding(Rule::DestroyResources, hedged(reason), None);
                    }
                    Flagged::Absent => {}
                }
                return;
            }
        }
        let args = unit.args.as_slice();
        let read_as = read_as(key);
        let values = values_of(read_as);
        if helped(args, &values) {
            return;
        }
        let said = match read_as {
            // Containers.
            "docker" | "podman" | "nerdctl" => engine(args, unit, self.split),
            "docker-compose" | "podman-compose" => compose(args, unit.shell),
            "docker-machine" => first_word(
                args,
                &values,
                |word| matches!(word, "rm" | "remove"),
                "deletes a virtual machine and its containers",
            ),
            "colima" => first_word(
                args,
                &values,
                |word| word == "delete",
                "deletes a virtual machine and its containers",
            ),
            // Clusters.
            "kubectl" | "oc" => kubectl(args, unit.shell),
            "microk8s" => microk8s(args, unit.shell),
            "k3s" => k3s(args, &[], &["kubectl"], unit.shell),
            // `kc` is k0s's short name for its kubectl.
            "k0s" => k3s(args, K0S_VALUES, &["kubectl", "kc"], unit.shell),
            "minikube" => minikube(args, unit.shell),
            "helm" => helm(args),
            "helmfile" => first_word(
                args,
                &values,
                |word| matches!(word, "destroy" | "delete"),
                "uninstalls the Helm releases a helmfile lists",
            ),
            "kind" => kind(args),
            "k3d" => k3d(args),
            "argocd" => ARGOCD.find(args, &values),
            "flux" => FLUX.find(args, &values),
            "nomad" => nomad(args, &values, unit.shell),
            "skaffold" => first_word(
                args,
                &values,
                |word| word == "delete",
                "deletes what skaffold deployed",
            ),
            "tilt" => first_word(
                args,
                &values,
                |word| word == "down",
                "deletes what tilt deployed",
            ),
            // Infrastructure.
            "terraform" | "tofu" => terraform(args, unit),
            "terragrunt" => terragrunt(args, unit),
            "pulumi" => pulumi(args),
            "cdk" => first_word(
                args,
                &values,
                |word| word == "destroy",
                "destroys the stacks of a CDK app",
            ),
            "cdktf" => first_word(
                args,
                &values,
                |word| word == "destroy",
                "destroys the stacks of a CDKTF app",
            ),
            "sst" => first_word(
                args,
                &values,
                |word| word == "remove",
                "removes everything an SST app created",
            ),
            // In PowerShell a bare `sls` is the alias of Select-String, and an
            // alias wins over any program on the path. So it never runs
            // serverless. Still, `sls.cmd`, a path and `serverless` do.
            "serverless" | "sls" if !is_select_string_alias(unit) => first_word(
                args,
                &values,
                |word| word == "remove",
                "removes a Serverless service and its resources",
            ),
            "vagrant" => first_word(
                args,
                &values,
                |word| word == "destroy",
                "destroys virtual machines",
            ),
            // Cloud.
            "aws" => aws(args, unit.shell),
            "gcloud" => gcloud(args, &values, unit.shell),
            "gsutil" => gsutil(args, unit.shell),
            "az" => AZ
                .find(args, &values)
                .or_else(|| complete_deployment(args, &values)),
            "doctl" => DOCTL.find(args, &values),
            "flyctl" | "fly" => FLYCTL
                .find(args, &values)
                .or_else(|| fly_scale(args, &values)),
            "vercel" => VERCEL.find(args, &values),
            "heroku" => HEROKU
                .find(args, &values)
                .or_else(|| heroku_scale(args, &values)),
            "wrangler" => WRANGLER.find(args, &values),
            "firebase" => firebase(args, &values),
            "hcloud" => or_else(HCLOUD.find(args, &values), || {
                HCLOUD_REBUILD.find(args, &values)
            }),
            "scw" => SCW.find(args, &values),
            "oci" => OCI.find(args, &values),
            "eksctl" => EKSCTL.find(args, &values),
            "kops" => KOPS.find(args, &values),
            "sam" => first_word(
                args,
                &values,
                |word| word == "delete",
                "deletes an AWS SAM application's stack",
            ),
            "amplify" => AMPLIFY.find(args, &values),
            "azd" => first_word(
                args,
                &values,
                |word| word == "down",
                "deletes the Azure resources of an azd project",
            ),
            "eb" => first_word(
                args,
                &values,
                |word| word == "terminate",
                "terminates an Elastic Beanstalk environment",
            ),
            "openstack" => OPENSTACK.find(args, &values),
            "linode-cli" => LINODE_CLI.find(args, &values),
            "exo" => EXO.find(args, &values),
            "ibmcloud" => IBMCLOUD.find(args, &values),
            "multipass" => first_word(
                args,
                &values,
                |word| matches!(word, "delete" | "purge"),
                "deletes virtual machines",
            ),
            "consul" => CONSUL.find(args, &values),
            // Repositories and sites.
            "gh" => forge(
                args,
                &values,
                "deletes a GitHub repository, release or other object",
                "deletes what a GitHub API call names",
                "calls the GitHub API with a method only known when it runs",
            ),
            "glab" => forge(
                args,
                &values,
                "deletes a GitLab project, release or other object",
                "deletes what a GitLab API call names",
                "calls the GitLab API with a method only known when it runs",
            ),
            "netlify" => NETLIFY.find(args, &values),
            "supabase" => SUPABASE.find(args, &values),
            // Storage.
            "rclone" | "s3cmd" | "mc"
                if rehearsed(args, &values, (read_as != "mc").then_some("-n")) =>
            {
                Safe
            }
            "rclone" => first_word(
                args,
                &values,
                |word| matches!(word, "purge" | "delete" | "deletefile" | "cleanup"),
                "deletes files in a remote store",
            ),
            "s3cmd" => first_word(
                args,
                &values,
                |word| matches!(word, "rb" | "del" | "rm"),
                "deletes S3 buckets or objects",
            ),
            "mc" => first_word(
                args,
                &values,
                |word| matches!(word, "rb" | "rm"),
                "deletes buckets or objects in an object store",
            ),
            _ => return,
        };
        let said = said.or_else(|| scaled(key, args, &values));
        match said {
            Safe => {}
            Destroys(reason, target) => self.add_finding(Rule::DestroyResources, reason, target),
            May(reason, target) => self.add_finding(Rule::DestroyResources, hedged(reason), target),
            Unread(Some(reason)) => self.add_finding(Rule::Unknown, reason, None),
            Unread(None) => self.add_finding(
                Rule::Unknown,
                format!(
                    "runs {} {key} command only known when it runs",
                    article(key)
                ),
                None,
            ),
        }
    }
}

/// Returns whether the unit is PowerShell's `sls`, the alias of `Select-String`.
///
/// It must be written bare: any case, no extension and no path.
fn is_select_string_alias(unit: &Unit) -> bool {
    unit.shell == Shell::PowerShell
        && unit
            .program
            .known()
            .is_some_and(|program| program.eq_ignore_ascii_case("sls"))
}

/// Returns the article before a program's name: `an aws command`, `a docker command`.
///
/// Programs taken as letters (`sst`) count by the sound of the first one.
fn article(program: &str) -> &'static str {
    if program.starts_with(['a', 'e', 'i', 'o', 'u'])
        || matches!(program, "sst" | "sls" | "scw" | "s3cmd" | "mc" | "mcli")
    {
        "an"
    } else {
        "a"
    }
}

/// Returns the program a front end, a renamed build or a copy is taken as.
///
/// A renamed build is a build of another name, and a copy is a second copy.
///
/// Each takes the same commands as the program it stands for:
/// - `kubecolor` colours kubectl's output;
/// - `microk8s.kubectl` is the kubectl a snap installs, and `microk8s.helm`
///   and `microk8s.helm3` its helm;
/// - `helm3` is a second helm;
/// - `podman-remote`, `finch` (a nerdctl in a virtual machine) and
///   `nerdctl.lima` take the commands of docker's own line;
/// - `mcli` is the `MinIO` client, where `mc` is Midnight Commander.
pub(super) fn read_as(key: &str) -> &str {
    match key {
        "kubecolor" | "microk8s.kubectl" => "kubectl",
        "helm3" | "microk8s.helm" | "microk8s.helm3" => "helm",
        "mcli" => "mc",
        "podman-remote" => "podman",
        "finch" | "nerdctl.lima" => "nerdctl",
        _ => key,
    }
}
