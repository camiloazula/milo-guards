//! Protected paths, folders holding them, and patterns picking them, and where
//! they land.

use super::*;
use crate::resolve::matching::pattern_matches;
use crate::spelling::glob;
use crate::{testing, Paths, Place, Protected, ProtectedKind, TopKind};

const SETTINGS: &str = "the agent's settings";

/// Returns `paths` with protected folders.
fn gated(paths: Paths, protected: &[&str]) -> Paths {
    kinds(paths, &[], protected)
}

/// Returns `paths` with protected files and folders.
fn kinds(paths: Paths, files: &[&str], folders: &[&str]) -> Paths {
    paths.with_protected(
        files
            .iter()
            .map(|path| Protected::file(*path, SETTINGS))
            .chain(
                folders
                    .iter()
                    .map(|path| Protected::folder(*path, SETTINGS)),
            ),
    )
}

#[test]
fn a_protected_path_and_everything_under_it_is_protected() {
    let paths = gated(testing::posix(), &["/home/me/.agent"]);
    let protected = Place::Protected(SETTINGS.into());
    for (path, place) in [
        ("/home/me/.agent", protected.clone()),
        ("/home/me/.agent/config.yaml", protected.clone()),
        ("/home/me/.agent/a/../rules", protected.clone()),
        ("/home/me/.agent/*", protected.clone()),
        ("/home/me/.agent/*.yaml", protected.clone()),
        ("/home/me/.agent/", protected.clone()),
        ("/home/me/.agent/.", protected.clone()),
        ("/home/me/x/../.agent", protected.clone()),
        // Names compare without case on every host.
        ("/home/me/.AGENT", protected.clone()),
        ("/home/me/.Agent/Rules", protected.clone()),
        // The home directory is a home directory, and keeps its words.
        ("/home/me", Place::Home { exact: true }),
        ("/home", Place::Home { exact: false }),
        // A sibling is not it.
        ("/home/me/.agents", Place::Outside),
        ("/home/me/other", Place::Outside),
    ] {
        assert_eq!(at(&paths, path, POSIX), place, "{path}");
    }
    let resolver = Resolver::new(&paths);
    assert_eq!(
        resolver.place(Spelling::Home(".agent/config.yaml"), POSIX),
        protected
    );
    assert!(!protected.harmless());
    assert_eq!(protected.words(), SETTINGS);
}

#[test]
fn a_protected_path_wins_over_the_workspace_and_a_temporary_folder() {
    let paths = gated(
        testing::posix(),
        &["/home/me/work/repo/.agent", "/tmp/state"],
    );
    let protected = Place::Protected(SETTINGS.into());
    for (path, place) in [
        (".agent", protected.clone()),
        (".agent/rules", protected.clone()),
        (".AGENT/rules", protected.clone()),
        ("/home/me/work/repo/.agent/rules", protected.clone()),
        ("src/main.rs", Place::Inside),
        (".agentrc", Place::Inside),
        ("/tmp/state/x", protected.clone()),
        ("/tmp/other", Place::Temp { exact: false }),
    ] {
        assert_eq!(at(&paths, path, POSIX), place, "{path}");
    }
    // A workspace that is itself protected is protected throughout, and
    // is still the workspace as a whole.
    let whole = gated(testing::posix(), &["/home/me/work/repo"]);
    assert_eq!(at(&whole, "src/x", POSIX), protected);
    assert_eq!(at(&whole, ".", POSIX), protected);
    assert_eq!(at(&whole, "/home/me", POSIX), Place::Home { exact: true });
}

#[test]
fn a_folder_holding_a_protected_path_is_protected_when_it_would_be_harmless() {
    let paths = kinds(
        testing::posix(),
        &["/home/me/work/repo/conf/app/x.yaml"],
        &[],
    );
    let protected = Place::Protected(SETTINGS.into());
    for (path, place) in [
        ("conf", protected.clone()),
        ("conf/app", protected.clone()),
        ("conf/app/x.yaml", protected.clone()),
        ("./conf/../conf/app", protected.clone()),
        ("CONF", protected.clone()),
        // Not holding it.
        ("conf/other.txt", Place::Inside),
        ("conf/app/y.yaml", Place::Inside),
        ("src", Place::Inside),
        ("confs", Place::Inside),
        // Already risky: keeps its own place and words.
        (".", Place::Workspace { exact: true }),
        ("/home/me/work/repo", Place::Workspace { exact: true }),
        ("/home/me/work", Place::Workspace { exact: false }),
        ("/home/me", Place::Home { exact: true }),
        ("/", Place::Top(TopKind::DiskRoot)),
    ] {
        assert_eq!(at(&paths, path, POSIX), place, "{path}");
    }
    // A temporary folder holding one, too.
    let temp = gated(testing::posix(), &["/tmp/state/x"]);
    assert_eq!(at(&temp, "/tmp/state", POSIX), protected);
    assert_eq!(at(&temp, "/tmp", POSIX), Place::Temp { exact: true });
    // A path written into is not a write of the folder's contents.
    let resolver = Resolver::new(&paths);
    let into = |path| resolver.place_into(Spelling::Plain(path), POSIX, DOTGLOB_OFF);
    assert_eq!(into("conf"), Place::Inside);
    assert_eq!(into("conf/app"), Place::Inside);
    assert_eq!(into("conf/app/x.yaml"), protected);
    assert_eq!(into("conf/app/x.yaml/y"), protected);
    assert_eq!(into("conf/new.txt"), Place::Inside);
    assert_eq!(into("conf/*"), Place::Inside);
    assert_eq!(into("conf/app/*"), protected);
    assert_eq!(into("conf/app/x*"), protected);
}

