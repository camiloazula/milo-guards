//! The raw scan of Ruby, and the reason `refusal` gives, read a text of
//! 256 KB in time linear in its length: a run of embedded documents that
//! never end (`=begin` on every line) once took seconds, each `=begin`
//! looking for its `=end` again. `just timing` runs this binary alone in an
//! optimized build. Every test of the reader that reads the clock is here.
//!
//! The time is measured here: the crate keeps no clock.

#![allow(
    clippy::disallowed_methods,
    reason = "the reader keeps no clock; only this test times it, to catch a quadratic read"
)]

use std::time::{Duration, Instant};

/// Far above what a linear read of this size takes, far below a quadratic one.
const LIMIT: Duration = Duration::from_secs(2);

/// Whether `took` is under `LIMIT`, saying on standard output how near it
/// came, as `timing: 41.0% <the row>` (CONTRIBUTING.md).
#[allow(
    clippy::disallowed_macros,
    reason = "a timing test prints each row's time, for the timing job's log"
)]
fn under(what: &str, took: Duration) -> bool {
    let share = took.as_secs_f64() / LIMIT.as_secs_f64();
    println!(
        "timing: {:5.1}% {took:.1?} of {LIMIT:?}: {what}",
        share * 100.0
    );
    took < LIMIT
}

#[cfg(feature = "ruby")]
#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn documents_that_never_end_are_scanned_in_a_bound() {
    use milo_guards_code::testing;
    use milo_guards_code::{refusal, Language};
    for (name, unit) in [
        ("a document opened on every line", "=begin\n"),
        (
            "documents ended where the grammar ends them",
            "=begin\n=end\n",
        ),
        ("documents with text", "=begin\nx = 1\n"),
    ] {
        let text = unit.repeat((256 << 10) / unit.len());
        let started = Instant::now();
        let _ = testing::ruby_raw(&text);
        let took = started.elapsed();
        assert!(under(&format!("{name}, raw"), took), "{name}: {took:?}");
        let started = Instant::now();
        let _ = refusal(Language::Ruby, &text);
        let took = started.elapsed();
        assert!(under(&format!("{name}, refusal"), took), "{name}: {took:?}");
    }
}

/// Code at the reader's length limit, the costliest shapes measured when the
/// limit rose from 3 KiB to 64 KiB (see "The length limit" in
/// `docs/design/code.md`), is read and understood in a bound, each call on a
/// thread of 1 MiB: a plain chain of calls (the slowest), a run of comment
/// lines in a block, `await` read as a name between operators with a list's
/// element every few units, Python the grammar reads two ways at once, a
/// bracket nested to the most the scan lets through on the first line of
/// many, a Ruby document opened on every line, and each shape with a real
/// head and with a half of the code as plain lines before it. Each is read,
/// or stopped by the budget, in time that grows with the code, not with its
/// square: a quadratic read of 64 KiB takes minutes.
#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
#[allow(
    clippy::disallowed_types,
    reason = "the readings run on a thread of 1 MiB, as a caller's may"
)]
fn code_at_the_length_limit_is_read_in_a_bound() {
    use milo_guards_code::Language::{self, JavaScript, Python, Ruby};
    use milo_guards_code::{read, understand, MAX_LEN};

    let nested = format!("x = {}a{}\n", "(".repeat(399), ")".repeat(399));
    let comments = format!("    #{}\n", "c".repeat(72));
    let rows: [(&str, Language, &str, &str); 11] = [
        ("a chain of calls", JavaScript, "x = a", ".b()"),
        ("a chain of members", Python, "x = a", ".b"),
        (
            "comment lines in a block",
            Python,
            "def f():\n    x = 1\n",
            &comments,
        ),
        ("comment lines at the top", Python, "", "# cccccccccc\n"),
        (
            "`await` between operators",
            JavaScript,
            "",
            "- await - await [a,a]",
        ),
        ("`await` before a slash", JavaScript, "", "(await /"),
        ("stars after operators", Python, "", "+*a"),
        ("starred names in a list", Python, "x = [", "*a, "),
        ("brackets nested deep, line after line", Python, "", &nested),
        (
            "brackets nested deep, line after line",
            JavaScript,
            "",
            &nested,
        ),
        ("a document opened on every line", Ruby, "", "=begin\n"),
    ];
    let real_head = "import os\nimport sys\n\n\ndef main(argv):\n    return os.getcwd()\n\n\n";
    let plain = "x = 1\n";
    for (name, language, head, unit) in rows {
        for (label, before) in [
            ("", String::new()),
            (" after a head", real_head.to_string()),
            (
                " after plain lines",
                plain.repeat(MAX_LEN / 2 / plain.len()),
            ),
        ] {
            let tail = if matches!(unit, ".b()" | ".b" | "*a, ") {
                "\n"
            } else {
                ""
            };
            let size = MAX_LEN - before.len() - head.len() - tail.len() - 8;
            let code = format!("{before}{head}{}{tail}", unit.repeat(size / unit.len()));
            assert!(code.len() <= MAX_LEN, "{name}: {} bytes", code.len());
            let what = format!("{name}{label}, {language:?}, {} bytes", code.len());
            let (took_read, took_understood) = std::thread::Builder::new()
                .stack_size(1 << 20)
                .spawn(move || {
                    let started = Instant::now();
                    let _ = read(language, &code);
                    let took_read = started.elapsed();
                    let started = Instant::now();
                    let _ = understand(language, &code);
                    (took_read, started.elapsed())
                })
                .unwrap()
                .join()
                .unwrap();
            assert!(
                under(&format!("{what}, read"), took_read),
                "{what}: {took_read:?}"
            );
            assert!(
                under(&format!("{what}, understand"), took_understood),
                "{what}: {took_understood:?}"
            );
        }
    }
}
