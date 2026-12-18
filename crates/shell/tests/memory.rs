//! The costliest shapes at the length limit, read within 256 MB of peak memory.
//!
//! The workspace forbids `unsafe`, so the test writes no counting allocator. It
//! reads the process's own high-water mark of resident memory instead. The
//! kernel keeps that mark for everything the process holds, tree-sitter's
//! allocations too.
//!
//! The mark is `VmHWM` in `/proc/self/status`, where the system has one, as on
//! Linux, where CI runs `just timing`. Where the system has none, the test says
//! so and passes. The counts that stop these lines before the grammar reads
//! them are checked in every build anyway:
//! - by the own tests of `pre_parse_limits.rs`;
//! - by `here_documents.rs`, which holds what the guard answers for each line
//!   here.
//!
//! `VmHWM` is the peak of the whole process. So before each shape, the test
//! writes `5` to `/proc/self/clear_refs`, which resets the mark to the memory
//! held then. Each row is then the peak of its own shape. Where that write is
//! refused, each row is an upper bound: the peak of every shape so far.
//!
//! Each test below guards against one way the memory could grow with the square
//! of the line.
//!
//! A long folder kept after a `cd` must be held once, shared by the commands
//! after it. With a `cd` to 32 KB and 8,100 commands, a copy in each command
//! takes 286 MB. That is 100 times the line without the folder. Shared, the
//! line takes about 17 MB. `src/unit/tests.rs` counts the copies in every
//! build.
//!
//! `explain` must also write the folder once, and so must the tree it prints. A
//! copy for each command takes 420 MB, and 687 MB with the tree's 269 MB of
//! text. Shared, both take about 19 MB.
//!
//! Inline code of thousands of `chdir`s must be counted before the places the
//! code may be in are built. At most twelve places are kept. Built first, each
//! run of `chdir`s from the first holds a copy of its targets. At 16 KiB that
//! takes 200 MB for Python and Node, and 64 MB for Ruby. Counted first, the
//! line takes about 13 MB. Ruby's 64 MB is at the bound below, so that row
//! cannot tell the two apart. The own test of `src/inline_code/apply.rs` counts
//! what is built in every build.
//!
//! A here-document body that is `\||` repeated must be counted before the
//! parse. So must each other shape of `common::lines::OPERATOR_RUNS`. Each is
//! the same pipeline of thousands of stages, ending in an error. It sits in a
//! body the grammar reads as code, or after a line that starts with the
//! delimiter. Such a line ends the body, with blanks before the delimiter or
//! not, and the rest of it is read as code. Uncounted, the grammar's recovery
//! from the error takes 270 MB at 16 KiB and 4 GB at 64 KiB. For `a|` after
//! `MILOEOF ` it takes 9 GB. Counted, these lines take a few megabytes.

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

/// Returns the kilobytes of the peak the text of `/proc/self/status` says.
fn peak_kb(status: &str) -> Option<usize> {
    status
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))
        .and_then(|rest| rest.trim().strip_suffix("kB"))
        .and_then(|number| number.trim().parse().ok())
}

/// Returns the peak, in kilobytes, of the memory the process holds while `line` is
/// read.
///
/// The reading runs on a thread of 1 MiB, as a caller's may. Where the system
/// does not say the peak, the answer is `before`.
fn peak_reading(line: String, paths: &Paths, before: usize) -> usize {
    peak_of(line, paths, before, |line, paths| {
        let _ = judge(line, Shell::Posix, paths);
    })
}

/// Measures the peak memory, in kilobytes, while a 1 MiB thread runs `read` on
/// `line`.
///
/// The answer is `before` where the system does not say.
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
    // The traps that set the variables Ruby loads code through. Each command
    // after them must not get the values of each trap, which takes 4 GB at 64
    // KiB.
    for (what, line) in common::lines::loader_trap_runs(64 * 1024) {
        let at = format!("{what}, {} bytes", line.len());
        let peak = peak_reading(line, &paths, before);
        println!("memory: {peak} kB of {MOST_KB} kB: {at}");
        assert!(peak <= MOST_KB, "{at}: peak {peak} kB");
    }
    // The patterns of rspec, whose braces must not be copied into each of their
    // alternatives: that takes 890 MB at 64 KiB. The rows also hold values with
    // empty alternatives, which must be counted.
    for (what, line) in common::lines::rspec_pattern_shapes(64 * 1024) {
        let at = format!("{what}, {} bytes", line.len());
        let peak = peak_reading(line, &paths, before);
        println!("memory: {peak} kB of {MOST_KB} kB: {at}");
        assert!(peak <= MOST_KB, "{at}: peak {peak} kB");
    }
}

/// The most memory, in kilobytes, a line with a long folder after `cd` may
/// take.
///
/// It measures 17 MB. A copy of the folder in every command would take 286 MB.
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
        // `explain`, and the tree it prints, must hold the folder once too. A
        // copy for each unit takes 420 MB, and 687 MB with 269 MB of text.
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
/// take.
///
/// It measures 13 MB. Building the places before counting them takes 200 MB.
/// Ruby's row took 64 MB that way, which this bound does not catch.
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
