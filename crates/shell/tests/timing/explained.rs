//! Timing of `judge`, `explain` and the tree it draws over the lines `robust/` reads.

use crate::common::lines::{
    deep_traps, dotglob_loops, exec_options_then_redirects, homes_from_the_working_folder,
    input_redirects_over_many_units, long_alias, nested_outputs, numbered, open_bracket_shapes,
    open_brackets, variable_chain, wide_traps, wrapper_shapes, EXTENDED_GLOB, HOME_FROM_PWD,
    OUTPUT_SHAPES, PACKAGE_RUNNERS, VARIABLE_COPIES,
};
use crate::common::{
    assert_linear_by, at, filled, head, linear_by, posix, steady_by, under, Maker, STEADY_SIZES,
};
use crate::{assert_linear, serial, took};
use milo_guards_shell::{explain, judge, Paths, Shell};
use std::time::{Duration, Instant};

// ---- `judge`, `explain` and the tree it draws, over the lines `robust/` reads ----

/// Times the slowest of `judge`, `explain` and the tree `explain` draws on
/// `line`.
///
/// Each is the quickest of three runs, and a bound holds for each. The tree is
/// timed apart from the reading it draws, as a caller pays for it apart. It
/// holds every argument of every unit, megabytes for a line read many ways.
#[allow(
    clippy::disallowed_methods,
    reason = "the guard keeps no clock; only a test times it, to catch a quadratic read"
)]
pub(crate) fn took_explained(line: &str, shell: Shell, paths: &Paths) -> Duration {
    let quickest = |run: &mut dyn FnMut() -> Duration| (0..3).map(|_| run()).min();
    let explained = quickest(&mut || {
        let started = Instant::now();
        let _ = explain(line, shell, paths);
        started.elapsed()
    });
    let explanation = explain(line, shell, paths);
    let drawn = quickest(&mut || {
        let started = Instant::now();
        let _ = explanation.to_string();
        started.elapsed()
    });
    [explained, drawn]
        .into_iter()
        .flatten()
        .fold(took(line, shell, paths), Duration::max)
}

