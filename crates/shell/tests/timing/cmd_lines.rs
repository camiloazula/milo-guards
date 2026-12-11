//! Timing of `cmd` lines that are read again, joined by a caret, or carry the VBS marker, and the shells and interpreters a `cmd` line starts.

use crate::common::lines::{
    cmd_commands_read_again, cmd_nested_before_two_ways, CMD_CHAINS, CMD_JOINED_LINES, VBS_MARKERS,
};
use crate::common::{filled, head, report, under, windows};
use crate::noise::paths_for;
use crate::{assert_linear, serial, took};
use milo_guards_shell::{classify, Shell};
use std::time::{Duration, Instant};

#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "the guard keeps no clock; only this test times it, to catch a stall"
)]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn cmd_commands_read_again_are_read_in_time() {
    let _serial = serial();
    // Each command of `cmd_commands_read_again` is read again as a statement
    // of its own, and holds the rest of the line: repeated, the line would
    // be read once for each. An optimized build reads each in a tenth of the
    // bound or less.
    const LIMIT: Duration = Duration::from_secs(2);
    let paths = paths_for(Shell::Cmd);
    for line in &cmd_commands_read_again() {
        let started = Instant::now();
        let _ = classify(line, Shell::Cmd, &paths);
        let took = started.elapsed();
        assert!(
            under(&head(line), took, LIMIT),
            "{took:?} for {:?}",
            &line[..40]
        );
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn cmd_lines_with_the_vbs_marker_are_read_in_linear_time() {
    let _serial = serial();
    // cmd's grammar reads such a line as one comment, and the guard reads it
    // once more with a caret before each marker, as the command cmd runs.
    // What each line gets is in `tests/cmd_comments.rs`.
    let paths = windows();
    for (what, line) in VBS_MARKERS {
        assert_linear(what, Shell::Cmd, &paths, line);
    }
}

/// Holds the time `took` of a line to at most `most` times the time `plain`
/// of the same line without what is being checked, and `extra` besides, for
/// a machine's timer: a slow or busy machine slows both alike, so its speed
/// cancels out, and a fixed bound would measure it. Says what is wrong if
/// not. It prints the share of the bound the line took (`report`).
pub(crate) fn no_slower_than(
    what: &str,
    took: Duration,
    plain: Duration,
    most: u32,
    extra: Duration,
) -> Result<(), String> {
    let bound = plain * most + extra;
    report(
        &format!("{took:.1?} of {bound:.1?}, {most} times {plain:.1?} and {extra:?}: {what}"),
        took.as_secs_f64() / bound.as_secs_f64(),
    );
    if took <= bound {
        Ok(())
    } else {
        Err(format!(
            "{what}: {took:?}, past {most} times the {plain:?} of the line without it, and {extra:?}"
        ))
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn cmd_texts_read_again_before_a_line_read_two_ways_are_read_in_time() {
    let _serial = serial();
    // `^%CD:~0,0%"` is read both ways, with command extensions on and off. A
    // text the guard reads again inside the line (a `call`, a `rem.` or a
    // label a caret and a line break join to the next line) was read both
    // ways again, and each such text in it again: each level doubled the
    // time, up to a budget of work it stopped at, 40 to 130 ms for lines of
    // 100 to 600 bytes, which a line without the texts takes a tenth of a
    // millisecond or less. The line is read both ways once, whole, and each
    // text inside it as the line is read, so the time grows with the depth,
    // and each line takes at most thirty times as long, and 5 ms for the
    // timer, as the line of the same length that reads each unit as a plain
    // command or line (the caret a space, `call` an `echo`): about seven times
    // at the most here, where the doubling read took over a hundred times.
    let paths = paths_for(Shell::Cmd);
    let plain = |line: &str| line.replace("^\n", " \n").replace("call ", "echo ");
    let mut wrong = Vec::new();
    for (what, line) in &cmd_nested_before_two_ways() {
        let without = plain(line);
        assert_eq!(without.len(), line.len(), "{what}");
        if let Err(row) = no_slower_than(
            &format!("{what} then the line read two ways"),
            took(line, Shell::Cmd, &paths),
            took(&without, Shell::Cmd, &paths),
            30,
            Duration::from_millis(5),
        ) {
            wrong.push(row);
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn chains_of_cmd_lines_a_caret_and_line_break_join_are_read_in_time() {
    let _serial = serial();
    // Each line of a chain of labels, comments and `rem` lines that a caret
    // and a line break join was read again with all the lines after it, up
    // to the budget of text read again: 40 ms for 2 KB, and about as much
    // for 60 KB, so the time of two lengths of it shows nothing, as it grew
    // no faster than a chain that is read once. The lines that hold only a
    // label, a comment or a `rem` are passed over, and the chain is read
    // once: it takes about four times as long for a line four times as long
    // (`assert_linear`), and at 2 KB, where the budget is the most of the
    // time, less than the chain of the same length whose lines no caret
    // joins, which is a statement for each: at most twice as long, and 0.2 ms
    // for the timer, not the ten or more times as long it took.
    let paths = paths_for(Shell::Cmd);
    let mut wrong = Vec::new();
    for (what, line) in CMD_CHAINS {
        assert_linear(what, Shell::Cmd, &paths, line);
        let joined = line(2 * 1024);
        let apart = joined.replace("^\n", " \n");
        assert_eq!(apart.len(), joined.len(), "{what}");
        if let Err(row) = no_slower_than(
            &format!("{what} of 2 KB"),
            took(&joined, Shell::Cmd, &paths),
            took(&apart, Shell::Cmd, &paths),
            2,
            Duration::from_micros(200),
        ) {
            wrong.push(row);
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    // A line joined to the one after it is read again on its own, as the
    // command it may be: the statements are many, and each costs the same.
    let (what, line) = CMD_JOINED_LINES;
    assert_linear(what, Shell::Cmd, &paths, line);
}

// ---- the shells and interpreters a cmd line starts ----

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn shells_and_interpreters_a_cmd_line_starts_are_read_in_linear_time() {
    let _serial = serial();
    // Each program's arguments are split again as the C runtime splits
    // them, and each script a shell is handed read in the POSIX grammar; a
    // shell handed an input hands it on to its script.
    let paths = windows();
    for part in [
        "bash -c \"echo \\\"a\\\"; rm -rf x\" & ",
        "uv run bash -c \"echo \\\"a\\\"; rm -rf x\" & ",
        "type x.py | cmd /c python & ",
        "cmd /c bash -c \"echo \\\"a\\\"\" < x & ",
    ] {
        assert_linear(part, Shell::Cmd, &paths, |size| filled(part, size, 0));
    }
    // A PowerShell line hands cmd its words as one command line.
    let part = "cmd /c bash -c \"echo a; rm -rf x\"; ";
    assert_linear(part, Shell::PowerShell, &paths, |size| {
        filled(part, size, 0)
    });
    let part = "\\\"";
    assert_linear("python \\\"\\\"…", Shell::Cmd, &paths, |size| {
        format!("python -c \"{}\"", filled(part, size, 16))
    });
}
