//! Tests `Resolver::holds_protected`: the protected path a program can reach.
//!
//! The program reaches it below a folder the line does not name.
//!
//! Such programs are a search, a patch, an archive or a recursive copy. The
//! protected path is one the folder is, is under or holds, whatever else the
//! folder is.
//!
//! The cases are in `tests/cases/holds_protected.cases`. The function
//! `holds_protected_picked`, which takes the names a search may act on, is
//! tested here.

use crate::common;
use crate::common::flags::DOTGLOB_OFF;

#[test]
fn a_folder_holds_the_protected_paths_below_it() {
    common::cases::check("holds_protected");
}

/// Checks what a search picks by name below a folder.
///
/// A protected file whose name it never acts on is not reached. The folder that
/// file is in, the file itself, a protected folder of any name, and a file on
/// Windows still are.
#[test]
fn a_search_reaches_a_protected_file_only_by_a_name_it_can_act_on() {
    use milo_guards_core::{Flavour, Protected, Resolver, Spelling};

    let posix = common::cases::posix().with_protected([
        Protected::file("/home/me/work/repo/.agent/rules.md", "the agent's rules"),
        Protected::folder("/home/me/work/repo/cfg", "the agent's settings"),
    ]);
    let resolver = Resolver::new(&posix);
    let logs = |name: &str| name == "debug.log";
    let rules = |name: &str| name == "rules.md";
    let held = |path: &str, acts_on: &dyn Fn(&str) -> bool| {
        resolver.holds_protected_picked(Spelling::Plain(path), Flavour::Posix, DOTGLOB_OFF, acts_on)
    };
    assert_eq!(held(".agent", &logs), None);
    assert_eq!(held("/home/me/work/repo/.agent", &logs), None);
    assert_eq!(held(".agent", &rules), Some("the agent's rules".into()));
    assert_eq!(
        held(".agent/rules.md", &logs),
        Some("the agent's rules".into())
    );
    assert_eq!(held("cfg", &logs), Some("the agent's settings".into()));
    assert_eq!(held(".", &logs), Some("the agent's settings".into()));
    assert_eq!(held("src", &rules), None);
    assert_eq!(
        resolver.holds_protected(Spelling::Plain(".agent"), Flavour::Posix, DOTGLOB_OFF),
        Some("the agent's rules".into())
    );

    let windows = common::cases::windows().with_protected([Protected::file(
        r"C:\Users\me\dev\repo\.agent\rules.md",
        "the agent's rules",
    )]);
    let resolver = Resolver::new(&windows);
    assert_eq!(
        resolver.holds_protected_picked(
            Spelling::Plain(".agent"),
            Flavour::Windows,
            DOTGLOB_OFF,
            &logs
        ),
        Some("the agent's rules".into())
    );
}

/// Checks that a program changing files in a dynamic folder can reach any
/// protected path.
///
/// The answer is the first's words, and none when none is named.
#[test]
fn any_protected_gives_the_words_of_the_first_protected_path() {
    use milo_guards_core::{Protected, Resolver};

    let none = common::cases::posix();
    assert_eq!(Resolver::new(&none).any_protected(), None);
    let two = none.with_protected([
        Protected::file("/home/me/work/repo/.agent/rules.md", "the agent's rules"),
        Protected::folder("/home/me/work/repo/cfg", "the agent's settings"),
    ]);
    assert_eq!(
        Resolver::new(&two).any_protected(),
        Some("the agent's rules".into())
    );
}
