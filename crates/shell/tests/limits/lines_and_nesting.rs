//! The longest line, the deepest nesting, and the most levels of each kind.
//!
//! The kinds are scripts, lists, shells, here documents and brackets.

use crate::common::{posix, windows};
use crate::noise::SHELLS;
use crate::{edge, stopped_by, unreadable};
use milo_guards_shell::{judge, Rule, Shell};

#[test]
fn the_longest_line_that_reads_is_the_limit() {
    // `MAX_LEN` in `unit/limits.rs`: a line of 64 KiB reads, a byte more does not.
    for shell in [Shell::Posix, Shell::PowerShell, Shell::Cmd] {
        let found = edge(70_000, |n| {
            !unreadable(&format!("echo {}", "a".repeat(n.saturating_sub(5))), shell)
        });
        assert_eq!(found, 64 * 1024, "{shell:?}");
    }
}

#[test]
fn the_deepest_nesting_that_reads_is_the_limit() {
    // `MAX_TREE_DEPTH` in `unit/limits.rs` is 400 levels of the parse tree; how many
    // brackets that is depends on how many levels the grammar gives each.
    // The edges are found by measuring and then held: a change to the limit,
    // or to how deep a grammar nests, moves one and fails here.
    for (shell, open, close, expected) in [
        (Shell::Posix, "(", ")", 400),
        (Shell::Posix, "$(", ")", 132),
        (Shell::Posix, "((", "))", 200),
        (Shell::Posix, "{ ", "; }", 397),
        (Shell::PowerShell, "(", ")", 32),
        (Shell::PowerShell, "$(", ")", 30),
        (Shell::PowerShell, "@(", ")", 30),
        (Shell::PowerShell, "{ ", " }", 26),
        (Shell::Cmd, "(", ")", 398),
    ] {
        let found = edge(1_000, |n| {
            !unreadable(&(open.repeat(n) + "echo" + &close.repeat(n)), shell)
        });
        assert_eq!(found, expected, "{shell:?} {open}");
    }
}

/// A way to start a script: the line that runs the script it is given.
pub(crate) type Starter<'a> = &'a dyn Fn(&str) -> String;

#[test]
fn the_levels_of_a_line_and_the_scripts_it_starts_add_up_to_the_limit() {
    // `MAX_TREE_DEPTH` is the line's budget, not each script's: a script a
    // line starts is read with the levels the line has left, however it is
    // started. The inner delete is read up to the edge and not past it, and
    // each level the outer script spends takes one from the inner.
    let inside = |outer: usize, start: &dyn Fn(&str) -> String, inner: usize| {
        let script = "( ".repeat(inner) + "rm -rf /" + &" )".repeat(inner);
        let line = format!(
            "{}{}{}",
            "( ".repeat(outer),
            start(&script),
            " )".repeat(outer)
        );
        reads_the_delete(&line)
    };
    let quoted = |script: &str| format!("sh -c '{script}'");
    let evaled = |script: &str| format!("eval '{script}'");
    let trapped = |script: &str| format!("trap '{script}' EXIT");
    let variable = |script: &str| format!("GIT_SSH_COMMAND='{script}' git fetch");
    let starters: [(&str, Starter); 4] = [
        ("sh -c", &quoted),
        ("eval", &evaled),
        ("trap", &trapped),
        ("a variable", &variable),
    ];
    for (name, start) in starters {
        let alone = edge(1_000, |n| inside(0, start, n));
        let mut last = alone;
        for outer in [1, 10, 100, 300] {
            let found = edge(1_000, |n| inside(outer, start, n));
            assert!(found < last, "{name}: {outer} levels above cost none");
            assert_eq!(alone - found, outer, "{name}, {outer} levels above");
            last = found;
        }
    }
    // The same through `bash -c "…"` twice: the levels of both add up.
    let twice = |outer: usize, middle: usize, inner: usize| {
        let script = "( ".repeat(inner) + "rm -rf /" + &" )".repeat(inner);
        let script = format!(
            "{}sh -c '{script}'{}",
            "( ".repeat(middle),
            " )".repeat(middle)
        );
        let line = format!(
            "{}sh -c '{}'{}",
            "( ".repeat(outer),
            script.replace('\'', "'\\''"),
            " )".repeat(outer)
        );
        reads_the_delete(&line)
    };
    let alone = edge(1_000, |n| twice(0, 0, n));
    let once = edge(1_000, |n| inside(0, &quoted, n));
    // The second shell takes the one level of its own, and no more.
    assert_eq!(once - alone, 1, "the second shell");
    assert_eq!(alone - edge(1_000, |n| twice(50, 100, n)), 150);
}

