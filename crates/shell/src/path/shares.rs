//! Drives, device prefixes and network shares in a Windows path.

use std::path::Path;

use milo_guards_core::Paths;

use crate::arg::Arg;
use crate::Shell;

/// Returns the drive letter a path starts with (`C` for `C:\Users\me`).
pub(crate) fn drive_of(dir: &str) -> Option<char> {
    let mut chars = dir.chars();
    let letter = chars.next().filter(char::is_ascii_alphabetic)?;
    (chars.next() == Some(':')).then(|| letter.to_ascii_uppercase())
}

/// Whether the caller names links, and how.
///
/// Only then may a path be lost on its way. A word that spells a link's
/// name is also read as that name only when the name has a wildcard or a
/// brace in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Linked {
    None,
    Named,
    Wild,
}

/// Whether `text` starts with a drive and a separator (`C:/x`, `C:\x`).
///
/// It also does when the drive comes behind the prefix of a device or long
/// path (`//./C:/x`, `//?/C:/x`). Windows opens such a path as the drive's
/// own.
pub(super) fn starts_with_drive(text: &str) -> bool {
    let plain = |text: &str| drive_of(text).is_some() && text[2..].starts_with(['/', '\\']);
    let rest = ["//./", "//?/", "\\\\.\\", "\\\\?\\"]
        .iter()
        .find_map(|prefix| text.strip_prefix(prefix));
    plain(text) || rest.is_some_and(plain)
}

/// Whether `text` starts with the prefix of the device namespace or of a long
/// path.
///
/// The prefixes are `//./`, `//?/`, `\\.\` and `\\?\`, with either kind of
/// separator. Such a path is a disk (`//./PhysicalDrive0`), a volume, a
/// drive (`//./C:`) or a share, which Windows opens as it is.
pub(super) fn starts_with_device_prefix(text: &str) -> bool {
    let mut chars = text.chars();
    let separator = |c: Option<char>| matches!(c, Some('/' | '\\'));
    separator(chars.next())
        && separator(chars.next())
        && matches!(chars.next(), Some('.' | '?'))
        && separator(chars.next())
}

/// The parts of a path spelled from a share of a server.
pub(super) struct ShareParts<'a> {
    pub(super) host: &'a str,
    pub(super) share: &'a str,
    pub(super) path: &'a str,
}

/// Returns the server, share and path of `text`, spelled from a share of a server.
///
/// Examples are `//host/C$/x` and `\\host\ADMIN$\x`, as a Windows program is
/// handed them. A long or device path to a share (`\\?\UNC\host\C$\x`) names
/// the host after its prefix.
pub(super) fn share_parts(text: &str) -> Option<ShareParts<'_>> {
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
    Some(ShareParts { host, share, path })
}

/// What an administrative share is: a disk (`C$`), or the Windows folder
/// (`ADMIN$`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Admin {
    Disk(char),
    Windows,
}

/// Returns what `share` is when it is an administrative one, in any case.
pub(super) fn admin_share(share: &str) -> Option<Admin> {
    if share.eq_ignore_ascii_case("admin$") {
        return Some(Admin::Windows);
    }
    let mut chars = share.chars();
    let letter = chars.next().filter(char::is_ascii_alphabetic)?;
    (chars.next() == Some('$') && chars.next().is_none())
        .then(|| Admin::Disk(letter.to_ascii_uppercase()))
}

/// Whether `text` is spelled from an administrative share of a server.
///
/// The shares are `C$` and `ADMIN$`, as in `//host/C$/x` and
/// `\\host\ADMIN$\x`. A Windows program is handed it as it is and opens it as
/// the share. So it is read as cmd reads it.
pub(super) fn starts_with_admin_share(text: &str) -> bool {
    share_parts(text)
        .is_some_and(|parts| !parts.host.is_empty() && admin_share(parts.share).is_some())
}

/// Whether `text` is spelled from a server's administrative share, with a path.
///
/// The path after the share is written out (see [`share_on_unknown_server`]).
pub(crate) fn on_admin_share(text: &str) -> bool {
    share_parts(text).is_some_and(|ShareParts { host, share, path }| {
        !host.is_empty() && admin_share(share).is_some() && !path.contains(['$', '%', '`'])
    })
}

/// Returns the path on the disk that `arg`, spelled from an administrative share,
/// names.
///
/// The share is of a dynamic server (`\\%COMPUTERNAME%\C$\x`,
/// `\\$env:COMPUTERNAME\C$\x`, `//$HOSTNAME/C$/x`). The machine's own name is
/// not known to the guard. So such a share may be this machine's disk, and the
/// path after it is that drive's path. An `ADMIN$` share is the Windows folder
/// on `C:`. The answer is `None` for any other word. It is `None` too when the
/// path after the share is dynamic too.
pub(crate) fn share_on_unknown_server(arg: &Arg, shell: Shell) -> Option<Arg> {
    let (Arg::Unknown(text) | Arg::Template { text, .. }) = arg else {
        return None;
    };
    // A word in double quotes is the text inside them.
    let text = text
        .strip_prefix('"')
        .and_then(|text| text.strip_suffix('"'))
        .unwrap_or(text);
    let ShareParts { host, share, path } = share_parts(text)?;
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
    // In a word of PowerShell or cmd, the path after the share may be dynamic
    // too. Then it is that drive's dynamic path: `\\%X%\C$\%Y%\.ssh\id_rsa` is
    // `C:\%Y%\.ssh\id_rsa`. It is read as a name below a dynamic folder is.
    if path.contains(['$', '%', '`']) {
        return (shell != Shell::Posix).then_some(Arg::Unknown(drive));
    }
    Some(Arg::Known(drive))
}

/// Returns the drive letter one of the caller's directories is on.
///
/// It is read through a long path's prefix as core reads it: `C` for
/// `\\?\C:\Users\me` and `//?/C:/Users/me`.
pub(crate) fn directory_drive(dir: &str) -> Option<char> {
    drive_of(milo_guards_core::spelling::verbatim(dir).unwrap_or(dir))
}

/// Whether the caller names a Windows-only root as a mount of the drives.
///
/// The roots are those of Git Bash or MSYS2 (`/`) and Cygwin's `/cygdrive`.
/// Such a root only exists on Windows. A mount is the folder core reads it as
/// ([`Paths::drive_mount_folders`]). So `/./` and `//` are `/`, and
/// `//cygdrive` and `/cygdrive/.` are `/cygdrive`.
pub(crate) fn mounts_windows(paths: &Paths) -> bool {
    paths
        .drive_mount_folders()
        .any(|folder| folder == Path::new("/") || folder == Path::new("/cygdrive"))
}
