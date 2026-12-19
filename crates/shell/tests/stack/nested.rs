//! Nesting at its deepest readable count, scripts in scripts and code under shells.

use crate::tables::{BUDGETS, EDGES, FLAT, NESTERS};
use crate::{nest, nested_line, read_every_way, too_deep, MAX_LINE, MAX_TREE_DEPTH, STACK};
use milo_guards_shell::Shell;

/// Returns lines of each nesting construct at the guard's most levels, and one
/// more.
///
/// Each is within the length limit. With them come the names of the constructs
/// that read at every count there is: flat ones, which have no edge. Each edge
/// is pinned in [`EDGES`] and checked here, on a thread with room for a reading
/// of any depth. It reads at the edge and is too deep one past it.
pub(crate) fn nesters_at_their_edge(
    nesters: &[(Shell, &str, &str, &str, &str)],
) -> (Vec<(String, Shell, String)>, Vec<String>) {
    let mut lines = Vec::new();
    let mut flat = Vec::new();
    for &(shell, name, open, middle, close) in nesters {
        let unit = (open.len() + close.len()).max(1);
        // A level of the tree is at least a bracket, so none reads past 400.
        let most = ((MAX_LINE - 128 - middle.len()) / unit).min(MAX_TREE_DEPTH + 1);
        let line = |count: usize| nested_line(name, open, middle, close, count);
        let Some(&(_, edge)) = EDGES.iter().find(|(pinned, _)| *pinned == name) else {
            // A construct with no edge pinned must read at every count.
            assert!(
                !too_deep(&line(most), shell),
                "{name} is too deep at {most} levels and has no edge in EDGES: add `(\"{name}\", n)`, n the most levels that read"
            );
            flat.push(name.to_string());
            continue;
        };
        assert!(
            !too_deep(&line(edge), shell),
            "{name} is too deep at its pinned edge of {edge} levels: it now reads fewer; lower its entry in EDGES to the most levels that read"
        );
        assert!(
            too_deep(&line(edge + 1), shell),
            "{name} reads at {} levels, one past its pinned edge of {edge}: raise its entry in EDGES to the most levels that read (or move it to FLAT if it reads at {most})",
            edge + 1
        );
        for count in [edge, edge + 1] {
            lines.push((format!("{name} x {count}"), shell, line(count)));
        }
    }
    (lines, flat)
}

/// Returns `line` as the one word of `starter`, in single quotes.
pub(crate) fn quoted(line: &str) -> String {
    format!("'{}'", line.replace('\'', "'\\''"))
}

/// Returns `line` as the one word of `sh -c`, in double quotes.
pub(crate) fn double_quoted(line: &str) -> String {
    format!(
        "\"{}\"",
        line.replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('$', "\\$")
            .replace('`', "\\`")
    )
}

/// Returns lines in which a script starts a script, `levels` times.
///
/// Each script is inside `count` of a nesting construct.
///
/// The scripts are read while the walk of the lines around them is still on the
/// stack.
pub(crate) fn scripts_in_scripts() -> Vec<(String, Shell, String)> {
    let mut lines = Vec::new();
    let mut add = |name: String, shell: Shell, line: String| {
        assert!(line.len() <= MAX_LINE, "{name}: {}", line.len());
        lines.push((name, shell, line));
    };
    posix_scripts_in_scripts(&mut add);
    powershell_scripts_in_scripts(&mut add);
    cmd_scripts_in_scripts(&mut add);
    lines
}

/// Adds the POSIX lines of [`scripts_in_scripts`]: a shell in a shell, nested.
fn posix_scripts_in_scripts(add: &mut impl FnMut(String, Shell, String)) {
    let count = 397;
    // A shell in a shell, as a word in single or double quotes, `eval`, a
    // trap, and the command a variable sets.
    for (name, open, close) in [
        ("subshells", "( ", " )"),
        ("ifs", "if true; then ", "; fi"),
        ("cmdsubs", "echo $(", ")"),
    ] {
        for (starter, quote) in [
            ("sh -c", double_quoted as fn(&str) -> String),
            ("sh -c", quoted),
            ("eval", quoted),
            ("trap", quoted),
            ("GIT_SSH_COMMAND=", quoted),
        ] {
            for levels in [1, 2, 8] {
                let mut line = nest(open, "echo x", close, count);
                let mut fits = true;
                for _ in 0..levels {
                    let script = quote(&line);
                    let word = match starter {
                        "trap" => format!("trap {script} EXIT"),
                        "GIT_SSH_COMMAND=" => format!("GIT_SSH_COMMAND={script} git fetch"),
                        _ => format!("{starter} {script}"),
                    };
                    line = nest(open, &word, close, count);
                    // Quotes in quotes grow by their escapes at each level.
                    fits = fits && line.len() <= MAX_LINE;
                }
                if fits {
                    add(format!("{starter} {name} x {levels}"), Shell::Posix, line);
                }
            }
        }
    }
}

