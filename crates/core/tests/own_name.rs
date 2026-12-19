//! Tests `Resolver::is_own_name`: whether a name is the user the home directory
//! is.
//!
//! The caller gives that home directory. Case is ignored on a Mac and on
//! Windows only.

use milo_guards_core::testing::{macos, posix, windows};
use milo_guards_core::{Paths, Resolver};

fn own(paths: &Paths, name: &str) -> bool {
    Resolver::new(paths).is_own_name(name)
}

#[test]
fn a_name_is_the_users_when_it_is_the_name_of_the_home_directory() {
    assert!(own(&posix(), "me"));
    assert!(!own(&posix(), "ME"));
    assert!(!own(&posix(), "you"));
    assert!(!own(&posix(), ""));
    assert!(own(&macos(), "me"));
    assert!(own(&macos(), "ME"));
    assert!(!own(&macos(), "you"));
    assert!(own(&windows(), "me"));
    assert!(own(&windows(), "ME"));
    assert!(!own(&windows(), "you"));
}

#[test]
fn a_home_with_no_name_is_nobody() {
    let root = Paths::new("/x", "/", ["/x"]);
    assert!(!own(&root, "me"));
    assert!(!own(&root, ""));
}
