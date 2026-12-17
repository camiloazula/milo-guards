//! The costliest shapes at the length limit, read within 256 MB of peak
//! memory. The workspace forbids `unsafe`, so no counting allocator is
//! written here; the peak is the process's own high-water mark of resident
//! memory, which the kernel keeps for everything it holds, tree-sitter's
//! allocations too: `VmHWM` of `/proc/self/status`, where the system has one
//! (Linux, where CI runs `just timing`). Where it has none the test says so
//! and passes: the counts that stop these lines before the grammar reads
//! them are checked in every build (`pre_parse_limits.rs`'s own tests, and
//! `here_documents.rs`, which holds what the guard answers for each line
//! here).
//!
//! `VmHWM` is the peak of the whole process, so before each shape the test
//! writes `5` to `/proc/self/clear_refs`, which resets it to the memory held
//! then: each row is the peak of its own shape. Where that write is refused,
//! each row is an upper bound (the peak of every shape so far).
//!
//! A folder past what the guard follows, kept after a `cd`, was copied into
//! every command after it: a `cd` to 32 KB and 8,100 commands took 286 MB at
//! the length limit, 100 times what the line costs without the folder, and
//! each such line a caller may be handed takes memory with the square of its
//! length. The folder is shared by the commands now and the line takes about
//! 17 MB; `src/unit/tests.rs` counts the copies in every build.
//! `explain` still wrote the folder into each command's explanation, and
//! its tree printed it for each: 420 MB, and 687 MB with the tree's 269 MB of
//! text. The commands share one text of the folder now, the tree writes it
//! once, and both take about 19 MB.
//!
//! Inline code of thousands of `chdir`s took 200 MB (Python and Node; Ruby
//! 64 MB, which is at the bound below, so that row does not tell the old read
//! from the new) at 16 KiB, the reader's length limit then (it is 64 KiB now):
//! the places the code may be in were built, each run of `chdir`s from the
//! first holding a copy of its targets, before they were counted against the
//! twelve there may be, so the memory grew with the square of the `chdir`s. They are counted first
//! now and the line takes about 13 MB; `src/inline_code/apply.rs`'s own test
//! counts what is built in every build.
//!
//! A here-document whose body was `\||` repeated, or any of the other shapes
//! of `common::lines::OPERATOR_RUNS` (the same pipeline of thousands of
//! stages, ending in an error, in a body the grammar reads as code, or after
//! a line that starts with the delimiter, after blanks or not, where it ends
//! the body and reads the rest of the line as code), took 270 MB at 16 KiB and 4 GB at
//! 64 KiB (9 GB for `a|` after `MILOEOF `): the grammar's recovery from the
//! error took memory with the square of the stages. They are counted before
//! the parse now and take a few megabytes.

#![allow(
    clippy::disallowed_methods,
    reason = "the guard keeps no file; only this test reads the peak of its own process's memory"
)]

mod common;

use common::lines::{
    many_chdirs, operator_run, operator_run_is_code, CHDIR_SHAPES, OPERATOR_HOLDERS, OPERATOR_RUNS,
};
use milo_guards_core::Paths;
use milo_guards_shell::{explain, judge, Shell};

/// The most memory, in kilobytes, the readings may bring the process to.
const MOST_KB: usize = 256 * 1000;

/// The kilobytes of the peak the text of `/proc/self/status` says.
fn peak_kb(status: &str) -> Option<usize> {
    status
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))
        .and_then(|rest| rest.trim().strip_suffix("kB"))
        .and_then(|number| number.trim().parse().ok())
}

/// The peak, in kilobytes, of the memory the process holds while a thread of
/// 1 MiB (as a caller's may be) reads `line`, or `before` where the system
/// does not say.
fn peak_reading(line: String, paths: &Paths, before: usize) -> usize {
    peak_of(line, paths, before, |line, paths| {
        let _ = judge(line, Shell::Posix, paths);
    })
}

