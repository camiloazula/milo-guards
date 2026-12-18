//! The most `&&` and pipes in cmd and in a POSIX line that read.

use crate::common::{posix, windows};
use crate::lines_and_nesting::counted_text;
use crate::{edge, stopped_by, unreadable};
use milo_guards_shell::{judge, Rule, Shell};

#[test]
fn the_most_ands_and_pipes_in_cmd_that_read_is_the_limit() {
    // `MAX_CMD_SEPARATORS` in `pre_parse_limits.rs`: each `&` or `|` in cmd is
    // counted before parsing.
    //
    // cmd's grammar nests a chain a level for each, and takes time that grows
    // with the square of them. `&&` and `||` count once, which
    // `pre_parse_limits.rs` tests. Escaped, where they separate nothing, the
    // count alone is measured. In a string they are text and not counted.
    let why = "too many commands";
    for separator in ["& ", "| "] {
        let found = edge(1_000, |n| {
            !stopped_by(
                &counted_text(&separator.repeat(n), Shell::Cmd),
                Shell::Cmd,
                why,
            )
        });
        assert_eq!(found, 400, "{separator}");
        let quoted = format!("echo \"{}\"", separator.repeat(2_000));
        assert!(!stopped_by(&quoted, Shell::Cmd, why), "{separator}");
    }
    // The two are counted apart, and PowerShell does not count them.
    assert!(!stopped_by(
        &counted_text(&"& | ".repeat(400), Shell::Cmd),
        Shell::Cmd,
        why
    ));
    assert!(!stopped_by(
        &format!("echo \"{}\"", "& | ".repeat(2_000)),
        Shell::PowerShell,
        why
    ));
    // A real chain is unreadable at the grammar's own depth, a little short
    // of the count, so the count never turns a line that reads away.
    for separator in [" & ", " | ", " && ", " || "] {
        let found = edge(3_000, |n| {
            !unreadable(
                &format!("echo x{}", format!("{separator}echo x").repeat(n)),
                Shell::Cmd,
            )
        });
        assert_eq!(found, 397, "{separator}");
    }
}

#[test]
fn the_most_pipes_in_a_posix_line_that_read_is_the_limit() {
    // `MAX_PIPES` in `pre_parse_limits.rs`: the bash grammar takes time that grows
    // with the square of a pipeline's stages when it ends in an error, so
    // each `|` is counted before parsing. Escaped, where it pipes nothing,
    // the count alone is measured, and a real pipeline has the same edge.
    let why = "too many commands";
    let found = edge(1_000, |n| {
        !stopped_by(&format!("echo {}", "\\| ".repeat(n)), Shell::Posix, why)
    });
    assert_eq!(found, 400);
    let found = edge(1_000, |n| {
        !unreadable(&format!("echo x{}", " | echo x".repeat(n)), Shell::Posix)
    });
    assert_eq!(found, 400);
    // A `|` in a string or a here-document that is a literal is text: none
    // is counted (and `||`, a list, is not a pipe: `pre_parse_limits.rs` tests it).
    for line in [
        format!("echo \"{}\"", "| a ".repeat(2_000)),
        format!("echo '{}'", "| a ".repeat(2_000)),
        format!("cat <<EOF\n{}\nEOF", "| a |\n".repeat(2_000)),
    ] {
        assert!(!stopped_by(&line, Shell::Posix, why), "{}", &line[..20]);
    }
    // PowerShell does not count it.
    let quoted = format!("echo \"{}\"", "a| ".repeat(2_000));
    assert!(!stopped_by(&quoted, Shell::PowerShell, why));
    // The count is a pipeline's, not the line's.
    //
    // So a script of many short pipelines reads. So does a commit message or a
    // pull request's body that holds a long table, in a quoted here-document in
    // a substitution.
    let table = format!(
        "## Summary\n\n| File | Change | Why |\n|---|---|---|\n{}",
        "| src/a.rs | read once | speed |\n".repeat(500)
    );
    for line in [
        format!("bash -c '{}'", "grep -c x f | wc -l; ".repeat(450)),
        format!("git commit -m \"$(cat <<'EOF'\n{table}EOF\n)\""),
        format!("gh pr create --title t --body \"$(cat <<'EOF'\n{table}EOF\n)\""),
        format!("gh pr create --title t --body $(cat <<'EOF'\n{table}EOF\n)"),
    ] {
        assert!(line.len() <= 64 * 1024, "{}", line.len());
        let found = judge(&line, Shell::Posix, &posix());
        assert!(found.is_safe(), "{:?}: {:?}", &line[..20], found.findings());
    }
    // A pipeline goes on through a list in brackets or a compound command,
    // and past a line break after a `|`, so these are one each.
    for stage in [
        "a | (b; c) | ",
        "a | { b; } | ",
        "a | if b; then c; fi | ",
        "a | while b; do c; done | ",
        "a |\n",
    ] {
        assert!(
            stopped_by(&stage.repeat(401), Shell::Posix, why),
            "{stage:?}"
        );
    }
}

