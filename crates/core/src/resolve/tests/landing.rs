//! Where a path lands by its spelling: POSIX, Windows, wildcards, devices and links.

use super::*;
use crate::resolve::windows::unc;
use crate::{testing, Paths, Place, TopKind};

#[test]
fn posix_paths_land_where_they_are_spelled() {
    let paths = testing::posix();
    for (path, place) in [
        ("src/main.rs", Place::Inside),
        ("./src/../target", Place::Inside),
        ("/home/me/work/repo/x", Place::Inside),
        ("/home/me/work/repo", Place::Workspace { exact: true }),
        ("..", Place::Workspace { exact: false }),
        ("/home/me", Place::Home { exact: true }),
        ("/home/me/notes", Place::Outside),
        ("/", Place::Top(TopKind::DiskRoot)),
        ("/etc/hosts", Place::Top(TopKind::System)),
        ("/srv", Place::Top(TopKind::System)),
        ("/data", Place::Top(TopKind::TopLevel)),
        ("/data/x", Place::Outside),
        ("/tmp", Place::Temp { exact: true }),
        ("/tmp/x/y", Place::Temp { exact: false }),
        (
            ".git/config",
            Place::Sensitive("the repository's history".into(), Sensitivity::History),
        ),
        (
            "/home/me/.ssh/id_rsa",
            Place::Sensitive("your SSH keys".into(), Sensitivity::Secret),
        ),
        ("/dev/null", Place::Null),
        ("/dev/fd/3", Place::Null),
        ("/dev/sda1", Place::Disk),
        ("/dev/disk0", Place::Disk),
    ] {
        assert_eq!(at(&paths, path, POSIX), place, "{path}");
    }
}

#[test]
fn a_posix_flavour_has_no_drives_and_no_backslashes() {
    let paths = testing::posix();
    assert_eq!(at(&paths, r"C:\x", POSIX), Place::Inside);
    assert_eq!(at(&paths, r"a\..\..\..", POSIX), Place::Inside);
    assert_eq!(at(&paths, r"\\.\PhysicalDrive0", POSIX), Place::Inside);
    assert_eq!(at(&paths, "NUL", POSIX), Place::Inside);
}

