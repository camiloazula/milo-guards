//! Where a path argument resolves, by its spelling alone, for a line run by
//! a given shell.
//!
//! The path model itself is [`milo_guards_core::Resolver`], which takes a
//! path spelled out as text. What is left here is what only a shell's
//! syntax gives a path a meaning for: `~` and `~user`, PowerShell's
//! provider paths (`HKLM:\Software`, `FileSystem::C:\x`), PowerShell's
//! `$null`, brace lists, and a `cd` that moved the line.

use std::collections::HashMap;
use std::path::PathBuf;

use milo_guards_core::spelling::glob;
use milo_guards_core::{Flavour, Paths, Sensitivity, Spelling};

pub(crate) use milo_guards_core::Place;

use crate::unit::Arg;
use crate::Shell;

/// How `shell` spells paths: a POSIX shell's are POSIX ones, the others'
/// are Windows ones.
fn flavour(shell: Shell) -> Flavour {
    if shell == Shell::Posix {
        Flavour::Posix
    } else {
        Flavour::Windows
    }
}

/// Registry hives as PowerShell names its drives.
const REGISTRY: [&str; 6] = ["hklm", "hkcu", "hkcr", "hku", "hkcc", "registry"];

/// What a path starts from, once the shell's own syntax is read.
enum Start<'a> {
    /// The path as written: absolute, or from the working directory.
    Plain,
    /// The part below `~`.
    Home(&'a str),
    /// A PowerShell drive that is not a disk (`HKLM:`), lower case, and the
    /// path on it.
    Provider(String, &'a str),
    /// PowerShell's `Temp:` drive, the user's temporary folder (a drive of
    /// the file system since PowerShell 7.4), and the path on it.
    Temp(&'a str),
    /// A path on a disk's drive with no separator after the colon (`C:x`,
    /// `C:*`): from that drive's own working directory. The drive letter,
    /// and the path after it.
    DriveRelative(char, &'a str),
    /// Another user's home (`~user`): the spelling does not say which folder
    /// it is (see [`user_homes`]).
    Unknown,
}

/// What is done with a `..` when a path is made absolute.
#[derive(Clone, Copy)]
enum Dots {
    /// Applied by spelling, as the guard judges a path.
    Applied,
    /// Left where it was written, for a caller that looks at the disk.
    Kept,
}

/// The `name:` a path starts with, and what follows it: a disk's drive
/// letter (`C:`), or in PowerShell any drive (`HKLM:`, `Env:`, a drive made
/// with `New-PSDrive`: `my_drive:`, `my-drive:`). A PowerShell drive's name
/// may hold any character but `: / \ . ~` and a wildcard. Read before
/// anything else, since a wildcard after it (`HKCU:*`) does not change what
/// it names (`x.txt:stream` is a file's stream, not a drive). A name that
/// starts with `$` is no drive the line has not made (see [`named`]): a
/// variable, `$env:X`, is only known when it runs, and what is left in single
/// quotes is the text of a file name, not a variable.
fn qualifier(text: &str, shell: Shell) -> Option<(&str, &str)> {
    named(text, shell).filter(|(name, _)| !name.starts_with('$'))
}

/// [`qualifier`], and a drive named with a `$` too, which `New-PSDrive` may
/// have made.
fn named(text: &str, shell: Shell) -> Option<(&str, &str)> {
    if shell == Shell::Posix {
        return None;
    }
    let (name, rest) = text.split_once(':')?;
    let named = if shell == Shell::PowerShell {
        !name.is_empty()
            && !name.contains(['/', '\\', '.', '~'])
            && !name.contains(flavour(shell).separators())
            && !glob::has_wildcard(name)
    } else {
        is_letter(name)
    };
    named.then_some((name, rest))
}

/// Whether `name` is one ASCII letter: a disk's drive letter.
fn is_letter(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic()) && chars.next().is_none()
}

/// Read what `text` starts from. The drive is read first; then a first part
/// holding a wildcard is a pattern, not a `~`, so it is left as written.
fn start(text: &str, shell: Shell) -> Start<'_> {
    let separators = flavour(shell).separators();
    if let Some((name, rest)) = qualifier(text, shell) {
        if name.eq_ignore_ascii_case("temp") {
            return Start::Temp(rest);
        }
        if !is_letter(name) {
            return Start::Provider(name.to_ascii_lowercase(), rest);
        }
        let letter = name.chars().next().unwrap_or_default();
        // `C:` alone is the drive's working directory.
        if rest.is_empty() {
            return Start::DriveRelative(letter, ".");
        }
        if !rest.starts_with(separators) {
            return Start::DriveRelative(letter, rest);
        }
        return Start::Plain;
    }
    let first = text.split(separators).next().unwrap_or_default();
    if glob::has_wildcard(first) {
        return Start::Plain;
    }
    if let Some(rest) = text.strip_prefix('~') {
        // `~:x` is the home folder and a colon: a variable that names it,
        // glued to a stream (PowerShell's `${HOME}:x`), is the home folder's,
        // and in a line of any shell it is read there, not as another user's.
        return if rest.is_empty() || rest.starts_with(separators) || rest.starts_with(':') {
            Start::Home(rest)
        } else {
            Start::Unknown
        };
    }
    Start::Plain
}

/// A name after a `~` that is no user's: a directory stack entry of bash's
/// (`~-`, the previous folder, `~+2`, `~-2`).
fn stack_name(name: &str) -> bool {
    name == "-"
        || name
            .strip_prefix(['+', '-'])
            .is_some_and(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
}

/// A word that starts with a directory stack entry (a `~` and a sign or a
/// number) as the same word with a `~` for the entry: the entry is a folder
/// only known when it runs, and the home directory is one it may be. `None`
/// for any other word.
pub(crate) fn stack_home(text: &str) -> Option<String> {
    let user = text.strip_prefix('~')?;
    let (name, _) = user.split_once('/').unwrap_or((user, ""));
    let entry = stack_name(name) || (!name.is_empty() && name.bytes().all(|b| b.is_ascii_digit()));
    entry.then(|| format!("~{}", &user[name.len()..]))
}

/// The most names counted from the end of a path below a folder only known
/// when it runs, each tried as a path in the home directory: a path of a key
/// or a credential is never deeper than that below the home directory.
const MOST_TAIL: usize = 8;

/// The keys and credentials the system itself keeps, by their names from the
/// root of the disk: the places core marks under a Windows drive and under
/// the root of a POSIX system. Which of them this machine has is core's to
/// say (see [`Resolver::system_secret_below_unknown_folder`]).
const SYSTEM_SECRETS: [&[&str]; 23] = [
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

/// The paths in the home directory (`~/…`, `~\…` in a shell of Windows)
/// that `arg` may be when it is a name below a folder only known when it
/// runs: a word with a variable for a whole part of its path, or a directory
/// stack entry for its first. The folder may be any, the home directory or
/// one that holds it or sits below it, so the names after the first part
/// only known when it runs are taken in each tail that may start at the home
/// directory: all of them, the ones after the last such part, and the last
/// [`MOST_TAIL`]. A part with a variable in it stays in a tail as it is, a
/// name only partly known. Each `..` takes off the name before it, and with
/// none to take off is dropped. Nothing for any other word, and when no name
/// follows that part.
pub(crate) fn below_unknown_folder(arg: &Arg, shell: Shell, windows: bool) -> Vec<String> {
    below_unknown_folder_then(arg, None, shell, windows)
}

/// [`below_unknown_folder`] of `arg` with the plain relative name `then`
/// written after it, as the one word `arg/then`.
fn below_unknown_folder_then(
    arg: &Arg,
    then: Option<&str>,
    shell: Shell,
    windows: bool,
) -> Vec<String> {
    use crate::posix::OPAQUE;
    let posix = shell == Shell::Posix;
    let text = match arg {
        Arg::Template { text, .. } if posix => text.clone(),
        Arg::Template { text, .. } => with_holes(text, shell),
        Arg::Unknown(source) if !posix => with_holes(source.trim_matches(['"', '\'']), shell),
        Arg::Known(text) | Arg::Unknown(text) if posix => {
            if stack_home(text).is_none() {
                return Vec::new();
            }
            let Some((_, rest)) = text.split_once('/') else {
                return Vec::new();
            };
            format!("{OPAQUE}/{rest}")
        }
        _ => return Vec::new(),
    };
    let text = match then {
        Some(then) => format!("{text}{}{then}", if posix { '/' } else { '\\' }),
        None => text,
    };
    let separators: &[char] = if posix { &['/'] } else { &['/', '\\'] };
    // The name of a server only known when it runs, and a share of it that
    // is named: what is below them is on the server, not in the home
    // directory (a share that is a drive of this machine is read where the
    // path is placed). A share that is only known when it runs may be the
    // drive of this machine, so what is below it is read as below any folder
    // only known when it runs. A POSIX line has no share unless it runs on
    // Windows (`windows`): `//` is a folder of the root there.
    let mut start = text.splitn(5, separators);
    if let (Some(""), Some(""), Some(server), share) =
        (start.next(), start.next(), start.next(), start.next())
    {
        if server.contains(OPAQUE)
            && !share.is_some_and(|share| share.contains(OPAQUE))
            && (windows || !posix)
        {
            return Vec::new();
        }
    }
    let text = bounded(text, separators);
    let parts: Vec<&str> = text.split(separators).collect();
    let Some(first) = parts.iter().position(|part| part.contains(OPAQUE)) else {
        return Vec::new();
    };
    let mut names: Vec<&str> = Vec::new();
    for part in parts.get(first + 1..).unwrap_or_default() {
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
    let mut starts = vec![0, names.len().saturating_sub(MOST_TAIL)];
    starts.extend(
        names
            .iter()
            .rposition(|name| name.contains(OPAQUE))
            .map(|at| at + 1),
    );
    starts.extend(names.len().saturating_sub(MOST_TAIL)..names.len());
    let separator = if posix { "/" } else { "\\" };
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
/// empty, as a variable an agent's shell has not set is: `~/.ssh$Y/id_rsa`
/// is `~/.ssh/id_rsa`. Each value after the start of the word is taken out;
/// one that starts it stays, a folder only known when it runs that
/// [`below_unknown_folder`] reads. A POSIX word only: an unset variable of
/// cmd stays as it is written. `None` for a word that starts as an option,
/// and when no value is past the start.
pub(crate) fn emptied(arg: &Arg, shell: Shell) -> Option<Arg> {
    use crate::posix::OPAQUE;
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

/// The most bytes of a path below a folder only known when it runs that are
/// read for the paths in the home directory it may be: of a longer one, the
/// last of them, behind a part only known when it runs when anything before
/// them was (a path with more names than that holds no key).
const MOST_TEXT: usize = 4096;

/// `text` as it is read for [`below_unknown_folder`]: as it is, or, when it is
/// longer than [`MOST_TEXT`], its end from a separator on, where a part only
/// known when it runs stands for what was cut off when it held one.
fn bounded(text: String, separators: &[char]) -> String {
    use crate::posix::OPAQUE;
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
/// [`crate::posix::OPAQUE`].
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
                    out.push_str(crate::posix::OPAQUE);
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
                    out.push_str(crate::posix::OPAQUE);
                }
                Some(next) if next.is_ascii_alphanumeric() || matches!(next, '_' | '?') => {
                    while chars
                        .peek()
                        .is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '?'))
                    {
                        chars.next();
                    }
                    out.push_str(crate::posix::OPAQUE);
                }
                _ => out.push('$'),
            },
            _ => out.push(c),
        }
    }
    out
}

