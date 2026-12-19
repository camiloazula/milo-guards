//! The links the caller has resolved (`Paths::links`).
//!
//! What the tests hold:
//! - a path through a link is placed where it lands, and `..` after it climbs
//!   from there;
//! - a link to a link is followed again, up to the system's own limit;
//! - a pattern that can pick a link is read through it too.
//!
//! The cases are in `tests/cases/resolved_links.cases`. What the API itself
//! does is tested here.

use crate::common;
use crate::common::flags::DOTGLOB_OFF;

use std::path::PathBuf;

use milo_guards_core::{Flavour, Link, Paths, Place, Resolver, Spelling};

#[test]
fn a_path_through_a_link_is_placed_where_it_lands() {
    common::cases::check("resolved_links");
}

/// Every question a case file asks, so that each case is asked them all.
const QUESTIONS: [&str; 14] = [
    "place",
    "into",
    "place_hidden",
    "startup",
    "below",
    "picks",
    "holds",
    "named",
    "kernel",
    "git",
    "absolute",
    "opened",
    "reaches",
    "network",
];

/// Links no path goes through must not change any answer.
///
/// Such links are a link no path of the cases goes through, and on Windows a
/// drive mount none is spelled through. They turn the walk through links on.
/// Every question of every case of the other files must get the answer it gets
/// without them. So the walk lands where the spelling did.
#[test]
fn a_link_no_path_goes_through_changes_no_answer() {
    let mut wrong = Vec::new();
    let mut asked = 0_usize;
    for name in [
        "absolute",
        "drives",
        "holds_protected",
        "named_secrets",
        "opened",
        "picks",
        "reaches_secret",
        "sensitive",
        "startup",
    ] {
        for case in common::cases::load(name) {
            let mut linked = case.clone();
            let windows = linked.paths.home.to_string_lossy().contains(':');
            // A mount is named beside the link on Windows, but not for the
            // drive mounts' own cases, which name the mounts they mean.
            linked.paths = if windows && name != "drives" {
                linked
                    .paths
                    .with_links([Link::new(r"Q:\nowhere\link", r"Q:\elsewhere")])
                    .with_drive_mounts(["/nowhere-mounted"])
            } else {
                linked
                    .paths
                    .with_links([Link::new("/nowhere/link", "/elsewhere")])
            };
            for question in QUESTIONS {
                asked += 1;
                let (plain, through) = (
                    common::cases::answer(&case, question),
                    common::cases::answer(&linked, question),
                );
                if plain != through {
                    wrong.push(format!(
                        "{}: {question} is {plain} without the link, {through} with it",
                        case.origin
                    ));
                }
            }
        }
    }
    assert!(asked > 10_000, "only {asked} questions were asked");
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn links_mounts_and_a_windows_home_are_added_by_each_call() {
    let paths = common::cases::posix();
    assert!(paths.links.is_empty() && paths.drive_mounts.is_empty());
    assert!(paths.windows_home.is_none());
    let paths = paths
        .with_links([Link::new("/home/me/work/repo/a", "/data")])
        .with_links([Link::new("/home/me/work/repo/b", "y")])
        .with_drive_mounts(["/mnt"])
        .with_drive_mounts(["/"])
        .with_windows_home(r"C:\Users\one")
        .with_windows_home(r"C:\Users\me");
    assert_eq!(
        paths.links.as_slice(),
        [
            Link::new("/home/me/work/repo/a", "/data"),
            Link::new("/home/me/work/repo/b", "y"),
        ]
    );
    assert_eq!(
        paths.drive_mounts,
        [PathBuf::from("/mnt"), PathBuf::from("/")]
    );
    assert_eq!(paths.windows_home, Some(PathBuf::from(r"C:\Users\me")));
    let resolver = Resolver::new(&paths);
    let place = |path| resolver.place(Spelling::Plain(path), Flavour::Posix);
    assert_eq!(place("a/b"), Place::Outside);
    assert_eq!(place("/mnt/c/Users/me"), Place::Home { exact: true });
    assert_eq!(place("/c/Users/me"), Place::Home { exact: true });
    assert_eq!(place("/mnt/c/Users/one"), Place::Outside);
}

/// Checks that a link sends what a guard is handed back by its spelling.
///
/// The workspace a path is in is the folder the caller named, as the caller
/// spelled it.
#[test]
fn the_workspace_a_path_is_in_is_spelled_as_the_caller_spelled_it() {
    let paths = Paths::new("/mnt/c/Users/me/repo", "/home/me", ["/mnt/c/Users/me/repo"])
        .with_drive_mounts(["/mnt"])
        .with_links([Link::new("/mnt/c/Users/me/repo/lib", "vendor/lib")]);
    let resolver = Resolver::new(&paths);
    assert_eq!(
        resolver.workspace_of(Spelling::Plain("lib/x"), Flavour::Posix),
        Some(PathBuf::from("/mnt/c/Users/me/repo"))
    );
    // The key of a file is the same through a link, a mount and as Windows
    // spells it.
    let key = |path, flavour| resolver.key(Spelling::Plain(path), flavour);
    let through = key("lib/x", Flavour::Posix);
    assert!(through.is_some());
    assert_eq!(through, key("vendor/lib/x", Flavour::Posix));
    assert_eq!(
        through,
        key(r"C:\Users\me\repo\vendor\lib\x", Flavour::Windows)
    );
    // A workspace with a link in it is not clear: a plain name there may go
    // anywhere.
    assert!(!resolver.cwd_is_clear() && !resolver.cwd_is_clear_but_for_named());
    let unlinked = Resolver::new(&Paths::new(
        "/mnt/c/Users/me/repo",
        "/home/me",
        ["/mnt/c/Users/me/repo"],
    ));
    assert!(unlinked.cwd_is_clear());
    // The flavour is the machine's, whatever its home lands on.
    assert_eq!(resolver.flavour(), Flavour::Posix);
}

/// Checks that a workspace a link lands in, or above, is not clear.
///
/// A name there may be one the link lends, though no link is in the workspace.
/// An example is `~/.config` as a link to the `dotfiles/config` the workspace
/// is in.
#[test]
fn a_workspace_a_link_lands_around_is_not_clear() {
    let clear = |target: &str| {
        let paths = Paths::new(
            "/home/me/dotfiles/config",
            "/home/me",
            ["/home/me/dotfiles/config"],
        )
        .with_links([Link::new("/home/me/.config", target)]);
        let resolver = Resolver::new(&paths);
        resolver.cwd_is_clear() || resolver.cwd_is_clear_but_for_named()
    };
    // The link lands in the workspace, and above it, and beside it.
    assert!(!clear("/home/me/dotfiles/config"));
    assert!(!clear("/home/me/dotfiles/config/sub"));
    assert!(!clear("/home/me/dotfiles"));
    assert!(clear("/home/me/other"));
    // A link in the workspace is as much in the way, wherever it lands.
    let inside = Paths::new("/home/me/work/repo", "/home/me", ["/home/me/work/repo"])
        .with_links([Link::new("/home/me/work/repo/data", "/data/x")]);
    let resolver = Resolver::new(&inside);
    assert!(!resolver.cwd_is_clear() && !resolver.cwd_is_clear_but_for_named());
}

/// Checks that a path follows a link only when a named link lies ahead.
///
/// With none named it never does.
#[test]
fn a_path_goes_through_a_link_only_when_one_is_named_on_its_way() {
    let paths =
        common::cases::posix().with_links([Link::new("/home/me/work/repo/keys", "/home/me/.ssh")]);
    let resolver = Resolver::new(&paths);
    let through = |path| resolver.through_link(Spelling::Plain(path), Flavour::Posix);
    assert!(through("keys/id_rsa"));
    assert!(through("keys"));
    assert!(!through("src/main.rs"));
    assert!(!through("/home/me/.ssh/id_rsa"));
    let plain = common::cases::posix();
    let resolver = Resolver::new(&plain);
    assert!(!resolver.through_link(Spelling::Plain("keys/id_rsa"), Flavour::Posix));
}

/// Checks that a link named with a wildcard or a brace is matched as spelled.
///
/// A word that spells such a link is the one path through it, not a pattern.
/// Any other link does not do this.
#[test]
fn a_link_named_with_a_wildcard_makes_wild_links() {
    let wild = |name: &str| {
        let paths = common::cases::posix().with_links([Link::new(
            format!("/home/me/work/repo/{name}"),
            "/home/me/.ssh",
        )]);
        Resolver::new(&paths).wild_links()
    };
    assert!(wild("[x]"));
    assert!(wild("a{b,c}"));
    assert!(wild("k*"));
    assert!(!wild("keys"));
    assert!(!Resolver::new(&common::cases::posix()).wild_links());
}

/// Checks that a link that climbs (`up` to `..`) leads to a startup file.
///
/// The pattern `.vscode/tasks.json` reads it as the one place there is, inside.
#[test]
fn a_path_through_a_link_that_climbs_is_one_place_in_the_workspace() {
    let paths = common::cases::posix().with_links([Link::new("/home/me/work/repo/up", "..")]);
    let resolver = Resolver::new(&paths);
    assert_eq!(
        resolver.places(
            Spelling::Plain(".vscode/tasks.json"),
            Flavour::Posix,
            DOTGLOB_OFF
        ),
        [Place::Inside]
    );
}
