//! Folders a path is read below when a part of it is only known when it
//! runs, and the homes it may name.

use super::{stack_home, stack_name, MOST_TAIL};
use crate::arg::{Arg, OPAQUE};
use crate::Shell;
use milo_guards_core::Flavour;

/// The keys and credentials the system itself keeps, by their names from the
/// root of the disk.
///
/// They are the places core marks under a Windows drive and under the root of
/// a POSIX system. Which of them this machine has is core's to say (see
/// [`ShellResolver::system_secret_below_unknown_folder`]).
pub(super) const SYSTEM_SECRETS: [&[&str]; 23] = [
    &["Windows", "System32", "config"],
    &["Windows", "Repair"],
    &["Windows", "System32", "Microsoft", "Protect"],
    &["ProgramData", "ssh"],
    &["ProgramData", "Microsoft", "Vault"],
    &["ProgramData", "Microsoft", "Crypto"],
    &["etc", "shadow"],
    &["etc", "gshadow"],
    &["etc", "master.passwd"],
    &["etc", "ssh"],
    &["etc", "ssl", "private"],
    &["etc", "pki", "tls", "private"],
    &["etc", "letsencrypt"],
    &["etc", "wireguard"],
    &["etc", "krb5.keytab"],
    &["etc", "NetworkManager", "system-connections"],
    &["etc", "ppp"],
    &["var", "db", "dslocal"],
    &["run", "secrets"],
    &["var", "run", "secrets"],
    &["var", "vm"],
    &["Library", "Keychains"],
    &["System", "Library", "Keychains"],
];

/// The paths in the home directory that `arg` may be, below an unknown folder.
///
/// The paths are spelled `~/…`, or `~\…` in a shell of Windows. The word
/// `arg` is a name below a folder only known when it runs. That is a word
/// with a variable for a whole part of its path, or a directory stack entry
/// for its first.
///
/// The folder may be any: the home directory, or one that holds it or sits
/// below it. So the names after the first part only known when it runs are
/// taken in each tail that may start at the home directory:
///
/// - all of them;
/// - the ones after the last such part;
/// - the last [`MOST_TAIL`].
///
/// A part with a variable in it stays in a tail as it is, a name only partly
/// known. Each `..` takes off the name before it, and with none to take off
/// is dropped. The answer is empty for any other word, and when no name
/// follows that part.
pub(crate) fn below_unknown_folder(arg: &Arg, shell: Shell, windows: bool) -> Vec<String> {
    below_unknown_folder_then(arg, None, shell, windows)
}

/// [`below_unknown_folder`] of `arg` with the plain relative name `then`
/// written after it, as the one word `arg/then`.
pub(super) fn below_unknown_folder_then(
    arg: &Arg,
    then: Option<&str>,
    shell: Shell,
    windows: bool,
) -> Vec<String> {
    let posix = shell == Shell::Posix;
    let Some(text) = unknown_folder_text(arg, shell) else {
        return Vec::new();
    };
    let text = match then {
        Some(then) => format!("{text}{}{then}", if posix { '/' } else { '\\' }),
        None => text,
    };
    let separators: &[char] = if posix { &['/'] } else { &['/', '\\'] };
    // A POSIX line names a share only when it runs on Windows.
    let shares = windows || !posix;
    if on_unknown_server(&text, separators, shares) {
        return Vec::new();
    }
    let text = bounded(text, separators);
    let parts: Vec<&str> = text.split(separators).collect();
    let Some(first) = parts.iter().position(|part| part.contains(OPAQUE)) else {
        return Vec::new();
    };
    let names = names_below(parts.get(first + 1..).unwrap_or_default());
    home_tails(&names, if posix { "/" } else { "\\" })
}

