//! The delete verbs of each cloud CLI, one constant each.
//!
//! Each holds how many of its first words a verb may be among, which words are
//! one, and the reason a prompt shows.

use super::verbs::DeleteVerbs;

/// The delete verbs of `gcloud`, past its release track (`alpha`, `beta`).
pub(super) const GCLOUD: DeleteVerbs = DeleteVerbs {
    depth: 6,
    colon: false,
    hit: |before, word| {
        matches!(word, "delete" | "destroy" | "bulk-delete")
            || (before == Some("storage") && word == "rm")
    },
    families: &["delete-"],
    reason: "deletes Google Cloud resources",
};

/// The delete verbs of `firebase`.
pub(super) const FIREBASE: DeleteVerbs = DeleteVerbs {
    depth: 1,
    colon: true,
    hit: |_, word| {
        word.ends_with(":delete") || word.ends_with(":remove") || word.ends_with(":uninstall")
    },
    families: &[],
    reason: "deletes Firebase resources",
};

/// The delete verbs of `nomad`.
pub(super) const NOMAD: DeleteVerbs = DeleteVerbs {
    depth: 3,
    colon: false,
    hit: |_, word| matches!(word, "delete" | "purge"),
    families: &[],
    reason: "deletes Nomad objects",
};

/// The delete verbs of `gh` and `glab`.
///
/// Each names what it deletes in its own words. So `reason` is filled in
/// where the CLI is read.
pub(super) const FORGE: DeleteVerbs = DeleteVerbs {
    depth: 2,
    colon: false,
    hit: |_, word| word == "delete",
    families: &["delete-"],
    reason: "",
};

/// The delete verbs of `argocd`.
pub(super) const ARGOCD: DeleteVerbs = DeleteVerbs {
    depth: 3,
    colon: false,
    hit: |_, word| matches!(word, "delete" | "rm" | "delete-resource"),
    families: &[],
    reason: "deletes Argo CD apps or their resources",
};

/// The delete verbs of `flux`.
pub(super) const FLUX: DeleteVerbs = DeleteVerbs {
    depth: 2,
    colon: false,
    hit: |_, word| matches!(word, "delete" | "uninstall"),
    families: &[],
    reason: "deletes Flux objects from a cluster",
};

/// The delete verbs of `az`.
pub(super) const AZ: DeleteVerbs = DeleteVerbs {
    depth: 5,
    colon: false,
    hit: |before, word| {
        (before == Some("storage") && word == "remove") || word == "delete" || word == "purge"
    },
    families: &["delete-", "purge-"],
    reason: "deletes Azure resources",
};

/// The delete verbs of `doctl`.
pub(super) const DOCTL: DeleteVerbs = DeleteVerbs {
    depth: 4,
    colon: false,
    hit: |_, word| matches!(word, "delete" | "del" | "d" | "rm"),
    families: &["delete-"],
    reason: "deletes DigitalOcean resources",
};

/// The delete verbs of `flyctl`, `fly`.
pub(super) const FLYCTL: DeleteVerbs = DeleteVerbs {
    depth: 3,
    colon: false,
    hit: |_, word| matches!(word, "destroy" | "delete" | "rm" | "remove"),
    families: &[],
    reason: "destroys a Fly.io app, machine or volume",
};

/// The delete verbs of `vercel`.
pub(super) const VERCEL: DeleteVerbs = DeleteVerbs {
    depth: 3,
    colon: false,
    hit: |_, word| matches!(word, "remove" | "rm" | "del"),
    families: &[],
    reason: "removes Vercel deployments, projects or settings",
};

/// The delete verbs of `heroku`.
pub(super) const HEROKU: DeleteVerbs = DeleteVerbs {
    depth: 2,
    colon: true,
    hit: |_, word| word == "destroy" || word.ends_with(":destroy") || word.ends_with(":delete"),
    families: &[],
    reason: "destroys a Heroku app or add-on",
};

/// The delete verbs of `wrangler`.
pub(super) const WRANGLER: DeleteVerbs = DeleteVerbs {
    depth: 4,
    colon: false,
    hit: |_, word| word == "delete" || word.ends_with(":delete"),
    families: &[],
    reason: "deletes Cloudflare resources",
};