/// The peak, in kilobytes, of the memory the process holds while a thread of
/// 1 MiB runs `read` on `line`, or `before` where the system does not say.
#[allow(
    clippy::disallowed_types,
    reason = "the readings run on a thread of 1 MiB, as a caller's may"
)]
#[allow(
    clippy::unwrap_used,
    reason = "a test helper: a thread that cannot start or panics fails the test"
)]
fn peak_of(line: String, paths: &Paths, before: usize, read: fn(&str, &Paths)) -> usize {
    // The tests run in parallel and the peak is the process's: one reading
    // at a time, from its reset to its read, so no row holds another's.
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // Reset the peak to what the process holds now (Linux, `5`).
    let _ = std::fs::write("/proc/self/clear_refs", "5");
    let paths = paths.clone();
    std::thread::Builder::new()
        .stack_size(1 << 20)
        .spawn(move || read(&line, &paths))
        .unwrap()
        .join()
        .unwrap();
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .as_deref()
        .and_then(peak_kb)
        .unwrap_or(before)
}

#[test]
fn peak_kb_reads_the_line_the_kernel_writes() {
    let status = "Name:\tmemory\nVmPeak:\t  900000 kB\nVmHWM:\t   12345 kB\nVmRSS:\t   10000 kB\n";
    assert_eq!(peak_kb(status), Some(12_345));
    assert_eq!(peak_kb("Name:\tmemory\n"), None);
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "memory: `just timing` runs it in an optimized build"
)]
#[allow(
    clippy::disallowed_macros,
    reason = "a memory test prints each row's peak, for the timing job's log"
)]
fn the_costliest_shapes_at_the_length_limit_stay_within_256_mb() {
    let Some(before) = std::fs::read_to_string("/proc/self/status")
        .ok()
        .as_deref()
        .and_then(peak_kb)
    else {
        println!("memory: skipped, this system has no /proc/self/status");
        return;
    };
    let paths = common::posix();
    for holder in OPERATOR_HOLDERS {
        for unit in OPERATOR_RUNS {
            // A body of text is a literal: not a shape the count stops.
            if !operator_run_is_code(holder, unit) {
                continue;
            }
            let line = operator_run(holder, unit, 64 * 1024);
            let at = format!("{:?} in {:?}, {} bytes", unit, holder.0, line.len());
            let peak = peak_reading(line, &paths, before);
            println!(
                "memory: {:5.1}% {peak} kB of {MOST_KB} kB: {at}",
                f64::from(u32::try_from(peak).unwrap_or(u32::MAX)) * 100.0
                    / f64::from(u32::try_from(MOST_KB).unwrap_or(u32::MAX))
            );
            assert!(peak <= MOST_KB, "{at}: peak {peak} kB");
        }
    }
    // The traps that set the variables Ruby loads code through, which gave
    // each command after them the values of each trap: 4 GB at 64 KiB.
    for (what, line) in common::lines::loader_trap_runs(64 * 1024) {
        let at = format!("{what}, {} bytes", line.len());
        let peak = peak_reading(line, &paths, before);
        println!("memory: {peak} kB of {MOST_KB} kB: {at}");
        assert!(peak <= MOST_KB, "{at}: peak {peak} kB");
    }
    // The patterns of rspec whose braces were copied into each of their
    // alternatives: 890 MB at 64 KiB, and the values whose empty alternatives
    // were not counted.
    for (what, line) in common::lines::rspec_pattern_shapes(64 * 1024) {
        let at = format!("{what}, {} bytes", line.len());
        let peak = peak_reading(line, &paths, before);
        println!("memory: {peak} kB of {MOST_KB} kB: {at}");
        assert!(peak <= MOST_KB, "{at}: peak {peak} kB");
    }
}