/// `~alice/.ssh/id_rsa` as the paths it can be: the user's home directory is
/// `/home/alice` or `/Users/alice`, and the root user's is `/root` or
/// `/var/root`, as core reads them, and the rest of the word is below it; on
/// a Windows machine (`windows`) it is `C:\Users\alice`. `None` for any other
/// word, and for a directory stack entry (see [`stack_home`]).
pub(crate) fn user_homes(text: &str, windows: bool) -> Option<Vec<String>> {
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
    let folders = if windows {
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

/// A path on PowerShell's `Temp:` drive as the part of it below the home
/// directory: the drive is the user's temporary folder, as `$env:TEMP` is.
fn in_temp(rest: &str) -> String {
    format!("\\AppData\\Local\\Temp\\{rest}")
}

/// What a PowerShell provider's own name (`Environment`,
/// `Microsoft.PowerShell.Core\Variable`) or a drive of it (`env`,
/// `variable`, lower case) holds when it is the session's own: its
/// environment or its variables, the words for which.
fn session(name: &str) -> Option<Place> {
    match name {
        "env" | "environment" => Some(Place::Session("the session's environment")),
        "variable" => Some(Place::Session("a session variable")),
        _ => None,
    }
}

/// A drive the line makes with `New-PSDrive`: its name, lower case, when it
/// is written out, and whether its provider is the registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Made {
    /// The drive's name; `None` when it is only known when it runs.
    pub(crate) name: Option<String>,
    /// Whether the provider is the registry, written out.
    pub(crate) registry: bool,
}

/// The drive letter a path starts with (`C` for `C:\Users\me`).
pub(crate) fn drive_of(dir: &str) -> Option<char> {
    let mut chars = dir.chars();
    let letter = chars.next().filter(char::is_ascii_alphabetic)?;
    (chars.next() == Some(':')).then(|| letter.to_ascii_uppercase())
}

/// Whether the caller names links, and how: only then may a path be lost
/// on its way, and only with a wildcard or a brace in a link's name is a
/// word that spells one also read as that name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Linked {
    None,
    Named,
    Wild,
}

/// Whether `text` starts with a drive and a separator (`C:/x`, `C:\x`), or
/// with one behind the prefix of a device or long path (`//./C:/x`,
/// `//?/C:/x`), which Windows opens as the drive's own.
fn starts_with_drive(text: &str) -> bool {
    let plain = |text: &str| drive_of(text).is_some() && text[2..].starts_with(['/', '\\']);
    let rest = ["//./", "//?/", "\\\\.\\", "\\\\?\\"]
        .iter()
        .find_map(|prefix| text.strip_prefix(prefix));
    plain(text) || rest.is_some_and(plain)
}

/// Whether `text` starts with the prefix of the device namespace or of a long
/// path (`//./`, `//?/`, `\\.\`, `\\?\`, either kind of separator): a disk
/// (`//./PhysicalDrive0`), a volume, a drive (`//./C:`) or a share, which
/// Windows opens as it is.
fn starts_with_device_prefix(text: &str) -> bool {
    let mut chars = text.chars();
    let separator = |c: Option<char>| matches!(c, Some('/' | '\\'));
    separator(chars.next())
        && separator(chars.next())
        && matches!(chars.next(), Some('.' | '?'))
        && separator(chars.next())
}

/// The server, share and path of `text`, spelled from a share of a server
/// (`//host/C$/x`, `\\host\ADMIN$\x`), as a Windows program is handed it. A
/// long or device path to a share (`\\?\UNC\host\C$\x`) names the host after
/// its prefix.
fn share_parts(text: &str) -> Option<(&str, &str, &str)> {
    let rest = text
        .strip_prefix("//")
        .or_else(|| text.strip_prefix("\\\\"))?;
    let rest = ["?/", "./", "?\\", ".\\"]
        .iter()
        .find_map(|prefix| rest.strip_prefix(prefix))
        .and_then(|rest| {
            rest.get(..4)
                .filter(|unc| unc.eq_ignore_ascii_case("unc/") || unc.eq_ignore_ascii_case("unc\\"))
                .map(|_| &rest[4..])
        })
        .unwrap_or(rest);
    let (host, rest) = rest.split_once(['/', '\\'])?;
    let (share, path) = rest.split_once(['/', '\\']).unwrap_or((rest, ""));
    Some((host, share, path))
}

/// What an administrative share is: a disk (`C$`), or the Windows folder
/// (`ADMIN$`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Admin {
    Disk(char),
    Windows,
}

/// What `share` is when it is an administrative one, in any case.
fn admin_share(share: &str) -> Option<Admin> {
    if share.eq_ignore_ascii_case("admin$") {
        return Some(Admin::Windows);
    }
    let mut chars = share.chars();
    let letter = chars.next().filter(char::is_ascii_alphabetic)?;
    (chars.next() == Some('$') && chars.next().is_none())
        .then(|| Admin::Disk(letter.to_ascii_uppercase()))
}

/// Whether `text` is spelled from an administrative share of a server (`C$`,
/// `ADMIN$`: `//host/C$/x`, `\\host\ADMIN$\x`), which a Windows program is
/// handed as it is and opens as the share, so it is read as cmd reads it.
fn starts_with_admin_share(text: &str) -> bool {
    share_parts(text)
        .is_some_and(|(host, share, _)| !host.is_empty() && admin_share(share).is_some())
}

/// Whether `text` is spelled from an administrative share of a server, with
/// the path after the share written out (see [`share_on_unknown_server`]).
pub(crate) fn on_admin_share(text: &str) -> bool {
    share_parts(text).is_some_and(|(host, share, path)| {
        !host.is_empty() && admin_share(share).is_some() && !path.contains(['$', '%', '`'])
    })
}

/// The path on the disk that `arg`, spelled from an administrative share of
/// a server only known when it runs (`\\%COMPUTERNAME%\C$\x`,
/// `\\$env:COMPUTERNAME\C$\x`, `//$HOSTNAME/C$/x`), names: the machine's own
/// name is not known to the guard, so such a share may be this machine's
/// disk, and the path after it is that drive's path (an `ADMIN$` share is the
/// Windows folder on `C:`). `None` for any other word, and when the path
/// after the share is only known when it runs too.
pub(crate) fn share_on_unknown_server(arg: &Arg, shell: Shell) -> Option<Arg> {
    let (Arg::Unknown(text) | Arg::Template { text, .. }) = arg else {
        return None;
    };
    // A word in double quotes is the text inside them.
    let text = text
        .strip_prefix('"')
        .and_then(|text| text.strip_suffix('"'))
        .unwrap_or(text);
    let (host, share, path) = share_parts(text)?;
    // PowerShell writes a `$` of a name with a backtick.
    let share = if shell == Shell::PowerShell {
        share.replace('`', "")
    } else {
        share.to_string()
    };
    let admin = admin_share(&share)?;
    if host.is_empty() {
        return None;
    }
    let drive = match admin {
        Admin::Disk(letter) => format!("{letter}:\\{path}"),
        Admin::Windows => format!("C:\\Windows\\{path}"),
    };
    // A path after the share that is only known when it runs too, in a word
    // of PowerShell or cmd, is that drive's path only known when it runs
    // (`\\%X%\C$\%Y%\.ssh\id_rsa` is `C:\%Y%\.ssh\id_rsa`), read as a
    // name below a folder only known when it runs is.
    if path.contains(['$', '%', '`']) {
        return (shell != Shell::Posix).then_some(Arg::Unknown(drive));
    }
    Some(Arg::Known(drive))
}

/// The drive letter one of the caller's directories is on, read through a
/// long path's prefix as core reads it (`C` for `\\?\C:\Users\me` and
/// `//?/C:/Users/me`).
pub(crate) fn directory_drive(dir: &str) -> Option<char> {
    drive_of(milo_guards_core::spelling::verbatim(dir).unwrap_or(dir))
}

/// Whether the caller names the root of Git Bash or MSYS2 (`/`) or Cygwin's
/// `/cygdrive` as a mount of the drives: such a root only exists on Windows.
/// A mount is the folder core reads it as (`/./` and `//` are `/`, `//cygdrive`
/// and `/cygdrive/.` are `/cygdrive`): an absolute path with its empty and
/// `.` parts dropped and each `..` applied.
pub(crate) fn mounts_windows(paths: &Paths) -> bool {
    paths.drive_mounts.iter().any(|mount| {
        let mount = mount.to_string_lossy();
        if !mount.starts_with('/') {
            return false;
        }
        let mut parts: Vec<&str> = Vec::new();
        for part in mount.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    parts.pop();
                }
                part => parts.push(part),
            }
        }
        matches!(parts.as_slice(), [] | ["cygdrive"])
    })
}

/// Judges path arguments against the caller's directories.
pub(crate) struct Resolver {
    core: milo_guards_core::Resolver,
    /// Whether a plain relative path (see [`plain_relative`]) is the agent's
    /// own, since the working directory is in a workspace that holds no key.
    clear: Clear,
    /// Whether the caller names any secret (`Paths::secrets`) or protects any
    /// path: only then is a path looked up among the named secrets and core's
    /// own under a protected path (see [`Resolver::named_secret`]).
    named: bool,
    /// Whether the caller names a link (`Paths::links`), and one with a
    /// wildcard or a brace in its name.
    linked: Linked,
    /// The drive the working directory is on, upper case; `None` when it is
    /// on no drive.
    cwd_drive: Option<char>,
    /// Whether the caller names the root of Git Bash or Cygwin as a mount of
    /// the drives (see [`mounts_windows`]).
    mounted: bool,
    /// The directories, kept for `effect` only (see [`Resolver::keep`]).
    paths: Option<Paths>,
    /// The drives the line makes with `New-PSDrive`, by name (lower case),
    /// each with whether every drive of that name is a registry one.
    made: HashMap<String, bool>,
    /// Whether the line makes a drive whose name is only known when it runs.
    made_unknown: bool,
    /// The places already found for the line (see [`Resolver::place_spelled`]).
    placed: std::cell::RefCell<HashMap<(String, Shell, bool, Hold), Place>>,
}

/// Whether a plain relative path (see [`plain_relative`]) from the working
/// directory can be a secret.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Clear {
    /// No: the working directory is in a workspace that holds no key.
    Yes,
    /// Only one the caller named: the workspace holds no key of core's own,
    /// so such a path is only looked up among the named ones (see
    /// [`Resolver::secret`]).
    ButNamed,
    /// It may be any.
    No,
}

/// How [`Resolver::locate`] reads a path: as one written into (a folder that
/// only holds a protected path is not a write of it), as a path it holds,
/// or as that with the names of file a search there may act on (see
/// [`Resolver::place_picked`]).
#[derive(Clone, Copy)]
enum Reading<'a> {
    Into,
    Holding,
    Picked(&'a dyn Fn(&str) -> bool),
    /// As `Holding`, of the name itself: a path that ends at a link the
    /// caller named is the link, not what it points to (`rm`, `mv`).
    Name,
}

/// How a place is asked for (see [`Reading`]): the item and what it holds,
/// what is written into it, or the name itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Hold {
    Whole,
    Into,
    Name,
}

/// The most places [`Resolver::place_spelled`] keeps for a line, and the
/// longest spelling it keeps one for: past either a path is placed again
/// each time, as before.
const MOST_PLACED: usize = 4_096;
const LONGEST_PLACED: usize = 1_024;

impl Resolver {
    /// Whether the machine the paths describe is a Windows one, where a
    /// list of folders is split at `;` whatever the shell of the line.
    pub(crate) fn windows_machine(&self) -> bool {
        self.core.flavour() == Flavour::Windows
    }