#[test]
fn the_most_pipes_a_posix_line_holds_in_all_is_the_limit() {
    // `MAX_LINE_PIPES` in `pre_parse_limits.rs`: the pipes of the whole line
    // add up to 4,096 at most.
    //
    // That counts every pipeline of the line and of the scripts it runs, each
    // pipeline short. `MAX_PIPES` is the limit of one pipeline. A pipeline
    // ended by `;`, `&` and a line break counts on.
    //
    // A `|` that a backslash escapes is a word to the grammar. It adds nothing
    // to the line, though it does to its pipeline. Nor does the body of a
    // here-document past the lines the grammar reads as code add anything. A
    // table or a log written through `cat <<'EOF'` is full of them.
    let why = "too many commands";
    for (unit, per) in [
        ("a|a;", 1),
        ("a|a&", 1),
        ("a|a\n", 1),
        ("a|a|a;", 2),
        ("(a|a);", 1),
        ("$(a|a);", 1),
        ("a|a||a;", 1),
    ] {
        let found = edge(20_000, |n| {
            !stopped_by(&unit.repeat(n), Shell::Posix, why) && unit.len() * n <= 64 * 1024
        });
        assert_eq!(found, 4_096 / per, "{unit:?}");
    }
    // A script the line runs adds its pipes to the line's.
    //
    // One that holds a pipeline of its own is counted once, however long the
    // line that holds it is.
    let nested = |line: String| line.len() <= 64 * 1024 && !stopped_by(&line, Shell::Posix, why);
    let found = edge(20_000, |n| nested("bash -c 'a|a|a'; ".repeat(n)));
    assert_eq!(found, 2_048);
    let found = edge(20_000, |n| {
        nested(format!(
            "echo {}; bash -c '{}'",
            "a|a;".repeat(n),
            "a|a;".repeat(n)
        ))
    });
    assert_eq!(found, 2_048);
    // Words with no pipe, and pipes the line's count leaves to others, are not
    // counted.
    //
    // That covers the same words with no pipe, and the pipes of a string, a
    // comment and a literal here-document. A list (`||`) is not counted. Nor
    // are PowerShell's pipes, which are its own to count.
    for line in [
        "a||a;".repeat(10_000),
        "a&&a;".repeat(10_000),
        format!("echo \"{}\"", "a|".repeat(10_000)),
        format!("echo '{}'", "a|".repeat(10_000)),
        format!("# {}\necho x", "a|".repeat(10_000)),
        format!("cat <<'EOF'\n{}EOF", "a|a\n".repeat(5_000)),
        "a \\| a;".repeat(10_000),
        // A body that starts with a backslash is counted as code for its
        // pipelines.
        //
        // But the grammar reads as code only the lines that start with a
        // backslash. After them the body is text.
        format!(
            "cat <<'EOF' > a.tex\n\\section{{A}}\n{}EOF",
            "$|x| + |y|$ \\\\\n".repeat(4_000)
        ),
        format!("cat <<EOF\n\\a\nx\n{}EOF", "\\a|b|c\n".repeat(5_000)),
        format!("cat <<'EOF'\n\\a\nx\n{}EOF", "p | q\n".repeat(5_000)),
        format!(
            "cat <<'EOF'\n{}EOF",
            "\\|x\\| \\le \\|y\\| \\\\\n".repeat(3_000)
        ),
    ] {
        assert!(!stopped_by(&line, Shell::Posix, why), "{}", &line[..20]);
    }
    assert!(!stopped_by(&"a|a;".repeat(10_000), Shell::PowerShell, why));
    // The lines of a body that start with a backslash are code to the grammar,
    // so they are counted.
    //
    // Each is a pipeline of its own, and thousands of them take the grammar
    // seconds. A body that may go on past them is counted too.
    for line in [
        format!("cat <<'EOF'\n{}EOF", "\\a|b|c\n".repeat(5_000)),
        format!("cat <<'EOF'\n\\a \"\n{}EOF", "x|y|z\n".repeat(5_000)),
    ] {
        assert!(stopped_by(&line, Shell::Posix, why), "{}", &line[..20]);
    }
    // What is under the limit is read, as the grammar reads it.
    let found = judge(&"a|a;".repeat(4_096), Shell::Posix, &posix());
    assert!(found.is_safe(), "{:?}", found.findings());
}

