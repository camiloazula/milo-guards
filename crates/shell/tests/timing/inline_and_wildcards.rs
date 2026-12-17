//! Timing of inline code, POSIX wildcards and the PowerShell item cmdlets.

use crate::common::lines::{
    doubled_names, long_code, long_hidden_listings, long_item_cmdlet_lines, long_program_calls,
    long_ruby_code, two_way_calls_then,
};
use crate::common::{head, posix, steady_by, under, windows};
use crate::{serial, took};
use milo_guards_shell::Shell;
use std::time::Duration;

// ---- inline code ----

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn long_inline_code_is_read_in_linear_time() {
    let _serial = serial();
    for line in long_code().0.into_iter().chain(long_ruby_code()) {
        let took = took(&line, Shell::Posix, &posix());
        assert!(
            under(&head(&line), took, Duration::from_secs(2)),
            "{:?} took {took:?}",
            &line[..20]
        );
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn many_calls_with_names_of_two_long_strings_are_read_in_a_tenth_of_a_second() {
    let _serial = serial();
    // Many calls that start a program, each with four names of two 3.8 KB
    // strings, and a delete after them.
    //
    // Unbounded, that makes 4,900 lists of 15 KB at 16 KiB. The shell takes
    // 0.33 s to judge them. For the call of 3 KiB it takes 0.76 s and 86 MB.
    //
    // The reader holds the bytes of the lists of all its calls (`LISTED_BYTES`
    // in `milo-guards-code`, held there in every build). So the calls past what
    // the code may build are one list each, and the line takes some 20 ms.
    //
    // The bar is a tenth of a second, a third of the unbounded time. It holds
    // the lines of 16 KiB, and the rows that do not grow with the length limit.
    // The lines of 64 KiB are held to how their time grows, in the next test.
    // The count is held by the reader's `tests/argument_lists.rs`.
    const BAR: Duration = Duration::from_millis(100);
    let rows = long_program_calls(16 * 1024)
        .into_iter()
        .chain(two_way_calls_then().into_iter().map(|(line, _)| line));
    for line in rows {
        let took = took(&line, Shell::Posix, &posix());
        assert!(
            under(&head(&line), took, BAR),
            "{:?} took {took:?}",
            &line[..20]
        );
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn many_calls_with_names_of_two_long_strings_take_at_most_ten_times_as_long_at_four_times_the_length(
) {
    let _serial = serial();
    // The same calls at 16 KiB and at the length limit, 64 KiB, which takes
    // some 120 ms.
    //
    // The longer line takes at most ten times as long as the shorter, so a
    // machine's speed cancels out (`steady_by`).
    let paths = posix();
    for at in 0..4 {
        let held = steady_by(
            &format!("long program calls, form {at}"),
            &[16],
            |line| took(line, Shell::Posix, &paths),
            |size| long_program_calls(size).swap_remove(at),
        );
        assert!(held.is_ok(), "{}", held.err().unwrap_or_default());
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn names_each_set_to_twice_the_one_before_are_read_in_bounded_time() {
    let _serial = serial();
    for (line, _) in &doubled_names() {
        let took = took(line, Shell::Posix, &posix());
        assert!(
            under(&head(line), took, Duration::from_secs(2)),
            "{} bytes took {took:?}: {line}",
            line.len()
        );
    }
}

// ---- POSIX wildcards ----

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_long_run_of_posix_class_openers_in_a_word_is_read_in_a_bound() {
    let _serial = serial();
    // A bracket whose only `]`s close `[:a:]`-style elements has no end.
    //
    // Each `[` after it must not scan to the end of the word again. Done that
    // way, a run of them takes minutes. zsh's reading of a word with
    // `extendedglob` on finds its brackets once too. Done naively, a run of `[`
    // that never closes takes seconds.
    let runs = [
        "[[:a:]".repeat(10_600),
        "[[.x.]".repeat(10_600),
        "[[=x=]".repeat(10_600),
        "[[:alpha:]".repeat(6_300),
        "[[::]".repeat(12_700),
        "[".repeat(63_000),
        "[[:".repeat(21_000),
    ];
    for run in runs {
        // `mv` takes a part of the run (the work per word is high in the
        // debug build); the others take the whole of it.
        let short = &run[..12_000];
        for line in [
            format!("mv {short} x"),
            format!("rm -rf {run}"),
            format!("rm -rf **/{run}(D)"),
            format!("shopt -s dotglob; rm -rf **/{run}"),
            format!("setopt extendedglob; rm -rf {run}#"),
        ] {
            assert!(line.len() <= 64 * 1024, "{}", line.len());
            let elapsed = took(&line, Shell::Posix, &posix());
            // The read is linear: about a tenth of a second in an optimized
            // build. A quadratic read takes ten seconds for the `mv` line alone
            // in a release build, and minutes at the full length.
            assert!(
                under(&head(&line), elapsed, Duration::from_secs(6)),
                "took {elapsed:?} for a line of {} bytes: {}",
                line.len(),
                &line[..line.len().min(40)]
            );
        }
    }
}

// ---- PowerShell item cmdlets ----

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_long_hidden_listing_is_read_quickly() {
    let _serial = serial();
    // Each place is also judged for the secret it may reach, so a line of this
    // many is slow in a debug build.
    //
    // These are far over the `MAX_HIDDEN_MATCHES` pairs the hidden match reads.
    for line in long_hidden_listings() {
        // Each of the thousands of words is resolved against the protected
        // names, which costs about a millisecond in a debug build; a
        // quadratic read would take minutes.
        let took = took(&line, Shell::PowerShell, &windows());
        assert!(
            under(&head(&line), took, Duration::from_secs(3)),
            "{} bytes took {took:?}",
            line.len()
        );
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn long_lists_and_pipelines_of_the_item_cmdlets_are_read_quickly() {
    let _serial = serial();
    // Each step grows the work by a step, not by a scan.
    //
    // Each item of a list is found by where it sits. A stage is handed the
    // output of the one it reads once for the line. The patterns of an
    // `-Include` are matched a bounded number of times.
    for line in long_item_cmdlet_lines() {
        let took = took(&line, Shell::PowerShell, &windows());
        assert!(
            under(&head(&line), took, Duration::from_secs(3)),
            "{} bytes took {took:?}",
            line.len()
        );
    }
}