#[test]
fn a_script_cmd_or_powershell_starts_is_read_with_the_levels_left_to_the_line() {
    // `cmd /c` and PowerShell's `iex` count the same: the levels above add
    // up with the levels inside.
    let cmd = |outer: usize, inner: usize| {
        format!(
            "{}cmd /c \"{}rd /s /q C:\\\"",
            "call ".repeat(outer),
            "call ".repeat(inner)
        )
    };
    let reads = |line: &str, shell: Shell, rule: Rule| {
        let assessment = judge(line, shell, &windows());
        let rules: Vec<Rule> = assessment.findings().iter().map(|f| f.rule).collect();
        rules.contains(&rule) && !rules.contains(&Rule::Unreadable)
    };
    let alone = edge(1_000, |n| reads(&cmd(0, n), Shell::Cmd, Rule::Delete));
    let above = edge(1_000, |n| reads(&cmd(100, n), Shell::Cmd, Rule::Delete));
    // A `call` is two levels of cmd's tree: a hundred above spend all of
    // the hundred inside, bar the one the rounding takes.
    assert_eq!((alone, above), (198, 99), "cmd");
    let powershell = |outer: usize, inner: usize| {
        format!(
            "{}iex '{}Remove-Item -Recurse -Force C:\\'",
            "$a = ".repeat(outer),
            "$a = ".repeat(inner)
        )
    };
    let alone = edge(1_000, |n| {
        reads(&powershell(0, n), Shell::PowerShell, Rule::Delete)
    });
    let above = edge(1_000, |n| {
        reads(&powershell(100, n), Shell::PowerShell, Rule::Delete)
    });
    assert_eq!(alone - above, 100);
}

#[test]
fn inline_code_under_more_than_a_quarter_of_the_levels_is_not_read() {
    // `MAX_LEVELS_ABOVE_CODE` in `unit/limits.rs`: how deep in the line inline
    // code may sit.
    //
    // The code reader walks its own tree on top of the line's. So past this
    // many levels of the line above it, inline code is unreadable. Below it,
    // the code is read as before.
    let python = |above: usize| {
        format!(
            "{}python3 -c 'import os; os.system(\"rm -rf /\")'{}",
            "( ".repeat(above),
            " )".repeat(above)
        )
    };
    let heredoc = |above: usize| {
        format!(
            "{}python3 <<'EOF'\nimport os; os.system(\"rm -rf /\")\nEOF\n{}",
            "( ".repeat(above),
            " )".repeat(above)
        )
    };
    // The program and its redirect are levels of their own: a here-document
    // takes one more than an argument.
    for (name, line, expected) in [
        ("-c", &python as &dyn Fn(usize) -> String, 99),
        ("here", &heredoc, 98),
    ] {
        let found = edge(1_000, |n| !stopped_by(&line(n), Shell::Posix, "too deeply"));
        assert_eq!(found, expected, "{name}");
        // Below the edge the code is read: the Delete of its `os.system` is
        // found, and at the edge, and not past it.
        let read = |n: usize| reads_the_delete(&line(n));
        assert!(read(expected), "{name}: the code is not read at {expected}");
        assert!(read(expected / 2), "{name}: the code is not read at half");
        assert!(!read(expected + 1), "{name}: the code is read past it");
    }
}