/// The text of `arg` for [`below_unknown_folder_then`], each part only known
/// when it runs marked [`OPAQUE`]. It is `None` for a word that starts at no
/// folder only known when it runs.
fn unknown_folder_text(arg: &Arg, shell: Shell) -> Option<String> {
    let posix = shell == Shell::Posix;
    match arg {
        Arg::Template { text, .. } if posix => Some(text.clone()),
        Arg::Template { text, .. } => Some(with_holes(text, shell)),
        Arg::Unknown(source) if !posix => Some(with_holes(source.trim_matches(['"', '\'']), shell)),
        Arg::Known(text) | Arg::Unknown(text) if posix => {
            stack_home(text)?;
            let (_, rest) = text.split_once('/')?;
            Some(format!("{OPAQUE}/{rest}"))
        }
        _ => None,
    }
}

/// Whether `text` starts with the name of a server only known when it runs,
/// and a share of it that is named.
///
/// What is below them is on the server, not in the home directory. A share
/// that is a drive of this machine is read where the path is placed. A share
/// that is only known when it runs may be the drive of this machine. So what
/// is below it is read as below any folder only known when it runs. A POSIX
/// line has no share unless it runs on Windows. Elsewhere `//` is a folder of
/// the root. `shares` says whether the line may name one.
fn on_unknown_server(text: &str, separators: &[char], shares: bool) -> bool {
    let mut start = text.splitn(5, separators);
    let (Some(""), Some(""), Some(server), share) =
        (start.next(), start.next(), start.next(), start.next())
    else {
        return false;
    };
    shares && server.contains(OPAQUE) && !share.is_some_and(|share| share.contains(OPAQUE))
}

/// The names in `parts`, the parts after the first one only known when it
/// runs. Each `..` takes off the name before it, and with none to take off is
/// dropped.
fn names_below<'a>(parts: &[&'a str]) -> Vec<&'a str> {
    let mut names: Vec<&str> = Vec::new();
    for part in parts {
        match *part {
            "" | "." => {}
            // A `..` after a part only known when it runs leaves the folder
            // as it is, only known when it runs.
            ".." => {
                if names.last().is_some_and(|last| !last.contains(OPAQUE)) {
                    names.pop();
                }
            }
            name => names.push(name),
        }
    }
    names
}

/// The tails of `names` that may start at the home directory, each as `~`
/// and the names joined by `separator` (see [`below_unknown_folder`]).
fn home_tails(names: &[&str], separator: &str) -> Vec<String> {
    let mut starts = vec![0, names.len().saturating_sub(MOST_TAIL)];
    starts.extend(
        names
            .iter()
            .rposition(|name| name.contains(OPAQUE))
            .map(|at| at + 1),
    );
    starts.extend(names.len().saturating_sub(MOST_TAIL)..names.len());
    let mut tails: Vec<String> = Vec::new();
    for start in starts {
        let Some(tail) = names.get(start..).filter(|tail| !tail.is_empty()) else {
            continue;
        };
        // A tail that starts in a part only known when it runs is a tail of
        // the one after it.
        if tail.first().is_some_and(|name| name.contains(OPAQUE)) {
            continue;
        }
        let tail = format!("~{separator}{}", tail.join(separator));
        if !tails.contains(&tail) {
            tails.push(tail);
        }
    }
    tails
}

/// `arg` as it is when the values only known when it runs inside it are
/// empty.
///
/// That is how a variable an agent's shell has not set reads. So
/// `~/.ssh$Y/id_rsa` is `~/.ssh/id_rsa`. Each value after the start of the
/// word is taken out. One that starts it stays: it is a folder only known
/// when it runs, which [`below_unknown_folder`] reads. This is for a POSIX
/// word only. An unset variable of cmd stays as it is written. It is `None`
/// for a word that starts as an option, and when no value is past the start.
pub(crate) fn emptied(arg: &Arg, shell: Shell) -> Option<Arg> {
    use OPAQUE;
    let Arg::Template { text, source, runs } = arg else {
        return None;
    };
    // A word that starts as an option is read by the program as its
    // options, whatever the value is (`cat -$X/.ssh/id_rsa`).
    if shell != Shell::Posix || text.starts_with('-') {
        return None;
    }
    let (lead, rest) = match text.strip_prefix(OPAQUE) {
        Some(rest) => (OPAQUE, rest),
        None => ("", text.as_str()),
    };
    if !rest.contains(OPAQUE) {
        return None;
    }
    let rest = rest.replace(OPAQUE, "");
    Some(if lead.is_empty() {
        Arg::Known(rest)
    } else {
        Arg::Template {
            text: format!("{lead}{rest}"),
            source: source.clone(),
            runs: *runs,
        }
    })
}

