//! The options each program takes a value for, before its command.
//!
//! A value that is missed would be taken as the command.

/// Returns the options a program, and the programs it runs, take a value for.
///
/// They are the words a rehearsal or help flag can be the value of. A
/// wrapper reads the lists of what it wraps too. Reading one word too many
/// as a value only makes a line riskier.
pub(super) fn values_of(key: &str) -> Vec<&'static str> {
    let list: &[&[&'static str]] = match key {
        "docker" | "podman" | "nerdctl" => &[ENGINE_VALUES, COMPOSE_VALUES, RM_VALUES, RMI_VALUES],
        "docker-compose" | "podman-compose" => &[COMPOSE_VALUES],
        "docker-machine" => &[DOCKER_MACHINE_VALUES],
        "colima" => &[COLIMA_VALUES],
        "kubectl" | "oc" | "k3s" => &[KUBECTL_VALUES],
        "k0s" => &[K0S_VALUES, KUBECTL_VALUES],
        "microk8s" => &[SMALL_CLUSTER_VALUES, KUBECTL_VALUES, HELM_VALUES],
        "minikube" => &[MINIKUBE_VALUES, KUBECTL_VALUES],
        "helm" => &[HELM_VALUES],
        "helmfile" => &[HELMFILE_VALUES],
        "argocd" => &[ARGOCD_VALUES],
        "flux" => &[FLUX_VALUES],
        "nomad" => &[NOMAD_VALUES],
        "skaffold" => &[SKAFFOLD_VALUES],
        "tilt" => &[TILT_VALUES],
        "gh" | "glab" => &[GH_VALUES],
        "netlify" => &[NETLIFY_VALUES],
        "supabase" => &[SUPABASE_VALUES],
        "openstack" => &[OPENSTACK_VALUES],
        "linode-cli" => &[LINODE_VALUES],
        "exo" => &[EXO_VALUES],
        "azd" => &[AZD_VALUES],
        "eb" => &[EB_VALUES],
        "consul" => &[CONSUL_VALUES],
        "rclone" => &[RCLONE_VALUES],
        "s3cmd" => &[S3CMD_VALUES],
        "mc" => &[MC_VALUES],
        "kind" | "k3d" => &[SMALL_CLUSTER_VALUES],
        "terragrunt" => &[TERRAGRUNT_VALUES],
        "pulumi" => &[PULUMI_VALUES],
        "cdk" => &[CDK_VALUES],
        "cdktf" => &[CDKTF_VALUES],
        "sst" => &[SST_VALUES],
        "serverless" | "sls" => &[SERVERLESS_VALUES],
        "aws" => &[AWS_VALUES],
        "gcloud" => &[GCLOUD_VALUES],
        "gsutil" => &[GSUTIL_VALUES],
        "az" => &[AZ_VALUES],
        "doctl" => &[DOCTL_VALUES],
        "flyctl" | "fly" => &[FLY_VALUES],
        "vercel" => &[VERCEL_VALUES],
        "heroku" => &[HEROKU_VALUES],
        "wrangler" => &[WRANGLER_VALUES],
        "firebase" => &[FIREBASE_VALUES],
        "hcloud" => &[HCLOUD_VALUES],
        "scw" => &[SCW_VALUES],
        "oci" => &[OCI_VALUES],
        "eksctl" => &[EKSCTL_VALUES],
        "kops" => &[KOPS_VALUES],
        _ => &[],
    };
    list.concat()
}

// What each program takes a value for, before its command. A value that is
// missed would be taken as the command, so a missing one is a false safe.
// Each list holds the global options the program has that take one, as far
// as its help, manual and docs show them. A new one is added when it turns
// up.

/// Options of docker, podman and nerdctl that take a value.
pub(crate) const ENGINE_VALUES: &[&str] = &[
    "--config",
    "-c",
    "--context",
    "-H",
    "--host",
    "-l",
    "--log-level",
    "--tlscacert",
    "--tlscert",
    "--tlskey",
    "--connection",
    "--identity",
    "--url",
    "--root",
    "--runroot",
    "--storage-driver",
    "--storage-opt",
    "--conmon",
    "--cgroup-manager",
    "--events-backend",
    "--hooks-dir",
    "--network-config-dir",
    "--runtime",
    "--runtime-flag",
    "--tmpdir",
    "--imagestore",
    "--module",
    "--namespace",
    "-n",
    "--address",
    "-a",
    "--cni-path",
    "--cni-netconfpath",
    "--data-root",
    "--hosts-dir",
    "--snapshotter",
    "--cni-config-dir",
    "--cdi-spec-dirs",
    "--cdi-spec-dir",
    "--bridge-ip",
    "--out",
    "--ssh",
    "--tls-ca",
    "--tls-cert",
    "--tls-key",
    "--tls-details",
    "--network-cmd-path",
    "--volumepath",
    "--db-backend",
    "--host-gateway-ip",
    "--registries-conf",
    "--signature-policy",
    "--global-dns",
    "--global-dns-opts",
    "--global-dns-search",
];