/// Runs [`took_explained`] once each, for `steady_by`.
///
/// `steady_by` times a pair again while it is over its ratio.
#[allow(
    clippy::disallowed_methods,
    reason = "the guard keeps no clock; only a test times it, to catch a quadratic read"
)]
pub(crate) fn took_explained_once(line: &str, shell: Shell, paths: &Paths) -> Duration {
    let started = Instant::now();
    let _ = judge(line, shell, paths);
    let classified = started.elapsed();
    let started = Instant::now();
    let explanation = explain(line, shell, paths);
    let explained = started.elapsed();
    let started = Instant::now();
    let _ = explanation.to_string();
    classified.max(explained).max(started.elapsed())
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_long_run_of_open_brackets_is_read_in_linear_time() {
    let _serial = serial();
    // A `[` with no `]` after it is a plain character; reading each one must
    // not scan to the end of the line again.
    for (shell, head, tail, paths) in open_bracket_shapes() {
        assert_linear_by(
            &format!("{head}[[[…{tail} in {shell:?}"),
            |line| took_explained(line, shell, &paths),
            |size| open_brackets(head, tail, size),
        );
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn nested_loops_that_may_turn_on_dotglob_are_read_in_linear_time() {
    let _serial = serial();
    // Each loop body is judged with hidden names matching when the line ever
    // turns that on; that must not scan every loop's text again.
    assert_linear_by(
        "130 loops around echo a; …",
        |line| took_explained(line, Shell::Posix, &posix()),
        dotglob_loops,
    );
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_trap_in_a_substitution_in_a_trap_is_read_in_linear_time() {
    let _serial = serial();
    // A `trap "$(…)"` has its substitution read where it stands.
    //
    // Reading it again inside the trap's script would double the work at each
    // level. The deep line's time is set by its levels, not its length, so it
    // is held to a bound. The wide line's time is set by its word, so it is
    // held to how its time grows.
    let took_deep = took_explained(&deep_traps(), Shell::Posix, &posix());
    assert!(
        under("traps nested deep", took_deep, Duration::from_millis(200)),
        "took {took_deep:?}"
    );
    assert_linear_by(
        "trap \"$(trap \"$(… echo aaa…)\" EXIT)\" EXIT",
        |line| took_explained(line, Shell::Posix, &posix()),
        wide_traps,
    );
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn brace_lists_and_redirects_in_loops_are_read_in_linear_time() {
    let _serial = serial();
    // Brace lists are spelt out only up to a bound, and a redirect in a loop is
    // read with each word in place.
    //
    // A word of many brace lists would make the product of their sizes in
    // words. The arguments of a command are spelt out, each as many words as
    // its lists make. That stops at as many words as a line of its length can
    // hold of its own, and at a count of bytes. The rows are:
    // - many words of many lists;
    // - lists in an option;
    // - lists only known when they run;
    // - programs that read every operand against every other (rsync).
    let each_made = "{a,b}".repeat(8);
    for (head, part, tail) in [
        ("cat ~/.ssh/", "{a,b}", ""),
        ("cat ", "{a,b}", ""),
        ("cp ~/", "{a,b}", " /tmp"),
        ("echo ", "{a,b} ", ""),
        ("echo ", "{1..3} ", ""),
        ("echo ", "{a,$x} ", ""),
        ("bash ", "{-c,x} ", ""),
        ("git ", "{-c,a=b} ", "log"),
        ("mkdir -p ", "src/{a,b}/{c,d} ", ""),
        ("echo ", &format!("{each_made} "), ""),
        ("rm -f ", &format!("{each_made}{each_made} "), ""),
        ("echo ", "{a,b}; echo ", "x"),
        ("sh -c 'echo ", "{a,b} ", "'"),
        ("rsync -a ", "{1..256} ", "host:"),
        ("rsync -a ", "{1..9} ", "host:"),
        ("rsync -a ", "a ", "host:"),
        ("tar czf x.tgz ", "~/{1..256} ", ""),
        ("cat ", "{1..256} ", ""),
        ("cp ", "{1..256} ", "x"),
        ("find . ", "{{1..300},-delete} ", ""),
        ("cat ", "~/.ssh/id_rsa{,{1..300}} ", ""),
        ("git -C ", "{'',} ", "status"),
        ("bash 2>/dev/null ", "{-c,x} ", ""),
        ("echo ", "'{'\\ ", "x"),
        ("echo >/dev/null ", "'{'\\ ", "x"),
        ("echo ", "{'a'\\ ", "x"),
        // A list the grammar cuts after its `{`, nodes that touch, joined
        // as one word however many there are.
        ("echo ", "{$1", ""),
        ("echo ", "{\\{", ""),
        ("echo ", "{\\}", ""),
        ("echo ", "{\\a", ""),
        ("xargs echo ", "{$1", ""),
        ("find . -exec echo ", "{$1", " \\;"),
        ("echo >/dev/null ", "{\\a", ""),
        ("", "node {-e,'1'}; ", ""),
        ("", "python3 {-c,'1'}; ", ""),
        ("", "node -e '1'; ", ""),
        ("", "export {A,B}; ", ""),
        ("", "shopt -u {dotglob,}; ", ""),
        ("", "for a in 1 2 3; do cat < ~/x$a; done; ", ""),
        ("for a in 1 2 3; do ", "cat < ~/x$a; ", "; done"),
    ] {
        assert_linear_by(
            &format!("{head}{part}…"),
            |line| took_explained(line, Shell::Posix, &posix()),
            |size| {
                format!(
                    "{head}{}{tail}",
                    filled(part, size, head.len() + tail.len())
                )
            },
        );
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn short_lines_of_lists_that_make_many_words_are_read_quickly() {
    let _serial = serial();
    // A short line cannot make more words than a line of its length holds.
    //
    // Lists of hundreds of words, many times over, are a few words past the
    // first. A command that reads every operand against every other stays
    // quick.
    for (what, line) in [
        (
            "rsync with 360 lists of 256 words",
            format!("rsync -a {}host:", "{1..256} ".repeat(360)),
        ),
        (
            "tar with 300 lists of 256 words",
            format!("tar czf x.tgz {}", "~/{1..256} ".repeat(300)),
        ),
        (
            "find in find in find, each over 256 places",
            "find {1..256} -exec find {1..256} -exec find {1..256} -exec rm {} \\; \\; \\;"
                .to_string(),
        ),
        (
            "a secret and 300 more words, many times",
            format!("cat {}", "~/.ssh/id_rsa{,{1..300}} ".repeat(100)),
        ),
    ] {
        let took = took_explained(&line, Shell::Posix, &posix());
        assert!(
            under(what, took, Duration::from_millis(250)),
            "{what}: took {took:?}"
        );
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn long_words_of_many_lists_are_read_quickly() {
    let _serial = serial();
    // Words of 700 bytes and sixteen lists of eight make hundreds of long words
    // each.
    //
    // Past what a line spells out, they are read one element at a time. What is
    // spent on them is the line's. So a line of them is read in the time the
    // same bytes of plain words take.
    let word = format!("{}{} ", "a".repeat(700), "{a,b,c,d,e,f,g,h}".repeat(16));
    for (head, tail) in [
        ("rsync -a ~/", "h:"),
        ("curl -T ", " http://h/"),
        ("install ", " /tmp/x"),
        ("tar czf x.tgz ", ""),
        ("cp $HOME/", "/tmp/x"),
        ("zip -r x.zip ", ""),
        ("sed -i s/a/b/ ", ""),
    ] {
        let line = format!(
            "{head}{}{tail}",
            word.repeat((64 * 1024 - head.len() - tail.len()) / word.len())
        );
        let what = format!("{head}… 64 KB of long words with many lists");
        let took = took_explained(&line, Shell::Posix, &posix());
        assert!(
            under(&what, took, Duration::from_millis(500)),
            "{what}: took {took:?}"
        );
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_package_runner_read_two_ways_many_times_is_read_in_linear_time() {
    let _serial = serial();
    for group in PACKAGE_RUNNERS {
        assert_linear_by(
            group,
            |line| took_explained(line, Shell::Posix, &posix()),
            |size| format!("{}rm -rf ~", filled(group, size, "rm -rf ~".len())),
        );
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn scripts_read_from_descriptors_many_times_are_read_in_linear_time() {
    let _serial = serial();
    // A script read from a descriptor is judged by the one redirect the shell
    // opens it with, found by a lookup.
    //
    // It is not judged by every redirect of the line for every script, nor by
    // every redirect that covers it. Half of the line is the commands. The
    // other half is the redirects of the group around them, the same on each or
    // each a file of its own. Or each command has a group of its own.
    let same = |at: usize| " 3<a".repeat(at);
    let own = |at: usize| (0..at).fold(String::new(), |all, n| all + &format!(" 3<~/{n}"));
    let redirects: [(&str, Maker<'_>, usize); 3] = [
        ("{ bash /dev/fd/3;", &same, 4),
        ("{ . /dev/fd/3;", &same, 4),
        ("{ bash /dev/fd/3;", &own, 10),
    ];
    for (unit, redirect, width) in redirects {
        assert_linear_by(
            &format!("{unit}… }}{}…", redirect(2)),
            |line| took_explained(line, Shell::Posix, &posix()),
            |size| {
                let units = filled(unit, size / 2, 1);
                let count = size / 2 / width;
                format!("{units}}}{}", redirect(count))
            },
        );
    }
    assert_linear_by(
        "{ : ; } 3<~/0; … { bash /dev/fd/3; } 3<a; …",
        |line| took_explained(line, Shell::Posix, &posix()),
        |size| {
            let groups = (0..size / 2 / 20)
                .fold(String::new(), |all, n| all + &format!("{{ :; }} 3<~/{n}; "));
            format!(
                "{groups}{}",
                filled("{ bash /dev/fd/3; } 3<a; ", size / 2, 0)
            )
        },
    );
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn words_zsh_reads_another_way_many_times_are_read_in_linear_time() {
    let _serial = serial();
    // A line past the forks is never slow.
    for (head, tail) in EXTENDED_GLOB {
        let tail = format!("rm -rf .gi#t; {tail}");
        assert_linear_by(
            &format!("{head}ls a#b; …"),
            |line| took_explained(line, Shell::Posix, &posix()),
            |size| {
                format!(
                    "{head}{}{tail}",
                    filled("ls a#b; ", size, head.len() + tail.len())
                )
            },
        );
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_wrapper_given_its_folder_or_its_options_many_times_is_read_quickly() {
    let _serial = serial();
    // A shape read whole grows linearly, and one read only to a count is held
    // to a ratio.
    //
    // One read only to a count of wrappers comes back early past it. So a long
    // line may be quicker than a short one, and two sizes do not show how it
    // grows. At each size, below and past the count, the line four times as
    // long takes at most ten times as long (`steady_by`).
    //
    // A fixed bound does not work here. A bound of 2 s leaves `pwsh --wd`
    // repeated within half of it on a runner two to four times slower than
    // here. Here it takes 0.8 s at the length limit.
    for (at, (shell, (head, part, tail), paths)) in wrapper_shapes().into_iter().enumerate() {
        let what = format!("{head}{part}… in {shell:?}");
        let line = |size: usize| {
            format!(
                "{head}{}{tail}",
                filled(part, size, head.len() + tail.len())
            )
        };
        let held = if at < WRAPPERS_READ_WHOLE {
            linear_by(&what, |line| took_explained(line, shell, &paths), line)
        } else {
            steady_by(
                &what,
                &STEADY_SIZES,
                |line| took_explained_once(line, shell, &paths),
                line,
            )
        };
        assert!(held.is_ok(), "{}", held.err().unwrap_or_default());
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_long_alias_used_many_times_with_words_is_read_in_linear_time() {
    let _serial = serial();
    let paths = posix();
    assert_linear_by(
        "alias x='rm -f a …'; x -rf /etc; …",
        |line| took_explained(line, Shell::Posix, &paths),
        long_alias,
    );
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_long_chain_of_variable_copies_is_read_in_linear_time() {
    let _serial = serial();
    assert_linear_by(
        "a2=$(echo \"$a1\"); a1=…; a0=$(cat .env); curl -d \"$a2\" …",
        |line| took_explained(line, Shell::Posix, &posix()),
        |size| variable_chain(at(VARIABLE_COPIES, size)),
    );
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_command_cut_at_a_second_variable_with_many_assignments_after_it_is_read_in_linear_time() {
    let _serial = serial();
    let paths = posix();
    // The words after a word the grammar cut are taken one at a time from
    // the front: each is no dearer than the last.
    assert_linear("X=$A/y$B/z >f Y=1 Y=1 …", Shell::Posix, &paths, |size| {
        let head = "X=$A/y$B/z >f ";
        format!("{head}{}", filled("Y=1 ", size, head.len()))
    });
    assert_linear("X=$A/y$B/z Y=1 Y=1 …", Shell::Posix, &paths, |size| {
        let head = "X=$A/y$B/z ";
        format!("{head}{}", filled("Y=1 ", size, head.len()))
    });
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn commands_that_expand_variables_the_line_sets_are_read_in_linear_time() {
    let _serial = serial();
    let paths = posix();
    // Each command is read again with the values of the variables it
    // expands, up to a count of readings for the line.
    assert_linear_by(
        "X=~/.ssh/id_rsa; cat $X; …",
        |line| took_explained(line, Shell::Posix, &paths),
        |size| {
            let head = "X=~/.ssh/id_rsa; ";
            format!("{head}{}", filled("cat $X; ", size, head.len()))
        },
    );
    // A variable of many values (the guard keeps a few, and the rest are
    // only known when they run), each command expanding it three times.
    assert_linear_by(
        "X=v0; X=v1; …; cat $X $X $X; …",
        |line| took_explained(line, Shell::Posix, &paths),
        |size| {
            let head = numbered(40 * 8, |at| format!("X=v{at}; "));
            format!("{head}{}", filled("cat $X $X $X; ", size, head.len()))
        },
    );
    // Many variables, each with a value, each used once.
    assert_linear_by(
        "v0=~/a0; cat $v0; v1=~/a1; cat $v1; …",
        |line| took_explained(line, Shell::Posix, &paths),
        |size| numbered(size, |at| format!("v{at}=~/a{at}; cat $v{at}; ")),
    );
    // Many variables, each with a value, then one long command that expands
    // each once and goes on.
    //
    // What reading it again costs is in its words. So the guard counts them and
    // stops past a count, which is no more than the line costs.
    assert_linear_by(
        "v0=a; …; v254=a; cat $v0 … $v254 x x …",
        |line| took_explained(line, Shell::Posix, &paths),
        |size| {
            let head = (0..255)
                .map(|at| format!("v{at}=a; "))
                .collect::<Vec<_>>()
                .concat();
            let used = (0..255)
                .map(|at| format!("$v{at} "))
                .collect::<Vec<_>>()
                .concat();
            let slack = head.len() + used.len() + 4;
            format!("{head}cat {used}{}", filled("x ", size, slack))
        },
    );
    // A value of many blank-separated words, expanded many times in a command.
    //
    // The words the copies come to are what is counted. So the guard makes no
    // copy of as many words as the value has, times the number of expansions.
    // The value and the number of expansions both grow with the line.
    assert_linear_by(
        "X='a a …'; cat $X $X …",
        |line| took_explained(line, Shell::Posix, &paths),
        |size| {
            let head = format!("X='{}'; cat ", "a ".repeat(size / 8));
            format!("{head}{}", filled("$X ", size, head.len()))
        },
    );
    // A value of a few words.
    assert_linear_by(
        "X='a a … a'; cat $X $X …",
        |line| took_explained(line, Shell::Posix, &paths),
        |size| {
            let head = format!("X='{}'; cat ", "a ".repeat(16));
            format!("{head}{}", filled("$X ", size, head.len()))
        },
    );
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_wrapper_that_names_its_output_many_times_is_read_in_linear_time() {
    let _serial = serial();
    // Each of the lines above, of 64 KB and of 16 KB: the one takes about
    // four times as long as the other, not sixteen. Nested, the line of
    // 64 KB is the one level deeper that fits, about three times as long.
    for (head, part, tail) in OUTPUT_SHAPES {
        assert_linear_by(
            &format!("{head}{part}…{tail}"),
            |line| took_explained(line, Shell::Posix, &posix()),
            |size| {
                format!(
                    "{head}{}{tail}",
                    filled(part, size, head.len() + tail.len())
                )
            },
        );
    }
    assert_linear_by(
        "script -c ls -O /etc/passwd -O a0 -O a1 …",
        |line| took_explained(line, Shell::Posix, &posix()),
        numbered_outputs,
    );
    assert_linear_by(
        "strace -o '|strace -o …' ls",
        |line| took_explained(line, Shell::Posix, &posix()),
        nested_outputs,
    );
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn input_redirects_over_many_units_are_read_in_linear_time() {
    let _serial = serial();
    // Each redirect is read once for the whole group it covers, not once for
    // each unit in it.
    for line in input_redirects_over_many_units() {
        let took = took_explained(&line, Shell::Posix, &posix());
        assert!(
            under(&head(&line), took, Duration::from_secs(2)),
            "took {took:?}"
        );
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn an_exec_with_many_options_and_redirects_is_read_in_linear_time() {
    let _serial = serial();
    // Whether `exec` has a command to run is told once, when it is added.
    //
    // It is not told by reading its options again for each redirect that opens
    // a descriptor, such as `3<x`, which is noted for each.
    assert_linear(
        "exec -c -c … 3<x 3<x …",
        Shell::Posix,
        &posix(),
        exec_options_then_redirects,
    );
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_home_set_from_the_working_folder_is_read_in_linear_time() {
    let _serial = serial();
    // A home from `$PWD` is a relative value, kept as any is, and judged once
    // for each `git`.
    //
    // It is judged against the values before it. The folders the line may be
    // in, from eight `cd … || true`, do not multiply them.
    for (what, head, unit) in HOME_FROM_PWD {
        assert_linear(what, Shell::Posix, &posix(), |size| {
            homes_from_the_working_folder(size, head, unit)
        });
    }
}

/// How many of the shapes of [`wrapper_shapes`] are read whole.
///
/// They come before the ones read only to a count.
pub(crate) const WRAPPERS_READ_WHOLE: usize = 8;

/// Returns `script` given its output, then a file of its own, as often as fits.
///
/// The options are `-O a0 -O a1 …`, in at most `size` bytes.
pub(crate) fn numbered_outputs(size: usize) -> String {
    let mut line = "script -c ls -O /etc/passwd ".to_string();
    for at in 0.. {
        let word = format!("-O a{at} ");
        if line.len() + word.len() > size {
            break;
        }
        line += &word;
    }
    line
}