#[test]
fn a_pattern_that_picks_a_protected_path_or_its_folder_is_protected() {
    let paths = kinds(
        testing::posix(),
        &[
            "/home/me/work/repo/settings.yaml",
            "/home/me/work/repo/conf/app/x.yaml",
        ],
        &["/home/me/work/repo/.agent"],
    );
    let protected = Place::Protected(SETTINGS.into());
    for (path, place) in [
        ("set*", protected.clone()),
        ("S*", protected.clone()),
        ("*.yaml", protected.clone()),
        ("settings.y?ml", protected.clone()),
        ("[s]ettings.yaml", protected.clone()),
        ("/home/me/work/repo/s*", protected.clone()),
        ("src/*/../../set*", protected.clone()),
        (".a*", protected.clone()),
        (".agent/*", protected.clone()),
        // A protected file has nothing below it.
        ("set*/x", Place::Inside),
        ("**/y.yaml", Place::Inside),
        ("**/*.rs", Place::Inside),
        ("**/conf/*/y*", Place::Inside),
        // A pattern that picks the folder holding one.
        ("c*", protected.clone()),
        ("conf/a*", protected.clone()),
        ("conf/a*/x.yaml", protected.clone()),
        ("*/*/*.yaml", protected.clone()),
        ("*/*/x.y*", protected.clone()),
        ("**/x.yaml", protected.clone()),
        ("conf/**", protected.clone()),
        ("conf/**/x.yaml", protected.clone()),
        ("**/**/x.yaml", protected.clone()),
        // What the pattern cannot pick stays the agent's own.
        ("*.log", Place::Inside),
        ("src/*.rs", Place::Inside),
        ("src/set*", Place::Inside),
        ("sr*/x", Place::Inside),
        ("conf/o*", Place::Inside),
        ("conf/*/y.yaml", Place::Inside),
        // The whole workspace is still the workspace.
        ("*", Place::Workspace { exact: true }),
    ] {
        assert_eq!(at(&paths, path, POSIX), place, "{path}");
    }
    // A pattern does not match a leading dot on POSIX unless hidden
    // names match.
    let only_hidden = gated(testing::posix(), &["/home/me/work/repo/.agent"]);
    let resolver = Resolver::new(&only_hidden);
    let hidden = |path, hidden| resolver.place_hidden(Spelling::Plain(path), POSIX, hidden);
    assert_eq!(hidden("*gent", DOTGLOB_OFF), Place::Inside);
    assert_eq!(hidden("*gent", DOTGLOB_ON), protected);
    // A pattern in a temporary folder.
    let temp = gated(testing::posix(), &["/tmp/state/x"]);
    for (path, place) in [
        ("/tmp/state/*", protected.clone()),
        ("/tmp/state/x*", protected.clone()),
        ("/tmp/*/x", protected.clone()),
        ("/tmp/s*", protected.clone()),
        ("/tmp/state/y*", Place::Temp { exact: false }),
        ("/tmp/*.log", Place::Temp { exact: false }),
        ("/tmp/*", Place::Temp { exact: true }),
    ] {
        assert_eq!(at(&temp, path, POSIX), place, "{path}");
    }
    // A pattern that picks the protected path in the home directory says
    // so, where one that picks the home directory itself says the home.
    let home = gated(testing::posix(), &["/home/me/.agent"]);
    assert_eq!(at(&home, "/home/me/.agent*", POSIX), protected);
    assert_eq!(at(&home, "/home/me/.a*", POSIX), protected);
    assert_eq!(at(&home, "/home/me/*", POSIX), Place::Home { exact: true });
    assert_eq!(at(&home, "/home/me/x*", POSIX), Place::Home { exact: true });
}

