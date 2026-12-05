//! The costliest shapes at the length limit, read within 256 MB of peak
//! memory. The workspace forbids `unsafe`, so no counting allocator is
//! written here; the peak is the process's own high-water mark of resident
//! memory, which the kernel keeps for everything it holds, tree-sitter's
//! allocations too: `VmHWM` of `/proc/self/status`, where the system has one
//! (Linux, where CI runs `just timing`). Where it has none the test says so
//! and passes: the counts that stop these lines before the grammar reads
//! them are checked in every build (`tangled.rs`'s own tests, and
//! `here_documents.rs`, which holds what the guard answers for each line
//! here).
//!
//! `VmHWM` is the peak of the whole process, so before each shape the test
//! writes `5` to `/proc/self/clear_refs`, which resets it to the memory held
//! then: each row is the peak of its own shape. Where that write is refused,
//! each row is an upper bound (the peak of every shape so far).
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

use common::lines::{operator_run, operator_run_is_code, OPERATOR_HOLDERS, OPERATOR_RUNS};
use milo_guards_shell::{classify, Shell};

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
    clippy::disallowed_types,
    reason = "the readings run on a thread of 1 MiB, as a caller's may"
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
            // Reset the peak to what the process holds now (Linux, `5`).
            let _ = std::fs::write("/proc/self/clear_refs", "5");
            let paths = paths.clone();
            std::thread::Builder::new()
                .stack_size(1 << 20)
                .spawn(move || {
                    let _ = classify(&line, Shell::Posix, &paths);
                })
                .unwrap()
                .join()
                .unwrap();
            let peak = std::fs::read_to_string("/proc/self/status")
                .ok()
                .as_deref()
                .and_then(peak_kb)
                .unwrap_or(before);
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
        let _ = std::fs::write("/proc/self/clear_refs", "5");
        let paths = paths.clone();
        std::thread::Builder::new()
            .stack_size(1 << 20)
            .spawn(move || {
                let _ = classify(&line, Shell::Posix, &paths);
            })
            .unwrap()
            .join()
            .unwrap();
        let peak = std::fs::read_to_string("/proc/self/status")
            .ok()
            .as_deref()
            .and_then(peak_kb)
            .unwrap_or(before);
        println!("memory: {peak} kB of {MOST_KB} kB: {at}");
        assert!(peak <= MOST_KB, "{at}: peak {peak} kB");
    }
}
