//! Programs that write a file the line names, beyond the redirects, copies
//! and cmdlets other files hold: each destination is judged where it lands,
//! so one beyond the workspace, in a startup place or protected is
//! `overwrite`, and one inside the workspace stays safe.
//!
//! The lines and their answers are in `tests/cases/writers.cases`.

use crate::common;

#[test]
fn every_case_holds() {
    common::cases::check("writers");
}

/// A file only known when it runs, joined to its option, is the target of the
/// finding as the same value in the next word is: what was written, without
/// the quote that opened the word.
#[test]
fn a_file_only_known_when_it_runs_joined_to_its_option_is_the_target() {
    let target = |line: &str| {
        let assessment =
            common::judge_agreeing(line, milo_guards_shell::Shell::Posix, &common::posix());
        assessment.findings()[0].target.clone()
    };
    for line in [
        "sort --output=$X x",
        "sort -o$X x",
        "sort \"-o$X\" x",
        "sort -o $X x",
        "sort '-o'$X x",
        "sort --out\\put=$X a",
        "sort --output\\=$X a",
        "sort '--output='$X x",
        "sort \"--output=$X\" x",
        "ssh -E$X host",
        "csplit --prefix=$X x.txt 1",
        "csplit -f$X x.txt 1",
        "git archive --out=$X HEAD",
        "git archive --output=$X HEAD",
        "git archive -o$X HEAD",
        "git diff --output=$X",
        "gh release download v1 -D$X",
        "http -o$X https://x.example",
    ] {
        assert_eq!(target(line).as_deref(), Some("$X"), "{line}");
    }
    assert_eq!(target("sort -o\"$X\" x").as_deref(), Some("\"$X\""));
    assert_eq!(target("sort --output=\"$X\" x").as_deref(), Some("\"$X\""));
}
