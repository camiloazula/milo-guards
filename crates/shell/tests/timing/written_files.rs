//! Timing of the files a wrapper writes output to, and files written then run.

use crate::common::lines::{many_chdirs, Shape, CHDIR_SHAPES};
use crate::common::{
    assert_within, filled, posix, steady_by, windows, Maker, STAGE_SIZES, STEADY_SIZES,
};
use crate::noise::paths_for;
use crate::{assert_linear, serial, took};
use milo_guards_shell::Shell;
use std::fmt::Write as _;
use std::time::Duration;

// ---- the files a wrapper writes its output to ----

/// Returns distinct options `option`, each naming a file of its own, in
/// about `size` bytes.
pub(crate) fn distinct(option: &str, size: usize) -> String {
    let mut words = String::new();
    for at in 0.. {
        let word = format!("{option} a{at} ");
        if words.len() + word.len() > size - 40 {
            break;
        }
        words.push_str(&word);
    }
    words
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn the_files_a_wrapper_names_are_told_apart_in_linear_time() {
    let _serial = serial();
    let (shell, paths) = (Shell::Posix, posix());
    // `script` reads its options both ways `-F` reads, and keeps each file
    // once, by a set of those it has, not a pass over them all.
    assert_linear("script -c ls -O a0 -O a1 …", shell, &paths, |size| {
        format!("script -c ls {}", distinct("-O", size))
    });
    assert_linear("strace -o a0 -o a1 … ls", shell, &paths, |size| {
        format!("strace {}ls", distinct("-o", size))
    });
}

// ---- files written and then run ----

/// Checks that each run on a line costs a bounded amount, whatever the line
/// writes.
///
/// So a long line that writes by patterns and runs scripts is read in time that
/// grows with its length. If each run were matched against every pattern, with
/// each extension, a line of 24 KB would take seconds in an optimized build. In
/// a debug build it would take minutes.
#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
#[allow(clippy::too_many_lines, reason = "a table of rows, one each")]
fn many_pattern_writes_and_many_runs_are_read_in_linear_time() {
    let _serial = serial();
    // A write by a pattern costs the guard more than a write by a name
    // whatever the runs are (about 0.1 ms in an optimized build).
    // A write and a run, each `#` in them the number of the pair: distinct
    // patterns, written out one after another.
    let numbered = |write: &str, run: &str, size: usize| {
        let mut line = String::new();
        let mut number = 0;
        loop {
            let next = format!("{write}{run}").replace('#', &number.to_string());
            if line.len() + next.len() > size {
                return line;
            }
            line += &next;
            number += 1;
        }
    };
    let star_name = format!("{}b", "a*".repeat(28));
    let backtracks = format!("sc *a*a*a*a*a*a*a*b x;.\\{};", "a".repeat(40));
    let star_write = format!("sc *{star_name}# x;");
    let lines: [(Shell, &str, Maker); 11] = [
        (
            Shell::PowerShell,
            "a pattern and a run, repeated",
            &|size| filled("sc *a x;.\\b;", size, 0),
        ),
        (Shell::PowerShell, "a pattern that backtracks", &|size| {
            filled(&backtracks, size, 0)
        }),
        (
            Shell::PowerShell,
            "a pattern and a run of a script",
            &|size| filled("sc *a x;.\\b.ps1;", size, 0),
        ),
        (
            Shell::PowerShell,
            "distinct patterns, each before a run",
            &|size| numbered("sc *a# x;", ".\\b;", size),
        ),
        (
            Shell::PowerShell,
            "patterns that backtrack, distinct",
            &|size| numbered(&star_write, ".\\aaaaaaaaaaaaaaaaaaaaaaaa;", size),
        ),
        (
            Shell::PowerShell,
            "a name only known when it runs, repeated",
            &|size| filled("sc a.txt,$x y;.\\b;", size, 0),
        ),
        (
            Shell::PowerShell,
            "a pattern and a run of a long name",
            &|size| format!("sc *a x;.\\{}", "a".repeat(size - 20)),
        ),
        (
            Shell::PowerShell,
            "a long pattern and a run of a long name",
            &|size| {
                format!(
                    "sc *{} x;.\\{}",
                    "a*".repeat(size / 8),
                    "a".repeat(size / 2)
                )
            },
        ),
        (Shell::Posix, "tee a pattern, repeated", &|size| {
            filled("tee *a;./b;", size, 0)
        }),
        (Shell::Posix, "a redirect to a pattern, repeated", &|size| {
            filled("echo x > *a; bash b;", size, 0)
        }),
        (
            Shell::Posix,
            "distinct patterns, each before a run",
            &|size| numbered("echo x > *a#;", " bash b;", size),
        ),
    ];
    for (shell, what, line) in lines {
        let paths = if shell == Shell::Posix {
            posix()
        } else {
            windows()
        };
        assert_linear(&format!("{what} in {shell:?}"), shell, &paths, line);
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn the_files_database_clients_write_are_read_in_linear_time() {
    let _serial = serial();
    let (shell, paths) = (Shell::Posix, posix());
    // Each client's statements are read once more for the files it writes,
    // and each run is looked up in what the line writes.
    assert_linear(
        "sqlite3 x.db '.output r0.sh'; sh r0.sh; …",
        shell,
        &paths,
        |size| {
            let mut line = String::new();
            for at in 0.. {
                let part = format!("sqlite3 x.db '.output r{at}.sh'; sh r{at}.sh; ");
                if line.len() + part.len() > size {
                    break;
                }
                line.push_str(&part);
            }
            line
        },
    );
    // Many clients, each running a program that writes a file, and a run of
    // each: every program is read once more for what it writes.
    assert_linear(
        "sqlite3 x.db '.shell echo x > r0.sh'; sh r0.sh; …",
        shell,
        &paths,
        |size| {
            let mut line = String::new();
            for at in 0.. {
                let part = format!("sqlite3 x.db '.shell echo x > r{at}.sh'; sh r{at}.sh; ");
                if line.len() + part.len() > size {
                    break;
                }
                line.push_str(&part);
            }
            line
        },
    );
    // One client running many programs that each start a client, and a run.
    assert_linear(
        "sqlite3 x.db \".shell sqlite3 y.db '.output r0.sh'\" …; sh r0.sh",
        shell,
        &paths,
        |size| {
            let mut line = String::from("sqlite3 x.db");
            for at in 0.. {
                let part = format!(" \".shell sqlite3 y.db '.output r{at}.sh'\"");
                if line.len() + part.len() + 10 > size {
                    break;
                }
                line.push_str(&part);
            }
            line.push_str("; sh r0.sh");
            line
        },
    );
    // Many clients of one stage that writes many files, and a run.
    //
    // The files are read only to a count, reached between 16 and 24 KB. So the
    // line is held to a bound at each size up to and past it.
    assert_within(
        "a stage of outputs to many clients",
        Duration::from_secs(1),
        &STAGE_SIZES,
        |line| took(line, shell, &paths),
        |size| {
            let mut said = String::new();
            for at in 0..size / 80 {
                let _ = write!(said, "echo '.output {at}.sh'; ");
            }
            let clients = filled("sqlite3 x.db; ", size / 2, 40);
            format!("{{ {said}}} | {{ {clients}}}; sh 0.sh")
        },
    );
}

#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "the guard keeps no clock; only this test times it, to catch a stall"
)]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn commands_variables_and_options_name_are_read_in_linear_time() {
    let _serial = serial();
    // Three shapes that must each be read once.
    //
    // A variable set again before each program that reads it must not copy the
    // list of values at each. The list is shared (`unit::Noted`). A chain of
    // `sg` must not read the rest of the line again at each. Its plain words
    // are the program and its arguments. Each of ssh's settings is a line of
    // its own.
    //
    // Each row is written at the length limit and a quarter as long. The long
    // one takes about four times as long as the short one.
    let distinct = |unit: fn(usize) -> String| {
        move |size: usize| {
            let mut line = String::new();
            for at in 0.. {
                let next = unit(at);
                if line.len() + next.len() > size {
                    break;
                }
                line += &next;
            }
            line
        }
    };
    let posix = paths_for(Shell::Posix);
    let windows = paths_for(Shell::PowerShell);
    assert_linear(
        "PAGER=aN; git log; …",
        Shell::Posix,
        &posix,
        distinct(|at| format!("PAGER=a{at}; git log; ")),
    );
    assert_linear(
        "$env:PAGER=\"aN\"; git log; …",
        Shell::PowerShell,
        &windows,
        distinct(|at| format!("$env:PAGER=\"a{at}\"; git log; ")),
    );
    for unit in ["sg g ", "sg - g -c "] {
        assert_linear(unit, Shell::Posix, &posix, |size| {
            format!("{}ls", unit.repeat(size.saturating_sub(2) / unit.len()))
        });
    }
    let ssh = " -o ProxyCommand=a -o LocalCommand=b";
    assert_linear("ssh -o … host", Shell::Posix, &posix, |size| {
        format!(
            "ssh{} host",
            ssh.repeat(size.saturating_sub(10) / ssh.len())
        )
    });
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_long_sed_script_is_read_in_linear_time() {
    let _serial = serial();
    // The script is split once for each way a delimiter may end a part, and
    // each command it finds is judged once.
    //
    // The rows are a script of many commands, and many files it writes, each
    // different or the same. They also include many words that are expansions,
    // many brackets, and many `-e` scripts.
    let posix = paths_for(Shell::Posix);
    let distinct = |each: fn(usize) -> String| {
        move |size: usize| {
            let mut script = String::new();
            for at in 0.. {
                let next = each(at);
                if script.len() + next.len() + 16 > size {
                    break;
                }
                script.push_str(&next);
            }
            format!("sed -n '{script}p' f")
        }
    };
    assert_linear(
        "sed 's/a/b/;s/a/b/;…' f",
        Shell::Posix,
        &posix,
        distinct(|_| "s/a/b/;".to_string()),
    );
    assert_linear(
        "sed 'w outN\\nw outM\\n…' f",
        Shell::Posix,
        &posix,
        distinct(|at| format!("w out{at}\n")),
    );
    assert_linear(
        "sed 'w out\\nw out\\n…' f",
        Shell::Posix,
        &posix,
        distinct(|_| "w out\n".to_string()),
    );
    assert_linear(
        "sed 'r inN\\nr inM\\n…' f",
        Shell::Posix,
        &posix,
        distinct(|at| format!("r in{at}\n")),
    );
    assert_linear(
        "sed 's/[a/]*[/]/b/;…' f",
        Shell::Posix,
        &posix,
        distinct(|_| "s/[a/]*[/]/b/;".to_string()),
    );
    assert_linear(
        "sed 's/[^/]*$//;…' f",
        Shell::Posix,
        &posix,
        distinct(|_| "s/[^/]*$//;".to_string()),
    );
    assert_linear("sed \"s/$a/$b/;…\" f", Shell::Posix, &posix, |size| {
        let part = "s/$a/$b/;";
        format!("sed \"{}p\" f", filled(part, size, 16))
    });
    // A line of many words is read to a count of them, and no further.
    let held = steady_by(
        "sed -e 's/a/b/' -e 's/a/b/' … f",
        &STEADY_SIZES,
        |line| took(line, Shell::Posix, &posix),
        |size| format!("sed {}f", filled("-e 's/a/b/' ", size, 12)),
    );
    assert!(held.is_ok(), "{}", held.err().unwrap_or_default());
    assert_linear("sed '1{1{1{…' f", Shell::Posix, &posix, |size| {
        format!("sed '{}p' f", filled("1{", size, 16))
    });
    assert_linear(
        "sed 'a text\\n…' f",
        Shell::Posix,
        &posix,
        distinct(|_| "a text\n".to_string()),
    );
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn words_a_value_is_spliced_into_are_read_in_linear_time() {
    let _serial = serial();
    let paths = posix();
    // A value the line sets with several words, put before a variable it does not
    // give.
    //
    // It is in each word of a command, or in a command repeated. The words are
    // counted against the budget of readings. So a longer line is read up to
    // the budget and no further.
    let shapes: [Shape; 4] = [
        ("one command of spliced words", |size| {
            format!("X=\"-T a b c\"; curl{}", filled(" $X$Y", size, 24))
        }),
        ("one command of spliced keys", |size| {
            format!(
                "X=\"-T a b c\"; curl{}",
                filled(" $X$Y/.ssh/id_rsa", size, 24)
            )
        }),
        ("a command repeated", |size| {
            format!(
                "X=\"-T a b c\"; {}",
                filled("curl $X$Y/.ssh/id_rsa u; ", size, 24)
            )
        }),
        ("many values", |size| {
            format!(
                "{}curl{}",
                (0..8).fold(String::new(), |line, at| line
                    + &format!("X=\"-T w{at} b c\"; ")),
                filled(" $X$Y", size, 160)
            )
        }),
    ];
    for (what, line) in shapes {
        assert_linear(what, Shell::Posix, &paths, line);
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn code_of_many_chdirs_is_read_in_linear_time() {
    let _serial = serial();
    // Code of many `chdir`s, held to the ratio `steady_by` holds any row to.
    //
    // The places the code may be in must not be built before they are counted.
    // Built first, each run of `chdir`s from the first holds a copy of its
    // targets. The own test of `src/inline_code/apply.rs` holds that count in
    // every build, and `memory.rs` holds the memory.
    //
    // This row holds only the time. At each size, the code four times as long
    // takes at most ten times as long. The quadratic read takes 5 to 8 times as
    // long, since it is only a part of the line's time. So this row does not
    // tell it from a linear one, only a read much worse than it. The reader
    // reads no code past 64 KiB, so the time grows with the code up to that and
    // stops.
    let paths = posix();
    for (what, head, unit, tail) in CHDIR_SHAPES {
        let held = steady_by(
            what,
            &STEADY_SIZES,
            |line| took(line, Shell::Posix, &paths),
            |size| many_chdirs(head, unit, tail, size),
        );
        assert!(held.is_ok(), "{}", held.err().unwrap_or_default());
    }
}
