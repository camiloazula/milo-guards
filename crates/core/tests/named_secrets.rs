//! The secrets a caller names (`Paths::secrets`).
//!
//! The function `place` answers each as a key, in the caller's words, before
//! the workspace it sits in. A pattern, or a folder read whole, reaches it as
//! it does a key. Where `place` answers a protected path, `named_secret` gives
//! it.
//!
//! The cases are in `tests/cases/named_secrets.cases`. What the API itself does
//! is tested here.

use crate::common;
use crate::common::flags::{DOTGLOB_OFF, DOTGLOB_ON, SHALLOW};

use milo_guards_core::{Flavour, Paths, Place, Resolver, Secret, Sensitivity, Spelling};

#[test]
fn a_named_secret_is_read_as_a_key() {
    common::cases::check("named_secrets");
}

#[test]
fn secrets_are_added_by_each_call() {
    let paths = common::cases::posix();
    assert!(paths.secrets.is_empty());
    let paths = paths
        .with_secrets([Secret::file("/home/me/work/repo/.env", "one")])
        .with_secrets([Secret::folder("/home/me/.vault", "two")]);
    assert_eq!(
        paths.secrets,
        [
            Secret::file("/home/me/work/repo/.env", "one"),
            Secret::folder("/home/me/.vault", "two"),
        ]
    );
    let resolver = Resolver::new(&paths);
    let place = |path| resolver.place(Spelling::Plain(path), Flavour::Posix);
    assert_eq!(
        place(".env"),
        Place::Sensitive("one".into(), Sensitivity::Secret)
    );
    assert_eq!(
        place("/home/me/.vault/x"),
        Place::Sensitive("two".into(), Sensitivity::Secret)
    );
}

/// Checks that a named secret changes the answer only where a path can reach
/// it.
///
/// Every question about a path that cannot reach it gets the answer it gets
/// with no secret named.
#[test]
fn a_named_secret_changes_only_what_can_reach_it() {
    let plain = Resolver::new(&common::cases::posix());
    let named = Resolver::new(&common::cases::posix().with_secrets([
        Secret::file("/home/me/work/repo/.env", "the project's environment file"),
        Secret::folder("/home/me/.vault", "your password vault"),
    ]));
    let flavour = Flavour::Posix;
    for path in [
        "src/main.rs",
        "*.rs",
        "src/*",
        ".envrc",
        ".env.example",
        "/home/me/.ssh/id_rsa",
        "/home/me/.s*/id_rsa",
        "/tmp/x",
        "/etc/shadow",
        "/home/me/.vaultx/x",
        "..",
    ] {
        let spelled = Spelling::Plain(path);
        assert_eq!(
            plain.place(spelled, flavour),
            named.place(spelled, flavour),
            "{path}"
        );
        assert_eq!(
            plain.place_into(spelled, flavour, DOTGLOB_ON),
            named.place_into(spelled, flavour, DOTGLOB_ON),
            "{path}"
        );
        assert_eq!(
            plain.picks_secret(spelled, flavour, DOTGLOB_ON),
            named.picks_secret(spelled, flavour, DOTGLOB_ON),
            "{path}"
        );
        assert_eq!(
            plain.reaches_secret(spelled, flavour, DOTGLOB_OFF, SHALLOW),
            named.reaches_secret(spelled, flavour, DOTGLOB_OFF, SHALLOW),
            "{path}"
        );
        assert_eq!(named.named_secret(spelled, flavour), None, "{path}");
    }
    // A path that can reach one does change.
    for path in [".env", ".e*", "/home/me/.vault/x", "/home/me/.va*t/x"] {
        let spelled = Spelling::Plain(path);
        assert_ne!(
            plain.reaches_secret(spelled, flavour, DOTGLOB_OFF, SHALLOW),
            named.reaches_secret(spelled, flavour, DOTGLOB_OFF, SHALLOW),
            "{path}"
        );
    }
}

/// Returns the named secrets of a project: a file, a folder and a hidden file.
fn repo_secrets() -> Paths {
    common::cases::posix().with_secrets([
        Secret::file("/home/me/work/repo/deploy/token.json", "the deploy token"),
        Secret::folder("/home/me/work/repo/keys", "the project's keys"),
        Secret::file("/home/me/work/repo/.env", "the project's environment file"),
    ])
}