    /// What follows `~name` in `text` when `name` is the user the caller's
    /// home directory is of (`~me/work` is `~/work`, so `/work`); `None` for
    /// any other word, another user's home directory included.
    pub(crate) fn own_home<'a>(&self, text: &'a str, shell: Shell) -> Option<&'a str> {
        let user = text.strip_prefix('~')?;
        let (name, _) = user.split_once('/').unwrap_or((user, ""));
        (shell == Shell::Posix && user_homes(text, false).is_some() && self.core.is_own_name(name))
            .then(|| &user[name.len()..])
    }

    /// Whether `text` is another user's home directory in a POSIX shell
    /// (`~user`, `~user/x`; the caller's own, `~me`, is the home directory):
    /// the classifier reads it as each place it may be (see [`user_homes`]),
    /// but a place the line reads is not one that can be spelled out as a
    /// path, so what only reads it is still only known when it runs, and what
    /// writes it may write a disk (`dd of=~user/x`: a system may keep a
    /// user's home in `/dev`).
    pub(crate) fn other_home(&self, text: &str, shell: Shell) -> bool {
        shell == Shell::Posix
            && matches!(start(text, shell), Start::Unknown)
            && user_homes(text, false).is_some()
            && self.own_home(text, shell).is_none()
    }

    pub(crate) fn new(paths: &Paths) -> Self {
        let core = milo_guards_core::Resolver::new(paths);
        Self {
            clear: if core.cwd_is_clear() {
                Clear::Yes
            } else if core.cwd_is_clear_but_for_named() {
                Clear::ButNamed
            } else {
                Clear::No
            },
            named: !paths.secrets.is_empty() || !paths.protected.is_empty(),
            linked: if core.wild_links() {
                Linked::Wild
            } else if paths.links.is_empty() {
                Linked::None
            } else {
                Linked::Named
            },
            core,
            cwd_drive: directory_drive(&paths.cwd.to_string_lossy()),
            mounted: mounts_windows(paths),
            paths: None,
            made: HashMap::new(),
            made_unknown: false,
            placed: std::cell::RefCell::new(HashMap::new()),
        }
    }

    /// Whether the caller names the root of Git Bash or Cygwin as a mount of
    /// the drives: such a root only exists on Windows.
    pub(crate) fn mounted(&self) -> bool {
        self.mounted
    }

    /// Read every path on a drive the line makes with `New-PSDrive` as
    /// that drive's provider (see [`Resolver::made_drive`]).
    pub(crate) fn made(&mut self, made: &[Made]) {
        self.placed.get_mut().clear();
        for drive in made {
            match &drive.name {
                Some(name) => {
                    let registry = self.made.entry(name.clone()).or_insert(true);
                    *registry &= drive.registry;
                }
                None => self.made_unknown = true,
            }
        }
    }

    /// Where a PowerShell path on a drive the line makes lands: the
    /// registry for a registry drive, and only known when it runs for any
    /// other (a file system drive's root is not followed). Once the line
    /// makes a drive whose name is only known when it runs, every path on a
    /// drive is only known then, a disk's included. `None` for a path on no
    /// such drive.
    fn made_drive(&self, text: &str, shell: Shell) -> Option<Place> {
        if shell != Shell::PowerShell || (self.made.is_empty() && !self.made_unknown) {
            return None;
        }
        let (name, _) = named(text, shell)?;
        if self.made_unknown {
            return Some(Place::Unknown);
        }
        self.made.get(&name.to_ascii_lowercase()).map(|&registry| {
            if registry {
                Place::Registry
            } else {
                Place::Unknown
            }
        })
    }

    /// Keep the directories, for what only `effect` asks: whether a path is
    /// inside a workspace folder whatever else it is, and the workspace
    /// folders themselves. `classify` does not keep them.
    pub(crate) fn keep(&mut self, paths: &Paths) {
        self.paths = Some(paths.clone());
    }

    /// The workspace folders, as spelled, when kept.
    pub(crate) fn workspaces(&self) -> Vec<String> {
        self.paths.as_ref().map_or_else(Vec::new, |paths| {
            paths
                .workspaces
                .iter()
                .map(|folder| folder.to_string_lossy().into_owned())
                .collect()
        })
    }

    /// Whether `arg` (already joined to where an earlier `cd` moved) is a path
    /// inside a workspace folder, or the folder itself, however else it is
    /// judged: a protected path or a startup file in the workspace is inside
    /// it, which the place of either does not say. Judged by the spelling
    /// alone, as the paths are (their keys, which are the same for every
    /// spelling of one file); a pattern by the folder it starts in. `false`
    /// for what cannot be read that far.
    pub(crate) fn inside_workspace(&self, arg: &Arg, shell: Shell) -> bool {
        let (Some(text), Some(paths)) = (arg.known(), self.paths.as_ref()) else {
            return false;
        };
        let shell = self.reading(text, shell);
        if brace_list(text) {
            return false;
        }
        if self.made_drive(text, shell).is_some() {
            return false;
        }
        let flavour = flavour(shell);
        let folder = pattern_folder(text);
        let temp;
        let spelling = match start(&folder, shell) {
            Start::Plain => Spelling::Plain(&folder),
            Start::Home(rest) => Spelling::Home(rest),
            Start::Temp(rest) => {
                temp = in_temp(rest);
                Spelling::Home(&temp)
            }
            _ => return false,
        };
        let Some(key) = self.core.key(spelling, flavour) else {
            return false;
        };
        paths.workspaces.iter().any(|workspace| {
            // A workspace folder is read as the caller spelled it: a
            // Windows path is one in a POSIX shell too (Git Bash on a
            // Windows machine), as the places are.
            let text = workspace.to_string_lossy();
            self.core
                .key(Spelling::Plain(&text), spelled_flavour(&text, flavour))
                .is_some_and(|folder| {
                    key == folder
                        || key.starts_with(&folder)
                            && (folder.ends_with('|') || key[folder.len()..].starts_with('/'))
                })
        })
    }

    /// Whether reading `arg` (joined to where an earlier `cd` moved), as a
    /// pattern the shell expands or, when `deep`, as a folder read with
    /// everything below it, can reach a secret that its place does not say.
    /// What cannot be spelled out can.
    pub(crate) fn reaches_secret(&self, arg: &Arg, shell: Shell, hidden: bool, deep: bool) -> bool {
        let Some(text) = arg.known() else {
            return true;
        };
        let shell = self.reading(text, shell);
        if brace_list(text) {
            return true;
        }
        if device(text, shell).is_some() {
            return false;
        }
        if let Some(place) = self.made_drive(text, shell) {
            return place == Place::Unknown;
        }
        let flavour = flavour(shell);
        if shell == Shell::PowerShell {
            if let Some((qualifier, rest)) = text.split_once("::") {
                let provider = qualifier.rsplit('\\').next().unwrap_or(qualifier);
                return provider.eq_ignore_ascii_case("filesystem")
                    && self.reaches_secret(&Arg::Known(rest.to_string()), shell, hidden, deep);
            }
        }
        match start(text, shell) {
            Start::Plain => self
                .core
                .reaches_secret(Spelling::Plain(text), flavour, hidden, deep),
            Start::Home(rest) => {
                self.core
                    .reaches_secret(Spelling::Home(rest), flavour, hidden, deep)
            }
            Start::Temp(rest) => {
                self.core
                    .reaches_secret(Spelling::Home(&in_temp(rest)), flavour, hidden, deep)
            }
            Start::Provider(..) => false,
            Start::DriveRelative(letter, rest) => {
                self.on_cwd_drive(letter, rest).is_some_and(|rest| {
                    self.core
                        .reaches_secret(Spelling::Plain(rest), flavour, hidden, deep)
                })
            }
            Start::Unknown => true,
        }
    }

    /// The shell whose spelling `text` is read in. On a Windows machine (the
    /// working directory on a drive), a POSIX word that starts with a drive
    /// and a separator (`C:/Users/me`, `C:\Users\me`), or with the prefix of
    /// the device namespace or of a long path (a disk, a volume, a share), is
    /// the Windows path: Git Bash, MSYS2 and Cygwin open it so, and hand it on
    /// so to a Windows program. It is read as cmd reads a path, since it is
    /// one of Windows'.
    /// Any other text is read as `shell` reads it.
    fn reading(&self, text: &str, shell: Shell) -> Shell {
        if shell == Shell::Posix
            && self.cwd_drive.is_some()
            && (starts_with_drive(text)
                || starts_with_admin_share(text)
                || starts_with_device_prefix(text))
        {
            Shell::Cmd
        } else {
            shell
        }
    }

    /// The shell whose spelling `arg`, written from `dir`, is read in (see
    /// [`reading`](Self::reading)): the path's own, or for a relative one
    /// the folder's, which it is joined to.
    fn reading_of(&self, dir: Option<&Arg>, arg: &Arg, shell: Shell) -> Shell {
        let Some(text) = arg.known() else {
            return shell;
        };
        let own = self.reading(text, shell);
        if own != shell || text.starts_with(['/', '~']) {
            return own;
        }
        dir.and_then(Arg::known)
            .map_or(shell, |dir| self.reading(dir, shell))
    }

    /// The path `rest` names on `letter`'s drive, from the working
    /// directory when that is the drive it is on; `None` on any other
    /// drive, whose own working directory is not known.
    fn on_cwd_drive<'a>(&self, letter: char, rest: &'a str) -> Option<&'a str> {
        (self.cwd_drive == Some(letter.to_ascii_uppercase())).then_some(rest)
    }

    /// A key for the single file `arg` names from `dir`; `None` when it is
    /// not one definite file (a device, a wildcard, a brace list, unknown).
    pub(crate) fn file_key(&self, dir: Option<&Arg>, arg: &Arg, shell: Shell) -> Option<String> {
        let shell = self.reading_of(dir, arg, shell);
        // A device is the same in any folder: read it before the join.
        if is_device(arg, shell) {
            return None;
        }
        let arg = within(dir, arg, shell);
        let text = arg.known()?;
        if brace_list(text)
            || device(text, shell).is_some()
            || glob::has_wildcard(text)
            || self.made_drive(text, shell).is_some()
        {
            return None;
        }
        let flavour = flavour(shell);
        match start(text, shell) {
            Start::Plain => self.core.key(Spelling::Plain(text), flavour),
            Start::Home(rest) => self.core.key(Spelling::Home(rest), flavour),
            Start::Temp(rest) => self.core.key(Spelling::Home(&in_temp(rest)), flavour),
            Start::Provider(name, rest) => {
                let parts = milo_guards_core::spelling::parts(rest, flavour).join("/");
                Some(format!("{name}:|{}", parts.to_ascii_lowercase()))
            }
            Start::DriveRelative(letter, rest) => {
                if let Some(rest) = self.on_cwd_drive(letter, rest) {
                    return self.core.key(Spelling::Plain(rest), flavour);
                }
                let parts = milo_guards_core::spelling::parts(rest, flavour).join("/");
                let letter = letter.to_ascii_uppercase();
                Some(format!("{letter}:~|{}", parts.to_ascii_lowercase()))
            }
            Start::Unknown => None,
        }
    }

    /// The absolute path `text` (already joined to where an earlier `cd`
    /// moved) names, by its spelling: `~` and `..` applied, the working
    /// directory in front of a relative one, nothing read from the disk. `None`
    /// for what is not a place on a disk: a device, a PowerShell drive that is
    /// not a disk (`HKLM:`, `Env:`), a path on another drive's own working
    /// directory, and what cannot be spelled out (`~user`).
    pub(crate) fn absolute(&self, text: &str, shell: Shell) -> Option<PathBuf> {
        self.resolved(text, shell, Dots::Applied)
    }

    /// The absolute path the system opens for `text`: as [`absolute`](Self::absolute),
    /// but every `..` stays where it was written, since the system applies it
    /// after the link before it (core's `Resolver::opened`).
    pub(crate) fn opened(&self, text: &str, shell: Shell) -> Option<PathBuf> {
        self.resolved(text, shell, Dots::Kept)
    }

    fn resolved(&self, text: &str, shell: Shell, dots: Dots) -> Option<PathBuf> {
        let shell = self.reading(text, shell);
        if brace_list(text)
            || device(text, shell).is_some()
            || self.made_drive(text, shell).is_some()
        {
            return None;
        }
        let flavour = flavour(shell);
        let make = |spelling| match dots {
            Dots::Applied => self.core.absolute(spelling, flavour),
            Dots::Kept => self.core.opened(spelling, flavour),
        };
        // `FileSystem::C:\x` is the provider's own path to `C:\x`.
        if shell == Shell::PowerShell {
            if let Some((qualifier, rest)) = text.split_once("::") {
                let provider = qualifier.rsplit('\\').next().unwrap_or(qualifier);
                return provider
                    .eq_ignore_ascii_case("filesystem")
                    .then(|| self.resolved(rest, shell, dots))
                    .flatten();
            }
        }
        match start(text, shell) {
            Start::Plain => make(Spelling::Plain(text)),
            Start::Home(rest) => make(Spelling::Home(rest)),
            Start::Temp(rest) => make(Spelling::Home(&in_temp(rest))),
            // cmd's working directory for that drive is not shown.
            Start::DriveRelative(..) if shell == Shell::Cmd => None,
            Start::DriveRelative(letter, rest) => self
                .on_cwd_drive(letter, rest)
                .and_then(|rest| make(Spelling::Plain(rest))),
            Start::Provider(..) | Start::Unknown => None,
        }
    }

    /// Whether `arg`, written from `dir`, is a file that cannot be placed:
    /// not a device, and unknown by itself or by where `dir` moved to.
    pub(crate) fn unplaced(&self, dir: Option<&Arg>, arg: &Arg, shell: Shell) -> bool {
        let shell = self.reading_of(dir, arg, shell);
        if is_device(arg, shell) {
            return false;
        }
        within(dir, arg, shell).is_unknown()
    }

    /// Whether a link the caller names has a wildcard or a brace in its
    /// name, so a word that spells one is that name.
    pub(crate) fn wild_links(&self) -> bool {
        self.linked == Linked::Wild
    }

    /// Whether `arg`, written from `dir`, goes on its way through more links
    /// than any system follows, a link the caller could not read or the
    /// guard could not place, or past the work a line may spend (see
    /// [`milo_guards_core::Resolver::lost`]): a read of it is not one of a
    /// place the line shows.
    pub(crate) fn lost(&self, dir: Option<&Arg>, arg: &Arg, shell: Shell) -> bool {
        if self.linked == Linked::None {
            return false;
        }
        let arg = within(dir, arg, shell);
        let Some(text) = arg.known() else {
            return false;
        };
        if brace_list(text)
            || device(text, shell).is_some()
            || self.made_drive(text, shell).is_some()
        {
            return false;
        }
        let flavour = flavour(shell);
        match start(text, shell) {
            Start::Plain => self.core.lost(Spelling::Plain(text), flavour),
            Start::Home(rest) => self.core.lost(Spelling::Home(rest), flavour),
            Start::Temp(rest) => self.core.lost(Spelling::Home(&in_temp(rest)), flavour),
            Start::DriveRelative(letter, rest) => self
                .on_cwd_drive(letter, rest)
                .is_some_and(|rest| self.core.lost(Spelling::Plain(rest), flavour)),
            Start::Provider(..) | Start::Unknown => false,
        }
    }

    /// Whether `arg`, written from `dir`, names a place on another machine:
    /// a UNC path (`\\server\share`, `//server/share`,
    /// `\\?\UNC\server\share`) in PowerShell or cmd. Reading it contacts
    /// the server, which is offered the user's credentials.
    ///
    /// The spelling is read by core's `spelling::network`.
    pub(crate) fn network(&self, dir: Option<&Arg>, arg: &Arg, shell: Shell) -> bool {
        if shell == Shell::Posix {
            return false;
        }
        let arg = within(dir, arg, shell);
        let Some(mut text) = arg.known() else {
            return false;
        };
        // `FileSystem::\\server\share`
        if shell == Shell::PowerShell {
            if let Some((provider, rest)) = text.split_once("::") {
                let provider = provider.rsplit('\\').next().unwrap_or(provider);
                if provider.eq_ignore_ascii_case("filesystem") {
                    text = rest;
                }
            }
        }
        milo_guards_core::spelling::network(text, flavour(shell))
            || (self.linked != Linked::None && self.lands_on_share(text, shell))
    }

    /// Whether a link the caller named takes `text` to another machine.
    fn lands_on_share(&self, text: &str, shell: Shell) -> bool {
        let flavour = flavour(shell);
        match start(text, shell) {
            Start::Plain => self.core.lands_on_share(Spelling::Plain(text), flavour),
            Start::Home(rest) => self.core.lands_on_share(Spelling::Home(rest), flavour),
            _ => false,
        }
    }

    /// What reading `arg`, written from `dir`, exposes when it is a key or a
    /// credential: the words for it (`your SSH keys`). A place core marks as
    /// holding one, a disk (its bytes hold every key on it) and, in a POSIX
    /// shell, what the kernel serves (`/proc/self/environ`, `/dev/mem`): the
    /// answers the file guard gives a read of the same path. `None` for
    /// anything else, a path known only when it runs included.
    pub(crate) fn secret(
        &self,
        dir: Option<&Arg>,
        arg: &Arg,
        shell: Shell,
        hidden: bool,
    ) -> Option<&'static str> {
        // A share of a server only known when it runs may be this machine's
        // disk (see `share_on_unknown_server`): on a Windows machine, the
        // path after it is read as that drive's.
        if shell != Shell::Posix || self.cwd_drive.is_some() {
            if let Some(path) = share_on_unknown_server(arg, shell) {
                return self.secret(None, &path, shell, hidden);
            }
        }
        let shell = self.reading_of(dir, arg, shell);
        // Most words are a name in the workspace, which is no secret, unless
        // the caller named one there: then it is only looked up among those.
        if let Some(text) = arg
            .known()
            .filter(|text| dir.is_none() && plain_relative(text, shell))
        {
            match self.clear {
                Clear::Yes => return None,
                // A POSIX name is read so exactly as the full lookup reads
                // it; a Windows one may end a part in a dot or a space, or
                // name a stream, which only the full lookup reads for the
                // file it names.
                Clear::ButNamed if shell == Shell::Posix => {
                    return self.named_plain(text, shell, hidden)
                }
                Clear::ButNamed | Clear::No => {}
            }
        }
        // From a folder only known when it runs, a name may be one in the
        // home directory, which that folder may be, or one the caller named,
        // wherever it is.
        let windows = shell != Shell::Posix || self.cwd_drive.is_some();
        for home in in_unknown_folders(dir, arg, shell, windows) {
            if let Some(words) = self.secret(None, &home, shell, hidden) {
                return Some(words);
            }
            if let Some(words) = self.system_secret_from_unknown_folder(&home, shell) {
                return Some(words);
            }
        }
        if let Some(words) = self.named_from_unknown_folder(dir, arg, shell, hidden) {
            return Some(words);
        }
        let owned;
        let arg = if dir.is_some() {
            owned = within(dir, arg, shell);
            &owned
        } else {
            arg
        };
        let text = arg.known()?;
        let mut place = self.place_of(text, shell, hidden, Hold::Whole);
        // A path protected as it is spelled is the key core knows it to be
        // before any stream is taken off it: `FileSystem::C:\Users\me\.ssh\id_rsa`
        // and `C:..\..\.ssh\id_rsa` hold a `:` that is no stream's.
        if matches!(place, Place::Protected(_)) {
            if let Some(words) = self.named_secret_of(text, shell) {
                return Some(words);
            }
        }
        // A Windows name the spelling does not settle (a stream, a part with
        // a trailing space) is read for the file it is a name of; PowerShell
        // takes `id_rsa::$DATA` for a provider's path, which is outside.
        let mut file = None;
        if matches!(place, Place::Unknown | Place::Outside | Place::Protected(_))
            && shell != Shell::Posix
        {
            if let Some(named) = without_streams(text) {
                place = self.place_of(&named, shell, hidden, Hold::Whole);
                file = Some(named);
            }
        }
        match place {
            Place::Sensitive(words, Sensitivity::Secret) => return Some(words),
            Place::Disk => return Some("a disk, and every key on it"),
            // A path the caller named both protected and secret is
            // protected to core; a read of it reads the secret.
            Place::Protected(_) => {
                if let Some(words) = self.named_secret_of(file.as_deref().unwrap_or(text), shell) {
                    return Some(words);
                }
            }
            _ => {}
        }
        self.picks(text, shell, hidden).or_else(|| {
            // What the kernel serves is not in the workspace, a temporary
            // folder or the home directory, so it is only looked for in the
            // places that are none of them (`/dev/fd/3` is the null device
            // to core, a path in another case is outside).
            if matches!(place, Place::Top(_) | Place::Outside | Place::Null) {
                self.kernel(text, shell)
            } else {
                None
            }
        })
    }

    /// The caller's words for a secret it named that `arg`, written from
    /// `dir`, is or is under, whatever its place is, read literally, a
    /// wildcard being a character of the name (see
    /// [`milo_guards_core::Resolver::named_secret`]). `None` for a path the
    /// caller named no secret at and what is only known when it runs.
    pub(crate) fn named_secret(
        &self,
        dir: Option<&Arg>,
        arg: &Arg,
        shell: Shell,
    ) -> Option<&'static str> {
        if !self.named {
            return None;
        }
        let shell = self.reading_of(dir, arg, shell);
        self.named_secret_of(within(dir, arg, shell).known()?, shell)
    }

    /// The secret the caller named that `text`, a plain relative path (see
    /// [`plain_relative`]) from the working directory, is or can pick: the
    /// one place such a path can find a secret where the workspace holds no
    /// other.
    fn named_plain(&self, text: &str, shell: Shell, hidden: bool) -> Option<&'static str> {
        self.named_secret_of(text, shell).or_else(|| {
            glob::has_wildcard(text)
                .then(|| {
                    self.core
                        .picks_secret(Spelling::Plain(text), flavour(shell), hidden)
                })
                .flatten()
        })
    }

    /// The secret the caller named that `arg`, a relative path written from
    /// `dir`, a folder only known when it runs, can name wherever that
    /// folder is (see
    /// [`milo_guards_core::Resolver::named_secret_in_unknown_folder`]):
    /// after `cd "$(git rev-parse --show-toplevel)"`, `.env` may be the
    /// workspace's `.env`. `None` when `dir` is known or where the line
    /// began, and when no secret is named.
    pub(crate) fn named_from_unknown_folder(
        &self,
        dir: Option<&Arg>,
        arg: &Arg,
        shell: Shell,
        hidden: bool,
    ) -> Option<&'static str> {
        if !self.named || dir?.known().is_some() || brace_list(arg.known()?) {
            return None;
        }
        let text = arg.known()?;
        self.core
            .named_secret_in_unknown_folder(text, flavour(shell), hidden)
    }

    /// The key or credential the system keeps that `home`, a path in the home
    /// directory (`~\Windows\System32\config\SAM`, from
    /// [`below_unknown_folder`]), can name below the root of the disk or a
    /// folder on the way to it, the folder being only known when it runs: the
    /// names of `home` must start with the secret's own names from some such
    /// folder down, all of them or two or more of the last (`System32\config\SAM`
    /// for `C:\Windows`; one name, `config`, is every folder of that name).
    /// The secrets are [`SYSTEM_SECRETS`], and the words are core's for the
    /// place each is on this machine. A name is matched as a pattern may pick it
    /// (without case in a Windows flavour), and Windows' trailing dots and spaces are dropped.
    pub(crate) fn system_secret_below_unknown_folder(
        &self,
        home: &str,
        shell: Shell,
    ) -> Option<&'static str> {
        self.system_secret_named(home, shell)
            .map(|(_, words)| words)
    }

    /// The path from the root of the disk of the key or credential the system
    /// keeps that `home` can name (see
    /// [`Self::system_secret_below_unknown_folder`]): `/etc/shadow` for
    /// `~/etc/shadow` and for `~/src/etc/shadow`, for a POSIX word, which is
    /// read as that path (a name a line writes after a folder only known when
    /// it runs is otherwise read as a name in the folder the line is in).
    /// `None` in any other shell.
    pub(crate) fn system_secret_rooted(&self, home: &str, shell: Shell) -> Option<String> {
        if shell != Shell::Posix {
            return None;
        }
        self.system_secret_named(home, shell).map(|(path, _)| path)
    }

    /// The path from the root of the disk and the words of the system secret
    /// `home` can name (see [`Self::system_secret_below_unknown_folder`]).
    fn system_secret_named(&self, home: &str, shell: Shell) -> Option<(String, &'static str)> {
        let windows = shell != Shell::Posix;
        let separators: &[char] = if windows { &['/', '\\'] } else { &['/'] };
        let names: Vec<&str> = home
            .strip_prefix('~')?
            .split(separators)
            .map(|name| {
                if windows {
                    name.trim_end_matches(['.', ' '])
                } else {
                    name
                }
            })
            .filter(|name| !name.is_empty())
            .collect();
        let spells = |part: &&str, name: &&str| glob::matches(part, name, flavour(shell), true);
        // A POSIX system keeps what is below `/etc` below `/private/etc` too.
        let private = ["private"];
        SYSTEM_SECRETS
            .iter()
            .flat_map(|secret| {
                let spelled: Vec<&str> = secret.to_vec();
                let under: Vec<&str> = private.iter().chain(secret.iter()).copied().collect();
                [spelled, under]
            })
            .find_map(|secret| {
                let starts = (0..secret.len())
                    .filter(|from| *from == 0 || secret.len() - from >= 2)
                    .any(|from| {
                        let own = &secret[from..];
                        names.len() >= own.len() && names.iter().zip(own).all(|(n, o)| spells(o, n))
                    });
                let words = starts
                    .then(|| self.system_secret_words(&secret, shell))
                    .flatten()?;
                Some((format!("/{}", secret.join("/")), words))
            })
    }

    /// The key or credential the system keeps that `home`, one of the paths
    /// [`in_unknown_folders`] reads a name after a `cd` to a folder only known
    /// when it runs as, can name (see
    /// [`Self::system_secret_below_unknown_folder`]), the way a word that
    /// spells the folder and then the name is read.
    pub(crate) fn system_secret_from_unknown_folder(
        &self,
        home: &Arg,
        shell: Shell,
    ) -> Option<&'static str> {
        self.system_secret_below_unknown_folder(home.known()?, shell)
    }

    /// The words core has for the system secret at `parts` from the root of
    /// the disk, on this machine: `None` when the machine keeps no such secret
    /// there (the Windows ones on a POSIX machine).
    fn system_secret_words(&self, parts: &[&str], shell: Shell) -> Option<&'static str> {
        let (separator, drives): (char, &[&str]) = if shell == Shell::Posix {
            ('/', &[""])
        } else {
            ('\\', &["", "C:"])
        };
        let path = format!("{separator}{}", parts.join(&separator.to_string()));
        drives.iter().find_map(|drive| {
            let spelled = Arg::Known(format!("{drive}{path}"));
            self.secret(None, &spelled, shell, true)
        })
    }

    /// The key or credential a pattern `arg`, written from `dir`, can pick
    /// (see [`milo_guards_core::Resolver::picks_secret`]), a secret the
    /// caller named among them: for a sender handed a pattern.
    pub(crate) fn picks_secret(
        &self,
        dir: Option<&Arg>,
        arg: &Arg,
        shell: Shell,
        hidden: bool,
    ) -> Option<&'static str> {
        let shell = self.reading_of(dir, arg, shell);
        self.picks(within(dir, arg, shell).known()?, shell, hidden)
    }

    fn named_secret_of(&self, text: &str, shell: Shell) -> Option<&'static str> {
        let shell = self.reading(text, shell);
        if !self.named
            || brace_list(text)
            || device(text, shell).is_some()
            || self.made_drive(text, shell).is_some()
        {
            return None;
        }
        if shell == Shell::PowerShell {
            if let Some((qualifier, rest)) = text.split_once("::") {
                let provider = qualifier.rsplit('\\').next().unwrap_or(qualifier);
                return provider
                    .eq_ignore_ascii_case("filesystem")
                    .then(|| self.named_secret_of(rest, shell))
                    .flatten();
            }
        }
        let flavour = flavour(shell);
        let ask = |spelling| self.core.named_secret(spelling, flavour);
        match start(text, shell) {
            Start::Plain => ask(Spelling::Plain(text)),
            Start::Home(rest) => ask(Spelling::Home(rest)),
            Start::Temp(rest) => ask(Spelling::Home(&in_temp(rest))),
            Start::DriveRelative(letter, rest) => {
                ask(Spelling::Plain(self.on_cwd_drive(letter, rest)?))
            }
            Start::Provider(..) | Start::Unknown => None,
        }
    }

    /// The key or credential a pattern can pick (`~/.s*/id_rsa`): see
    /// [`milo_guards_core::Resolver::picks_secret`].
    fn picks(&self, text: &str, shell: Shell, hidden: bool) -> Option<&'static str> {
        let shell = self.reading(text, shell);
        if !glob::has_wildcard(text) || brace_list(text) {
            return None;
        }
        let flavour = flavour(shell);
        // `FileSystem::C:\x*` is the provider's own path.
        if shell == Shell::PowerShell {
            if let Some((qualifier, rest)) = text.split_once("::") {
                let provider = qualifier.rsplit('\\').next().unwrap_or(qualifier);
                return provider
                    .eq_ignore_ascii_case("filesystem")
                    .then(|| self.picks(rest, shell, hidden))
                    .flatten();
            }
        }
        if self.made_drive(text, shell).is_some() {
            return None;
        }
        let temp;
        let spelling = match start(text, shell) {
            Start::Plain => Spelling::Plain(text),
            Start::Home(rest) => Spelling::Home(rest),
            Start::Temp(rest) => {
                temp = in_temp(rest);
                Spelling::Home(&temp)
            }
            Start::DriveRelative(letter, rest) => Spelling::Plain(self.on_cwd_drive(letter, rest)?),
            Start::Provider(..) | Start::Unknown => return None,
        };
        self.core.picks_secret(spelling, flavour, hidden)
    }

    /// The words for a place that holds keys without being one: the home
    /// directory, a folder holding it, the root of the disk. Reading a
    /// folder all the way down reads what is in it.
    pub(crate) fn holder(
        &self,
        dir: Option<&Arg>,
        arg: &Arg,
        shell: Shell,
        hidden: bool,
        follows: bool,
    ) -> Option<&'static str> {
        let shell = self.reading_of(dir, arg, shell);
        // A plain name holds no home directory, named secrets or not.
        if dir.is_none()
            && self.clear != Clear::No
            && arg.known().is_some_and(|text| plain_relative(text, shell))
        {
            return None;
        }
        let arg = within(dir, arg, shell);
        let text = arg.known()?;
        let holds = |place: Place| {
            matches!(
                place,
                Place::Home { .. } | Place::Top("the root of the disk")
            )
            .then(|| place.words())
        };
        if let Some(words) = holds(self.place_of(text, shell, hidden, Hold::Whole)) {
            return Some(words);
        }
        // A folder that holds a link the caller named holds what the link
        // lands on, for a reader that follows the links it meets.
        if follows {
            let linked = self.linked_of(text, shell);
            if linked.is_some() {
                return linked;
            }
        }
        // A POSIX pattern part that can match `..` (`.*`) may be the parent:
        // each reading core gives is asked, as `place` asks them all.
        if shell != Shell::Posix || !glob::has_wildcard(text) || brace_list(text) {
            return None;
        }
        let spelling = match start(text, shell) {
            Start::Plain => Spelling::Plain(text),
            Start::Home(rest) => Spelling::Home(rest),
            _ => return None,
        };
        self.core
            .places(spelling, Flavour::Posix, hidden)
            .into_iter()
            .find_map(holds)
    }

    /// The words of what a link the caller named at or below `arg`, written
    /// from `dir`, lands on, for a tool that follows the links it meets (see
    /// [`milo_guards_core::Resolver::linked_holder`]).
    pub(crate) fn linked(
        &self,
        dir: Option<&Arg>,
        arg: &Arg,
        shell: Shell,
    ) -> Option<&'static str> {
        if self.linked == Linked::None {
            return None;
        }
        let arg = within(dir, arg, shell);
        self.linked_of(arg.known()?, shell)
    }

    fn linked_of(&self, text: &str, shell: Shell) -> Option<&'static str> {
        if self.linked == Linked::None || brace_list(text) {
            return None;
        }
        match start(text, shell) {
            Start::Plain => self
                .core
                .linked_holder(Spelling::Plain(text), flavour(shell)),
            Start::Home(rest) => self
                .core
                .linked_holder(Spelling::Home(rest), flavour(shell)),
            _ => None,
        }
    }

    /// What the kernel serves that `text` names, in a POSIX shell: see
    /// [`milo_guards_core::Resolver::kernel`].
    fn kernel(&self, text: &str, shell: Shell) -> Option<&'static str> {
        if shell != Shell::Posix || brace_list(text) {
            return None;
        }
        let spelling = match start(text, shell) {
            Start::Plain => Spelling::Plain(text),
            Start::Home(rest) => Spelling::Home(rest),
            _ => return None,
        };
        self.core.kernel(spelling, Flavour::Posix)
    }

    /// Where `arg` lands when `shell` runs it from `dir`, where an earlier
    /// `cd` moved; `hidden` says a wildcard in it may match a leading dot
    /// (`dotglob`). A device is the same in any folder, so it is read as
    /// written, before `arg` is joined to `dir`; in PowerShell only where
    /// that holds (see [`Access`]).
    pub(crate) fn place(
        &self,
        dir: Option<&Arg>,
        arg: &Arg,
        shell: Shell,
        hidden: bool,
        access: Access,
    ) -> Place {
        self.locate(dir, arg, shell, hidden, access, Reading::Holding)
    }

    /// As [`place`](Self::place), for what a search finds (see [`FOUND`])
    /// when `picks` says which names of file it may act on: a protected file
    /// whose name it never acts on is not among what it finds (see
    /// [`milo_guards_core::Resolver::holds_protected_picked`]).
    pub(crate) fn place_picked(
        &self,
        dir: Option<&Arg>,
        arg: &Arg,
        shell: Shell,
        hidden: bool,
        picks: &dyn Fn(&str) -> bool,
    ) -> Place {
        self.locate(
            dir,
            arg,
            shell,
            hidden,
            Access::Item,
            Reading::Picked(picks),
        )
    }

    /// As [`place`](Self::place), for a path something is written into: a
    /// folder that only holds a protected path is not a write of it.
    pub(crate) fn place_into(
        &self,
        dir: Option<&Arg>,
        arg: &Arg,
        shell: Shell,
        hidden: bool,
        access: Access,
    ) -> Place {
        self.locate(dir, arg, shell, hidden, access, Reading::Into)
    }

    /// As [`place`](Self::place), for what acts on the name itself (`rm`,
    /// `unlink`, `mv`): a path that ends at a link the caller named is the
    /// link, unless a trailing separator says to go through it.
    pub(crate) fn place_name(
        &self,
        dir: Option<&Arg>,
        arg: &Arg,
        shell: Shell,
        hidden: bool,
        access: Access,
    ) -> Place {
        let through = arg.known().is_some_and(|text| text.ends_with(['/', '\\']));
        let reading = if through {
            Reading::Holding
        } else {
            Reading::Name
        };
        self.locate(dir, arg, shell, hidden, access, reading)
    }

    /// Where `arg` lands, a path already joined to where the line runs: a
    /// bare device name is read as written, as it is with no `cd` before it.
    pub(crate) fn place_joined(&self, arg: &Arg, shell: Shell, hidden: bool) -> Place {
        self.locate(None, arg, shell, hidden, Access::Item, Reading::Holding)
    }

    /// Where `arg` lands, read as `reading` says.
    fn locate(
        &self,
        dir: Option<&Arg>,
        arg: &Arg,
        shell: Shell,
        hidden: bool,
        access: Access,
        reading: Reading<'_>,
    ) -> Place {
        if matches!(arg, Arg::Null) {
            return Place::Null;
        }
        let shell = self.reading_of(dir, arg, shell);
        // On a drive the line makes, a device name is an item's name there.
        let made = dir
            .and_then(Arg::known)
            .is_some_and(|dir| self.made_drive(dir, shell).is_some());
        if let Some(device) = arg
            .known()
            .filter(|_| !made && device_in_any_folder(dir, shell, access))
            .and_then(|text| device(text, shell))
        {
            return device;
        }
        let arg = &within(dir, arg, shell);
        match arg.known() {
            Some(text) => {
                let (holding, picks) = match reading {
                    Reading::Into => (Hold::Into, None),
                    Reading::Holding => (Hold::Whole, None),
                    Reading::Picked(picks) => (Hold::Whole, Some(picks)),
                    Reading::Name => (Hold::Name, None),
                };
                self.place_found(text, shell, hidden, holding, picks)
            }
            None => Place::Unknown,
        }
    }

    /// The words of a file a tool runs on its own that a write to `arg`
    /// is, in a workspace folder at any depth (`.envrc`,
    /// `.github/workflows/ci.yml`); with `below`, one a recursive copy to it
    /// can replace, so a folder that holds one counts too (`.github`).
    /// `None` for any other path, and for one the shell reads another way
    /// (a brace list, a device, a registry or other provider path).
    pub(crate) fn startup(
        &self,
        arg: &Arg,
        shell: Shell,
        hidden: bool,
        below: bool,
    ) -> Option<&'static str> {
        let text = arg.known()?;
        self.startup_of(text, self.reading(text, shell), hidden, below)
    }

    fn startup_of(
        &self,
        text: &str,
        shell: Shell,
        hidden: bool,
        below: bool,
    ) -> Option<&'static str> {
        if brace_list(text)
            || device(text, shell).is_some()
            || self.made_drive(text, shell).is_some()
        {
            return None;
        }
        if shell == Shell::PowerShell {
            if let Some((qualifier, rest)) = text.split_once("::") {
                let provider = qualifier.rsplit('\\').next().unwrap_or(qualifier);
                return provider
                    .eq_ignore_ascii_case("filesystem")
                    .then(|| self.startup_of(rest, shell, hidden, below))
                    .flatten();
            }
        }
        let flavour = flavour(shell);
        let ask = |spelling| {
            if below {
                self.core.startup_below(spelling, flavour, hidden)
            } else {
                self.core.startup(spelling, flavour, hidden)
            }
        };
        match start(text, shell) {
            Start::Plain => ask(Spelling::Plain(text)),
            Start::Home(rest) => ask(Spelling::Home(rest)),
            Start::Temp(rest) => ask(Spelling::Home(&in_temp(rest))),
            Start::DriveRelative(letter, rest) => {
                ask(Spelling::Plain(self.on_cwd_drive(letter, rest)?))
            }
            Start::Provider(..) | Start::Unknown => None,
        }
    }

    /// The caller's words for a protected path that a program which picks
    /// the files it changes in the folder `arg` itself (a search, a patch,
    /// an archive, a recursive copy) can reach there, run from `dir`: one
    /// the folder is, is under or holds, whatever else the folder is (see
    /// `Resolver::holds_protected`). `None` for a folder only known when it
    /// runs and for one the shell reads another way (a brace list, a device,
    /// a registry or other provider path), whose own place says what it is.
    pub(crate) fn holds_protected(
        &self,
        dir: Option<&Arg>,
        arg: &Arg,
        shell: Shell,
        hidden: bool,
    ) -> Option<&'static str> {
        let shell = self.reading_of(dir, arg, shell);
        self.holds_protected_of(within(dir, arg, shell).known()?, shell, hidden)
    }

    /// The words of a protected path a program that changes files in a folder
    /// only known when it runs can reach (see `Resolver::any_protected`).
    pub(crate) fn any_protected(&self) -> Option<&'static str> {
        self.core.any_protected()
    }

    /// The workspace folder that holds `arg`, run from `dir`, or is it: the
    /// top of the work tree git works at from there (see
    /// `Resolver::workspace_of`). `None` when it is in none, or is only
    /// known when it runs.
    pub(crate) fn workspace_of(&self, dir: Option<&Arg>, arg: &Arg, shell: Shell) -> Option<Arg> {
        let shell = self.reading_of(dir, arg, shell);
        let absolute = self.absolute(within(dir, arg, shell).known()?, shell)?;
        let text = absolute.to_string_lossy();
        let top = self
            .core
            .workspace_of(Spelling::Plain(&text), flavour(shell))?;
        Some(Arg::Known(top.to_string_lossy().into_owned()))
    }

    /// Whether `arg`, run from `dir`, is the config of a workspace folder's
    /// own repository (`/home/me/work/repo/.git/config`), which `git config
    /// --file` writes as `--local` does.
    pub(crate) fn workspace_git_config(&self, dir: Option<&Arg>, arg: &Arg, shell: Shell) -> bool {
        let Some(top) = self.workspace_of(dir, arg, shell) else {
            return false;
        };
        let config = Arg::Known(".git/config".to_string());
        let shell = self.reading_of(dir, arg, shell);
        let own = within(Some(&top), &config, shell);
        match (within(dir, arg, shell).known(), own.known()) {
            (Some(text), Some(own)) => {
                let path = self.absolute(text, shell);
                path.is_some() && path == self.absolute(own, shell)
            }
            _ => false,
        }
    }

    fn holds_protected_of(&self, text: &str, shell: Shell, hidden: bool) -> Option<&'static str> {
        self.holds_protected_picked(text, self.reading(text, shell), hidden, None)
    }

    /// As [`Self::holds_protected_of`], with `picks` as for
    /// [`place_picked`](Self::place_picked).
    fn holds_protected_picked(
        &self,
        text: &str,
        shell: Shell,
        hidden: bool,
        picks: Option<&dyn Fn(&str) -> bool>,
    ) -> Option<&'static str> {
        if brace_list(text)
            || device(text, shell).is_some()
            || self.made_drive(text, shell).is_some()
        {
            return None;
        }
        if shell == Shell::PowerShell {
            if let Some((qualifier, rest)) = text.split_once("::") {
                let provider = qualifier.rsplit('\\').next().unwrap_or(qualifier);
                return provider
                    .eq_ignore_ascii_case("filesystem")
                    .then(|| self.holds_protected_picked(rest, shell, hidden, picks))
                    .flatten();
            }
        }
        let flavour = flavour(shell);
        let ask = |spelling| match picks {
            Some(picks) => self
                .core
                .holds_protected_picked(spelling, flavour, hidden, picks),
            None => self.core.holds_protected(spelling, flavour, hidden),
        };
        match start(text, shell) {
            Start::Plain => ask(Spelling::Plain(text)),
            Start::Home(rest) => ask(Spelling::Home(rest)),
            Start::Temp(rest) => ask(Spelling::Home(&in_temp(rest))),
            Start::DriveRelative(letter, rest) => {
                ask(Spelling::Plain(self.on_cwd_drive(letter, rest)?))
            }
            Start::Provider(..) | Start::Unknown => None,
        }
    }

    fn place_of(&self, text: &str, shell: Shell, hidden: bool, holding: Hold) -> Place {
        self.place_found(text, shell, hidden, holding, None)
    }

    /// As [`Self::place_of`], with `picks` as for
    /// [`place_picked`](Self::place_picked).
    fn place_found(
        &self,
        text: &str,
        shell: Shell,
        hidden: bool,
        holding: Hold,
        picks: Option<&dyn Fn(&str) -> bool>,
    ) -> Place {
        // A folder a search or a listing hands on whole is the folder, and
        // everything it holds, a protected path among them.
        if let Some(folder) = marked_folder(text, WHOLE) {
            return match self.place_spelled(folder, shell, hidden, holding) {
                place
                    if place.harmless()
                        || matches!(
                            place,
                            Place::Workspace { exact: true } | Place::Temp { exact: true }
                        ) =>
                {
                    self.holds_protected_of(folder, shell, hidden)
                        .map_or(place, Place::Protected)
                }
                place => place,
            };
        }
        let place = self.place_spelled(text, shell, hidden, holding);
        // What a search or a filtered listing finds in a folder may be any
        // entry below it, a protected one among them.
        match marked_folder(text, FOUND) {
            Some(folder) if place.harmless() => self
                .holds_protected_picked(folder, shell, hidden, picks)
                .map_or(place, Place::Protected),
            _ => place,
        }
    }

    /// Where `text` lands, kept for the line: the drives the line makes are
    /// known before any path is placed, so a spelling lands at one place for
    /// the whole line. A pattern is matched against every protected and
    /// secret path, a tenth of a millisecond, so PowerShell's `sc *a x;.\b;`
    /// repeated to the length limit placed `*a` thousands of times, half a
    /// second.
    fn place_spelled(&self, text: &str, shell: Shell, hidden: bool, holding: Hold) -> Place {
        let shell = self.reading(text, shell);
        if text.len() > LONGEST_PLACED {
            return self.place_spelled_now(text, shell, hidden, holding);
        }
        let key = (text.to_string(), shell, hidden, holding);
        if let Some(place) = self.placed.borrow().get(&key) {
            return *place;
        }
        let place = self.place_spelled_now(text, shell, hidden, holding);
        let mut placed = self.placed.borrow_mut();
        if placed.len() < MOST_PLACED {
            placed.insert(key, place);
        }
        place
    }

    fn place_spelled_now(&self, text: &str, shell: Shell, hidden: bool, holding: Hold) -> Place {
        let place_core = |spelling: Spelling<'_>, flavour: Flavour| match holding {
            Hold::Whole => self.core.place_hidden(spelling, flavour, hidden),
            Hold::Into => self.core.place_into(spelling, flavour, hidden),
            Hold::Name => self.core.place_name(spelling, flavour, hidden),
        };
        // A brace list (`{~,x}`, `x{,/../..}`) expands to paths its spelling
        // does not show, so it is checked before the text is taken for a
        // device.
        if brace_list(text) {
            // A link the caller named may be named with braces (`{a,b}`),
            // and a quoted word is that name: where it lands is a place too.
            if self.wild_links() && matches!(start(text, shell), Start::Plain) {
                let place = place_core(Spelling::Plain(text), flavour(shell));
                if !place.harmless() {
                    return place;
                }
            }
            return Place::Unknown;
        }
        if let Some(device) = device(text, shell) {
            return device;
        }
        if let Some(place) = self.made_drive(text, shell) {
            return place;
        }
        // `Microsoft.PowerShell.Core\FileSystem::C:\x`: a provider-qualified
        // path is the provider's own path.
        if shell == Shell::PowerShell {
            if let Some((qualifier, rest)) = text.split_once("::") {
                let provider = qualifier
                    .rsplit('\\')
                    .next()
                    .unwrap_or(qualifier)
                    .to_ascii_lowercase();
                return match provider.as_str() {
                    "filesystem" => self.place_of(rest, shell, hidden, holding),
                    "registry" => Place::Registry,
                    other => session(other).unwrap_or(Place::Outside),
                };
            }
        }
        let flavour = flavour(shell);
        match start(text, shell) {
            Start::Plain => place_core(Spelling::Plain(text), flavour),
            Start::Home(rest) => place_core(Spelling::Home(rest), flavour),
            Start::Temp(rest) => place_core(Spelling::Home(&in_temp(rest)), flavour),
            Start::Provider(name, _) if REGISTRY.contains(&name.as_str()) => Place::Registry,
            // `Env:` and `Variable:` are the session's own; `Alias:` and
            // `Function:` change what a later command runs, and any other
            // provider's items are beyond the workspace.
            Start::Provider(name, _) => session(&name).unwrap_or(Place::Outside),
            // cmd keeps a working directory for every drive and the line
            // never shows where each is, so `C:x` is a place only known when
            // it runs, whichever drive the line is on. Read from the line's
            // own folder it may land somewhere that matters (`C:..\..\.ssh`):
            // then that is what it is judged as.
            Start::DriveRelative(letter, rest) if shell == Shell::Cmd => self
                .on_cwd_drive(letter, rest)
                .map(|rest| place_core(Spelling::Plain(rest), flavour))
                .filter(|place| !place.harmless())
                .unwrap_or(Place::Unknown),
            Start::DriveRelative(letter, rest) => match self.on_cwd_drive(letter, rest) {
                Some(rest) => place_core(Spelling::Plain(rest), flavour),
                None => Place::Outside,
            },
            // The caller's own home directory, spelled with its name (`~me`),
            // is `~`. Another user's, in a POSIX shell, is a folder of the
            // user that no spelling says, wherever the system keeps it: it
            // is read as each place it may be, and lands where the most
            // serious of them does, never as a path of the workspace, which
            // the home of another user is not.
            Start::Unknown => {
                if let Some(rest) = self.own_home(text, shell) {
                    return place_core(Spelling::Home(rest), flavour);
                }
                let windows = self.windows_machine();
                let homes_flavour = if windows {
                    Flavour::Windows
                } else {
                    Flavour::Posix
                };
                user_homes(text, windows)
                    .filter(|_| shell == Shell::Posix)
                    .map_or(Place::Unknown, |homes| {
                        milo_guards_core::Resolver::most_serious_beyond(
                            homes
                                .iter()
                                .map(|home| place_core(Spelling::Plain(home), homes_flavour)),
                        )
                    })
            }
        }
    }
}