#[test]
fn literal_text_is_not_counted_before_parsing() {
    // Text the shell reads as a literal holds no command, so the counts before
    // parsing skip it.
    //
    // The counts are in `pre_parse_limits.rs`. Such text is a single-quoted
    // string, or the body of a here-document whose delimiter is quoted. It is
    // also a body with a plain-name delimiter and nothing in the body that
    // runs. These lines are safe.
    let macro_lines = |line: &str| {
        format!(
            "cat > x.h <<'EOF'\n#define X \\\n{}  0\nEOF",
            line.repeat(300)
        )
    };
    let safe = [
        format!("printf '%s\\n'{}", " 'a<<b'".repeat(300)),
        format!("echo '{}'", ":( ".repeat(500)),
        format!("echo $'{}'", ":( \\' ".repeat(500)),
        macro_lines("  std::cout << x << \\\n"),
        macro_lines("  (1u << n) | \\\n"),
        format!("cat > notes.md <<EOF\n{}EOF", "a (b <<c | d\n".repeat(500)),
        format!("cat > notes.md <<-'EOF'\n{}\tEOF\n", "<<a (\n".repeat(500)),
        // A substitution in a string is walked to its `)`.
        format!("echo \"$(a)\" '{}'", "(".repeat(500)),
    ];
    for line in &safe {
        assert!(line.len() <= 64 * 1024, "{}", line.len());
        let found = judge(line, Shell::Posix, &posix());
        assert!(found.is_safe(), "{:?}: {:?}", &line[..30], found.findings());
    }
    // What follows a literal is still read, and still counted.
    let after = format!("echo '{}'; rm -rf /", "(".repeat(500));
    let rules: Vec<Rule> = judge(&after, Shell::Posix, &posix())
        .findings()
        .iter()
        .map(|finding| finding.rule)
        .collect();
    assert_eq!(rules, [Rule::Delete]);
    let after = format!("echo '('; echo {}", "(".repeat(500));
    assert!(stopped_by(&after, Shell::Posix, "too deeply"));
    // The same text where the shell may run it is counted.
    //
    // Such text is a here-document whose body substitutes or joins lines, or
    // whose delimiter cannot be followed. It is also a quote left open, and a
    // string the walk cannot follow past.
    for line in [
        format!("cat <<EOF\n$(a)\n{}EOF", "(\n".repeat(500)),
        format!("cat <<EOF\n\\\n{}EOF", "(\n".repeat(500)),
        format!("cat <<$x\n{}$x", "(\n".repeat(500)),
        format!("cat <<'EOF'\n{}", "(\n".repeat(500)),
        format!("echo 'a{}", "(".repeat(500)),
        format!("echo \"`a`\" '{}'", "(".repeat(500)),
        format!("x=\"$(case a in a) b;; esac)\" '{}'", "(".repeat(500)),
    ] {
        assert!(
            stopped_by(&line, Shell::Posix, "too deeply"),
            "{:?}",
            &line[..20]
        );
    }
    // cmd's strings closed on their line are text; one escaped is not.
    assert!(judge(
        &format!("echo \"{}\"", "(a & b | c) ".repeat(500)),
        Shell::Cmd,
        &windows()
    )
    .is_safe());
    assert!(stopped_by(
        &format!("echo ^\"{}\"", "(".repeat(500)),
        Shell::Cmd,
        "too deeply"
    ));
}