/// Options of `docker compose` that take a value.
pub(crate) const COMPOSE_VALUES: &[&str] = &[
    "-f",
    "--file",
    "-p",
    "--project-name",
    "--profile",
    "--project-directory",
    "--env-file",
    "--ansi",
    "--parallel",
    "--progress",
    "--podman-args",
    "--podman-pull-args",
    "--podman-push-args",
    "--podman-build-args",
    "--podman-inspect-args",
    "--podman-run-args",
    "--podman-start-args",
    "--podman-stop-args",
    "--podman-rm-args",
    "--podman-volume-args",
    "--podman-path",
    "--in-pod",
    "--pod-args",
    "--context",
    "-H",
    "--host",
    "--log-level",
    "--tlscacert",
    "--tlscert",
    "--tlskey",
];

/// Options of the `prune` and `rm` subcommands that take a value.
///
/// The subcommands are those of `docker system`, `volume` and their like.
/// `--filter until=24h` names no target.
pub(super) const PRUNE_VALUES: &[&str] = &["--filter"];

/// Options of `docker rm` and `podman rm` that take a value.
pub(super) const RM_VALUES: &[&str] = &["-t", "--time", "--cidfile", "--filter"];

/// Options of kubectl and oc that take a value.
///
/// They are the global ones and those of the commands that matter here
/// (`delete`, `drain`, `scale`, `apply`).
pub(crate) const KUBECTL_VALUES: &[&str] = &[
    "-n",
    "--namespace",
    "--context",
    "--cluster",
    "--kubeconfig",
    "--user",
    "-s",
    "--server",
    "--token",
    "--as",
    "--as-group",
    "--as-uid",
    "--as-user-extra",
    "--kuberc",
    "--proxy-url",
    "--certificate-authority",
    "--client-certificate",
    "--client-key",
    "--cache-dir",
    "--request-timeout",
    "--tls-server-name",
    "--username",
    "--password",
    "--profile",
    "--profile-output",
    "-v",
    "--v",
    "--vmodule",
    "--log-flush-frequency",
    "--loglevel",
    "--log-file",
    "--log-dir",
    "--log-file-max-size",
    "--log-backtrace-at",
    "--stderrthreshold",
    "--config",
    "-f",
    "--filename",
    "-k",
    "--kustomize",
    "-l",
    "--selector",
    "-o",
    "--output",
    "--field-selector",
    "--grace-period",
    "--timeout",
    "--raw",
    "--replicas",
    "--current-replicas",
    "--resource-version",
    "--pod-selector",
    "--chunk-size",
    "--template",
    "--prune-allowlist",
    "--field-manager",
];

/// Options of helm that take a value.
pub(super) const HELM_VALUES: &[&str] = &[
    "-n",
    "--namespace",
    "--kube-context",
    "--kubeconfig",
    "--kube-as-user",
    "--kube-as-group",
    "--kube-apiserver",
    "--kube-ca-file",
    "--kube-token",
    "--kube-tls-server-name",
    "--burst-limit",
    "--qps",
    "--registry-config",
    "--repository-cache",
    "--repository-config",
    "--description",
    "--cascade",
    "--timeout",
    "--color",
    "--colour",
    "--content-cache",
];

/// Options of minikube that take a value.
pub(super) const MINIKUBE_VALUES: &[&str] = &[
    "-p",
    "--profile",
    "-v",
    "--v",
    "--vmodule",
    "--log_dir",
    "--log_file",
    "--log_file_max_size",
    "--stderrthreshold",
    "-o",
    "--output",
    "-b",
    "--bootstrapper",
    "--user",
    "--log_backtrace_at",
];

/// Options of k3d, kind and microk8s that take a value.
pub(super) const SMALL_CLUSTER_VALUES: &[&str] =
    &["--loglevel", "-v", "--verbosity", "--name", "-n"];