/// Checks that a relative name may be a named secret after an unfollowed `cd`.
///
/// The guard cannot follow the `cd`.
///
/// It may be one wherever the folder is.
///
/// Such a name spells its last names, or is a pattern that can pick them, or is
/// a name below a named folder.
#[test]
fn a_name_from_an_unknown_folder_is_matched_by_the_named_paths_last_names() {
    let paths = repo_secrets();
    let resolver = Resolver::new(&paths);
    let named =
        |rest, hidden| resolver.named_secret_in_unknown_folder(rest, Flavour::Posix, hidden);
    assert_eq!(
        named("token.json", DOTGLOB_OFF),
        Some("the deploy token".into())
    );
    assert_eq!(
        named("deploy/token.json", DOTGLOB_OFF),
        Some("the deploy token".into())
    );
    assert_eq!(
        named("./deploy/TOKEN.json", DOTGLOB_OFF),
        Some("the deploy token".into())
    );
    assert_eq!(
        named("deploy/tok*", DOTGLOB_OFF),
        Some("the deploy token".into())
    );
    assert_eq!(
        named("keys", DOTGLOB_OFF),
        Some("the project's keys".into())
    );
    assert_eq!(
        named("keys/signing.pem", DOTGLOB_OFF),
        Some("the project's keys".into())
    );
    assert_eq!(
        named("keys/*", DOTGLOB_OFF),
        Some("the project's keys".into())
    );
    assert_eq!(
        named(".env", DOTGLOB_OFF),
        Some("the project's environment file".into())
    );
    assert_eq!(
        named(".e*", DOTGLOB_OFF),
        Some("the project's environment file".into())
    );
    // A name is matched by the folds that make it the named one as a name
    // spelled out is: the long s (`ſ`) for `s`, the Kelvin sign for `k`.
    assert_eq!(
        named("deploy/to\u{212a}en.json", DOTGLOB_OFF),
        Some("the deploy token".into())
    );
    assert_eq!(
        named("\u{212a}eys/signing.pem", DOTGLOB_OFF),
        Some("the project's keys".into())
    );
    assert_eq!(
        named("key\u{17f}/signing.pem", DOTGLOB_OFF),
        Some("the project's keys".into())
    );
    assert_eq!(named(".en\u{17f}", DOTGLOB_OFF), None);
    // A pattern of nothing but wildcards may be any of them.
    assert_eq!(named("*", DOTGLOB_OFF), Some("the deploy token".into()));
    assert_eq!(named("*.pem", DOTGLOB_OFF), None);
}

#[test]
fn a_name_from_an_unknown_folder_is_not_matched_by_what_does_not_spell_a_last_name() {
    let paths = repo_secrets();
    let resolver = Resolver::new(&paths);
    let named =
        |rest, hidden| resolver.named_secret_in_unknown_folder(rest, Flavour::Posix, hidden);
    // Names that are not a named secret after such a `cd`, and how `..` moves.
    //
    // These are not: a name that does not spell a named path's own last name, a
    // file with something below it, and a path with a root or a `~`. A `..` is
    // applied, and one above the first name climbs to another such folder.
    assert_eq!(named("signing.pem", DOTGLOB_OFF), None);
    assert_eq!(named("token.json/x", DOTGLOB_OFF), None);
    assert_eq!(named("other/token.json", DOTGLOB_OFF), None);
    assert_eq!(named("/home/me/work/repo/.env", DOTGLOB_OFF), None);
    assert_eq!(named("~/.env", DOTGLOB_OFF), None);
    assert_eq!(
        named("../.env", DOTGLOB_OFF),
        Some("the project's environment file".into())
    );
    assert_eq!(
        named("src/../.env", DOTGLOB_OFF),
        Some("the project's environment file".into())
    );
    assert_eq!(named("..", DOTGLOB_OFF), None);
    assert_eq!(named("", DOTGLOB_OFF), None);
    // A wildcard picks a leading dot only where the shell says so.
    assert_eq!(named("*env", DOTGLOB_OFF), None);
    assert_eq!(
        named("*env", DOTGLOB_ON),
        Some("the project's environment file".into())
    );
}