#[test]
fn the_longest_chain_of_lists_that_reads_is_the_limit() {
    // A chain of `&&` and `||` is as deep as it is long, and past the depth
    // limit is unreadable.
    //
    // The POSIX grammar makes the left side of each `&&` and `||` a list of its
    // own, a level of the tree deeper. The walk reads the lists on the left in
    // a loop, not by recursing, but counts each as a level all the same. A unit
    // of two operators makes two lists.
    for (unit, expected) in [
        ("echo x && ", 397),
        ("echo x || ", 397),
        ("cd a && echo x || ", 198),
    ] {
        let found = edge(1_000, |n| {
            !unreadable(&(unit.repeat(n) + "echo"), Shell::Posix)
        });
        assert_eq!(found, expected, "{unit}");
    }
}

/// Returns `text` as the script of `sh -c "…"`, its backslashes and double
/// quotes escaped.
pub(crate) fn shell_around(text: &str) -> String {
    format!(
        "sh -c \"{}\"",
        text.replace('\\', "\\\\").replace('"', "\\\"")
    )
}

/// Whether `line`, which hides `rm -rf /` at its centre, is read to the delete.
///
/// It is when the line is risky as a delete and not unreadable.
pub(crate) fn reads_the_delete(line: &str) -> bool {
    let assessment = judge(line, Shell::Posix, &posix());
    let rules: Vec<Rule> = assessment
        .findings()
        .iter()
        .map(|finding| finding.rule)
        .collect();
    rules.contains(&Rule::Delete) && !rules.contains(&Rule::Unreadable)
}

#[test]
fn the_most_shells_in_shells_that_read_is_the_limit() {
    // `MAX_DEPTH` in `unit/limits.rs`: eight shells started inside shells read, the
    // ninth is too deep.
    let found = edge(12, |n| {
        let mut line = "rm -rf /".to_string();
        for _ in 0..n {
            line = shell_around(&line);
        }
        reads_the_delete(&line)
    });
    // `edge` counts from one shell; the line with none is the plain delete
    // (in limits.cases).
    assert_eq!(found, 8);
}

#[test]
fn a_script_a_builtin_or_a_variable_holds_is_one_shell_deeper() {
    // Texts the shell reads one level deeper than what holds them.
    //
    // `let` reads its words as the arithmetic `(( … ))` holds. The value of
    // `PROMPT_COMMAND` is a script the shell runs later. So with eight shells
    // around it, the text is too deep, where a plain `echo` is read.
    for inner in ["let x=1", "PROMPT_COMMAND='rm -rf /'"] {
        let found = edge(12, |n| {
            let mut line = inner.to_string();
            for _ in 0..n {
                line = shell_around(&line);
            }
            !stopped_by(&line, Shell::Posix, "too deeply")
        });
        assert_eq!(found, 7, "{inner}");
    }
}

#[test]
fn the_most_here_documents_started_on_a_line_that_read_is_the_limit() {
    // `MAX_HEREDOCS` in `pre_parse_limits.rs`: here-documents are counted
    // before a POSIX script is parsed.
    //
    // The bash grammar holds every here-document started on a line until the
    // line ends. It takes time that grows with the square of how many there
    // are. The edge is found by the reason the limit gives.
    let why = "too many here-documents";
    let found = edge(2_000, |n| {
        !stopped_by(&"cat <<A; ".repeat(n), Shell::Posix, why)
    });
    assert_eq!(found, 256);
    // A line continued with a backslash is one line.
    let found = edge(2_000, |n| {
        !stopped_by(&"cat <<A; \\\n".repeat(n), Shell::Posix, why)
    });
    assert_eq!(found, 256);
    // Here-strings, and here-documents after a command on lines of their own,
    // are not counted.
    //
    // Here-strings are not here-documents. Here-documents after a command on
    // lines of their own, closed or not, cost no more than the text. With no
    // command before the `<<`, the grammar is slow, which no count reaches. The
    // budget of what its lexer reads stops it instead (see `timing/`).
    for line in [
        "cat <<< a; ".repeat(2_000),
        "cat <<EOF\n".repeat(2_000),
        "cat <<EOF\nx\nEOF\n".repeat(2_000),
    ] {
        assert!(!stopped_by(&line, Shell::Posix, why), "{}", &line[..20]);
    }
    // And only a POSIX shell has them: `<<` is no more than a word, or a
    // shift, in the others.
    for shell in [Shell::PowerShell, Shell::Cmd] {
        assert!(!stopped_by(&"cat <<A; ".repeat(2_000), shell, why));
    }
}

