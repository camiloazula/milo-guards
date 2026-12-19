//! Tests `Resolver::workspace_of`: the workspace folder a path is in, as the
//! caller spelled it.
//!
//! There is none for a path that is not one definite place on a disk. Such
//! paths are a device, a wildcard, and a path on another drive's own working
//! directory.

use crate::common;

use milo_guards_core::{Flavour, Paths, Resolver, Spelling};
use std::path::PathBuf;

fn of(paths: &Paths, path: &str, flavour: Flavour) -> Option<PathBuf> {
    Resolver::new(paths).workspace_of(Spelling::Plain(path), flavour)
}

#[test]
fn a_path_is_in_the_deepest_workspace_folder_that_holds_it() {
    let paths = Paths::new(
        "/home/me/work/repo",
        "/home/me",
        ["/home/me/work", "/home/me/work/repo"],
    );
    let repo = Some(PathBuf::from("/home/me/work/repo"));
    assert_eq!(of(&paths, "src/x", Flavour::Posix), repo);
    assert_eq!(of(&paths, "/home/me/work/repo", Flavour::Posix), repo);
    assert_eq!(
        of(&paths, "/home/me/work/other/x", Flavour::Posix),
        Some(PathBuf::from("/home/me/work"))
    );
    assert_eq!(of(&paths, "/home/me/x", Flavour::Posix), None);
}

#[test]
fn a_device_a_wildcard_and_another_drive_are_in_no_workspace() {
    let posix = common::cases::posix();
    assert!(of(&posix, "src/x", Flavour::Posix).is_some());
    assert_eq!(of(&posix, "src/*", Flavour::Posix), None);
    assert_eq!(of(&posix, "s?c/x", Flavour::Posix), None);

    let windows = common::cases::windows();
    assert!(of(&windows, "src", Flavour::Windows).is_some());
    assert_eq!(of(&windows, "nul", Flavour::Windows), None);
    assert_eq!(of(&windows, "src\\*", Flavour::Windows), None);
    assert_eq!(of(&windows, "D:x", Flavour::Windows), None);
}
