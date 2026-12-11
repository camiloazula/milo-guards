//! The deprecated `classify` is `judge` with the shell and the line the other
//! way round, kept for one release.

#![allow(deprecated, reason = "this is the test of the deprecated function")]

use milo_guards_shell::{classify, judge, Paths, Shell};

#[test]
fn classify_gives_the_answer_of_judge() {
    let paths = Paths::new("/home/me/work/repo", "/home/me", ["/home/me/work/repo"]);
    for line in ["cargo build", "rm -rf ~", "cat ~/.ssh/id_rsa"] {
        assert_eq!(
            classify(line, Shell::Posix, &paths),
            judge(line, Shell::Posix, &paths),
            "{line}"
        );
    }
}