/// Options of pulumi that take a value.
pub(super) const PULUMI_VALUES: &[&str] = &[
    "--color",
    "-C",
    "--cwd",
    "--memprofilerate",
    "--profiling",
    "--tracing",
    "-v",
    "--verbose",
    "-s",
    "--stack",
    "-t",
    "--target",
    "-m",
    "--message",
    "-p",
    "--parallel",
    "--config-file",
    "--policy-pack",
    "--tracing-header",
];

/// Options of terragrunt that take a value.
pub(super) const TERRAGRUNT_VALUES: &[&str] = &[
    "--terragrunt-config",
    "--terragrunt-working-dir",
    "--terragrunt-download-dir",
    "--terragrunt-tfpath",
    "--terragrunt-log-level",
    "--working-dir",
    "--config",
    "--download-dir",
    "--tf-path",
    "--log-level",
    "--queue-include-dir",
    "--queue-exclude-dir",
    "--terragrunt-include-dir",
    "--terragrunt-exclude-dir",
    "--parallelism",
    "--terragrunt-parallelism",
    "--source",
    "--terragrunt-source",
    "--iam-assume-role",
    "--terragrunt-iam-role",
    "--log-format",
];

/// Options of cdk that take a value.
const CDK_VALUES: &[&str] = &[
    "-a",
    "--app",
    "-c",
    "--context",
    "-p",
    "--plugin",
    "-r",
    "--role-arn",
    "--profile",
    "--proxy",
    "--ca-bundle-path",
    "-o",
    "--output",
    "--toolkit-stack-name",
    "-t",
    "--build",
    "--telemetry-file",
    "--unstable",
];

/// Options of cdktf that take a value.
///
/// They are the global ones and those of the commands that destroy or
/// deploy.
const CDKTF_VALUES: &[&str] = &[
    "--log-level",
    "-a",
    "--app",
    "-o",
    "--output",
    "--parallelism",
    "--outputs-file",
    "--var",
    "--var-file",
];

/// Options of sst that take a value.
const SST_VALUES: &[&str] = &["--stage", "--profile", "--region", "--config"];

/// Options of serverless that take a value.
const SERVERLESS_VALUES: &[&str] = &[
    "--stage",
    "-s",
    "--region",
    "-r",
    "--aws-profile",
    "--config",
    "-c",
    "--param",
];

/// Options of the aws CLI that take a value.
pub(super) const AWS_VALUES: &[&str] = &[
    "--profile",
    "--region",
    "--output",
    "--endpoint-url",
    "--query",
    "--color",
    "--ca-bundle",
    "--cli-read-timeout",
    "--cli-connect-timeout",
    "--cli-binary-format",
];

/// Options of gcloud that take a value.
///
/// They are the global ones and those common to its commands. They are also
/// those of the everyday commands that name a thing.
const GCLOUD_VALUES: &[&str] = &[
    "--project",
    "--account",
    "--configuration",
    "--billing-project",
    "--impersonate-service-account",
    "--verbosity",
    "--format",
    "--filter",
    "--flags-file",
    "--access-token-file",
    "--trace-token",
    "--zone",
    "--region",
    "--limit",
    "--sort-by",
    "--page-size",
    "--tag",
    "--key-file",
    "--secret",
    "--member",
    "--role",
    "--cluster",
    "--location",
    "--source",
    "--config",
    "--timeout",
    "--substitutions",
    "--service-account",
    "--network",
    "--machine-type",
    "--image",
    "--metadata",
    "--labels",
    "--description",
];

/// Options of gsutil that take a value.
pub(super) const GSUTIL_VALUES: &[&str] = &["-o", "-h", "-u", "-i"];

/// Options of the az CLI that take a value.
const AZ_VALUES: &[&str] = &[
    "-g",
    "--resource-group",
    "-n",
    "--name",
    "--subscription",
    "-o",
    "--output",
    "--query",
    "-l",
    "--location",
];

/// Options of doctl that take a value.
const DOCTL_VALUES: &[&str] = &[
    "-t",
    "--access-token",
    "-c",
    "--config",
    "--context",
    "-o",
    "--output",
    "-u",
    "--api-url",
];

/// Options of flyctl that take a value.
const FLY_VALUES: &[&str] = &[
    "-a",
    "--app",
    "-c",
    "--config",
    "-t",
    "--access-token",
    "-o",
    "--org",
];

/// Options of vercel that take a value.
const VERCEL_VALUES: &[&str] = &[
    "-t",
    "--token",
    "-S",
    "--scope",
    "--cwd",
    "-A",
    "--local-config",
    "-Q",
    "--global-config",
    "--team",
    "-T",
    "--project",
];