/// `arg`, a plain relative name (see [`plain_relative`], one that climbs with
/// `..` included) written from `dir`, a folder only known when it runs, as
/// the names in the home directory it may be, which the folder may be: after
/// a `cd` the guard cannot follow, a name may be in the home directory, and
/// after a `cd` to a folder below a part only known when it runs, in the
/// folder of that name below the home directory. The folder and `arg` are
/// read as the one word that spells them, each tail of its names a path (see
/// [`below_unknown_folder`]): the folder may be the root of the disk or the
/// one that holds the home directory, and then `arg` reaches it by its tails,
/// as `cat "$X"/me/.ssh/id_rsa` does. Nothing when
/// `dir` is known or where the line began, or `arg` is not such a name. cmd
/// has no `~`, but the guard spells `%USERPROFILE%` so, and reads cmd's names
/// so too.
pub(crate) fn in_unknown_folders(
    dir: Option<&Arg>,
    arg: &Arg,
    shell: Shell,
    windows: bool,
) -> Vec<Arg> {
    let Some(dir) = dir.filter(|dir| dir.known().is_none()) else {
        return Vec::new();
    };
    // A name that climbs (`../me/.ssh/id_rsa`, `a/../me/.ssh/id_rsa`) is
    // read by the tails of the names around the `..`, so it is plain when
    // the names it keeps are.
    let kept = |text: &str| {
        let kept: Vec<&str> = text
            .split(['/', '\\'])
            .filter(|part| *part != "..")
            .collect();
        plain_relative(&kept.join("/"), shell)
    };
    let Some(text) = arg.known().filter(|text| kept(text)) else {
        return Vec::new();
    };
    let sep = if shell == Shell::Posix { '/' } else { '\\' };
    let mut tails = below_unknown_folder_then(dir, Some(text), shell, windows);
    // A folder that names no part only known when it runs is any folder.
    if tails.is_empty() {
        let any = Arg::Template {
            text: crate::posix::OPAQUE.to_string(),
            source: Box::default(),
            runs: false,
        };
        tails = below_unknown_folder_then(&any, Some(text), shell, windows);
    }
    std::iter::once(format!("~{sep}{text}"))
        .chain(tails)
        .map(Arg::Known)
        .collect()
}