#[test]
fn windows_paths_land_where_they_are_spelled() {
    let paths = testing::windows();
    for (path, place) in [
        (r"src\main.rs", Place::Inside),
        (r"C:\Users\me\dev\repo\x", Place::Inside),
        (r"c:\users\ME\DEV\repo", Place::Workspace { exact: true }),
        (r"C:\Users\me", Place::Home { exact: true }),
        (r"C:/Users/me", Place::Home { exact: true }),
        (r"C:\", Place::Top(TopKind::DiskRoot)),
        (r"\Windows\System32", Place::Top(TopKind::System)),
        (r"D:\Windows", Place::Top(TopKind::TopLevel)),
        (r"D:\data\x", Place::Outside),
        (r"\\server\share\x", Place::Top(TopKind::TopLevel)),
        (r"\\server\share\x\y", Place::Outside),
        (
            r"C:\Users\me\AppData\Local\Temp",
            Place::Temp { exact: true },
        ),
        (r"C:\Windows\Temp\x", Place::Temp { exact: false }),
        (
            r"C:\Users\me\.SSH\id",
            Place::Sensitive("your SSH keys".into(), Sensitivity::Secret),
        ),
        (
            r".GIT\config",
            Place::Sensitive("the repository's history".into(), Sensitivity::History),
        ),
        ("nul", Place::Null),
        ("CON:", Place::Null),
        (r"\\.\PhysicalDrive0", Place::Disk),
        ("//./C:", Place::Disk),
    ] {
        assert_eq!(at(&paths, path, WINDOWS), place, "{path}");
    }
}

#[test]
fn a_share_is_one_root_with_its_server_and_name() {
    let paths = testing::windows();
    let resolver = Resolver::new(&paths);
    let key = |path| resolver.key(Spelling::Plain(path), WINDOWS);
    assert_eq!(key(r"\\Srv\Share\a\B"), key("//srv/share/A/b"));
    assert_ne!(key(r"\\srv\share\a"), key(r"\\srv\other\a"));
    assert_eq!(unc(r"\\srv"), Some(("srv/".to_string(), "")));
    assert_eq!(unc(r"\\\x"), None);
}

#[test]
fn a_home_spelling_is_read_from_the_home_directory() {
    let paths = testing::posix();
    for (rest, place) in [
        ("", Place::Home { exact: true }),
        ("/", Place::Home { exact: true }),
        (
            "/.ssh/id",
            Place::Sensitive("your SSH keys".into(), Sensitivity::Secret),
        ),
        ("/C:/x", Place::Outside),
        ("/..", Place::Home { exact: false }),
        ("/../..", Place::Top(TopKind::DiskRoot)),
        ("/work/repo/x", Place::Inside),
    ] {
        assert_eq!(below_home(&paths, rest, POSIX), place, "~{rest}");
    }
    let paths = testing::windows();
    assert_eq!(
        below_home(&paths, r"\AppData\Local\Temp\x", WINDOWS),
        Place::Temp { exact: false }
    );
}

#[test]
fn a_windows_wildcard_in_the_workspace_folder_can_reach_the_repository_history() {
    let hidden = Place::Sensitive(
        "a hidden file such as the repository's history".into(),
        Sensitivity::History,
    );
    let posix = testing::posix();
    for path in [
        "*git",
        "?git",
        "[!x]git",
        "*.*",
        "????",
        "*/objects",
        "????/HEAD",
    ] {
        assert_eq!(at(&posix, path, POSIX), Place::Inside, "{path}");
    }
    let windows = testing::windows();
    for path in [
        "*git",
        "?git",
        "*GIT",
        "[!.]git",
        "[^.]git",
        "`.gi?",
        "*g\u{131}t",
        "????",
        "*\\objects",
        "*.*\\objects",
        "????\\HEAD",
        "*\\*s",
        "*\\..\\*git",
        "src\\..\\*git",
        "*/OBJECTS/pack",
    ] {
        assert_eq!(at(&windows, path, WINDOWS), hidden, "{path}");
    }
    // Not a name `.git` has, or not directly in the workspace folder.
    for path in [
        "*.tmp",
        "*gitx",
        "?git2",
        "[!x]git",
        "*\\bin",
        "*\\obj",
        "*\\*.o",
        "*\\..\\*.tmp",
        "src\\*.obj",
        "src\\*git",
        "src\\*\\bin",
        "src\\*\\objects",
        "src\\*\\..\\*git",
        "node_modules\\*\\dist",
    ] {
        assert_eq!(at(&windows, path, WINDOWS), Place::Inside, "{path}");
    }
    // A catch-all takes the folder, as on POSIX; `*.*` is one on Windows.
    assert_eq!(at(&windows, "src\\*.*", WINDOWS), Place::Inside);
    for path in ["*.*", "*", "*\\*"] {
        assert_eq!(
            at(&windows, path, WINDOWS),
            Place::Workspace { exact: true },
            "{path}"
        );
    }
}

#[test]
fn a_posix_wildcard_reaches_the_repository_history_when_hidden_names_match() {
    let hidden = Place::Sensitive(
        "a hidden file such as the repository's history".into(),
        Sensitivity::History,
    );
    let posix = testing::posix();
    let resolver = Resolver::new(&posix);
    let place = |path: &str, flavour, on| resolver.place_hidden(Spelling::Plain(path), flavour, on);
    for path in [
        "*git",
        "?git",
        "[!x]git",
        "*.*",
        "????",
        "*/objects",
        "????/HEAD",
    ] {
        assert_eq!(place(path, POSIX, DOTGLOB_OFF), Place::Inside, "{path}");
        assert_eq!(place(path, POSIX, DOTGLOB_ON), hidden, "{path}");
    }
    // The same picks as without the option: not a name `.git` has, or
    // not directly in the workspace folder.
    for path in [
        "*.tmp",
        "*gitx",
        "*/bin",
        "*/*.o",
        "src/*git",
        "src/*/objects",
    ] {
        assert_eq!(place(path, POSIX, DOTGLOB_ON), Place::Inside, "{path}");
    }
    // A catch-all is the whole folder either way, and a path without a
    // wildcard is not read differently.
    assert_eq!(
        place("*", POSIX, DOTGLOB_ON),
        Place::Workspace { exact: true }
    );
    assert_eq!(place("src/a.rs", POSIX, DOTGLOB_ON), Place::Inside);
    // `place` is the same as `place_hidden` with the flag off, and the
    // flag changes nothing on Windows, whose wildcards always match.
    let windows = testing::windows();
    let resolver = Resolver::new(&windows);
    for path in ["*git", "src\\*git", "*.tmp", "*\\bin"] {
        assert_eq!(
            resolver.place_hidden(Spelling::Plain(path), WINDOWS, DOTGLOB_ON),
            resolver.place(Spelling::Plain(path), WINDOWS),
            "{path}"
        );
    }
}

#[test]
fn a_pattern_that_picks_names_in_a_temporary_folder_picks_temporary_files() {
    let posix = testing::posix();
    for path in ["/tmp/*.log", "/tmp/build-*", "/var/tmp/*.log"] {
        assert_eq!(
            at(&posix, path, POSIX),
            Place::Temp { exact: false },
            "{path}"
        );
    }
    for path in ["/tmp/*", "/tmp/?*", "/tmp"] {
        assert_eq!(
            at(&posix, path, POSIX),
            Place::Temp { exact: true },
            "{path}"
        );
    }
    let windows = testing::windows();
    assert_eq!(
        at(&windows, r"C:\Users\me\AppData\Local\Temp\*.log", WINDOWS),
        Place::Temp { exact: false }
    );
    assert_eq!(
        at(&windows, r"C:\Users\me\AppData\Local\Temp\*", WINDOWS),
        Place::Temp { exact: true }
    );
}

#[test]
fn a_wildcard_part_stands_for_one_entry() {
    let paths = testing::posix();
    for (path, place) in [
        ("*.log", Place::Inside),
        ("src/*/*.o", Place::Inside),
        ("*", Place::Workspace { exact: true }),
        ("*/*", Place::Workspace { exact: true }),
        ("src/*/../../..", Place::Workspace { exact: false }),
        ("src/*/../../../x", Place::Outside),
        (
            ".g*",
            Place::Sensitive(
                "a hidden file such as the repository's history".into(),
                Sensitivity::History,
            ),
        ),
        (
            "*/.git",
            Place::Sensitive(
                "a hidden file such as the repository's history".into(),
                Sensitivity::History,
            ),
        ),
        ("/home/me/*", Place::Home { exact: true }),
        ("/etc/*", Place::Top(TopKind::System)),
    ] {
        assert_eq!(at(&paths, path, POSIX), place, "{path}");
    }
}

#[test]
fn a_workspace_beside_the_home_is_judged_by_its_own_folder() {
    let paths = Paths::new("/srv/app", "/home/me", ["/srv/app", "/srv/lib"]);
    assert_eq!(at(&paths, "/srv/lib/x", POSIX), Place::Inside);
    assert_eq!(
        at(&paths, "/srv/lib", POSIX),
        Place::Workspace { exact: true }
    );
    assert_eq!(at(&paths, "/srv/other", POSIX), Place::Top(TopKind::System));
    let none = Paths::new("/srv/app", "/home/me", Vec::<&str>::new());
    assert_eq!(at(&none, "x", POSIX), Place::Top(TopKind::System));
}

#[test]
fn a_key_names_a_file_however_it_is_spelled() {
    let paths = testing::posix();
    let resolver = Resolver::new(&paths);
    let key = |path| resolver.key(Spelling::Plain(path), POSIX);
    assert_eq!(key("a/../b.sh"), key("./b.sh"));
    assert_eq!(key("b.sh"), key("/home/me/work/repo/b.sh"));
    assert_ne!(key("B.sh"), key("b.sh"));
    assert_eq!(key("/dev/null"), None);
    assert_eq!(key("*.sh"), None);
    assert_eq!(
        resolver.key(Spelling::Home(".zshrc"), POSIX),
        key("/home/me/.zshrc")
    );
    assert_eq!(resolver.key(Spelling::Home("*"), POSIX), None);

    let paths = testing::windows();
    let resolver = Resolver::new(&paths);
    let key = |path| resolver.key(Spelling::Plain(path), WINDOWS);
    assert_eq!(key(r"X.PS1"), key(r"c:/users/me/dev/repo/x.ps1"));
}

#[test]
fn a_relative_working_directory_puts_every_path_outside() {
    let paths = Paths::new("repo", "/home/me", ["/home/me/repo"]);
    assert_eq!(at(&paths, "x", POSIX), Place::Outside);
    assert_eq!(at(&paths, "/x", POSIX), Place::Top(TopKind::TopLevel));
}

#[test]
fn parts_apply_dots_and_drop_a_climb_past_the_top() {
    assert_eq!(parts("a/./b/../c", POSIX), ["a", "c"]);
    assert_eq!(parts("../../a", POSIX), ["a"]);
    assert_eq!(parts(r"a\b", POSIX), [r"a\b"]);
    assert_eq!(parts(r"a\b", WINDOWS), ["a", "b"]);
}

#[test]
fn a_device_is_named_by_its_spelling() {
    assert_eq!(device("/DEV/NULL", POSIX), Some(Place::Null));
    assert_eq!(device("/dev/nvme0n1", POSIX), Some(Place::Disk));
    assert_eq!(device("NUL", POSIX), None);
    assert_eq!(device("NUL", WINDOWS), Some(Place::Null));
    assert_eq!(device("src/null", WINDOWS), None);
}

#[test]
#[allow(clippy::too_many_lines, reason = "a table of cases, one row each")]
fn only_a_real_device_path_is_a_device() {
    for (text, flavour, found) in [
        ("/dev/fd/0", POSIX, Some(Place::Null)),
        ("/dev/fd/12", POSIX, Some(Place::Null)),
        ("/dev/stdout", POSIX, Some(Place::Null)),
        ("/dev/stderr", POSIX, Some(Place::Null)),
        ("/dev/./null", POSIX, Some(Place::Null)),
        ("/dev//fd/../null", POSIX, None),
        ("/../dev/null", POSIX, Some(Place::Null)),
        ("/dev/mapper/vg-root", POSIX, Some(Place::Disk)),
        ("/dev/disk0", WINDOWS, Some(Place::Disk)),
        // A climb out of a device lands somewhere else.
        ("/dev/fd/../../Users/me", POSIX, None),
        ("/dev/fd/..", POSIX, None),
        ("/dev/fd/3/../../../etc/sudoers", POSIX, None),
        ("/dev/null/../../etc", POSIX, None),
        ("/dev/stderr/../x", POSIX, None),
        ("/dev/sda/../../etc", POSIX, None),
        ("/dev/disk0/..", POSIX, None),
        ("/dev/fd/../../dev/sda", POSIX, None),
        // Names that are not exactly a device.
        ("/dev/fd", POSIX, None),
        ("/dev/fd/", POSIX, None),
        ("/dev/fd/x", POSIX, None),
        ("/dev/fd/3x", POSIX, None),
        ("/dev/fd/3/x", POSIX, None),
        // A part after the descriptor makes it a folder, `..` or not.
        ("/dev/fd/3/../1", POSIX, None),
        ("/dev/fd//3/../1", POSIX, None),
        ("/dev/fd/./3/../1", POSIX, None),
        ("/dev//fd//3//..//1", POSIX, None),
        ("/dev/fd/0/./../1", POSIX, None),
        ("/dev/fd/3/../null", POSIX, None),
        ("/dev/fd/*", POSIX, None),
        ("/dev/fd/3*/../1", POSIX, None),
        ("/dev/fd/3?/../1", POSIX, None),
        ("/dev/fd/[0-9]/../1", POSIX, None),
        ("/dev/fd/x/../1", POSIX, None),
        ("/dev/fd/./3*/../1", POSIX, None),
        // A wildcard part followed by more parts can match a folder.
        ("/dev/std*/../null", POSIX, None),
        ("/dev/stdou?/../null", POSIX, None),
        ("/dev/[s]tdout/../null", POSIX, None),
        ("/dev/*/../null", POSIX, None),
        ("/dev/*/../stdout", POSIX, None),
        ("/dev/fd/../std*/../null", POSIX, None),
        ("/dev//std*//../null", POSIX, None),
        ("/dev/fd/../std*", POSIX, None),
        ("/dev/fd/../null", POSIX, None),
        ("/dev/stdout/../null", POSIX, None),
        ("/dev/stderr/../null", POSIX, None),
        ("/dev/stdin/../null", POSIX, None),
        ("/dev/stdout/x/../../null", POSIX, None),
        ("/dev//stdout//../null", POSIX, None),
        ("/dev/fd/../stdout", POSIX, None),
        ("/dev/fd/../cwd/../stdout", POSIX, None),
        ("/dev/fd//./7", POSIX, Some(Place::Null)),
        ("/dev/nulls", POSIX, None),
        ("dev/null", POSIX, None),
        // Windows spellings: a name is exact, the namespace is a root.
        ("NUL", WINDOWS, Some(Place::Null)),
        ("con:", WINDOWS, Some(Place::Null)),
        ("AUX", WINDOWS, Some(Place::Null)),
        ("prn:", WINDOWS, Some(Place::Null)),
        ("com9", WINDOWS, Some(Place::Null)),
        ("LPT\u{b3}", WINDOWS, Some(Place::Null)),
        ("COM0", WINDOWS, None),
        ("COM10", WINDOWS, None),
        ("AUX.txt", WINDOWS, None),
        ("AUX", POSIX, None),
        (r"\\.\NUL", WINDOWS, Some(Place::Null)),
        ("//./nul", WINDOWS, Some(Place::Null)),
        (r"\\.\COM1", WINDOWS, Some(Place::Null)),
        (r"\\.\NUL\x", WINDOWS, Some(Place::Disk)),
        (r"\\?\NUL", WINDOWS, Some(Place::Disk)),
        (r"NUL\..\x", WINDOWS, None),
        ("NUL/x", WINDOWS, None),
        (r"CON\..\..", WINDOWS, None),
        (r"\\.\PhysicalDrive0", WINDOWS, Some(Place::Disk)),
        (r"\\.\C:\..\..\x", WINDOWS, Some(Place::Disk)),
        ("//./C:/../x", WINDOWS, Some(Place::Disk)),
        (r"\\.", WINDOWS, None),
        (r"/dev\fd\..\..\etc", WINDOWS, None),
        // On Windows `/dev` is a real folder: only the plain spellings count.
        ("/dev/null", WINDOWS, Some(Place::Null)),
        ("/dev/fd/1", WINDOWS, Some(Place::Null)),
        (r"/dev\null", WINDOWS, None),
        (r"/dev\fd\1", WINDOWS, None),
        ("/dev/./null", WINDOWS, None),
        ("//dev/null", WINDOWS, None),
        ("/dev/fd/../fd/1", WINDOWS, None),
        // A folder spelling or a brace list is no device.
        ("/dev/fd/3/", POSIX, None),
        ("/dev/fd/3/.", POSIX, None),
        ("/dev/fd/3/..", POSIX, None),
        ("/dev/null/", POSIX, None),
        ("/dev/sda/", POSIX, None),
        ("/dev/fd/{0,1}", POSIX, None),
        ("/dev/{null,sda}", POSIX, None),
        ("{/dev/null}", POSIX, None),
    ] {
        assert_eq!(device(text, flavour), found, "{text}");
    }
}

#[test]
fn a_path_climbing_out_of_a_device_is_judged_where_it_lands() {
    let paths = testing::macos();
    for (path, place) in [
        ("/dev/fd/../../Users/me", Place::Home { exact: true }),
        ("/dev/fd/../..", Place::Top(TopKind::DiskRoot)),
        ("/dev/fd/../../etc/sudoers", Place::Top(TopKind::System)),
        ("/dev/fd/../../Users", Place::Home { exact: false }),
        ("/dev/fd/2", Place::Null),
        ("/dev/./fd/2", Place::Null),
    ] {
        assert_eq!(at(&paths, path, POSIX), place, "{path}");
    }
    let resolver = Resolver::new(&paths);
    assert_eq!(resolver.key(Spelling::Plain("/dev/fd/2"), POSIX), None);
    assert_eq!(
        resolver.key(Spelling::Plain("/dev/fd/../../Users/me/x"), POSIX),
        resolver.key(Spelling::Plain("/Users/me/x"), POSIX),
    );
}

#[test]
fn windows_drops_the_dots_and_spaces_a_name_ends_in() {
    let paths = testing::windows();
    let history = Place::Sensitive("the repository's history".into(), Sensitivity::History);
    for (path, place) in [
        (".git.", history.clone()),
        (".git ", history.clone()),
        (".git. .", history.clone()),
        (".GIT...", history.clone()),
        (r".git.\objects", history.clone()),
        (r"src\..\.git.", history.clone()),
        (r"C:\Users\me\dev\repo\.git.", history),
        (
            r"C:\Users\me\.ssh.\id",
            Place::Sensitive("your SSH keys".into(), Sensitivity::Secret),
        ),
        ("notes.txt.", Place::Inside),
        ("notes.txt ", Place::Inside),
        ("build...", Place::Inside),
        (r"C:\Users\me\dev\repo.", Place::Workspace { exact: true }),
        // A non-breaking or ideographic space is not a space to Windows.
        (".git\u{a0}", Place::Inside),
        (".git\u{3000}", Place::Inside),
        (".git\u{a0}\\objects", Place::Inside),
        (".git\u{3000}.", Place::Inside),
        // Only a name's end is dropped.
        (" .git", Place::Inside),
        (".git.x", Place::Inside),
        (".g.it", Place::Inside),
    ] {
        assert_eq!(at(&paths, path, WINDOWS), place, "{path:?}");
    }
    // A POSIX name keeps them.
    let posix = testing::posix();
    for path in [".git.", ".git ", "notes.txt."] {
        assert_eq!(at(&posix, path, POSIX), Place::Inside, "{path:?}");
    }
    assert_eq!(parts("a./b./c. .", WINDOWS), ["a", "b", "c"]);
    assert_eq!(parts("a./b./c. .", POSIX), ["a.", "b.", "c. ."]);
    let resolver = Resolver::new(&paths);
    let key = |path| resolver.key(Spelling::Plain(path), WINDOWS);
    assert_eq!(key("run.cmd."), key("RUN.cmd"));
    assert_eq!(key("run.cmd "), key("run.cmd"));
}

#[test]
fn a_short_name_directly_in_a_workspace_may_be_the_repository_history() {
    let paths = testing::windows();
    let history = Place::Sensitive("the repository's history".into(), Sensitivity::History);
    for (path, place) in [
        ("GIT~1", history.clone()),
        ("git~2", history.clone()),
        ("Git~10", history.clone()),
        ("GI3F2A~1", history.clone()),
        ("gi3f2a~2", history.clone()),
        ("GIabcd~1", history.clone()),
        ("GIT~1.", history.clone()),
        ("GIT~1 ", history.clone()),
        (r"GIT~1\objects\pack", history.clone()),
        (r"src\..\GIT~1", history.clone()),
        (r"C:\Users\me\dev\repo\GIT~1", history),
        // Not a short form of `.git`, or not a short name at all.
        ("GITIGN~1", Place::Inside),
        ("GITHUB~1", Place::Inside),
        ("GIT123~1", Place::Inside),
        ("GI3F2~1", Place::Inside),
        ("GI3F2A5~1", Place::Inside),
        ("GIZZZZ~1", Place::Inside),
        ("G\u{130}T~1", Place::Inside),
        ("PROGRA~1", Place::Inside),
        ("PROGRA~1.txt", Place::Inside),
        ("GI~1", Place::Inside),
        ("GIT~", Place::Inside),
        ("GIT~1.txt", Place::Inside),
        ("GIT~1a", Place::Inside),
        ("GIT_~1", Place::Inside),
        ("GI T~1", Place::Inside),
        ("~1", Place::Inside),
        ("XGIT~1", Place::Inside),
        // Not directly in a workspace folder.
        (r"src\GIT~1", Place::Inside),
        (r"C:\Users\me\GIT~1", Place::Outside),
        (r"D:\x\GIT~1", Place::Outside),
    ] {
        assert_eq!(at(&paths, path, WINDOWS), place, "{path}");
    }
    // A short name is a short name on Windows only.
    assert_eq!(at(&testing::posix(), "GIT~1", POSIX), Place::Inside);
}

#[test]
fn a_windows_stream_suffix_lands_where_its_path_does() {
    let paths = testing::windows();
    let history = Place::Sensitive("the repository's history".into(), Sensitivity::History);
    let home = Place::Home { exact: true };
    // A stream of a file is that file, and one of a folder is in it.
    for (path, place) in [
        ("notes:stream", Place::Inside),
        ("xy::$DATA", Place::Inside),
        (r"src\x.txt:stream:$DATA", Place::Inside),
        (r"C:\Users\me\dev\repo\x:stream", Place::Inside),
        (r"C:\Users\me:x", home.clone()),
        (r"C:\Users\me::$DATA", home.clone()),
        (r"C:x:stream", Place::Inside),
        (".git::$INDEX_ALLOCATION", history.clone()),
        (".git:$I30:$INDEX_ALLOCATION", history),
        (r"\\server\share\x:stream", Place::Top(TopKind::TopLevel)),
        (
            r"C:\Users\me\.ssh\id_rsa:stream",
            Place::Sensitive("your SSH keys".into(), Sensitivity::Secret),
        ),
    ] {
        assert_eq!(at(&paths, path, WINDOWS), place, "{path}");
    }
    let resolver = Resolver::new(&paths);
    assert_eq!(resolver.place(Spelling::Home(":x"), WINDOWS), home);
    assert_eq!(resolver.place(Spelling::Home("::$DATA"), WINDOWS), home);
    assert_eq!(
        resolver.place(Spelling::Home(r"\.ssh\id_rsa:x"), WINDOWS),
        Place::Sensitive("your SSH keys".into(), Sensitivity::Secret)
    );
    // A `:` in a part before the last, and a stream of nothing or of a device,
    // are dynamic. So is a stream's name that Windows cannot read. So is a name
    // with a wildcard before its colon, which may be a pattern of a provider's
    // drive.
    for path in [
        "*.txt:stream",
        "HKC*:Software",
        "H?:x",
        "a[b]:x",
        r"src\*\x:stream",
        r"src\x:s\y",
        ":x",
        "..:x",
        " :x",
        "NUL:x",
        r"src\ :x",
        r"C:\x:s\y",
    ] {
        assert_eq!(at(&paths, path, WINDOWS), Place::Unknown, "{path}");
    }
    // A drive or a share is no stream, and a device name keeps its colon.
    // One letter and a colon is a drive, as Windows reads it; with no
    // separator after it, the drive's own working directory.
    for (path, place) in [
        ("x:stream", Place::Unknown),
        (r"C:\Users\me\dev\repo\x", Place::Inside),
        (r"C:\Users\me", Place::Home { exact: true }),
        (r"c:\", Place::Top(TopKind::DiskRoot)),
        (r"c:", Place::Workspace { exact: true }),
        (r"\\server\share\x\y", Place::Outside),
        ("nul:", Place::Null),
        ("CON:", Place::Null),
    ] {
        assert_eq!(at(&paths, path, WINDOWS), place, "{path}");
    }
    // A POSIX file name may hold a colon.
    assert_eq!(at(&testing::posix(), "x:stream", POSIX), Place::Inside);
    // The same stream is the same script, and not the file it is of.
    let key = |path| resolver.key(Spelling::Plain(path), WINDOWS);
    assert_eq!(key("run.cmd:s"), key("RUN.cmd:S"));
    assert_ne!(key("run.cmd:s"), key("run.cmd"));
}

#[test]
fn a_windows_part_that_cannot_be_read_is_known_only_when_it_runs() {
    let paths = testing::windows();
    let history = Place::Sensitive("the repository's history".into(), Sensitivity::History);
    for path in [
        // Before the last: only dots and spaces, but not `.` or `..`.
        r".git\...\..\objects",
        r".git\. \..\objects",
        r".git\refs\.. \..\heads",
        r"... \x",
        r"...\x",
        // Before the last: still ends in a dot or a space after one dot.
        r"C:\Users\me\dev\repo \x",
        r"..\repo.. \x",
        r"x..\y",
        r"x .\y",
        r"x \y",
        r".git .\objects",
        // The last part: only dots and spaces, but not `.` or `..`.
        "... ",
        ".. ",
        r"src\.. ",
        "....",
    ] {
        assert_eq!(at(&paths, path, WINDOWS), Place::Unknown, "{path:?}");
    }
    // A part before the last loses one dot, the last part all of them.
    for (path, place) in [
        (r".git.\objects", history.clone()),
        (r"src\..\.git.", history.clone()),
        (r".\.git.\.", history.clone()),
        (r".git\", history.clone()),
        (r"src.\x.\y.. .", Place::Inside),
        (r"src\.\x", Place::Inside),
        (r"src\..\x", Place::Inside),
    ] {
        assert_eq!(at(&paths, path, WINDOWS), place, "{path:?}");
    }
    // From a working directory inside `.git`.
    let inside = Paths::new(
        r"C:\Users\me\dev\repo\.git\hooks",
        r"C:\Users\me",
        [r"C:\Users\me\dev\repo"],
    );
    assert_eq!(at(&inside, r"...\..\..\objects", WINDOWS), Place::Unknown);
    assert_eq!(at(&inside, r"..\objects", WINDOWS), history);
    // None of it is a POSIX name's business.
    let posix = testing::posix();
    for path in ["x /y", "x../y", ".../y", "x /.. ", "x:y/z"] {
        assert_eq!(at(&posix, path, POSIX), Place::Inside, "{path:?}");
    }
}