/// Options of heroku that take a value, before or after its command.
pub(crate) const HEROKU_VALUES: &[&str] =
    &["-a", "--app", "-r", "--remote", "-t", "--team", "--confirm"];

/// Options of wrangler that take a value.
const WRANGLER_VALUES: &[&str] = &[
    "-c",
    "--config",
    "-e",
    "--env",
    "--name",
    "--binding",
    "--namespace-id",
    "--cwd",
    "--env-file",
];

/// Options of firebase that take a value.
const FIREBASE_VALUES: &[&str] = &["--project", "-P", "--config", "--token", "--account"];

/// Options of hcloud that take a value.
const HCLOUD_VALUES: &[&str] = &[
    "--config",
    "--context",
    "--endpoint",
    "--poll-interval",
    "--debug-file",
];

/// Options of scw that take a value.
const SCW_VALUES: &[&str] = &["-p", "--profile", "-c", "--config", "-o", "--output"];

/// Options of oci that take a value.
const OCI_VALUES: &[&str] = &[
    "--profile",
    "--region",
    "--config-file",
    "--endpoint",
    "--output",
    "--query",
    "--cert-bundle",
    "--auth",
    "-bn",
    "--bucket-name",
    "-ns",
    "--namespace-name",
    "--compartment-id",
    "--cluster-id",
    "--instance-id",
    "--display-name",
    "--from-json",
];

/// Options of eksctl that take a value.
const EKSCTL_VALUES: &[&str] = &[
    "-r",
    "--region",
    "-p",
    "--profile",
    "-v",
    "--verbose",
    "-C",
    "--color",
];

/// Options of kops that take a value.
const KOPS_VALUES: &[&str] = &["--name", "--state", "--config", "-v", "--v"];

/// Options of `docker rmi` and `podman rmi` that take a value.
pub(super) const RMI_VALUES: &[&str] = &["--platform"];

/// Options of docker-machine that take a value.
const DOCKER_MACHINE_VALUES: &[&str] = &[
    "-s",
    "--storage-path",
    "--tls-ca-cert",
    "--tls-ca-key",
    "--tls-client-cert",
    "--tls-client-key",
    "--github-api-token",
    "--bugsnag-api-token",
];

/// Options of colima that take a value.
const COLIMA_VALUES: &[&str] = &["-p", "--profile"];

/// Options of k0s that take a value, before the kubectl it runs.
pub(super) const K0S_VALUES: &[&str] = &[
    "-c",
    "--config",
    "--data-dir",
    "--debugListenOn",
    "--status-socket",
];

/// Options of helmfile that take a value.
const HELMFILE_VALUES: &[&str] = &[
    "-f",
    "--file",
    "-e",
    "--environment",
    "--state-values-set",
    "--state-values-set-string",
    "--state-values-file",
    "-l",
    "--selector",
    "-n",
    "--namespace",
    "--kube-context",
    "--kubeconfig",
    "-b",
    "--helm-binary",
    "-k",
    "--kustomize-binary",
    "--log-level",
    "-c",
    "--chart",
    "--args",
];

/// Options of argocd that take a value.
const ARGOCD_VALUES: &[&str] = &[
    "--server",
    "--auth-token",
    "--config",
    "--argocd-context",
    "--grpc-web-root-path",
    "-H",
    "--header",
    "--logformat",
    "--loglevel",
    "--port-forward-namespace",
    "--client-crt",
    "--client-crt-key",
    "--server-crt",
    "--kube-context",
    "--server-name",
    "--repo-server-name",
    "--redis-name",
    "--redis-haproxy-name",
    "--controller-name",
    "--http-retry-max",
];

/// Options of flux that take a value.
///
/// Its `-s` is `delete --silent`, never a server, so kubectl's list is not
/// used.
const FLUX_VALUES: &[&str] = &[
    "--context",
    "--kubeconfig",
    "-n",
    "--namespace",
    "--timeout",
    "--as",
    "--as-group",
    "--as-uid",
    "--cache-dir",
    "--certificate-authority",
    "--client-certificate",
    "--client-key",
    "--cluster",
    "--server",
    "--tls-server-name",
    "--token",
    "--user",
    "--kube-api-burst",
    "--kube-api-qps",
];

/// Options of nomad that take a value (Go flags, written after the command).
const NOMAD_VALUES: &[&str] = &[
    "-address",
    "-region",
    "-namespace",
    "-token",
    "-ca-cert",
    "-ca-path",
    "-client-cert",
    "-client-key",
    "-tls-server-name",
];