/// Whether a path is a name or a few from the working directory and nothing
/// else: plain characters, no `..`, no `~`, no drive, no variable, no root. In
/// a workspace that holds no key it lands in the workspace.
fn plain_relative(text: &str, shell: Shell) -> bool {
    !text.is_empty()
        && !text.starts_with(['/', '\\'])
        && text.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(
                    b,
                    b'_' | b'-'
                        | b'.'
                        | b'/'
                        | b'\\'
                        | b' '
                        | b'+'
                        | b','
                        | b'*'
                        | b'?'
                        | b'['
                        | b']'
                )
        })
        && text.split(['/', '\\']).all(|part| part != "..")
        // A POSIX pattern part that can match `..` (`.*`, `.?`) climbs in an
        // old shell.
        && (shell != Shell::Posix
            || text.split('/').all(|part| {
                !(part.starts_with('.')
                    && glob::has_wildcard(part)
                    && glob::matches(part, "..", Flavour::Posix, false))
            }))
}

/// A Windows path with what makes its name unreadable taken off each part: a
/// stream (`id_rsa::$DATA`, `id_rsa:x`, `.ssh::$INDEX_ALLOCATION`), and the
/// dots and spaces Windows drops from the end of a name. A drive's own colon
/// stays. `None` when nothing is taken off.
fn without_streams(text: &str) -> Option<String> {
    let mut changed = false;
    let parts: Vec<&str> = text
        .split(['/', '\\'])
        .map(|part| {
            let drive = part.len() == 2 && part.ends_with(':');
            let name = if drive {
                part
            } else {
                part.split(':').next().unwrap_or(part)
            };
            let name = if matches!(name, "." | "..") {
                name
            } else {
                name.trim_end_matches([' ', '.'])
            };
            changed |= name.len() != part.len();
            name
        })
        .collect();
    // The separators are put back as `\`, which Windows reads as it reads `/`.
    changed.then(|| parts.join("\\"))
}