#[test]
fn only_a_protected_folder_has_something_below_a_pattern_part() {
    let protected = Place::Protected(SETTINGS.into());
    let file = kinds(
        testing::posix(),
        &["/home/me/work/repo/conf/app/x.yaml"],
        &[],
    );
    for (path, place) in [
        ("**/x.yaml", protected.clone()),
        ("**/x.*", protected.clone()),
        ("conf/**", protected.clone()),
        ("conf/*/x.yaml", protected.clone()),
        ("conf", protected.clone()),
        ("conf/app/x.yaml", protected.clone()),
        ("**/y.yaml", Place::Inside),
        ("**/*.rs", Place::Inside),
        ("**/*.pyc", Place::Inside),
        ("*/*/x.yaml/z", Place::Inside),
        ("conf/app/x.yaml/*", protected.clone()),
    ] {
        assert_eq!(at(&file, path, POSIX), place, "{path}");
    }
    let folder = gated(testing::posix(), &["/home/me/work/repo/conf/app/x.yaml"]);
    for path in ["**/y.yaml", "**/*.rs", "conf/*/x.yaml/z", "conf/app/x*/z"] {
        assert_eq!(at(&folder, path, POSIX), protected, "{path}");
    }
    assert_eq!(Protected::file("/a", "x").kind, ProtectedKind::File);
    assert_eq!(Protected::folder("/a", "x").kind, ProtectedKind::Folder);
}

#[test]
fn globstar_stars_can_take_the_protected_name_itself() {
    let paths = gated(testing::posix(), &["/home/me/work/repo/cfg"]);
    let protected = Place::Protected(SETTINGS.into());
    for (path, place) in [
        ("**/rules", protected.clone()),
        ("**/*.yaml", protected.clone()),
        ("**/*.rs", protected.clone()),
        ("**/cfg", protected.clone()),
        ("**/cfg/x", protected.clone()),
        ("src/**/x", Place::Inside),
        // A star part does not take a hidden name.
        ("**", Place::Workspace { exact: true }),
    ] {
        assert_eq!(at(&paths, path, POSIX), place, "{path}");
    }
    let hidden = gated(testing::posix(), &["/home/me/work/repo/.cfg"]);
    assert_eq!(at(&hidden, "**/rules", POSIX), Place::Inside);
    let resolver = Resolver::new(&hidden);
    let on = |path| resolver.place_hidden(Spelling::Plain(path), POSIX, DOTGLOB_ON);
    assert_eq!(on("**/rules"), protected);
}

#[test]
fn a_windows_protected_path_compares_without_case() {
    let paths = gated(
        testing::windows(),
        &[r"C:\Users\me\.agent", r"C:\Users\me\dev\repo\.agent"],
    );
    let protected = Place::Protected(SETTINGS.into());
    for (path, place) in [
        (r"C:\Users\me\.agent", protected.clone()),
        (r"c:\users\ME\.AGENT\config.yaml", protected.clone()),
        (r"C:/Users/me/.agent/config.yaml", protected.clone()),
        (r"C:\Users\me\.agent.\config.yaml", protected.clone()),
        (r"C:\Users\me\.agent\*", protected.clone()),
        (r".agent\rules", protected.clone()),
        (r"src\main.rs", Place::Inside),
        (r"C:\Users\me\.agents", Place::Outside),
        (r"C:\Users\me", Place::Home { exact: true }),
    ] {
        assert_eq!(at(&paths, path, WINDOWS), place, "{path}");
    }
    let resolver = Resolver::new(&paths);
    assert_eq!(
        resolver.place(Spelling::Home(r".agent\config.yaml"), WINDOWS),
        protected
    );
    // A name Windows reads as another is judged as that name.
    assert_eq!(at(&paths, r".agent\x:stream", WINDOWS), protected);
}

#[test]
fn a_protected_path_compares_without_case_on_a_mac_too() {
    let paths = gated(testing::macos(), &["/Users/me/dev/repo/.agent"]);
    for path in [
        ".AGENT",
        ".Agent/rules",
        ".agent/rules",
        ".AGE*",
        "/Users/me/dev/repo/.AGENT",
    ] {
        assert_eq!(
            at(&paths, path, POSIX),
            Place::Protected(SETTINGS.into()),
            "{path}"
        );
    }
}

#[test]
fn a_windows_short_name_is_the_protected_name() {
    let paths = kinds(
        testing::windows(),
        &[r"C:\Users\me\dev\repo\conf\settings.yaml"],
        &[r"C:\Users\me\dev\repo\.agent"],
    );
    let protected = Place::Protected(SETTINGS.into());
    for (path, place) in [
        (r"AGENT~1\rules", protected.clone()),
        (r"agent~1", protected.clone()),
        (r"AGENT~2\rules", protected.clone()),
        (r"AG1B2C~1\rules", protected.clone()),
        (r"AGENT~*\rules", protected.clone()),
        (r"conf\SETTIN~1.YAM", protected.clone()),
        (r"conf\SETTIN~1.YAML", Place::Inside),
        (r"conf\SETTIN~1", Place::Inside),
        (r"conf\settin~1.yam", protected.clone()),
        (r"conf\SETTIN~*", protected),
        // Another name's short form is another name.
        (r"AGEN~1\rules", Place::Inside),
        (r"AGENTS~1\rules", Place::Inside),
        (r"OTHER~1\rules", Place::Inside),
    ] {
        assert_eq!(at(&paths, path, WINDOWS), place, "{path}");
    }
    // A short name is a Windows thing.
    let posix = gated(testing::posix(), &["/home/me/work/repo/.agent"]);
    assert_eq!(at(&posix, "AGENT~1/rules", POSIX), Place::Inside);
}

