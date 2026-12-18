//! A `file:` URL: the path it names, placed through core's resolver like any
//! other path.

use std::borrow::Cow;

use milo_guards_core::{Flavour, Paths, Place, Resolver, Sensitivity, Spelling};
use percent_encoding::percent_decode_str;
use url::Url;

/// Whether the machine `paths` describes is a Windows one.
///
/// The machine is a Windows one when its home directory starts with a drive
/// (`C:`) or a share (`\\server`). The resolver decides the same way. This
/// tells a `file:///C:/Users/me` path from a POSIX one that happens to start
/// with a folder called `C:`.
fn flavour(paths: &Paths) -> Flavour {
    let home = paths.home.to_string_lossy();
    let mut chars = home.chars();
    let drive = chars.next().is_some_and(|c| c.is_ascii_alphabetic()) && chars.next() == Some(':');
    if drive || home.starts_with("\\\\") {
        Flavour::Windows
    } else {
        Flavour::Posix
    }
}

/// Returns the path a `file:` URL names, as text the resolver reads.
///
/// Percent-escapes are undone: `%2e%2e` is `..`, and `%2f` a separator. Both
/// are read as what they become. On a Windows machine `/C:/x` is `C:/x`.
fn path_of(url: &Url, flavour: Flavour) -> String {
    let decoded = percent_decode_str(url.path()).decode_utf8_lossy();
    let mut path = decoded.into_owned();
    if flavour == Flavour::Windows {
        let b = path.as_bytes();
        if b.len() >= 3 && b[0] == b'/' && b[1].is_ascii_alphabetic() && matches!(b[2], b':' | b'|')
        {
            path.remove(0);
            path.replace_range(1..2, ":");
        }
    }
    path
}

/// Returns the path as a prompt shows it, each control character a mark.
///
/// A control character is shown as a mark, not as a byte.
fn shown(path: String) -> String {
    path.chars()
        .map(|c| if c.is_control() { '\u{fffd}' } else { c })
        .collect()
}

/// Why a `file:` URL is risky, and the path it reads.
pub(crate) struct FileRead {
    /// The finding's reason, such as `reads your SSH keys`.
    pub(crate) reason: String,
    /// The path, as a prompt shows it.
    pub(crate) path: String,
}

/// Returns why a `file:` URL is risky, and the path it reads.
///
/// A `file:` URL is always a finding, since a page fetch is not how a file is
/// meant to be read; where the path lands only sharpens the words. A `file:`
/// URL with a host names a file on another machine, which a Windows client
/// reaches over the network.
pub(crate) fn judge_file_url(url: &Url, paths: &Paths) -> FileRead {
    let flavour = flavour(paths);
    let path = path_of(url, flavour);
    if url.host().is_some() {
        return FileRead {
            reason: "reads a file from another machine".to_string(),
            path: shown(path),
        };
    }
    // A control character cannot be placed: the name is not what it reads as.
    let words = if path.chars().any(char::is_control) {
        Cow::Borrowed("a path only known when it runs")
    } else {
        let resolver = Resolver::new(paths);
        let mut place = placed(&resolver, &path, flavour);
        // With a link, a drive mount or a Windows home named, the path is
        // also placed on each other set of the paths. The more telling words
        // are kept: a key's first, then any other sensitive or protected
        // place's, then any place's that is not the agent's own.
        for other in paths.also_judged_on() {
            let other = placed(&Resolver::new(&other), &path, flavour);
            if telling(&other) > telling(&place) {
                place = other;
            }
        }
        // A link the caller named may land on another machine, which says
        // more than any place that is not a sensitive one.
        if telling(&place) < 2 && resolver.lands_on_share(Spelling::Plain(&path), flavour) {
            Cow::Borrowed("a file from another machine")
        } else {
            Cow::Owned(place.words().to_owned())
        }
    };
    FileRead {
        reason: format!("reads {words}"),
        path: shown(path),
    }
}

/// Returns how much a place's words tell, as a rank.
///
/// A key's tell most. Then come any other sensitive or protected place's, then
/// any place's that is not the agent's own.
fn telling(place: &Place) -> u8 {
    match place {
        Place::Sensitive(_, Sensitivity::Secret) => 3,
        Place::Sensitive(..) | Place::Protected(_) => 2,
        Place::Temp { exact: true }
        | Place::Workspace { .. }
        | Place::Home { .. }
        | Place::Top(_)
        | Place::Registry
        | Place::Disk
        | Place::Outside
        | Place::Unknown => 1,
        Place::Inside | Place::Temp { exact: false } | Place::Null | Place::Session(_) => 0,
    }
}

/// Returns where `path` lands on `resolver`.
///
/// A path the caller named both protected and secret is protected to the
/// resolver, and a fetch of it reads the secret.
fn placed(resolver: &Resolver, path: &str, flavour: Flavour) -> Place {
    let spelled = Spelling::Plain(path);
    match resolver.place(spelled, flavour) {
        place @ Place::Protected(_) => match resolver.named_secret(spelled, flavour) {
            Some(words) => Place::Sensitive(words, Sensitivity::Secret),
            None => place,
        },
        place => place,
    }
}
