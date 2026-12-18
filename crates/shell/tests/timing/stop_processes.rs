//! Timing of the rules for stopping processes and of the fork bomb scan.

use crate::common::lines::listing_chain;
use crate::common::{at, head, posix, under, windows, Maker};
use crate::{assert_linear, serial, took};
use milo_guards_shell::Shell;
use std::fmt::Write as _;
use std::time::Duration;

// ---- processes stopped ----

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn the_process_rules_read_long_patterns_in_linear_time() {
    let _serial = serial();
    // Each pattern: the head, the part repeated, the tail, and the count a line
    // of 64 KB holds (`at`).
    //
    // At 16 KB it holds a quarter of them, which must take about a quarter of
    // the time, not a sixteenth.
    for (head, part, tail, count) in [
        ("", "x{", "}", 31_000),
        ("x", "{1", "", 31_000),
        ("", "(", "", 60_000),
        ("", "a|", "", 30_000),
        ("", "^(.*", "", 15_000),
        ("", "[a-z]x?(a|b)+", "", 4_000),
        ("", "(a|b|c)", "", 8_000),
        ("", "[a]*", "x", 15_000),
    ] {
        let line = |size| format!("pkill '{head}{}{tail}'", part.repeat(at(count, size)));
        assert!(line(64 * 1024).len() <= 64 * 1024, "{part}");
        assert_linear(
            &format!("pkill '{head}{part}…{tail}'"),
            Shell::Posix,
            &posix(),
            line,
        );
    }
}

