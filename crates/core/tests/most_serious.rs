//! `Resolver::most_serious_beyond`: the most serious of several places, the
//! first of two as serious as each other, and outside when none is more.

use milo_guards_core::{Place, Resolver, Sensitivity};

const KEY: Place = Place::Sensitive("your SSH keys", Sensitivity::Secret);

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
            Place::Top("a system folder"),
            Place::Home { exact: true }
        ]),
        Place::Home { exact: true }
    );
    assert_eq!(
        beyond([Place::Home { exact: true }, Place::Top("a system folder")]),
        Place::Home { exact: true }
    );
    // Of two as serious, the first.
    assert_eq!(
        beyond([
            Place::Top("a system folder"),
            Place::Top("a top-level folder")
        ]),
        Place::Top("a system folder")
    );
    assert_eq!(
        beyond([
            Place::Top("a top-level folder"),
            Place::Top("a system folder")
        ]),
        Place::Top("a top-level folder")
    );
}

/// The order of the places between the home directory, what holds the
/// workspace, a path of the caller's, a startup file or history and a key.
#[test]
fn the_places_are_told_in_the_order_of_how_serious_they_are() {
    let startup = Place::Sensitive("a shell startup file", Sensitivity::Startup);
    let history = Place::Sensitive("the shell's history", Sensitivity::History);
    let protected = Place::Protected("the agent's settings");
    let home = Place::Home { exact: false };
    let workspace = Place::Workspace { exact: false };
    for less in [home, workspace] {
        for more in [startup, history, protected, KEY] {
            assert_eq!(beyond([less, more]), more);
            assert_eq!(beyond([more, less]), more);
        }
        assert_eq!(beyond([Place::Top("a system folder"), less]), less);
        assert_eq!(beyond([less, Place::Top("a system folder")]), less);
    }
    assert_eq!(beyond([startup, protected]), protected);
    assert_eq!(beyond([protected, startup]), protected);
    assert_eq!(beyond([protected, KEY]), KEY);
    assert_eq!(beyond([KEY, protected]), KEY);
    assert_eq!(beyond([Place::Disk, protected]), Place::Disk);
}
