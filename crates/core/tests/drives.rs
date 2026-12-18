//! How a machine spells another system's drives (`Paths::drive_mounts`).
//!
//! The spellings are WSL's `/mnt/c`, Git Bash's `/c` and Cygwin's
//! `/cygdrive/c`. Once the caller names the mount, each is placed where the
//! drive's path lands. The tests also cover the Windows home a WSL caller names
//! (`Paths::windows_home`). The cases are in `tests/cases/drives.cases`.

use crate::common;
use crate::common::flags::{DOTGLOB_OFF, DOTGLOB_ON};

#[test]
fn a_mounted_drive_is_placed_where_the_drive_lands() {
    common::cases::check("drives");
}

/// What acts on a name reads a mount's folder a pattern picks as `place` does.
///
/// A wildcard picks a folder whose name starts with a dot only with `dotglob`.
#[test]
fn a_pattern_picks_a_mounts_hidden_folder_for_a_name_only_with_dotglob() {
    use milo_guards_core::{Flavour, Paths, Place, Resolver, Sensitivity, Spelling, TopKind};

    let paths = Paths::new("/home/me/work/repo", "/home/me", ["/home/me/work/repo"])
        .with_drive_mounts(["/mnt/.drives"]);
    let resolver = Resolver::new(&paths);
    let name = |hidden| {
        resolver.place_name(
            Spelling::Plain("/mnt/*/c/Users/me/.ssh/id_rsa"),
            Flavour::Posix,
            hidden,
        )
    };
    assert_eq!(name(DOTGLOB_OFF), Place::Top(TopKind::TopLevel));
    assert_eq!(
        name(DOTGLOB_ON),
        Place::Sensitive("your SSH keys".into(), Sensitivity::Secret)
    );
}
