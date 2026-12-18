//! Timing of the line shapes that can stall a grammar or a rule.

use crate::common::at;
use crate::long_lines::fit;
use crate::noise::paths_for;
use crate::variables::{distinct_assignments, distinct_names, distinct_patterns};
use crate::Time::{Grows, Stops};
use crate::{serial, took, Grown, Time};
use milo_guards_shell::Shell;

/// Returns each shape that can stall a grammar or a rule, with its time's
/// growth.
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
        // Nested `${` alone is not timed. PowerShell's lexer is handed the nest
        // hundreds of times over. GitHub's runner took about thirty times as
        // long on it as a fast machine, so its time measured the machine.
        // Instead, `tests/lexer_budget.rs` holds it to the exact bytes its lexer
        // is handed. The two rows below nest deeper than is read at every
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
        // Many pipelines, each under the count for one (`MAX_PIPES`), that add
        // up to more than a line is read for (`MAX_LINE_PIPES`). The grammar
        // takes about twice as long over a stage as over a command. So each row
        // costs just over a quarter of a second at the length limit if nothing
        // stops it. Below the count they are read in linear time, and past it
        // they stop.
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
        // Noise the grammar recovers from at every token. With the recoveries
        // uncounted, each row takes from a fifth of a second to more than half
        // of one.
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
        // The same, followed for a secret the line then sends. Each name must
        // be paired with the folder once, not once for every source. Each pair
        // is placed once (`copied_by` in `detect/send/copies.rs`). The command
        // `rsync` is a sender itself, and `tar` pairs each member with its
        // archive.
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
        // A script after the line's recoveries are spent. It must not pay for
        // its first recovery in full before the parse looks at the budget.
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
        // Chains whose links must each be read once, not again from each link.
        // Read again, each grows with the square of the chain:
        // - the left side of each `||` before a negated `cd`, a quarter of a
        //   second at the length limit (`Walker::negates` in `posix.rs`);
        // - each assignment of a chain in `for (( ))`, copying the rest of the
        //   chain, seconds (`value` in `posix/values.rs`);
        // - an assignment in `(( ))`, walking up to the arithmetic from each
        //   operand, 0.15 s at 400 deep (`in_arithmetic`);
        // - a chain of PowerShell calls, each asking whether the chain before
        //   it names a hook, reaches the session or starts at
        //   `$PSDefaultParameterValues` (`Walker::names_hook` in
        //   `powershell/session.rs`).
        //
        // The PowerShell chain grows so up to the depth a tree may have. With
        // the answer kept for each link, it is read in linear time at every
        // length, past that depth too. Here that is 111 ms at the length limit,
        // and 29 ms at 16 KB.
        //
        // No count stops it, so it is held to how its time grows, not to a
        // fixed bound. On GitHub's runner it took 285 ms at 64 KB, past a bound
        // of 250 ms.
        (
            Shell::Posix,
            Grows,
            Box::new(|size| fit("cd a || exit || ", "", "", size)),
        ),
        // Whether a unit read so far renames a builtin, asked at each `||` that
        // ends the shell. It must not read every unit each time, which costs
        // half a second at the length limit (`Split::renames_builtins` in
        // `unit/split/state/definitions.rs`).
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
        // secret. Each match costs a tenth of a millisecond, half a second over
        // a line at the length limit. The rows are:
        // - the same pattern again (`placed` in `path.rs`);
        // - a pattern of its own each time, with letters and digits
        //   (`could_pick` in core's `resolve/matching.rs`);
        // - a pattern of its own each time, with none (`plain_matches` in
        //   core's `resolve/matching.rs`).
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
        // A runner that starts another, each read in turn. It costs up to a
        // fifth of a second at the length limit in a release build.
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
    // Each row is a shape that costs from half a second to over a minute in a
    // release build, unless something bounds it. What bounds each family:
    // - The grammar going back over the rest of the line at every token: the
    //   budget of what its lexer reads (`MAX_LEXED` in `unit/limits.rs`).
    // - A pipeline ending in an error, also behind a shift in arithmetic and
    //   through compound commands: a count (`MAX_PIPES` in
    //   `pre_parse_limits.rs`).
    // - The readings of `Copy-Item` and `Move-Item`: taken once for each
    //   spelling, not pair by pair.
    // - Each path of `New-Item` with a list given to its `-Name`: one name, the
    //   list joined, not each path with each item.
    // - A folder one deeper at each `cd`, read again for every path: a bound on
    //   its length (`MAX_DIR_LEN` in `unit/limits.rs`), which folds a round
    //   trip down and back up.
    // - PowerShell's children: not asked one by one for the next.
    // - A long word: not read back to its start at each `(` (`qualifier` in
    //   `posix/line_continuations.rs`).
    //
    // Brackets left open make the grammar recover from an error at each one.
    // PowerShell's lexer also reads on to the next `}` at each `${`. Uncounted,
    // they cost a tenth of a second to a second at the length limit. `${`
    // repeated costs 3.4 s on a slow machine, inside the lexer's budget. So
    // they are counted before parsing (`Openers` in `pre_parse_limits.rs`).
    //
    // A chain of PowerShell assignments (`$a = $a = … gc .env`) must not read
    // its value again for its variables at each level. That costs over two
    // seconds in a debug build. Each level reads only its own nodes
    // (`variables` in `powershell.rs`).
    //
    // A path is judged again from each other folder a `cd` may have left the
    // line in, where the `cd` may have failed or not run. Two things keep the
    // `cd` rows from being two to three times slower:
    // - a `cd ..` back from such a folder after `&&` adds no folder;
    // - every folder only known when the line runs counts as one
    //   (`MAX_ELSEWHERE` in `unit/limits.rs`).
    //
    // The POSIX and PowerShell grammars recover from noise at every token.
    // Examples are `${a}`, `1 2 ` or `$a[0]` repeated, and `{` ten deep then
    // closed. Uncounted, that costs a second at the length limit, a few tens of
    // microseconds for each recovery. Yet the line holds no more text than a
    // plain one. So the recoveries are counted from the grammar's log
    // (`MAX_RECOVERIES` in `unit/limits.rs`).
    //
    // A `cp` of thousands of names into a folder thousands of bytes long must
    // not place each name with the whole folder for every time it is given.
    // Each name is placed once, and the bytes placed are counted
    // (`MAX_LANDING_BYTES` in `programs/written_files.rs`). The same holds
    // where the copies are followed for a send (`copied_by` in
    // `detect/send/copies.rs`).
    //
    // The log the recoveries are counted from makes lines 30 to 70 per cent
    // slower. A parse first runs without it for a line's first steps
    // (`MAX_QUIET` in `unit/limits.rs`). A line of a few kilobytes fits in
    // those steps, so only a longer line pays for the log.
    //
    // The slowest rows are a `cd` back up in PowerShell and a runner that
    // starts another. They take up to 190 ms at the length limit in an
    // optimized build. A fixed bound of 250 ms leaves no room for that on a
    // busy machine.
    //
    // So each row is held to how its time grows instead. It is written at the
    // length limit, with the counts a line of 64 KB has (`at`), and at a
    // quarter of that length. The long one must take about four times as long
    // as the short one, not sixteen.
    //
    // A row read only up to a budget or a count takes no longer past it. Such
    // counts are the openers counted before parsing, and the recoveries and
    // lexer characters counted from the log. Two lengths cannot show how such a
    // row's time grows. So at each of several lengths, below and past the
    // count, the line four times as long must take at most ten times as long
    // (`Stops`).
    //
    // Some shapes cmd's grammar reads in quadratic time below its lexer's
    // budget. They are held to that budget instead, in every build
    // (`tests/lexer_budget.rs`). On GitHub's runner their time grew far more
    // than the machine's speed explains. They are these, each repeated:
    // - `@`
    // - `()`
    // - `(echo) `
    // - `cd x; echo y > NUL; `
    // - `echo ` then `$((1<<2)); echo `
    // - `for %%i in (a) do `
    //
    // Every row is timed, and the test names every row over its bound at once.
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