/// The most memory, in kilobytes, a line with a long folder after a `cd` may
/// bring the process to: 17 MB measured, 286 MB when every command held a copy.
const MOST_KB_FOLDER: usize = 64 * 1000;

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "memory: `just timing` runs it in an optimized build"
)]
#[allow(
    clippy::disallowed_macros,
    reason = "a memory test prints each row's peak, for the timing job's log"
)]
fn a_long_folder_kept_after_a_cd_is_held_once_not_for_every_command() {
    let Some(before) = std::fs::read_to_string("/proc/self/status")
        .ok()
        .as_deref()
        .and_then(peak_kb)
    else {
        println!("memory: skipped, this system has no /proc/self/status");
        return;
    };
    let paths = common::posix();
    let folder = "a".repeat(32 * 1024);
    let rows = [
        ("cd <32 KB>; ls; …", format!("cd /{folder}; "), "ls; "),
        (
            "cd <32 KB> || true; ls; …",
            format!("cd /{folder} || true; "),
            "ls; ",
        ),
        (
            "M=<32 KB>; cd \"$M\"; ls; …",
            format!("M=/{folder}; cd \"$M\"; "),
            "ls; ",
        ),
        (
            "cd \"$HOME<32 KB>\"; ls; …",
            format!("cd \"$HOME/{folder}\"; "),
            "ls; ",
        ),
        (
            "cd <32 KB>; touch x; cat y; …",
            format!("cd /{folder}; "),
            "touch x; cat y; ",
        ),
    ];
    for (what, enter, unit) in rows {
        let line = format!(
            "{enter}{}",
            unit.repeat((64 * 1024 - enter.len()) / unit.len())
        );
        let at = format!("{what}, {} bytes", line.len());
        let peak = peak_reading(line.clone(), &paths, before);
        println!(
            "memory: {:5.1}% {peak} kB of {MOST_KB_FOLDER} kB: {at}",
            f64::from(u32::try_from(peak).unwrap_or(u32::MAX)) * 100.0
                / f64::from(u32::try_from(MOST_KB_FOLDER).unwrap_or(u32::MAX))
        );
        assert!(peak <= MOST_KB_FOLDER, "{at}: peak {peak} kB");
        // `explain`, and the tree it prints, hold the folder once too: they
        // took 420 MB and 687 MB (269 MB of text) when each unit held a copy.
        let peak = peak_of(line, &paths, before, |line, paths| {
            let _ = explain(line, Shell::Posix, paths).to_string();
        });
        println!(
            "memory: {:5.1}% {peak} kB of {MOST_KB_FOLDER} kB: explain and its tree, {at}",
            f64::from(u32::try_from(peak).unwrap_or(u32::MAX)) * 100.0
                / f64::from(u32::try_from(MOST_KB_FOLDER).unwrap_or(u32::MAX))
        );
        assert!(peak <= MOST_KB_FOLDER, "explain, {at}: peak {peak} kB");
    }
}

/// The most memory, in kilobytes, a line of code that is only `chdir`s may
/// bring the process to: 13 MB measured, 200 MB when the places were built
/// before they were counted (Ruby's row, 64 MB then, is no tighter than the
/// bound).
const MOST_KB_CHDIRS: usize = 64 * 1000;

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "memory: `just timing` runs it in an optimized build"
)]
#[allow(
    clippy::disallowed_macros,
    reason = "a memory test prints each row's peak, for the timing job's log"
)]
fn code_of_many_chdirs_is_read_without_building_every_place_it_may_be_in() {
    let Some(before) = std::fs::read_to_string("/proc/self/status")
        .ok()
        .as_deref()
        .and_then(peak_kb)
    else {
        println!("memory: skipped, this system has no /proc/self/status");
        return;
    };
    let paths = common::posix();
    for (what, head, unit, tail) in CHDIR_SHAPES {
        // The code the reader reads is at most 64 KiB, the line's own limit;
        // the head and the tail are within it.
        let line = many_chdirs(head, unit, tail, 64 * 1024);
        let at = format!("{what}, {} bytes", line.len());
        let peak = peak_reading(line, &paths, before);
        println!(
            "memory: {:5.1}% {peak} kB of {MOST_KB_CHDIRS} kB: {at}",
            f64::from(u32::try_from(peak).unwrap_or(u32::MAX)) * 100.0
                / f64::from(u32::try_from(MOST_KB_CHDIRS).unwrap_or(u32::MAX))
        );
        assert!(peak <= MOST_KB_CHDIRS, "{at}: peak {peak} kB");
    }
}
