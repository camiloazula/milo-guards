//! Tests `Resolver::places`: every place a path can land.
//!
//! The one it is read as written is first, and none of the readings of a path
//! is dropped.

use crate::common;
use crate::common::flags::DOTGLOB_OFF;

use milo_guards_core::{Flavour, Place, Resolver, Sensitivity, Spelling};

#[test]
fn a_path_lands_in_each_place_it_can_be_read_as() {
    let paths = common::cases::posix();
    let resolver = Resolver::new(&paths);
    let places = |path, flavour| resolver.places(Spelling::Plain(path), flavour, DOTGLOB_OFF);
    assert_eq!(places("src/x", Flavour::Posix), [Place::Inside]);
    assert_eq!(
        places("/home/me/.ssh/id_rsa", Flavour::Posix),
        [Place::Sensitive(
            "your SSH keys".into(),
            Sensitivity::Secret
        )]
    );
    // Past `/dev/fd` a path is where it is spelled and where only the
    // system knows.
    assert_eq!(
        places("/dev/fd/../null", Flavour::Posix),
        [Place::Null, Place::Unknown]
    );
    assert_eq!(places("/dev/fd/1", Flavour::Posix), [Place::Null]);
}
