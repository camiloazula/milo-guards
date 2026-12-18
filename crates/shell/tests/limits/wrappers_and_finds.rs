//! The most wrappers, finds in finds, `find -exec` work and parallel jobs.

use crate::common::lines::finds_in_finds_of_heavy_arguments;
use crate::common::posix;
use crate::lines_and_nesting::reads_the_delete;
use crate::{edge, stopped_by, unreadable};
use milo_guards_shell::{effect, Effect, Shell};

#[test]
fn the_most_wrappers_in_front_of_a_program_that_read_is_the_limit() {
    // `MAX_WRAPPERS` in `launch.rs`: fifteen wrappers and the program read;
    // with a sixteenth the line is too wrapped.
    for wrapper in [
        "sudo", "env", "nohup", "nice", "command", "time", "exec", "xargs",
    ] {
        let found = edge(40, |n| {
            reads_the_delete(&format!("{}rm -rf /", format!("{wrapper} ").repeat(n)))
        });
        assert_eq!(found, 15, "{wrapper}");
    }
}

#[test]
fn the_most_finds_in_finds_that_read_is_the_limit() {
    // `find -exec find -exec …`: each is a wrapper, and is read as deep as
    // the wrappers are, sixteen of them.
    let found = edge(40, |n| {
        reads_the_delete(&format!("{}rm -rf x \\;", "find . -exec ".repeat(n)))
    });
    assert_eq!(found, 16);
}

#[test]
fn finds_in_finds_cost_what_the_line_is_long_not_what_it_multiplies_to() {
    // Each `find` runs its program once for each place it searches, and the
    // program is a `find` doing the same.
    //
    // Eight places and sixteen levels make eight to the sixteenth reads if
    // every one is made. Past a budget the line is unreadable instead.
    let wide = "find a a a a a a a a -exec ".repeat(16) + "rm -rf x \\;";
    // And as deep as the line is long: this overflowed the stack once.
    let deep = "find . -exec ".repeat(5_000) + "rm -rf x \\;";
    for line in [wide, deep] {
        assert!(line.len() <= 64 * 1024, "{}", line.len());
        assert!(unreadable(&line, Shell::Posix));
        assert!(!matches!(
            effect(&line, Shell::Posix, &posix()),
            Effect::ReadsOnly(_)
        ));
    }
}

#[test]
fn finds_in_finds_whose_arguments_weigh_a_lot_are_unreadable() {
    // The work of `find -exec` is the bytes it builds.
    //
    // So a few arguments of many `{}` each, or one big one, run the budget out
    // as surely as many arguments do. Their time is in `tests/timing/`.
    for (what, line) in &finds_in_finds_of_heavy_arguments() {
        assert!(line.len() <= 64 * 1024, "{what}: {}", line.len());
        assert!(unreadable(line, Shell::Posix), "{what}");
    }
}

#[test]
fn the_most_work_find_exec_may_do_is_counted_in_bytes_and_is_the_limit() {
    // `MAX_EXEC_WORK` in `find.rs`: every place `find` searches runs the
    // program once.
    //
    // Each run costs the bytes of its arguments, with `{}` replaced by the
    // place. Here each place costs the bytes of `echo` and five hundred `{}`.
    // The place is `a`, searched whole, so it is passed on as the folder and
    // what it holds, five bytes. The edge is where the budget, 1 MiB, runs out.
    let why = "runs too many programs";
    let line = |places: usize| {
        format!(
            "find {}-exec echo {}\\;",
            "a ".repeat(places),
            "{} ".repeat(500)
        )
    };
    let found = edge(2_000, |n| !stopped_by(&line(n), Shell::Posix, why));
    assert_eq!(found, 261);
    // One argument of a thousand `{}` is fewer arguments and more bytes, so
    // fewer places fit: the bytes count, not the arguments.
    let heavy = |places: usize| {
        format!(
            "find {}-exec echo {}\\;",
            "a ".repeat(places),
            "{}".repeat(1_000)
        )
    };
    assert!(!stopped_by(&heavy(149), Shell::Posix, why));
    assert!(stopped_by(&heavy(150), Shell::Posix, why));
    // Everyday finds are far under it (in limits.cases).
}

#[test]
fn the_most_jobs_sources_and_bytes_parallel_builds_that_read_are_the_limit() {
    // `MAX_JOBS` in `parallel.rs`: each value after `:::` is a job, and 256
    // of them read.
    let jobs = edge(400, |n| {
        !stopped_by(
            &format!("parallel rm -rf ::: {}", "a ".repeat(n)),
            Shell::Posix,
            "runs more commands than can be read one by one",
        )
    });
    assert_eq!(jobs, 256);
    // `MAX_SOURCES`: each `:::` is a source a job takes a value from.
    let sources = edge(100, |n| {
        !stopped_by(
            &format!("parallel rm -rf{}", " ::: a".repeat(n)),
            Shell::Posix,
            "runs more commands than can be read one by one",
        )
    });
    assert_eq!(sources, 32);
    // `MAX_LEN` in `unit/limits.rs`: the jobs' lines are one script, built only
    // as far as the longest line.
    //
    // Three jobs, and the one that takes every value, are four lines. Each is
    // `echo`, the command, and a value or three, ended by a line break. In all
    // they take 4n + 36 bytes.
    let bytes = edge(40_000, |n| {
        !stopped_by(
            &format!("parallel echo {} ::: a b c", "x".repeat(n)),
            Shell::Posix,
            "runs commands too long to read",
        )
    });
    assert_eq!(bytes, 16_375);
}
