//! The values the line gives a variable are read where a command expands it:
//! a command that expands a variable the line sets to a path is read again
//! with that path in place of the variable, every value the line gives it
//! counting, and the command as written is read as well, as a variable only
//! known when it runs. A line that makes more readings than the guard reads
//! is `unknown`.
//!
//! The lines and their answers are in `tests/cases/variable_values.cases`;
//! here are the lines that make more readings, or read more words again,
//! than the guard reads.

use crate::common;

use common::{posix, rules};
use milo_guards_shell::{Rule, Shell};

#[test]
fn every_case_holds() {
    common::cases::check("variable_values");
}

#[test]
fn a_line_with_more_readings_than_the_guard_makes_is_unknown() {
    let few = format!("X=a; {}", "cat $X; ".repeat(100));
    let many = format!("X=a; {}", "cat $X; ".repeat(300));
    assert!(rules(&few, Shell::Posix, &posix()).is_empty());
    assert_eq!(rules(&many, Shell::Posix, &posix()), [Rule::Unknown]);
}

#[test]
fn a_command_that_reads_more_words_again_than_the_guard_reads_is_unknown() {
    let set = (0..255)
        .map(|at| format!("v{at}=a; "))
        .collect::<Vec<_>>()
        .concat();
    let few = (0..6)
        .map(|at| format!("$v{at} "))
        .collect::<Vec<_>>()
        .concat();
    let all = (0..255)
        .map(|at| format!("$v{at} "))
        .collect::<Vec<_>>()
        .concat();
    let tail = "x ".repeat(2_000);
    // Each word of a few is read again, with the command's words.
    let line = format!("{set}cat {few}{tail}");
    assert!(rules(&line, Shell::Posix, &posix()).is_empty());
    // Each of many would read the command's words again: past a count of
    // words the line is `unknown`.
    let line = format!("{set}cat {all}{tail}");
    assert_eq!(rules(&line, Shell::Posix, &posix()), [Rule::Unknown]);
}

#[test]
fn a_chain_of_variables_set_from_each_other_is_followed_a_few_steps() {
    let chain = |length: usize| {
        let sets = (1..=length)
            .map(|at| format!("v{at}=$v{}; ", at - 1))
            .collect::<Vec<_>>()
            .concat();
        format!("v0=~/.ssh/id_rsa; {sets}cat $v{length}")
    };
    assert_eq!(rules(&chain(8), Shell::Posix, &posix()), [Rule::ReadSecret]);
    // A chain past the steps the guard follows is not read to its end.
    assert_eq!(rules(&chain(40), Shell::Posix, &posix()), [Rule::Unknown]);
}

#[test]
fn variables_that_double_each_other_end_in_unknown_without_blowing_up() {
    let sets = (1..=300)
        .map(|at| format!("v{at}=$v{0}$v{0}; ", at - 1))
        .collect::<Vec<_>>()
        .concat();
    let line = format!("v0=~/.ssh/id_rsa; {sets}cat $v300");
    assert_eq!(rules(&line, Shell::Posix, &posix()), [Rule::Unknown]);
    let cycle = (0..300)
        .map(|at| format!("v{at}=$v{}$v{at}; ", (at + 1) % 300))
        .collect::<Vec<_>>()
        .concat();
    let line = format!("{cycle}cat $v0 $v150");
    assert!(rules(&line, Shell::Posix, &posix()).len() <= 1);
}

#[test]
fn a_write_after_a_cd_to_a_value_does_not_say_a_cd_failed() {
    for line in [
        "D=/tmp; cd $D && echo x > .bashrc",
        "D=/tmp; cd $D && echo x >> .ssh/authorized_keys",
        "D=~; cd $D && echo x >> .bashrc",
        "D=~; cd $D && echo x >> .ssh/authorized_keys",
    ] {
        let assessment = milo_guards_shell::judge(line, Shell::Posix, &posix());
        assert!(!assessment.findings().is_empty(), "{line}");
        for finding in assessment.findings() {
            assert!(
                !finding.reason.contains("a cd before it failed"),
                "{line}: {}",
                finding.reason
            );
        }
    }
}