/// What a command does with a path it names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Access {
    /// Writes a file by its file system path: a redirect, `Out-File`,
    /// `Tee-Object -FilePath`, `Invoke-WebRequest -OutFile`. These fail in a
    /// PowerShell provider that is not the file system, so a device name
    /// there is never a harmful one.
    Content,
    /// Reaches the item itself, in whatever provider the folder is: deletes,
    /// moves, changes permissions or properties of, or creates it, and
    /// `Set-Content`, `Add-Content`, `Clear-Content` and a copy or move's
    /// destination, which the `Env:`, `Variable:`, `Function:` and `Alias:`
    /// providers (content) and the registry (a key) take. In a provider other
    /// than the file system `NUL` and `CON` are ordinary item names there, so
    /// a device is read only where the folder is the file system.
    Item,
}

/// Whether a device spelling written from `dir` is a device wherever `dir`
/// is: in cmd and POSIX a `cd` is always to the file system. In PowerShell a bare
/// `NUL` or `CON` is the device for a content write (which fails elsewhere)
/// or after a `cd` to the file system; after a `cd` to the registry, `Env:`,
/// or a place only known when it runs, it is an item's name, so it joins to
/// where the `cd` went. PowerShell's `$null` is not a spelling at all (see
/// [`Arg::Null`]).
fn device_in_any_folder(dir: Option<&Arg>, shell: Shell, access: Access) -> bool {
    if shell != Shell::PowerShell || access == Access::Content {
        return true;
    }
    match dir {
        None => true,
        Some(Arg::Known(dir)) => on_file_system(dir),
        Some(_) => false,
    }
}

