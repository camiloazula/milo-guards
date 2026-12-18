//! Finding the delete verb of a CLI.
//!
//! The CLI's command is one word or the first few words.

use super::args::{command, words, written};
use super::Say;
use super::Say::{Destroys, Safe, Unread};
use crate::unit::Arg;

/// Returns a command whose only name is its first word.
pub(super) fn first_word<'a>(
    args: &'a [Arg],
    values: &[&str],
    hit: fn(&str) -> bool,
    reason: &'static str,
) -> Say<'a> {
    let Some((word, rest)) = command(args, values) else {
        return Safe;
    };
    match word.known() {
        Some(text) if hit(text) => Destroys(reason, words(rest, values).first().copied()),
        Some(_) => Safe,
        None => Unread(None),
    }
}

/// How a cloud CLI names the verbs that delete.
///
/// It records where among its first words one stands, and which words are one.
///
/// A verb that makes or sets something (see [`makes`]) takes names after it,
/// never a verb: `argocd app create delete` makes an app named `delete`.
pub(super) struct DeleteVerbs {
    /// How many of the first words a delete verb may be among.
    ///
    /// An example is `gcloud compute instances delete vm`.
    pub(super) depth: usize,
    /// Whether a `topic:command` word (`heroku config:set`) is a whole command.
    ///
    /// The words after it are then operands.
    pub(super) colon: bool,
    /// Whether a word is a delete verb, given the word before it.
    pub(super) hit: fn(Option<&str>, &str) -> bool,
    /// The prefixes of a family of delete verbs (`delete-`, as in
    /// `delete-access-config`).
    ///
    /// A word with one is a verb only where a verb can be. After a verb that
    /// takes operands (`deploy`, `create`), it is the name of what that verb
    /// makes (`gcloud functions deploy delete-user`). A word `hit` names is
    /// still read after a verb that takes operands, since some of those verbs
    /// are also groups (`gcloud deploy targets delete`).
    pub(super) families: &'static [&'static str],
    /// What a prompt says the command destroys.
    pub(super) reason: &'static str,
}

impl DeleteVerbs {
    /// Returns what a command line of the CLI destroys.
    ///
    /// It gives the reason and the word after the delete verb. Or it says that a
    /// word is dynamic.
    pub(super) fn find<'a>(&self, args: &'a [Arg], values: &[&str]) -> Say<'a> {
        let words = words(args, values);
        let mut before = None;
        let mut unread = false;
        let mut leaf = false;
        let mut made = false;
        for (at, word) in words.iter().take(self.depth).enumerate() {
            match word.known() {
                Some(text) => {
                    let family =
                        !leaf && self.families.iter().any(|prefix| text.starts_with(prefix));
                    if !made && (family || (self.hit)(before, text)) {
                        return Destroys(self.reason, words.get(at + 1).copied());
                    }
                    made = made || makes(text);
                    // A verb that does not delete takes operands, not another
                    // verb: `describe $vm` names a machine.
                    leaf = leaf || leaf_verb(text) || (self.colon && text.contains(':'));
                }
                // `FOO=$BAR` after `config:set` is an assignment, never a verb.
                None => unread = unread || !(leaf || assignment(written(word))),
            }
            before = word.known();
        }
        if unread {
            Unread(None)
        } else {
            Safe
        }
    }
}

/// Verbs of the cloud CLIs that read, create, copy or change one thing.
///
/// They take operands after them. A dynamic word behind one is an operand,
/// not the verb that might delete. A word that is a group in a CLI that reads
/// it (`gcloud run`, `gcloud projects`) is not one. The word after it is a
/// verb.
const LEAF_VERBS: &[&str] = &[
    "list",
    "ls",
    "describe",
    "get",
    "show",
    "create",
    "add",
    "set",
    "update",
    "read",
    "logs",
    "status",
    "info",
    "inspect",
    "start",
    "stop",
    "restart",
    "reboot",
    "resize",
    "ssh",
    "scp",
    "deploy",
    "login",
    "whoami",
    "version",
    "put",
    "submit",
    "access",
    "use",
    "link",
    "cp",
    "mv",
    "rsync",
    "upload",
    "download",
    "upload-batch",
    "download-batch",
    "publish",
    "connect",
    "activate",
    "build",
    "pull",
    "promote",
    "redeploy",
    "tail",
    "dev",
    "execute",
    "authenticate",
    "invoke",
    "call",
    "patch",
    "cancel",
    "pause",
    "resume",
];

/// Returns whether a known word is a verb that reads, creates or changes one thing.
///
/// It is one of [`LEAF_VERBS`], or a longer name for one. Examples are
/// `get-credentials`, `add-metadata`, `create-kubeconfig`, `update-labels`,
/// `set-iam-policy` and `list-tags`.
fn leaf_verb(text: &str) -> bool {
    LEAF_VERBS.contains(&text)
        || ["get-", "add-", "create-", "update-", "set-", "list-"]
            .iter()
            .any(|prefix| text.starts_with(prefix))
}

/// Returns whether a known word is a verb that makes, writes or sets one thing.
///
/// No CLI here uses such a verb as a group. Examples are `create`, `new`,
/// `put`, `set`, and a longer name for creating (`service-instance-create`,
/// `bucket-create`, `create-key`). What follows it is a name, even one that
/// reads like a delete verb.
fn makes(text: &str) -> bool {
    matches!(text, "create" | "new" | "put" | "set")
        || text.ends_with("-create")
        || text.starts_with("create-")
}

/// Returns whether a word is an assignment (`FOO=$BAR`, `web=2`): a name, then `=`.
fn assignment(text: &str) -> bool {
    text.split_once('=').is_some_and(|(name, _)| {
        name.chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}
