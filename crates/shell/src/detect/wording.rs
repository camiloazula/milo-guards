//! The wording of findings.
//!
//! This hedges a reason for a dynamic option. It also reads the words of a
//! unit by the file name they end in.

use crate::path::ShellResolver;
use std::borrow::Cow;

use super::{path, Arg, Shell, Unit};

/// Returns `arg` with each unknown folder taken off the front of a written name.
///
/// The folder is dynamic (`"$PWD/.env"` after a `cd` to a name that may hold
/// code, `"$x/.env"`). The result is the name, as the rules that follow a
/// secret read it. A secret is named by its file name wherever the folder is.
/// `None` when no name is left to read, or the word holds another expansion
/// past the last folder.
pub(super) fn named_in_unknown_folder(arg: &Arg) -> Option<Arg> {
    let Arg::Template { text, .. } = arg else {
        return None;
    };
    // A share of a dynamic server may be this machine's disk, which its name
    // says (`//$HOST/C$/x`). So the word stays as it is for the path model to
    // read.
    if path::on_admin_share(text) {
        return Some(Arg::Known(text.clone()));
    }
    let folder = format!("{}/", crate::arg::OPAQUE);
    if !text.contains(&folder) {
        return None;
    }
    // A folder is a whole part of the path. A value after other text of a part
    // below a folder written out is in the name of a folder the word names
    // (`~/.ssh$Y/id_rsa`). What stands before the first separator may be an
    // option or a field (`-T$X/.env`, `f=@$X/.env`).
    if text
        .match_indices(&folder)
        .any(|(at, _)| text[..at].rfind('/').is_some_and(|slash| slash + 1 < at))
    {
        return None;
    }
    let name = text.replace(&folder, "");
    if name.contains(crate::arg::OPAQUE) {
        return None;
    }
    // A `..` after a dynamic folder may leave it for any other. What stays a
    // name is the file the word ends in, a name of one part (`"$x/../.env"` is
    // `.env`). A `name/..` pair of the word goes first.
    let mut parts: Vec<&str> = Vec::new();
    for part in name
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
    {
        if part == ".." && parts.last().is_some_and(|last| *last != "..") {
            parts.pop();
        } else {
            parts.push(part);
        }
    }
    if let Some((last, folders)) = parts.split_last() {
        if !folders.is_empty() && *last != ".." && folders.iter().all(|part| *part == "..") {
            return Some(Arg::Known((*last).to_string()));
        }
    }
    Some(Arg::Known(name))
}

/// Returns `unit` with its words read by the name they end in.
///
/// This is for the rules that follow a secret (`secret_unit_reads`,
/// `judge_secrets_sent`, `judge_secrets`). So `curl -T "$PWD/.env"` sends `.env` from
/// wherever `$PWD` is. The words of any other rule stay as the line wrote
/// them, dynamic.
pub(super) fn named<'u>(unit: &'u Unit, resolver: &ShellResolver) -> Cow<'u, Unit> {
    if unit.shell != Shell::Posix {
        return Cow::Borrowed(unit);
    }
    let names: Vec<Option<Arg>> = unit
        .args
        .iter()
        .map(|arg| named_in_unknown_folder(&resolver.slashed(arg, unit.shell)))
        .collect();
    if names.iter().all(Option::is_none) {
        return Cow::Borrowed(unit);
    }
    let args = unit
        .args
        .iter()
        .zip(names)
        .map(|(arg, name)| name.unwrap_or_else(|| arg.clone()))
        .collect();
    Cow::Owned(Unit {
        args,
        ..Unit::clone(unit)
    })
}

/// The reason for a delete another machine makes.
///
/// `rsync --remove-source-files` makes one, and so does a command `ssh` sends.
pub(super) const DELETES_ELSEWHERE: &str = "deletes files on another machine";

/// How a reason ends when only an option the line hides makes it so.
///
/// That option is a dynamic argument that may be it. An example is `may force a
/// push with an option only known when it runs`. `effect` reads such a finding
/// as not understood, not as a change.
pub(crate) const UNREAD_OPTION: &str = " with an option only known when it runs";

/// The verbs a reason may join to its first with `and` or `or`.
///
/// An example is `rewrites or deletes`. [`hedged`] puts them in their plain
/// form too.
pub(super) const JOINED_VERBS: [&str; 6] = [
    "deletes",
    "recreates",
    "removes",
    "destroys",
    "writes",
    "throws",
];

/// Returns a finding's `reason`, reworded as what a program may do.
///
/// A reason is reworded so when only an option the line does not show turns
/// it on. So `deletes a tag` becomes `may delete a tag with an option only
/// known when it runs`.
pub(crate) fn hedged(reason: &str) -> String {
    if reason.ends_with(UNREAD_OPTION) {
        return reason.to_string();
    }
    let mut out = String::from("may");
    let mut joined = false;
    for (at, word) in reason.split(' ').enumerate() {
        out.push(' ');
        if at == 0 || (joined && JOINED_VERBS.contains(&word)) {
            out.push_str(&plain_verb(word));
        } else {
            out.push_str(word);
        }
        joined = matches!(word, "and" | "or");
    }
    // A reason with a comma in it (`leaves a swarm, even as its last
    // manager`) takes one before the option too.
    if reason.contains(',') {
        out.push(',');
    }
    out.push_str(UNREAD_OPTION);
    out
}

/// Returns a verb of the third person in its plain form.
///
/// So `deletes` is `delete`, `pushes` is `push` and `empties` is `empty`.
pub(super) fn plain_verb(word: &str) -> Cow<'_, str> {
    if let Some(stem) = word.strip_suffix("ies") {
        return Cow::Owned(format!("{stem}y"));
    }
    if let Some(stem) = word
        .strip_suffix("es")
        .filter(|stem| stem.ends_with("sh") || stem.ends_with("ch") || stem.ends_with("ss"))
    {
        return Cow::Borrowed(stem);
    }
    Cow::Borrowed(word.strip_suffix('s').unwrap_or(word))
}
