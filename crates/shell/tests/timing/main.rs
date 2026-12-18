//! The time the shell guard takes over the worst lines it is given.
//!
//! Every test of the guard that reads the clock is here, and no other test file
//! reads it. These are timed, so they run one at a time (`SERIAL`). They are in
//! a binary of their own, which `just timing` runs alone in an optimized build.
//! A clock read while other tests hammer the cores measures the machine, not
//! the guard.
//!
//! What the guard answers for each of these lines is checked beside the rules,
//! in every build. Here only the time is.

#[path = "../common/mod.rs"]
mod common;
#[path = "../noise/mod.rs"]
mod noise;

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use common::{assert_linear_by, linear_by, steady_by, STEADY_SIZES};
use milo_guards_shell::{judge, Paths, Shell};

/// Held for the whole of a timed test, so no two are timed at once.
static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Times `judge` on `line`: the best of three runs.
///
/// So a busy machine slows it less.
#[allow(
    clippy::disallowed_methods,
    reason = "the guard keeps no clock; only a test times it, to catch a quadratic read"
)]
fn took(line: &str, shell: Shell, paths: &Paths) -> Duration {
    (0..3)
        .map(|_| {
            let started = Instant::now();
            let _ = judge(line, shell, paths);
            started.elapsed()
        })
        .min()
        .unwrap_or_default()
}

/// Checks that `judge` takes a quarter of the time on a quarter-size line.
///
/// A line read in quadratic time takes sixteen times as long. This is
/// `assert_linear_by`, with the time of [`took`].
fn assert_linear(what: &str, shell: Shell, paths: &Paths, line: impl Fn(usize) -> String) {
    assert_linear_by(what, |line| took(line, shell, paths), line);
}

/// How the time of a row of a timed table grows with its length.
#[derive(Clone, Copy)]
enum Time {
    /// With the length: the row at the length limit takes about four times as
    /// long.
    ///
    /// It is compared with the row a quarter as long, and must not take sixteen
    /// times as long (`assert_linear`).
    Grows,
    /// A row the guard reads up to a count or a budget, and no further.
    ///
    /// Past it, a longer line is no slower. So two lengths do not show how the
    /// time grows below it. At each of [`STEADY_SIZES`], below and past the
    /// count, the row four times as long takes at most ten times as long
    /// (`steady_by`).
    ///
    /// A fixed bound of 250 ms measures the machine. One row goes past it on
    /// GitHub's runner: `${` nested in PowerShell, 263 ms at 2 KB. The slowest
    /// take 30 to 60 ms here. That is within half of the bound on a runner two
    /// to four times slower.
    Stops,
}

use Time::{Grows, Stops};

mod archives_and_clients;
mod cmd_lines;
mod explained;
mod find_and_flags;
mod inline_and_wildcards;
mod long_lines;
mod loops_and_settings;
mod redirects_and_secrets;
mod ruby;
mod shell_variables;
mod stalled_shapes;
mod stop_processes;
mod variables;
mod written_files;

/// What makes a row of a timed table of the size it is given, boxed.
///
/// So a table holds rows that keep what they build from.
type Grown = Box<dyn Fn(usize) -> String>;

impl Time {
    /// Holds the row `line` makes, at its given size, to how its time grows.
    ///
    /// The time of a line is taken by `took`. It says what is wrong if the row
    /// does not hold, so a table names every row that does not.
    fn holds(
        self,
        what: &str,
        took: impl Fn(&str) -> Duration,
        line: impl Fn(usize) -> String,
    ) -> Result<(), String> {
        match self {
            Grows => linear_by(what, took, line),
            Stops => steady_by(what, &STEADY_SIZES, took, line),
        }
    }
}
