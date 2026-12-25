//! Timing of random lines, wrappers and the lines at the length limit.

use crate::common::lines::finds_in_finds_of_heavy_arguments;
use crate::common::{at, head, posix, under};
use crate::noise::{paths_for, wide_lines, SHELLS};
use crate::variables::splatted;
use crate::Time::{Grows, Stops};
use crate::{serial, Grown};
use milo_guards_shell::{effect, judge, Paths, Shell};
use std::time::{Duration, Instant};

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
            let _ = judge(&line, shell, &paths);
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
        let _ = judge(line, Shell::Posix, &posix());
        let took = started.elapsed();
        assert!(under(what, took, LIMIT), "{what}: {took:?}");
    }
}

/// Returns how long `judge` and `effect` take on `line` together, the quickest of
/// three runs.
#[allow(
    clippy::disallowed_methods,
    reason = "the guard keeps no clock; only this test times it, to catch a stall"
)]
pub(crate) fn took_with_effect(line: &str, shell: Shell, paths: &Paths) -> Duration {
    (0..3)
        .map(|_| {
            let started = Instant::now();
            let _ = judge(line, shell, paths);
            let _ = effect(line, shell, paths);
            started.elapsed()
        })
        .min()
        .unwrap_or_default()
}

/// Returns `unit` repeated between `head` and `tail` to fill `size` bytes.
///
/// There is no `unit` when they fill it already.
pub(crate) fn fit(unit: &str, head: &str, tail: &str, size: usize) -> String {
    let count = size.saturating_sub(head.len() + tail.len()) / unit.len();
    format!("{head}{}{tail}", unit.repeat(count))
}

/// Returns `open` nested to fill `size` bytes, closed by `)` after an `echo`.
fn nested(open: &str, size: usize) -> String {
    let count = (size - 4) / (open.len() + 1);
    format!("{}echo{}", open.repeat(count), ")".repeat(count))
}

/// Returns the separator that ends a command in `shell`.
///
/// It is `;` in POSIX shell and PowerShell. In cmd it is a space, where `&` is.
fn chain(shell: Shell) -> &'static str {
    match shell {
        Shell::Cmd => "echo x & ",
        _ => "echo x; ",
    }
}

/// Returns the shapes a real or a broken line takes, each by its size.
#[allow(
    clippy::too_many_lines,
    reason = "a table of line shapes, one row each"
)]
fn shapes(shell: Shell) -> [(&'static str, Grown); 21] {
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
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn lines_up_to_the_length_limit_are_read_in_linear_time() {
    let _serial = serial();
    // The longest line there is, in the shapes a real or a broken line takes,
    // and each a quarter as long.
    //
    // The long one takes about four times as long as the short one, `judge` and
    // `effect` together. A POSIX line that turns zsh's `extendedglob` on costs
    // up to about twice as much. A word or redirect the option reads another
    // way is judged both ways. A line with a loop or a function body is read a
    // second time. That doubles both lengths alike.
    //
    // PowerShell reads brackets and loops it cannot parse only to a count. The
    // counts are the openers left open, counted before it parses, and the
    // recoveries its grammar makes.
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

/// Returns `count` numbers of `each` digits, joined by spaces.
fn padded_numbers(count: usize, each: usize) -> String {
    (0..count)
        .map(|at| format!("{at:0each$}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Returns lines of wrappers, runners and archivers that build their command, each long.
#[allow(clippy::too_many_lines, reason = "a table of lines, one row each")]
fn wrapper_rows() -> Vec<String> {
    vec![
        // Every value put in at each of many replacement strings.
        format!(
            "parallel echo {} ::: {}",
            "{}".repeat(8_000),
            padded_numbers(255, 120)
        ),
        format!(
            "parallel echo {} ::: {}",
            "{1}".repeat(5_000),
            padded_numbers(255, 120)
        ),
        // A long command run with many values.
        format!(
            "parallel echo {} ::: {}",
            "a".repeat(60_000),
            padded_numbers(255, 4)
        ),
        format!(
            "parallel -q echo {} ::: {}",
            "a b ".repeat(15_000),
            padded_numbers(255, 4)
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
        format!(
            "parallel ::: {} ::: {}",
            "a".repeat(30_000),
            padded_numbers(255, 4)
        ),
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
        // Commands that variables and options name, many times over.
        //
        // A command a variable names is set once and run by each program that
        // reads it. It is also set again and again, or set to many values.
        // Commands that options name come many times over too.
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
    ]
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
fn wrappers_that_build_their_command_are_read_in_time() {
    let _serial = serial();
    // `parallel` builds a line for each job from its command and its values.
    //
    // `wsl`, `env -S`, `nix run`, `nix shell`, `nix-shell`, `limactl shell`,
    // `sem` and the other runners read their words as a command. An optimized
    // build reads each in a tenth of the bound or less.
    const LIMIT: Duration = Duration::from_secs(2);
    let rows = wrapper_rows();
    for line in &rows {
        assert!(line.len() <= 64 * 1024, "{}", line.len());
        let started = Instant::now();
        let _ = judge(line, Shell::Posix, &posix());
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
fn a_long_mounted_source_under_many_arguments_is_read_in_linear_time() {
    let _serial = serial();
    // Each argument below a mount takes a copy of its source.
    crate::assert_linear(
        "a mount under many arguments",
        Shell::Posix,
        &posix(),
        |size| {
            format!(
                "docker run -v /srv/{}:/h alpine rm -rf{}",
                "a".repeat(at(30_000, size)),
                " /h".repeat(at(11_000, size))
            )
        },
    );
}
