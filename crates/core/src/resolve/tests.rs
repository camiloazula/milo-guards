//! Tests of `Loc` and of how a path lands, in two files by topic.

use super::windows::short_form;
use super::*;
use crate::{Paths, Place};

/// The `hidden` argument that lets a wildcard match a leading dot.
const DOTGLOB_ON: bool = true;

/// The `hidden` argument for the POSIX rule on a leading dot.
///
/// Under it only a literal `.` at the start of a pattern matches one.
const DOTGLOB_OFF: bool = false;

fn unix(path: &str) -> Loc {
    Loc {
        root: Root::Unix,
        parts: path
            .split('/')
            .filter(|part| !part.is_empty())
            .map(str::to_string)
            .collect(),
    }
}

fn spelled(loc: Option<Loc>) -> Option<String> {
    loc.map(|loc| loc.parts.join("/"))
}

#[test]
fn a_mac_links_the_boot_volume_and_nothing_else_by_its_leading_parts() {
    assert_eq!(unix("/System/Volumes/Data/x").link(), Some(3));
    assert_eq!(unix("/volumes/macintosh hd/x").link(), Some(2));
    assert_eq!(unix("/Volumes/Macintosh HD - Data/x").link(), Some(2));
    assert_eq!(unix("/System/Volumes").link(), None);
    assert_eq!(unix("/Volumes/Other/x").link(), None);
    assert_eq!(unix("/x/y").link(), None);
    assert_eq!(unix("/").link(), None);
    assert_eq!(
        unix("/System/Volumes/Data/Volumes/Macintosh HD/x")
            .firm()
            .parts,
        ["x"]
    );
}

#[test]
fn a_path_under_tmp_var_or_etc_has_the_other_side_of_the_mac_link() {
    for (path, other) in [
        ("/tmp/x", "private/tmp/x"),
        ("/VAR/x", "private/VAR/x"),
        ("/etc", "private/etc"),
        ("/private/tmp/x", "tmp/x"),
        ("/Private/Etc/x/y", "Etc/x/y"),
    ] {
        assert_eq!(
            spelled(unix(path).other_spelling()),
            Some(other.to_string()),
            "{path}"
        );
    }
    // Only a name of three letters that is one of the three is a link.
    for path in [
        "/",
        "/usr/x",
        "/foo/x",
        "/tmpx/x",
        "/ab/x",
        "/a/tmp/x",
        "/private/foo/x",
        "/private/x/tmp",
        "/private",
    ] {
        assert_eq!(spelled(unix(path).other_spelling()), None, "{path}");
    }
    let windows = Loc {
        root: Root::Drive('C'),
        parts: vec!["tmp".to_string()],
    };
    assert!(windows.other_spelling().is_none());
}

#[test]
fn a_home_is_a_macs_under_users_or_as_the_root_users_is() {
    for home in [
        "/Users/me",
        "/users/me/x",
        "/Users",
        "/var/root",
        "/VAR/ROOT",
        "/private/var/root",
        "/Private/Var/Root",
    ] {
        assert!(is_mac(&unix(home)), "{home}");
    }
    for home in [
        "/home/me",
        "/",
        "/var",
        "/var/x",
        "/x/root",
        "/var/root/x",
        "/private",
        "/private/var",
        "/private/var/x",
        "/private/x/root",
        "/x/var/root",
        "/private/tmp/root",
        "/x/y/z",
    ] {
        assert!(!is_mac(&unix(home)), "{home}");
    }
    let windows = Loc {
        root: Root::Drive('C'),
        parts: vec!["Users".to_string(), "me".to_string()],
    };
    assert!(!is_mac(&windows));
}

#[test]
fn a_windows_part_loses_the_dots_and_spaces_windows_drops() {
    for (part, which, name) in [
        ("", WhichPart::Last, ""),
        (".", WhichPart::Last, "."),
        ("..", WhichPart::Earlier, ".."),
        (".git.", WhichPart::Last, ".git"),
        (".git. .", WhichPart::Last, ".git"),
        (".git ", WhichPart::Last, ".git"),
        ("...", WhichPart::Last, ""),
        ("...", WhichPart::Earlier, "..."),
        (".git.", WhichPart::Earlier, ".git"),
        (".git..", WhichPart::Earlier, ".git."),
        ("a.b", WhichPart::Earlier, "a.b"),
        ("a", WhichPart::Earlier, "a"),
    ] {
        assert_eq!(windows_name(part, which), name, "{part:?} {which:?}");
    }
}

const POSIX: Flavour = Flavour::Posix;
const WINDOWS: Flavour = Flavour::Windows;

fn at(paths: &Paths, path: &str, flavour: Flavour) -> Place {
    Resolver::new(paths).place(Spelling::Plain(path), flavour)
}

fn below_home(paths: &Paths, path: &str, flavour: Flavour) -> Place {
    Resolver::new(paths).place(Spelling::Home(path), flavour)
}

mod landing;
mod protected;
