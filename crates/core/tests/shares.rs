//! Shares: the caller's own, administrative ones, and those a link takes a path
//! to.
//!
//! The tests cover:
//! - a share of the caller's own (`Resolver::on_foreign_disk_share`);
//! - an administrative share (`\\host\C$`), read as the disk it may be;
//! - a path a link the caller named takes to a share
//!   (`Resolver::lands_on_share`).
//!
//! An administrative share is read as a disk unless something the caller names
//! is on it. That is its working directory, home directory, a workspace folder,
//! a protected path or a secret. Any one of them alone is enough.

use milo_guards_core::{Flavour, Link, Paths, Protected, Resolver, Secret, Spelling};

const SHARE: &str = r"\\box\C$\work";

fn foreign(paths: &Paths, path: &str) -> bool {
    Resolver::new(paths).on_foreign_disk_share(Spelling::Plain(path), Flavour::Windows)
}

fn base() -> Paths {
    Paths::new(
        r"C:\Users\me\dev\repo",
        r"C:\Users\me",
        [r"C:\Users\me\dev\repo"],
    )
}

#[test]
fn a_share_is_the_callers_when_any_one_of_its_own_places_is_on_it() {
    let nothing = base();
    assert!(foreign(&nothing, SHARE));
    assert!(foreign(&nothing, r"\\BOX\c$\x"));
    // Another share, another host, and a path that is no share, are as they
    // were.
    assert!(foreign(&nothing, r"\\other\C$\work"));
    assert!(!foreign(&nothing, r"C:\work"));
    assert!(!foreign(&nothing, r"\\box\data\work"));

    let none: [&str; 0] = [];
    let cwd = Paths::new(SHARE, r"C:\Users\me", none);
    let home = Paths::new(r"C:\Users\me\dev\repo", SHARE, none);
    // A home directory that is a link to the share lands on it.
    let landed =
        Paths::new(r"C:\x", r"C:\Users\me", none).with_links([Link::new(r"C:\Users\me", SHARE)]);
    let workspace = Paths::new(r"C:\Users\me\dev\repo", r"C:\Users\me", [SHARE]);
    // A workspace folder that is a link to the share lands on it, and one on
    // the share that is a link elsewhere is on it as spelled.
    let landed_workspace =
        Paths::new(r"C:\x", r"C:\Users\me", [r"C:\w"]).with_links([Link::new(r"C:\w", SHARE)]);
    let spelled_workspace = Paths::new(r"C:\x", r"C:\Users\me", [SHARE])
        .with_links([Link::new(SHARE, r"C:\elsewhere")]);
    let protected = base().with_protected([Protected::folder(SHARE, "the agent's settings")]);
    let secret = base().with_secrets([Secret::file(r"\\box\C$\work\.env", "the environment file")]);
    for (name, paths) in [
        ("cwd", cwd),
        ("home", home),
        ("home landed", landed),
        ("workspace", workspace),
        ("workspace landed", landed_workspace),
        ("workspace spelled", spelled_workspace),
        ("protected", protected),
        ("secret", secret),
    ] {
        assert!(!foreign(&paths, SHARE), "{name}");
        assert!(!foreign(&paths, r"\\BOX\c$\x"), "{name}");
        assert!(foreign(&paths, r"\\other\C$\work"), "{name}");
    }
}

fn lands(paths: &Paths, path: &str) -> bool {
    Resolver::new(paths).lands_on_share(Spelling::Plain(path), Flavour::Windows)
}

#[test]
fn a_link_takes_a_path_to_a_share_where_its_spelling_does_not_say_so() {
    let paths = base().with_links([
        Link::new(r"C:\Users\me\dev\repo\j", r"\\server\share\x"),
        Link::new(r"C:\Users\me\dev\repo\keys", r"C:\Users\me\.ssh"),
        Link::new(r"C:\Users\me\dev\repo\nul", r"\\server\share\x"),
    ]);
    assert!(lands(&paths, r"j\y"));
    assert!(lands(&paths, "j"));
    assert!(!lands(&paths, r"keys\id_rsa"));
    assert!(!lands(&paths, r"src\main.rs"));
    // A spelling that says it is a share, a device, and a path that is only
    // known when it runs, are not what a link takes.
    assert!(!lands(&paths, r"\\server\share\x"));
    assert!(!lands(&paths, "nul"));
    assert!(!lands(&paths, r"j\y:a:b"));
    assert!(!lands(&paths, r"D:j"));
    // With no link named, none.
    assert!(!lands(&base(), r"j\y"));
}