#[test]
fn a_short_name_is_read_the_way_windows_makes_it() {
    assert!(short_name("GIT~1", ".git"));
    assert!(short_name("git~12", ".git"));
    assert!(short_name("GI1A2B~1", ".git"));
    assert!(!short_name("GIT", ".git"));
    assert!(!short_name("GIT~", ".git"));
    assert!(!short_name("GITHUB~1", ".git"));
    assert!(!short_name("~1", ""));
    assert!(!short_name("GIXYZW~1", ".git"));
    assert!(short_name("SETTIN~1.YAM", "settings.yaml"));
    assert!(!short_name("SETTIN~1", "settings.yaml"));
    assert!(!short_name("SETTIN~1.YAM", "settings"));
    assert_eq!(short_form(".agent").as_deref(), Some("AGENT~1"));
    assert_eq!(short_form("settings.yaml").as_deref(), Some("SETTIN~1.YAM"));
    assert_eq!(short_form("..."), None);
    assert_eq!(short_form("notes.txt").as_deref(), Some("NOTES~1.TXT"));
}

#[test]
fn protected_paths_are_added_by_each_call() {
    let paths = testing::posix();
    assert!(paths.protected.is_empty());
    let paths = paths
        .with_protected([Protected::folder("/home/me/.a", "one")])
        .with_protected([Protected::folder("/home/me/.b", "two")]);
    assert_eq!(
        at(&paths, "/home/me/.a/x", POSIX),
        Place::Protected("one".into())
    );
    assert_eq!(
        at(&paths, "/home/me/.b/x", POSIX),
        Place::Protected("two".into())
    );
}

#[test]
fn with_no_protected_paths_nothing_changes() {
    let plain = testing::posix();
    let empty = testing::posix().with_protected([]);
    for path in [".agent", "*", "set*", "/home/me/.agent/x", "/tmp/x"] {
        assert_eq!(at(&plain, path, POSIX), at(&empty, path, POSIX), "{path}");
    }
}

/// Checks that the cheaper ways to match a pattern part agree with matching by
/// tokens.
///
/// Each says what matching each reading by its tokens says.
///
/// The cheaper ways are a test of the letters and digits a part must hold,
/// and a matcher of plain ASCII parts. They are tried for every part of up
/// to three characters of a few that matter. The names start with a dot,
/// differ in case, or have a short name.
#[test]
fn a_pattern_part_picks_the_same_names_however_it_is_matched() {
    let by_tokens = |part: &str, name: &str, flavour, hidden, windows| {
        let fold = |part: &str, name: &str| {
            glob::matches(part, name, flavour, hidden)
                || glob::matches(&part.to_lowercase(), &name.to_lowercase(), flavour, hidden)
        };
        fold(part, name) || (windows && short_form(name).is_some_and(|short| fold(part, &short)))
    };
    let pieces = [
        "*", "?", "a", "A", "s", ".", "1", "~", "j", "[", "]", "`", "\u{212a}",
    ];
    let mut parts = vec![String::new()];
    for _ in 0..3 {
        let longer: Vec<String> = parts
            .iter()
            .flat_map(|part| pieces.iter().map(move |piece| format!("{part}{piece}")))
            .collect();
        parts.extend(longer);
    }
    parts.sort();
    parts.dedup();
    let names = [
        "a",
        "A",
        ".a",
        "as",
        "AS1",
        ".vscode",
        "tasks.json",
        "TASKS~1.JSO",
        "s~1",
        "k",
        "\u{212a}",
        "settings.local.json",
        ".envrc",
        "Jenkinsfile",
        "[a]",
        "a`s",
        "",
    ];
    for part in &parts {
        for name in names {
            for flavour in [Flavour::Posix, Flavour::Windows] {
                for hidden in [false, true] {
                    for windows in [false, true] {
                        assert_eq!(
                            pattern_matches(part, name, flavour, hidden.into(), windows),
                            by_tokens(part, name, flavour, hidden, windows),
                            "{part:?} {name:?} {flavour:?} hidden {hidden} windows {windows}"
                        );
                    }
                }
            }
        }
    }
}