/// Adds the PowerShell lines of [`scripts_in_scripts`]: `iex` and `pwsh -c`,
/// nested.
fn powershell_scripts_in_scripts(add: &mut impl FnMut(String, Shell, String)) {
    // PowerShell: a script of `iex` or `pwsh -c` inside a long chain of
    // assignments, and `iex` in blocks of `if`.
    for runner in ["iex", "pwsh -c"] {
        for levels in [1, 4, 8] {
            let mut line = "$a = ".repeat(150) + "1";
            for _ in 0..levels {
                line = format!(
                    "{}{runner} '{}'",
                    "$a = ".repeat(150),
                    line.replace('\'', "''")
                );
            }
            add(
                format!("{runner} assignments x {levels}"),
                Shell::PowerShell,
                line,
            );
        }
    }
    for count in [10, 24, 26] {
        let mut line = nest("if ($true) {", "rm x", "}", count);
        for _ in 0..7 {
            line = nest(
                "if ($true) {",
                &format!("iex '{}'", line.replace('\'', "''")),
                "}",
                count,
            );
        }
        add(format!("iex ifs {count} x 7"), Shell::PowerShell, line);
    }
}

/// Adds the cmd lines of [`scripts_in_scripts`]: `call` and `cmd /c`, nested.
fn cmd_scripts_in_scripts(add: &mut impl FnMut(String, Shell, String)) {
    // cmd: `call` as far as it reads, and `cmd /c` around each kind.
    add(
        "call x 199".to_string(),
        Shell::Cmd,
        "call ".repeat(199) + "echo x",
    );
    for (name, open) in [("call", "call "), ("if", "if 1==1 "), ("and", "echo x && ")] {
        for levels in [1, 2, 4, 8] {
            for count in [50, 100, 199] {
                let mut line = format!("{}echo x", open.repeat(count));
                for _ in 0..levels {
                    line = format!("{}cmd /c \"{line}\"", open.repeat(count));
                }
                if line.len() <= MAX_LINE {
                    add(
                        format!("cmd /c {name} {count} x {levels}"),
                        Shell::Cmd,
                        line,
                    );
                }
            }
        }
    }
}

/// Returns `inner` inside `count` of `open` and `close`, in nested `sh -c`
/// scripts.
///
/// The scripts nest `scripts` times. The line and its scripts share the budget
/// of levels.
pub(crate) fn scripts_under(
    open: &str,
    close: &str,
    inner: &str,
    scripts: usize,
    count: usize,
) -> String {
    let mut line = nest(open, inner, close, count);
    for _ in 0..scripts {
        line = nest(open, &format!("sh -c {}", quoted(&line)), close, count);
    }
    line
}

/// Returns lines at the worst case of the shared budget.
///
/// They are `scripts` shells in shells, each inside as many levels as the whole
/// still reads. Each is inside about 400 over `scripts + 1` levels, the most
/// the sum of the levels allows each. In `scripts_in_scripts`, each is inside
/// 397, and the inner scripts are refused at once.
///
/// The levels are subshells, `if`s and `$(…)`s around `echo x`. They also wrap
/// Python as `-c` and as a here-document, whose code is read only under 100
/// levels of the line.
pub(crate) fn shared_budget() -> Vec<(String, Shell, String)> {
    let code = format!("x = {}\n", nest("(", "a", ")", 399));
    let python_c = format!("python3 -c {}", quoted(&code));
    let here_document = format!("python3 <<'EOF'\n{code}EOF\n");
    let mut lines = Vec::new();
    for (name, open, close, inner) in [
        ("subshells", "( ", " )", "echo x"),
        ("ifs", "if true; then ", "; fi", "echo x"),
        ("cmdsubs", "echo $(", ")", "echo x"),
        ("python3 -c ifs", "if true; then ", "; fi", &*python_c),
        ("python3 -c cmdsubs", "echo $(", ")", &*python_c),
        // A `;` after the delimiter's line is an error: `fi` takes its own.
        (
            "python3 heredoc ifs",
            "if true; then ",
            "\nfi",
            &*here_document,
        ),
        ("python3 heredoc cmdsubs", "echo $(", ")", &*here_document),
    ] {
        for scripts in 1..=8 {
            // The most levels each script may have for the whole to read,
            // pinned in `BUDGETS`.
            let pinned = BUDGETS
                .iter()
                .find(|(pinned, count, _)| *pinned == name && *count == scripts);
            assert!(
                pinned.is_some(),
                "{name} x {scripts} has no entry in BUDGETS: add `(\"{name}\", {scripts}, n)`, n the most levels that read"
            );
            let low = pinned.map_or(0, |&(_, _, low)| low);
            let refused = |at: usize| {
                let line = scripts_under(open, close, inner, scripts, at);
                line.len() > MAX_LINE || too_deep(&line, Shell::Posix)
            };
            // Zero levels is the floor of the search: it is read, not checked.
            assert!(
                low == 0 || !refused(low),
                "{name} x {scripts} does not read at its pinned {low} levels: lower its entry in BUDGETS to the most levels that read"
            );
            assert!(
                refused(low + 1),
                "{name} x {scripts} reads at {} levels, one past its pinned {low}: raise its entry in BUDGETS to the most levels that read",
                low + 1
            );
            let line = scripts_under(open, close, inner, scripts, low);
            assert!(line.len() <= MAX_LINE, "{name} x {scripts}: {}", line.len());
            lines.push((format!("{name} x {scripts} x {low}"), Shell::Posix, line));
        }
    }
    lines
}

