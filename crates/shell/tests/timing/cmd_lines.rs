//! Timing of `cmd` lines read again, joined by a caret, or carrying the VBS
//! marker.
//!
//! The shells and interpreters a `cmd` line starts are timed too.

use crate::common::lines::{
    cmd_commands_read_again, cmd_nested_before_two_ways, CMD_CHAINS, CMD_JOINED_LINES, VBS_MARKERS,
};
use crate::common::{filled, head, report, under, windows};
use crate::noise::paths_for;
use crate::{assert_linear, serial, took};
use milo_guards_shell::{judge, Shell};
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
        let _ = judge(line, Shell::Cmd, &paths);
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

/// Holds the time `took` of a line to `most` times `plain`, plus `extra`.
///
/// `extra` allows for a machine's timer.
///
/// `plain` is the time of the same line without what is being checked. A slow
/// or busy machine slows both alike, so its speed cancels out. A fixed bound
/// would measure the machine instead. It tells what is wrong if the bound is not
/// met. It prints the share of the bound the line took (`report`).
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
    // A text the guard reads again inside the line is read the way the line is
    // read, not both ways again.
    //
    // The text `^%CD:~0,0%"` is read both ways, with command extensions on and
    // off. Such texts are a `call`, and a `rem.` or a label that a caret and a
    // line break join to the next line.
    //
    // Read both ways again at each level, each level doubles the time, up to a
    // budget of work. That takes 40 to 130 ms for lines of 100 to 600 bytes. A
    // line without the texts takes a tenth of a millisecond or less.
    //
    // So the line is read both ways once, whole, and each text inside it as the
    // line is read. The time grows with the depth. Each line must take at most
    // thirty times as long as a plain line of the same length, plus 5 ms for
    // the timer. The plain line reads each unit as a plain command or line: the
    // caret a space, `call` an `echo`. Here the most is about seven times,
    // against over a hundred times for the doubling read.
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
    // A chain of labels, comments and `rem` lines that a caret and a line break
    // join is read once.
    //
    // Read naively, each line of the chain is read again with all the lines
    // after it, up to the budget of text read again. That takes 40 ms for 2 KB,
    // and about as much for 60 KB. So two lengths of it show nothing, as it
    // grows no faster than a chain read once.
    //
    // The lines that hold only a label, a comment or a `rem` are passed over,
    // and the chain is read once. It takes about four times as long for a line
    // four times as long (`assert_linear`). At 2 KB, where the budget is the
    // most of the time, it is held against a chain of the same length that no
    // caret joins. That chain is a statement for each line. The joined chain
    // must take at most twice as long, plus 0.2 ms for the timer. Read naively,
    // it takes ten or more times as long.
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
    // Each program's arguments are split again as the C runtime splits them.
    //
    // Each script a shell is handed is read in the POSIX grammar. A shell
    // handed an input passes it on to its script.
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