#[test]
fn a_name_from_an_unknown_folder_is_read_as_a_home_a_drive_or_a_spelled_wildcard() {
    // A `~` is the home directory, not a folder of that name.
    let tilde = common::cases::posix()
        .with_secrets([Secret::file("/home/me/work/repo/~/.env", "the tilde file")]);
    let resolver = Resolver::new(&tilde);
    assert_eq!(
        resolver.named_secret_in_unknown_folder("~/.env", Flavour::Posix, DOTGLOB_OFF),
        None
    );
    // A drive is only one on Windows: on a POSIX host `c:x` is a file name.
    let colon = common::cases::posix()
        .with_secrets([Secret::file("/home/me/work/repo/c:x", "the colon file")]);
    let resolver = Resolver::new(&colon);
    assert_eq!(
        resolver.named_secret_in_unknown_folder("c:x", Flavour::Posix, DOTGLOB_OFF),
        Some("the colon file".into())
    );
    // A name with a wildcard character in it is spelled out, and only that.
    let starred = common::cases::posix().with_secrets([Secret::file(
        "/home/me/work/repo/keys[1].json",
        "the starred file",
    )]);
    let resolver = Resolver::new(&starred);
    let named = |rest| resolver.named_secret_in_unknown_folder(rest, Flavour::Posix, DOTGLOB_OFF);
    assert_eq!(named("keys[1].json"), Some("the starred file".into()));
    assert_eq!(named("other.json"), None);
    // With none named, none.
    let plain = Resolver::new(&common::cases::posix());
    assert_eq!(
        plain.named_secret_in_unknown_folder(".env", Flavour::Posix, DOTGLOB_OFF),
        None
    );
    // On Windows names compare without case, the dots and spaces a name
    // ends in are dropped, and either separator is one.
    let windows = common::cases::windows().with_secrets([
        Secret::file(
            r"C:\Users\me\dev\repo\deploy\token.json",
            "the deploy token",
        ),
        Secret::file(r"C:\Users\me\dev\repo\.env", "the environment file"),
    ]);
    let resolver = Resolver::new(&windows);
    let named = |rest| resolver.named_secret_in_unknown_folder(rest, Flavour::Windows, DOTGLOB_OFF);
    assert_eq!(
        named(r"DEPLOY\token.json."),
        Some("the deploy token".into())
    );
    assert_eq!(named("deploy/token.json"), Some("the deploy token".into()));
    assert_eq!(named(r"C:\x\token.json"), None);
    // The last part loses every dot and space, one before it a dot only.
    assert_eq!(
        named(r"deploy\token.json.. ."),
        Some("the deploy token".into())
    );
    assert_eq!(named(r"deploy..\token.json"), None);
    assert_eq!(
        named(r"deploy.\token.json"),
        Some("the deploy token".into())
    );
    // A wildcard always picks a leading dot.
    assert_eq!(named("*env"), Some("the environment file".into()));
}

/// Checks that a plain name may be the named secret its workspace holds.
///
/// So the working directory is not clear. A secret outside the workspace leaves
/// it clear.
#[test]
fn a_workspace_holding_a_named_secret_is_not_clear() {
    let held = |secret: Secret| {
        Resolver::new(&Paths::with_secrets(common::cases::posix(), [secret])).cwd_is_clear()
    };
    assert!(!held(Secret::file("/home/me/work/repo/.env", "x")));
    assert!(!held(Secret::folder("/home/me/work/repo/sub/keys", "x")));
    assert!(!held(Secret::folder("/home/me/work", "x")));
    assert!(held(Secret::folder("/home/me/.vault", "x")));
    assert!(held(Secret::file("/home/me/work/other/.env", "x")));
    // Core's own keys are told apart from the named ones.
    //
    // With only a named secret in the workspace, the working directory is clear
    // but for it. With a key of core's own, it is not, named or not.
    let named = Paths::with_secrets(
        common::cases::posix(),
        [Secret::file("/home/me/work/repo/.env", "x")],
    );
    assert!(!Resolver::new(&named).cwd_is_clear());
    assert!(Resolver::new(&named).cwd_is_clear_but_for_named());
    let clear = common::cases::posix();
    assert!(Resolver::new(&clear).cwd_is_clear());
    assert!(Resolver::new(&clear).cwd_is_clear_but_for_named());
    let home = Paths::new("/home/me", "/home/me", ["/home/me"]);
    assert!(!Resolver::new(&home).cwd_is_clear());
    assert!(!Resolver::new(&home).cwd_is_clear_but_for_named());
}