/// Returns inline Python code under subshells, as a here-document and as
/// `python3 -c`.
///
/// The subshells are just below and above the levels the guard reads code
/// under, and 390 deep.
pub(crate) fn code_under_subshells() -> Vec<(String, Shell, String)> {
    let code = format!("x = {}\n", nest("(", "a", ")", 399));
    let mut lines = Vec::new();
    for count in [0, 90, 98, 99, 100, 101, 150, 390] {
        let (open, close) = ("( ".repeat(count), " )".repeat(count));
        lines.push((
            format!("python3 heredoc under {count}"),
            Shell::Posix,
            format!("{open}python3 <<'EOF'\n{code}EOF\n{close}"),
        ));
        lines.push((
            format!("python3 -c under {count}"),
            Shell::Posix,
            format!("{open}python3 -c {}{close}", quoted(&code)),
        ));
    }
    lines
}

#[test]
#[allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "the readings run on a thread with a small stack"
)]
fn nesting_at_its_deepest_readable_count_fits_a_small_stack() {
    // The constructs are read in parts, on the machine's cores.
    //
    // Each part finds its edges on a thread with room for any reading. It reads
    // them on a thread of [`STACK`] bytes.
    let workers: Vec<_> = (0..8)
        .map(|worker| {
            let part: Vec<_> = NESTERS.iter().copied().skip(worker).step_by(8).collect();
            std::thread::Builder::new()
                .stack_size(256 << 20)
                .spawn(move || {
                    let (lines, flat) = nesters_at_their_edge(&part);
                    std::thread::Builder::new()
                        .stack_size(STACK)
                        .spawn(move || {
                            for (_, shell, line) in &lines {
                                read_every_way(line, *shell);
                            }
                        })
                        .unwrap()
                        .join()
                        .unwrap();
                    flat
                })
                .unwrap()
        })
        .collect();
    let mut flat: Vec<String> = workers
        .into_iter()
        .flat_map(|worker| worker.join().unwrap())
        .collect();
    flat.sort();
    // The constructs with no edge to hold: each reads at every count the line
    // allows, or at 401, past the depth any reading has. A construct that
    // joins them, or leaves them, is a change to look at.
    assert_eq!(flat, FLAT, "constructs that never reach the limit");
}

#[test]
#[allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "the readings run on a thread with a small stack"
)]
fn scripts_in_scripts_and_code_under_shells_fit_a_small_stack() {
    // The lines are found on a thread with room for a reading of any depth,
    // and read on one of [`STACK`] bytes.
    let lines = std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| {
            let mut lines = scripts_in_scripts();
            lines.extend(shared_budget());
            lines.extend(code_under_subshells());
            lines
        })
        .unwrap()
        .join()
        .unwrap();
    // Each line is read on a thread of [`STACK`] bytes, in parts on the
    // machine's cores.
    let lines = std::sync::Arc::new(lines);
    let readers: Vec<_> = (0..8)
        .map(|worker| {
            let lines = std::sync::Arc::clone(&lines);
            std::thread::Builder::new()
                .stack_size(STACK)
                .spawn(move || {
                    for (_, shell, line) in lines.iter().skip(worker).step_by(8) {
                        read_every_way(line, *shell);
                    }
                })
                .unwrap()
        })
        .collect();
    for reader in readers {
        reader.join().unwrap();
    }
}
