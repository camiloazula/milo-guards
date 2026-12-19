//! The other sets of directories a guard judges on, and when two `Links` are
//! equal.
//!
//! The sets are:
//! - `as_spelled`: no link, no drive mount, no Windows home;
//! - `mounts_alone`: the links dropped, the mounts kept;
//! - `also_judged_on`: those that are named.
//!
//! Two `Links` are equal when they name the same links.

use milo_guards_core::{Link, Links, Paths, Protected, Secret};

fn plain() -> Paths {
    Paths::new("/home/me/repo", "/home/me", ["/home/me/repo"])
        .with_protected([Protected::file(
            "/home/me/repo/settings.json",
            "your settings",
        )])
        .with_secrets([Secret::file("/home/me/repo/.env", "your secrets")])
}

fn link() -> Link {
    Link::new("/home/me/repo/keys", "/home/me/.ssh")
}

/// Returns what a set of directories names, to tell two apart.
fn named(paths: &Paths) -> (usize, usize, bool) {
    (
        paths.links.len(),
        paths.drive_mounts.len(),
        paths.windows_home.is_some(),
    )
}

fn same_base(paths: &Paths) {
    let base = plain();
    assert_eq!(paths.cwd, base.cwd);
    assert_eq!(paths.home, base.home);
    assert_eq!(paths.workspaces, base.workspaces);
    assert_eq!(paths.protected.len(), 1);
    assert_eq!(paths.secrets.len(), 1);
}

#[test]
fn plain_directories_have_no_other_set() {
    let paths = plain();
    assert!(paths.as_spelled().is_none());
    assert!(paths.mounts_alone().is_none());
    assert!(paths.also_judged_on().is_empty());
}

#[test]
fn each_of_a_link_a_mount_and_a_windows_home_gives_the_spelled_set() {
    let linked = plain().with_links([link()]);
    let mounted = plain().with_drive_mounts(["/mnt"]);
    let homed = plain().with_windows_home("C:\\Users\\me");
    for paths in [linked, mounted, homed] {
        let spelled = paths.as_spelled();
        assert!(spelled.is_some());
        let spelled = spelled.unwrap_or_else(plain);
        assert_eq!(named(&spelled), (0, 0, false));
        same_base(&spelled);
    }
}

#[test]
fn links_alone_have_the_spelled_set_and_no_mounts_alone_set() {
    let paths = plain().with_links([link()]);
    assert!(paths.mounts_alone().is_none());
    assert_eq!(paths.also_judged_on().len(), 1);
}

#[test]
fn mounts_alone_are_no_set_of_their_own() {
    for paths in [
        plain().with_drive_mounts(["/mnt"]),
        plain().with_windows_home("C:\\Users\\me"),
        plain()
            .with_drive_mounts(["/mnt"])
            .with_windows_home("C:\\Users\\me"),
    ] {
        assert!(paths.mounts_alone().is_none());
        assert_eq!(paths.also_judged_on().len(), 1);
    }
}

#[test]
fn links_and_a_mount_or_a_windows_home_give_the_mounts_alone_set() {
    let mounted = plain().with_links([link()]).with_drive_mounts(["/mnt"]);
    let homed = plain()
        .with_links([link()])
        .with_windows_home("C:\\Users\\me");
    for (paths, mounts, home) in [(mounted, 1, false), (homed, 0, true)] {
        let alone = paths.mounts_alone();
        assert!(alone.is_some());
        let alone = alone.unwrap_or_else(plain);
        assert_eq!(named(&alone), (0, mounts, home));
        same_base(&alone);
        let sets = paths.also_judged_on();
        assert_eq!(sets.len(), 2);
        assert_eq!(named(&sets[0]), (0, 0, false));
        assert_eq!(named(&sets[1]), (0, mounts, home));
    }
}

#[test]
fn links_are_equal_when_they_name_the_same_links() {
    let one = plain().with_links([link()]).links;
    let again = plain().with_links([link()]).links;
    let other = plain()
        .with_links([Link::new("/home/me/repo/keys", "/home/me/.aws")])
        .links;
    assert_eq!(one, again);
    assert_ne!(one, other);
    assert_ne!(one, Links::default());
    assert_eq!(Links::default(), Links::default());
}