/// Returns `text` written so that `shell`'s grammar reads it as plain text.
///
/// The counts still count it.
///
/// In a POSIX shell and PowerShell, it is in a double-quoted string. In cmd,
/// whose counts do not read a string, each byte is escaped by `^`.
pub(crate) fn counted_text(text: &str, shell: Shell) -> String {
    if shell == Shell::Cmd {
        let escaped: String = text
            .chars()
            .map(|c| {
                if c == ' ' {
                    " ".to_string()
                } else {
                    format!("^{c}")
                }
            })
            .collect();
        format!("echo {escaped}")
    } else {
        format!("echo \"{text}\"")
    }
}

#[test]
fn the_most_brackets_opened_that_read_is_the_limit() {
    // `MAX_TREE_DEPTH` in `unit/limits.rs` is also the most brackets open
    // with none closed. They are counted before parsing, by `Openers` in
    // `pre_parse_limits/pipelines.rs`. Where the grammar sees no nesting the
    // count alone is measured, so the edge is the same in every shell.
    for shell in SHELLS {
        let found = edge(1_000, |n| {
            !stopped_by(&counted_text(&"(".repeat(n), shell), shell, "too deeply")
        });
        assert_eq!(found, 400, "{shell:?}");
        // A bracket closed in between is not one still open.
        let closed = counted_text(&"() ".repeat(2_000), shell);
        assert!(!stopped_by(&closed, shell, "too deeply"), "{shell:?}");
    }
    // The other openers a grammar takes too long over: `${` in a POSIX
    // shell, and `{`, `${` and `[` in PowerShell, count with the `(` open.
    for (shell, open, close) in [
        (Shell::Posix, "${", "}"),
        (Shell::PowerShell, "{", "}"),
        (Shell::PowerShell, "${", "}"),
        (Shell::PowerShell, "[", "]"),
    ] {
        let found = edge(1_000, |n| {
            !stopped_by(&counted_text(&open.repeat(n), shell), shell, "too deeply")
        });
        assert_eq!(found, 400, "{shell:?} {open}");
        let found = edge(1_000, |n| {
            let mixed = format!("({open}").repeat(n);
            !stopped_by(&counted_text(&mixed, shell), shell, "too deeply")
        });
        assert_eq!(found, 200, "{shell:?} {open}");
        let closed = counted_text(&format!("{open}a{close} ").repeat(2_000), shell);
        assert!(
            !stopped_by(&closed, shell, "too deeply"),
            "{shell:?} {open}"
        );
        // A closer closes only its own kind.
        let crossed = counted_text(&format!("({close}").repeat(401), shell);
        assert!(
            stopped_by(&crossed, shell, "too deeply"),
            "{shell:?} {open}"
        );
    }
    // A `{` that is no `${` is a word in a POSIX shell, and nothing but a
    // `(` is counted in cmd.
    assert!(!stopped_by(
        &format!("echo {}", "{ ".repeat(2_000)),
        Shell::Posix,
        "too deeply"
    ));
    for open in ["{", "${", "["] {
        let many = counted_text(&open.repeat(2_000), Shell::Cmd);
        assert!(!stopped_by(&many, Shell::Cmd, "too deeply"), "{open}");
    }
    // A string cmd reads as one, and a POSIX shell's single-quoted string,
    // are text: not counted at all.
    assert!(!stopped_by(
        &format!("echo '{}'", "${".repeat(2_000)),
        Shell::Posix,
        "too deeply"
    ));
    let many = "(".repeat(2_000);
    assert!(!stopped_by(
        &format!("echo \"{many}\""),
        Shell::Cmd,
        "too deeply"
    ));
    assert!(!stopped_by(
        &format!("echo '{many}'"),
        Shell::Posix,
        "too deeply"
    ));
}