/// Returns `f(){ OPEN×depth f; ×calls CLOSE×depth }`: a body nested `depth`
/// deep.
pub(crate) fn nested(open: &str, close: &str, depth: usize, calls: usize) -> String {
    format!(
        "f(){{ {}{}{} }}",
        open.repeat(depth),
        "f; ".repeat(calls),
        close.repeat(depth)
    )
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn the_fork_bomb_scan_reads_many_words_and_functions_in_linear_time() {
    let _serial = serial();
    // A loop over thousands of words in a function body, and thousands of
    // functions that call each other in one cycle.
    //
    // At 64 KB each holds the count written here (`at`), and at 16 KB a quarter
    // of it.
    let cycle = |size| {
        let count = at(2_400, size);
        (0..count).fold(String::new(), |mut line, at| {
            let _ = write!(
                line,
                "f{at}(){{ f{} & f{}; }}; ",
                (at + 1) % count,
                at * 7 % count
            );
            line
        })
    };
    let lines: [(&str, Maker); 2] = [
        ("f() { for x in a …; do f & done; }", &|size| {
            format!(
                "f() {{ for x in {}; do f & done; }}",
                "a ".repeat(at(30_000, size))
            )
        }),
        ("f0(){ f1 & f0; }; …", &cycle),
    ];
    for (what, line) in lines {
        assert!(line(64 * 1024).len() <= 64 * 1024, "{what}");
        assert_linear(what, Shell::Posix, &posix(), line);
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn the_fork_bomb_scan_reads_nested_functions_quickly() {
    let _serial = serial();
    // Each line is as deep as the guard reads, or deeper.
    //
    // Its time is set by the depth, not by the length, so it is held to a fixed
    // bound. An optimized build here takes a twentieth of it or less.
    let linux = posix();
    let slow = Duration::from_millis(500);
    let lines = [
        format!("{}f & {}", "f(){ ".repeat(390), "; }".repeat(390)),
        format!("{}{}", "f(){ f & ".repeat(390), "}; ".repeat(390)),
        format!("{}f; {}", "f(){ ".repeat(1_000), "; }".repeat(1_000)),
        format!(
            "f() {{ {}f & {}; }}",
            "{ ".repeat(1_500),
            "echo x; ".repeat(2_500)
        ),
        format!("f() {{ {}{}f & }}", "{ ".repeat(1_500), "f; ".repeat(5_000)),
    ];
    // A body of balanced `if`, `while` and `( )` nested near the depth limit,
    // with thousands of calls to the function inside it. A read that climbs
    // from each call takes minutes; the limit is loose so that a slow or
    // busy machine does not trip it.
    let deep = [
        nested("if true; then ", "fi; ", 390, 15_000),
        nested("while true; do ", "done; ", 390, 15_000),
        nested("( ", ") ", 390, 15_000),
        // Loops over a word known when it runs, each call checked against
        // the variable of each.
        format!(
            "f(){{ {}{}{} }}",
            "for d in $x; do ".repeat(390),
            "f \"$d\" & ".repeat(15_000),
            "done; ".repeat(390)
        ),
    ];
    let limits = lines
        .iter()
        .map(|line| (line, slow))
        .chain(deep.iter().map(|line| (line, slow * 8)));
    for (line, limit) in limits {
        let took = took(line, Shell::Posix, &linux);
        assert!(
            under(&head(line), took, limit),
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
fn the_process_rules_read_long_patterns_and_pipelines_in_linear_time() {
    let _serial = serial();
    // Each line: the shell, the head, the part repeated, the tail, and the
    // count a line of 64 KB holds (`at`).
    //
    // At 16 KB it holds a quarter of them, which must take about a quarter of
    // the time, not a sixteenth. In a long pipeline most of the time is the
    // parser's, not the rules'.
    let windows = windows();
    for (shell, head, part, tail, count) in [
        (
            Shell::PowerShell,
            "Stop-Process -Name '",
            "*",
            "zz'",
            60_000,
        ),
        (Shell::Cmd, "taskkill /IM ", "*?", "q", 30_000),
        (Shell::PowerShell, "Stop-Process -Name '", "[", "'", 60_000),
        (
            Shell::PowerShell,
            "Stop-Process -Name '",
            "[a]",
            "'",
            20_000,
        ),
        (Shell::PowerShell, "gps", "|kill", "", 12_000),
        (
            Shell::PowerShell,
            "Get-Process",
            " | Stop-Process",
            "",
            4_000,
        ),
    ] {
        let line = |size| format!("{head}{}{tail}", part.repeat(at(count, size)));
        assert!(line(64 * 1024).len() <= 64 * 1024, "{head}{part}");
        assert_linear(&format!("{head}{part}…{tail}"), shell, &windows, line);
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn the_process_rules_read_few_wildcards_and_nested_listings_quickly() {
    let _serial = serial();
    // A few wildcards, and listings nested inside the arguments of a
    // `Stop-Process`.
    //
    // The wildcards are as many as make a matcher that backtracks take seconds.
    // Each is read once, and nothing below another command is read again. Their
    // time is set by a count or a depth, not by the length. So each is held to
    // a fixed bound, which an optimized build here takes a fiftieth of or less.
    // Most of the time of a deep listing is the parser's, so its bound is
    // looser.
    let windows = windows();
    let slow = Duration::from_millis(500);
    let wildcards = [
        (
            Shell::PowerShell,
            format!("Stop-Process -Name '{}zz'", "*".repeat(26)),
        ),
        (Shell::Cmd, format!("taskkill /IM {}q", "*".repeat(30))),
    ];
    let listings = [
        (Shell::PowerShell, listing_chain(50)),
        (Shell::PowerShell, listing_chain(300)),
        (Shell::PowerShell, listing_chain(1_600)),
        (
            Shell::PowerShell,
            format!(
                "Stop-Process -InputObject {}x{}",
                "(Get-Process ".repeat(2_000),
                ")".repeat(2_000)
            ),
        ),
        (
            Shell::PowerShell,
            format!(
                "Stop-Process -InputObject {}x{}",
                "(Get-Process | ".repeat(1_600),
                ")".repeat(1_600)
            ),
        ),
    ];
    let limits = wildcards
        .iter()
        .map(|row| (row, slow))
        .chain(listings.iter().map(|row| (row, slow * 8)));
    for ((shell, line), limit) in limits {
        assert!(line.len() <= 64 * 1024, "{}", line.len());
        let took = took(line, *shell, &windows);
        assert!(
            under(&head(line), took, limit),
            "{shell:?} {} bytes took {took:?}",
            line.len()
        );
    }
}