/// The delete verbs of `hcloud`.
pub(super) const HCLOUD: DeleteVerbs = DeleteVerbs {
    depth: 3,
    colon: false,
    hit: |_, word| word == "delete",
    families: &[],
    reason: "deletes Hetzner Cloud resources",
};

/// The delete verbs of `hcloud`.
pub(super) const HCLOUD_REBUILD: DeleteVerbs = DeleteVerbs {
    depth: 3,
    colon: false,
    hit: |_, word| word == "rebuild",
    families: &[],
    reason: "wipes a Hetzner Cloud server's disk",
};

/// The delete verbs of `scw`.
pub(super) const SCW: DeleteVerbs = DeleteVerbs {
    depth: 4,
    colon: false,
    hit: |_, word| matches!(word, "delete" | "terminate"),
    families: &[],
    reason: "deletes Scaleway resources",
};

/// The delete verbs of `oci`.
pub(super) const OCI: DeleteVerbs = DeleteVerbs {
    depth: 6,
    colon: false,
    hit: |_, word| matches!(word, "delete" | "bulk-delete" | "terminate"),
    families: &[],
    reason: "deletes Oracle Cloud resources",
};

/// The delete verbs of `eksctl`.
pub(super) const EKSCTL: DeleteVerbs = DeleteVerbs {
    depth: 2,
    colon: false,
    hit: |_, word| word == "delete",
    families: &[],
    reason: "deletes an EKS cluster or its parts",
};

/// The delete verbs of `kops`.
pub(super) const KOPS: DeleteVerbs = DeleteVerbs {
    depth: 2,
    colon: false,
    hit: |_, word| word == "delete",
    families: &[],
    reason: "deletes a kops cluster or its parts",
};

/// The delete verbs of `amplify`.
pub(super) const AMPLIFY: DeleteVerbs = DeleteVerbs {
    depth: 2,
    colon: false,
    hit: |before, word| word == "delete" || (before == Some("env") && word == "remove"),
    families: &[],
    reason: "deletes an Amplify project's cloud resources",
};

/// The delete verbs of `openstack`.
pub(super) const OPENSTACK: DeleteVerbs = DeleteVerbs {
    depth: 4,
    colon: false,
    hit: |_, word| matches!(word, "delete" | "purge"),
    families: &[],
    reason: "deletes OpenStack resources",
};

/// The delete verbs of `linode-cli`.
pub(super) const LINODE_CLI: DeleteVerbs = DeleteVerbs {
    depth: 3,
    colon: false,
    hit: |_, word| matches!(word, "delete" | "rm" | "rb"),
    families: &[],
    reason: "deletes Linode resources",
};

/// The delete verbs of `exo`.
pub(super) const EXO: DeleteVerbs = DeleteVerbs {
    depth: 4,
    colon: false,
    hit: |_, word| matches!(word, "delete" | "del" | "rm"),
    families: &[],
    reason: "deletes Exoscale resources",
};

/// The delete verbs of `ibmcloud`.
pub(super) const IBMCLOUD: DeleteVerbs = DeleteVerbs {
    depth: 4,
    colon: false,
    hit: |_, word| {
        matches!(word, "delete" | "rm") || word.ends_with("-delete") || word.ends_with("-rm")
    },
    families: &["delete-"],
    reason: "deletes IBM Cloud resources",
};

/// The delete verbs of `consul`.
pub(super) const CONSUL: DeleteVerbs = DeleteVerbs {
    depth: 3,
    colon: false,
    hit: |_, word| word == "delete",
    families: &[],
    reason: "deletes Consul data or settings",
};

/// The delete verbs of `netlify`.
pub(super) const NETLIFY: DeleteVerbs = DeleteVerbs {
    depth: 1,
    colon: true,
    hit: |_, word| word.ends_with(":delete") || word.ends_with(":unset"),
    families: &[],
    reason: "deletes a Netlify site or its settings",
};

/// The delete verbs of `supabase`.
pub(super) const SUPABASE: DeleteVerbs = DeleteVerbs {
    depth: 3,
    colon: false,
    hit: |_, word| word == "delete",
    families: &[],
    reason: "deletes Supabase projects or their parts",
};