/// Whether a PowerShell location is on the file system: a path with no
/// provider, or one the file system provider names.
fn on_file_system(dir: &str) -> bool {
    if let Some((qualifier, _)) = dir.split_once("::") {
        let provider = qualifier.rsplit('\\').next().unwrap_or(qualifier);
        return provider.eq_ignore_ascii_case("filesystem");
    }
    !matches!(
        start(dir, Shell::PowerShell),
        Start::Provider(..) | Start::Unknown
    )
}

/// Whether `arg` is a device wherever it is written from: PowerShell's
/// `$null` value, or a spelling [`device`] reads. In a POSIX shell `$null` is
/// the variable `null`, only known when it runs; in cmd, and quoted in
/// PowerShell (`'$null'`), it is a file name.
fn is_device(arg: &Arg, shell: Shell) -> bool {
    matches!(arg, Arg::Null)
        || arg
            .known()
            .is_some_and(|text| device(text, shell).is_some())
}

/// Whether `text` names a device that holds nothing to read: the null
/// device, or in Windows the console (`NUL`, `/dev/null`, `CON`).
pub(crate) fn null_device(text: &str, shell: Shell) -> bool {
    device(text, shell) == Some(Place::Null)
}

/// Whether `text` names a device that holds nothing, whatever the line opens
/// on it: the null device, and not a descriptor, which holds what the line
/// opened on it (`/dev/fd/3`, `/dev/stderr`, `/dev/tty`).
pub(crate) fn empty_device(text: &str, shell: Shell) -> bool {
    if !null_device(text, shell) {
        return false;
    }
    let lower = text.to_ascii_lowercase();
    let parts = milo_guards_core::spelling::parts(&lower, flavour(shell));
    !matches!(
        parts.as_slice(),
        [dev, name, ..] if dev == "dev" && matches!(name.as_str(), "fd" | "stdout" | "stderr" | "tty")
    )
}

/// The number of the descriptor `text` names (`/dev/fd/3`, spelled any way
/// [`device`] reads as one), in a POSIX shell: `/dev/stdin`, `/dev/stdout`
/// and `/dev/stderr` are the descriptors 0, 1 and 2. A number too long to be
/// one is one no redirect opens (`u64::MAX`).
pub(crate) fn descriptor(text: &str, shell: Shell) -> Option<u64> {
    if shell != Shell::Posix || !null_device(text, shell) {
        return None;
    }
    let lower = text.to_ascii_lowercase();
    // The one device of three parts is `/dev/fd/<digits>`.
    match milo_guards_core::spelling::parts(&lower, flavour(shell)).as_slice() {
        [_, _, number] => Some(number.parse().unwrap_or(u64::MAX)),
        [_, name] => match name.as_str() {
            "stdin" => Some(0),
            "stdout" => Some(1),
            "stderr" => Some(2),
            _ => None,
        },
        _ => None,
    }
}

/// A device a path names, by its spelling: the core's.
fn device(text: &str, shell: Shell) -> Option<Place> {
    milo_guards_core::spelling::device(text, flavour(shell))
}

/// Whether `text` holds a brace list: a `{` with a `,` before a later `}`.
pub(crate) fn brace_list(text: &str) -> bool {
    match (text.find('{'), text.rfind('}')) {
        (Some(open), Some(close)) if open < close => text[open..close].contains(','),
        _ => false,
    }
}

/// Whether `text` holds a brace expansion bash and zsh spell out into words:
/// a brace list, or a sequence expression (`{1..3}`, `{a..c}`, `{1..9..2}`).
pub(crate) fn brace_expansion(text: &str) -> bool {
    // From each `{`, only to the next brace: the text between is the one a
    // sequence would be, and each is read once.
    brace_list(text)
        || text.match_indices('{').any(|(open, _)| {
            let after = text.get(open + 1..).unwrap_or_default();
            after.find(['{', '}']).is_some_and(|end| {
                after.as_bytes().get(end) == Some(&b'}') && sequence(&after[..end])
            })
        })
}

/// Whether `inner`, the text between a `{` and its `}`, is a sequence
/// expression: two integers or two single characters, and an integer step.
pub(crate) fn sequence(inner: &str) -> bool {
    let number = |part: &str| {
        let digits = part.strip_prefix(['-', '+']).unwrap_or(part);
        !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
    };
    let single = |part: &str| part.chars().count() == 1;
    let parts: Vec<&str> = inner.split("..").collect();
    let (from, to, step) = match parts.as_slice() {
        [from, to] => (*from, *to, None),
        [from, to, step] => (*from, *to, Some(*step)),
        _ => return false,
    };
    step.is_none_or(number) && ((number(from) && number(to)) || (single(from) && single(to)))
}

/// `path` as seen from `dir`, where an earlier `cd` moved: a relative path
/// is joined to it, and is unknown when where it moved is.
pub(crate) fn within(dir: Option<&Arg>, path: &Arg, shell: Shell) -> Arg {
    let (Some(dir), Arg::Known(text)) = (dir, path) else {
        return path.clone();
    };
    // In PowerShell a rooted path with no drive (`\x`, `/x`) is the root of
    // the drive or share the folder before it is on, which after a `cd` to
    // another provider is that provider's, not the file system's.
    if shell == Shell::PowerShell && rooted(text) {
        return match root_of(dir) {
            Root::Plain => path.clone(),
            Root::Drive(drive) | Root::Share(drive) => Arg::Known(format!("{drive}{text}")),
            Root::Unknown => Arg::Unknown(text.clone()),
        };
    }
    // A relative path the file system provider names (`FileSystem::x`,
    // `Microsoft.PowerShell.Core\FileSystem::x`) is from the folder the line
    // is in, as a plain one is; after a `cd` to another provider, or to a
    // place only known when it runs, where it lands is only known then.
    if shell == Shell::PowerShell {
        if let Some((qualifier, rest)) = text.split_once("::") {
            let provider = qualifier.rsplit('\\').next().unwrap_or(qualifier);
            if provider.eq_ignore_ascii_case("filesystem") && !rest.is_empty() {
                let inner = Arg::Known(rest.to_string());
                let joined = within(Some(dir), &inner, shell);
                return if joined == inner {
                    path.clone()
                } else if file_system_folder(dir) {
                    joined
                } else {
                    Arg::Unknown(text.clone())
                };
            }
        }
    }
    // `~` is the home of the provider the folder is in, and only the file
    // system has one: elsewhere the `cd ~` fails and stays where it was, so
    // the place is only known when it runs.
    if shell == Shell::PowerShell && home(text) && !file_system_folder(dir) {
        return Arg::Unknown(text.clone());
    }
    let drive =
        text.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) && text[1..].starts_with(':');
    let absolute = text.starts_with(['/', '~'])
        || (shell != Shell::Posix && text.starts_with('\\'))
        || (shell != Shell::Posix && drive)
        || (shell == Shell::PowerShell
            && (text.contains("::") || qualifier(text, shell).is_some()));
    if absolute {
        // A path on a drive's own working directory (`C:x`) is not where a
        // `cd` on another drive, or this one, left it.
        if matches!(start(text, shell), Start::DriveRelative(..)) {
            return Arg::Unknown(text.clone());
        }
        return path.clone();
    }
    match dir {
        // After `cd C:` a path is on the drive's working directory (`C:x`),
        // not at the drive's root (`C:/x`).
        Arg::Known(dir) if shell != Shell::Posix && drive_of(dir).is_some() && dir.len() == 2 => {
            Arg::Known(format!("{dir}{text}"))
        }
        Arg::Known(dir) => Arg::Known(format!("{dir}/{text}")),
        _ => Arg::Unknown(text.clone()),
    }
}

