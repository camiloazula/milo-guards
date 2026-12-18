//! Tests `Resolver::most_serious_beyond`: the most serious of several places.
//!
//! The first of two equally serious places wins, and the answer is outside when
//! none is more.

use std::borrow::Cow;

use milo_guards_core::{Place, Resolver, Sensitivity, TopKind};

const KEY: Place = Place::Sensitive(Cow::Borrowed("your SSH keys"), Sensitivity::Secret);

fn beyond(places: impl IntoIterator<Item = Place>) -> Place {
    Resolver::most_serious_beyond(places)
}

#[test]
fn a_path_that_may_be_in_several_folders_is_in_the_most_serious() {
    assert_eq!(beyond([]), Place::Outside);
    assert_eq!(beyond([Place::Inside, Place::Null]), Place::Outside);
    assert_eq!(beyond([Place::Inside, KEY, Place::Outside]), KEY);
    assert_eq!(beyond([KEY, Place::Inside]), KEY);
    assert_eq!(
        beyond([
            Place::Outside,
            Place::Top(TopKind::System),
            Place::Home { exact: true }
        ]),
        Place::Home { exact: true }
    );
    assert_eq!(
        beyond([Place::Home { exact: true }, Place::Top(TopKind::System)]),
        Place::Home { exact: true }
    );
    // Of two as serious, the first.
    assert_eq!(
        beyond([Place::Top(TopKind::System), Place::Top(TopKind::TopLevel)]),
        Place::Top(TopKind::System)
    );
    assert_eq!(
        beyond([Place::Top(TopKind::TopLevel), Place::Top(TopKind::System)]),
        Place::Top(TopKind::TopLevel)
    );
}

/// Checks the order of the places from the home directory to a key.
///
/// The order covers the home directory, what holds the workspace, a path of the
/// caller's, a startup file or history, and a key.
#[test]
fn the_places_are_told_in_the_order_of_how_serious_they_are() {
    let startup = Place::Sensitive("a shell startup file".into(), Sensitivity::Startup);
    let history = Place::Sensitive("the shell's history".into(), Sensitivity::History);
    let protected = Place::Protected("the agent's settings".into());
    let home = Place::Home { exact: false };
    let workspace = Place::Workspace { exact: false };
    for less in [home, workspace] {
        for more in [&startup, &history, &protected, &KEY] {
            assert_eq!(beyond([less.clone(), more.clone()]), *more);
            assert_eq!(beyond([more.clone(), less.clone()]), *more);
        }
        assert_eq!(beyond([Place::Top(TopKind::System), less.clone()]), less);
        assert_eq!(beyond([less.clone(), Place::Top(TopKind::System)]), less);
    }
    assert_eq!(beyond([startup.clone(), protected.clone()]), protected);
    assert_eq!(beyond([protected.clone(), startup]), protected);
    assert_eq!(beyond([protected.clone(), KEY]), KEY);
    assert_eq!(beyond([KEY, protected.clone()]), KEY);
    assert_eq!(beyond([Place::Disk, protected]), Place::Disk);
}