/// Options of skaffold that take a value.
const SKAFFOLD_VALUES: &[&str] = &["-v", "--verbosity", "--color"];

/// Options of tilt that take a value.
const TILT_VALUES: &[&str] = &["--klog"];

/// Options of gh and glab that take a value.
const GH_VALUES: &[&str] = &["-R", "--repo"];

/// Options of `gh api` and `glab api` that take a value.
pub(super) const GH_API_VALUES: &[&str] = &[
    "-X",
    "--method",
    "-H",
    "--header",
    "-f",
    "--raw-field",
    "-F",
    "--field",
    "-q",
    "--jq",
    "-t",
    "--template",
    "--input",
    "--hostname",
    "-p",
    "--preview",
    "--cache",
];

/// Options of netlify that take a value.
const NETLIFY_VALUES: &[&str] = &["--auth", "--filter"];

/// Options of supabase that take a value.
pub(crate) const SUPABASE_VALUES: &[&str] = &[
    "--workdir",
    "--profile",
    "-o",
    "--output",
    "--network-id",
    "--dns-resolver",
    "--project-ref",
    "--db-url",
];

/// Options of openstack that take a value.
const OPENSTACK_VALUES: &[&str] = &[
    "--os-cloud",
    "--os-region-name",
    "--os-auth-url",
    "--os-auth-type",
    "--os-project-name",
    "--os-project-id",
    "--os-project-domain-name",
    "--os-project-domain-id",
    "--os-username",
    "--os-user-id",
    "--os-password",
    "--os-user-domain-name",
    "--os-user-domain-id",
    "--os-domain-name",
    "--os-domain-id",
    "--os-default-domain",
    "--os-token",
    "--os-trust-id",
    "--os-system-scope",
    "--os-interface",
    "--os-identity-api-version",
    "--os-endpoint",
    "--os-cacert",
    "--os-cert",
    "--os-key",
    "--log-file",
];

/// Options of linode-cli that take a value.
const LINODE_VALUES: &[&str] = &[
    "--as-user",
    "--format",
    "--delimiter",
    "--page",
    "--page-size",
    "--column-width",
    "--max-column-width",
];

/// Options of exo that take a value.
const EXO_VALUES: &[&str] = &[
    "-C",
    "--config",
    "-z",
    "--zone",
    "-A",
    "--use-account",
    "-O",
    "--output-format",
    "--output-template",
];

/// Options of azd that take a value.
const AZD_VALUES: &[&str] = &["-C", "--cwd", "-e", "--environment"];

/// Options of the Elastic Beanstalk CLI that take a value.
const EB_VALUES: &[&str] = &["--profile", "-r", "--region", "--endpoint-url"];

/// Options of consul that take a value (Go flags, written after the command).
const CONSUL_VALUES: &[&str] = &[
    "-http-addr",
    "-token",
    "-token-file",
    "-datacenter",
    "-namespace",
    "-partition",
    "-ca-file",
    "-ca-path",
    "-client-cert",
    "-client-key",
    "-tls-server-name",
];

/// Options of rclone that take a value, global ones and the common filters.
const RCLONE_VALUES: &[&str] = &[
    "--config",
    "--log-file",
    "--log-level",
    "--cache-dir",
    "--temp-dir",
    "--transfers",
    "--checkers",
    "--bwlimit",
    "--tpslimit",
    "--retries",
    "--low-level-retries",
    "--timeout",
    "--contimeout",
    "--user-agent",
    "--stats",
    "--exclude",
    "--exclude-from",
    "--include",
    "--include-from",
    "--filter",
    "--filter-from",
    "--files-from",
    "--min-age",
    "--max-age",
    "--min-size",
    "--max-size",
    "--max-depth",
    "--max-transfer",
    "--backup-dir",
    "--suffix",
];

/// Options of s3cmd that take a value.
const S3CMD_VALUES: &[&str] = &[
    "-c",
    "--config",
    "--access_key",
    "--secret_key",
    "--access_token",
    "--host",
    "--host-bucket",
    "--region",
    "--bucket-location",
];

/// Options of `mc`, the client of the `MinIO` object store, that take a value.
const MC_VALUES: &[&str] = &[
    "-C",
    "--config-dir",
    "--limit-upload",
    "--limit-download",
    "-H",
    "--custom-header",
    "--resolve",
    "--conn-read-deadline",
    "--conn-write-deadline",
];