/// The most bytes of a path below an unknown folder that are read.
///
/// They are read for the paths in the home directory it may be. Of a longer
/// path, the last bytes are read. A part only known when it runs stands
/// before them when anything before them was one. A path with more names
/// than that holds no key.
pub(super) const MOST_TEXT: usize = 4096;

/// `text` as it is read for [`below_unknown_folder`].
///
/// It is read as it is, or, when it is longer than [`MOST_TEXT`], its end
/// from a separator on. A part only known when it runs then stands for what
/// was cut off, when that held one.
pub(super) fn bounded(text: String, separators: &[char]) -> String {
    use OPAQUE;
    if text.len() <= MOST_TEXT {
        return text;
    }
    let mut cut = text.len() - MOST_TEXT;
    while !text.is_char_boundary(cut) {
        cut += 1;
    }
    let (before, rest) = text.split_at(cut);
    let from = rest.find(separators).unwrap_or(rest.len());
    let (skipped, kept) = rest.split_at(from);
    let hole = before.contains(OPAQUE) || skipped.contains(OPAQUE);
    format!("{}{kept}", if hole { OPAQUE } else { "x" })
}

/// `text`, a word of cmd or PowerShell, with each variable in it
/// (`%NAME%`, `$name`, `$env:NAME`, `${name}`, `$(…)`) standing as
/// [`OPAQUE`].
pub(crate) fn with_holes(text: &str, shell: Shell) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, shell) {
            ('%', Shell::Cmd) => {
                let mut name = String::new();
                let mut closed = false;
                for next in chars.by_ref() {
                    if next == '%' {
                        closed = true;
                        break;
                    }
                    name.push(next);
                }
                if closed {
                    out.push_str(OPAQUE);
                } else {
                    out.push('%');
                    out.push_str(&name);
                }
            }
            ('$', Shell::PowerShell) => match chars.peek().copied() {
                Some(open @ ('(' | '{')) => {
                    let close = if open == '(' { ')' } else { '}' };
                    let mut depth = 0_usize;
                    for next in chars.by_ref() {
                        if next == open {
                            depth += 1;
                        } else if next == close {
                            depth = depth.saturating_sub(1);
                            if depth == 0 {
                                break;
                            }
                        }
                    }
                    out.push_str(OPAQUE);
                }
                Some(next) if next.is_ascii_alphanumeric() || matches!(next, '_' | '?') => {
                    while chars
                        .peek()
                        .is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '?'))
                    {
                        chars.next();
                    }
                    out.push_str(OPAQUE);
                }
                _ => out.push('$'),
            },
            _ => out.push(c),
        }
    }
    out
}

/// `~alice/.ssh/id_rsa` as the paths it can be.
///
/// The user's home directory is `/home/alice` or `/Users/alice`, and the
/// root user's is `/root` or `/var/root`, as core reads them. The rest of
/// the word is below it. On a Windows machine ([`Flavour::Windows`]) it is
/// `C:\Users\alice`. The answer is `None` for any other word, and for a
/// directory stack entry (see [`stack_home`]).
pub(crate) fn user_homes(text: &str, machine: Flavour) -> Option<Vec<String>> {
    let user = text.strip_prefix('~')?;
    let (name, rest) = user.split_once('/').unwrap_or((user, ""));
    if name.is_empty()
        || stack_name(name)
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
    {
        return None;
    }
    let folders = if machine == Flavour::Windows {
        vec![format!("C:\\Users\\{name}")]
    } else {
        let mut folders = vec![format!("/home/{name}"), format!("/Users/{name}")];
        if name == "root" {
            folders.extend(["/root".to_string(), "/var/root".to_string()]);
        }
        folders
    };
    Some(
        folders
            .into_iter()
            .map(|folder| format!("{folder}/{rest}"))
            .collect(),
    )
}