/// Whether `text` is `~` or a path below it (`~\x`, `~/x`).
fn home(text: &str) -> bool {
    text.strip_prefix('~')
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['\\', '/']))
}

/// Whether the PowerShell folder `dir` is on the file system: a disk, or no
/// drive at all. A provider drive, a provider path, and a place only known
/// when it runs are not.
fn file_system_folder(dir: &Arg) -> bool {
    match root_of(dir) {
        Root::Plain | Root::Share(_) => true,
        Root::Drive(drive) => {
            let name = drive.trim_end_matches(':');
            is_letter(name) || name.eq_ignore_ascii_case("temp")
        }
        Root::Unknown => false,
    }
}

/// Whether `text` is a path rooted at the current drive, with no drive of its
/// own: `\x` or `/x`, but not a UNC path (`\\server\share`).
fn rooted(text: &str) -> bool {
    text.starts_with(['\\', '/']) && !text[1..].starts_with(['\\', '/'])
}

/// The drive a PowerShell folder is on, as its root is read.
enum Root {
    /// The file system's current drive: no earlier folder, or one that names
    /// no drive.
    Plain,
    /// A drive of its own: `HKCU:`, `Function:`, `C:`.
    Drive(String),
    /// A share of the file system, as its folder spells it:
    /// `\\server\share`, `\\?\UNC\server\share`.
    Share(String),
    /// Only known when it runs, or a provider path with no drive.
    Unknown,
}

/// The drive the folder `dir` is on.
fn root_of(dir: &Arg) -> Root {
    match dir {
        Arg::Known(dir) => root_of_text(dir),
        _ => Root::Unknown,
    }
}

fn root_of_text(dir: &str) -> Root {
    // `FileSystem::C:\x` is the file system's own path, and any other
    // provider's `Provider::path` has no drive to take the root of.
    if let Some((qualifier, rest)) = dir.split_once("::") {
        let provider = qualifier.rsplit('\\').next().unwrap_or(qualifier);
        return if provider.eq_ignore_ascii_case("filesystem") {
            root_of_text(rest)
        } else {
            Root::Unknown
        };
    }
    if let Some(root) = share_root(dir) {
        return root;
    }
    match qualifier(dir, Shell::PowerShell) {
        Some((name, _)) => Root::Drive(format!("{name}:")),
        None => Root::Plain,
    }
}

/// The root of a folder spelled from two separators: a share
/// (`\\server\share\x`, `\\?\UNC\server\share\x`) is its own root, a long
/// path to a drive (`\\?\C:\x`) that drive's, and anything else (a device,
/// a share with no name) has no root the guard can read. `None` for a folder
/// that does not start so.
fn share_root(dir: &str) -> Option<Root> {
    let separator = |c: char| matches!(c, '\\' | '/');
    let mut chars = dir.chars();
    if !(chars.next().is_some_and(separator) && chars.next().is_some_and(separator)) {
        return None;
    }
    let names: Vec<&str> = chars.as_str().split(separator).collect();
    // The first `count` names, each a plain name, as one root.
    let root = |count: usize| {
        let first = names.get(..count)?;
        first
            .iter()
            .all(|name| !matches!(*name, "" | "." | ".."))
            .then(|| format!("\\\\{}", first.join("\\")))
    };
    let share = match names.first().copied() {
        Some("?") => {
            let rest = milo_guards_core::spelling::verbatim(dir).unwrap_or_default();
            if let Some((letter, tail)) = rest.split_once(':') {
                if is_letter(letter) && (tail.is_empty() || tail.starts_with(separator)) {
                    return Some(Root::Drive(format!("{letter}:")));
                }
            }
            names
                .get(1)
                .filter(|kind| kind.eq_ignore_ascii_case("unc"))
                .and_then(|_| root(4))
        }
        Some(".") => None,
        _ => root(2),
    };
    Some(share.map_or(Root::Unknown, Root::Share))
}

/// What a listing of `text` hands on, as paths the resolver reads: a
/// pattern is handed on as written, so the resolver judges it as it would
/// judge a delete of it (`..` applied, then what it can match), and with
/// `recurses` also as what it finds at any depth below the folder it starts
/// in, since its last part then matches in every folder below
/// (`Get-ChildItem *.yaml -Recurse`); a filtered listing hands files inside
/// its folder; a folder listed whole (`.`, `~`) hands everything in it,
/// which is the folder itself and what it holds (see [`WHOLE`]), unless it
/// is an item handed on as itself (`Get-Item`, not `whole`).
pub(crate) fn listed(text: &str, filtered: bool, recurses: bool, whole: bool) -> Vec<String> {
    match (glob::has_wildcard(text), filtered) {
        (true, _) if recurses => vec![text.to_string(), found_below(text)],
        (false, true) => vec![found_in(text)],
        (false, false) if whole => vec![whole_of(text)],
        _ => vec![text.to_string()],
    }
}

/// The name an entry stands as that a search or a filtered listing finds
/// inside a folder (`find . -name '*.yaml'`, `Get-ChildItem -Filter`): which
/// one, the line does not show, so it may be any entry at any depth below
/// the folder. A name that is not a wildcard, a device or anything else a
/// path is read as, so the entry is judged as a plain file in the folder,
/// and then as what the folder holds. A path a line spells with it is read
/// the same way (`rm ./…`), which costs only a finding where the folder
/// holds a protected path.
pub(crate) const FOUND: &str = "\u{2026}";

/// The name that stands for a folder a search or a listing hands on whole
/// (`find . -type f`, `ls`, `Get-ChildItem -Recurse`): the folder itself,
/// judged as it is (a delete of it says so), and every entry below it,
/// which may be a protected path the folder holds. Read as [`FOUND`] is.
pub(crate) const WHOLE: &str = "\u{22ef}";

/// What a pattern whose last part matches in every folder below the one it
/// starts in finds (`Get-ChildItem *.yaml -Recurse`, `del /s *.yaml`): an
/// entry at any depth below that folder (see [`FOUND`]).
pub(crate) fn found_below(pattern: &str) -> String {
    let mut folder = pattern_folder(pattern);
    // A drive's root is its folder with the separator (`C:\*`).
    if folder.ends_with(':') {
        folder.push('\\');
    }
    found_in(&folder)
}

/// An entry a search finds inside `folder` (see [`FOUND`]).
pub(crate) fn found_in(folder: &str) -> String {
    format!("{folder}/{FOUND}")
}

/// `folder` handed on whole (see [`WHOLE`]).
pub(crate) fn whole_of(folder: &str) -> String {
    format!("{folder}/{WHOLE}")
}

/// The folder `text` stands for when it is exactly a folder handed on whole
/// (see [`WHOLE`]), not a path made from one: what a delete of it deletes.
pub(crate) fn whole_folder(text: &str) -> Option<&str> {
    let folder = text.strip_suffix(WHOLE)?.strip_suffix(['/', '\\'])?;
    Some(if folder.is_empty() { "/" } else { folder })
}

/// The folder a search or a listing found the entry `text` in, when `text`
/// is one, marked with `marker`, or is made from one (`-exec cp {} {}.bak`):
/// what comes before the first `marker` part.
fn marked_folder<'a>(text: &'a str, marker: &str) -> Option<&'a str> {
    let at = text.find(marker)?;
    let folder = text[..at].strip_suffix(['/', '\\'])?;
    Some(if folder.is_empty() { "/" } else { folder })
}

/// The parent folder a wildcard part can also pick, written as a path to
/// read: a part that starts with a dot and matches `..` (`.*`, `.?`) is
/// `..` in the shells whose patterns match it, so `cat .*/x` can read the
/// folder above. `None` when no part can.
pub(crate) fn climb(text: &str, shell: Shell) -> Option<String> {
    let flavour = flavour(shell);
    let mut start = 0;
    for part in text.split(flavour.separators()) {
        if part.starts_with('.')
            && glob::has_wildcard(part)
            && glob::matches(part, "..", flavour, true)
        {
            return Some(format!("{}..", &text[..start]));
        }
        start += part.len() + 1;
    }
    None
}

/// How the absolute path `text`, a folder the caller names, is spelled: the
/// Windows way when it starts with a drive or a backslash, else `flavour`.
fn spelled_flavour(text: &str, flavour: Flavour) -> Flavour {
    let windows = matches!(text.as_bytes(), [letter, b':', ..] if letter.is_ascii_alphabetic())
        || text.starts_with('\\');
    if windows {
        Flavour::Windows
    } else {
        flavour
    }
}

/// The last name of `text`, a path as `shell`'s system spells it: after the
/// last `/` (on Windows also `\`, and the drive of `C:name`), trailing
/// separators left off; `None` for a path that ends in `..` or names no
/// file (`/`, `C:`). The guard's own reading, the same on every host, where
/// `std::path` reads a path by the rules of the host it runs on.
pub(crate) fn last_name(text: &str, shell: Shell) -> Option<&str> {
    let separators = flavour(shell).separators();
    let mut text = text.trim_end_matches(separators);
    if shell != Shell::Posix {
        if let [letter, b':', ..] = text.as_bytes() {
            if letter.is_ascii_alphabetic() {
                text = &text[2..];
            }
        }
    }
    let name = text.rsplit(separators).next().unwrap_or(text);
    (!name.is_empty() && name != "..").then_some(name)
}

/// The extension of the last name of `text` (see [`last_name`]), as
/// `std::path::Path::extension` reads one: what follows its last dot, unless
/// that dot is its first character (`.bashrc` has none) or the name is `.`.
/// The same on every host for the shell given: `C:.py` is the name `.py` on
/// Windows, with no extension, and the name `C:.py` in a POSIX shell, whose
/// extension is `py`.
pub(crate) fn extension(text: &str, shell: Shell) -> Option<&str> {
    let name = last_name(text, shell)?;
    match name.rsplit_once('.') {
        Some(("", _)) | None => None,
        Some((_, extension)) => Some(extension),
    }
}

/// The folder a pattern starts in: what comes before its first wildcard,
/// up to the last separator before it (`.` when nothing does), or the text
/// itself when it holds none.
pub(crate) fn pattern_folder(text: &str) -> String {
    let Some(wild) = text.find(['*', '?', '[']) else {
        return text.to_string();
    };
    match text[..wild].rfind(['/', '\\']) {
        Some(0) => text[..1].to_string(),
        Some(at) => text[..at].to_string(),
        None => ".".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_last_name_is_read_by_the_rules_of_the_shell_given() {
        for (text, posix, windows) in [
            ("a/b.py", Some("b.py"), Some("b.py")),
            (r"a\b.py", Some(r"a\b.py"), Some("b.py")),
            ("C:.py", Some("C:.py"), Some(".py")),
            ("C:x.py", Some("C:x.py"), Some("x.py")),
            ("src/", Some("src"), Some("src")),
            (r"src\", Some(r"src\"), Some("src")),
            ("a/..", None, None),
            ("/", None, None),
            ("C:", Some("C:"), None),
        ] {
            assert_eq!(last_name(text, Shell::Posix), posix, "{text}");
            assert_eq!(last_name(text, Shell::PowerShell), windows, "{text}");
            assert_eq!(last_name(text, Shell::Cmd), windows, "{text}");
        }
    }

    #[test]
    fn an_extension_is_read_as_std_reads_one_whatever_the_host() {
        for (text, posix, windows) in [
            ("build.ts", Some("ts"), Some("ts")),
            ("a/b.tar.gz", Some("gz"), Some("gz")),
            (".bashrc", None, None),
            ("x/.bashrc", None, None),
            (".x.rb", Some("rb"), Some("rb")),
            ("foo.", Some(""), Some("")),
            (".", None, None),
            ("noext", None, None),
            ("C:.py", Some("py"), None),
            (r"a.d\b", Some(r"d\b"), None),
            (r"C:\x\s.PY", Some("PY"), Some("PY")),
        ] {
            assert_eq!(extension(text, Shell::Posix), posix, "{text}");
            assert_eq!(extension(text, Shell::PowerShell), windows, "{text}");
        }
    }
}
