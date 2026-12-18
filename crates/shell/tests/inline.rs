//! Inline code: Python, JavaScript, Ruby and Perl given with `-c`, `-e`, `eval`
//! or a here-document.
//!
//! The code is read, and what it deletes, writes and runs is judged like the
//! same shell command. A finding names the path and why. A path is read as the
//! shell reads it. Code that starts code is read to a limit. Long code is read
//! in linear time.
//!
//! The lines and their answers are in `tests/cases/inline.cases`. Here are the
//! path a finding names, the code nested past the limit, and long code whose
//! parse the reader stops. The time long code takes is in `tests/timing/`.

use crate::common;

use common::inline::nest;
use common::lines::{
    collapsed_keys, long_code, long_program_calls, long_ruby_code, two_way_calls_then,
};
use common::{posix, rules};
use milo_guards_shell::{judge, Rule, Shell};

#[test]
fn every_case_holds() {
    common::cases::check("inline");
}

#[test]
fn a_finding_names_the_path_and_why() {
    let paths = posix();
    let judge = |line: &str| judge(line, Shell::Posix, &paths).findings().to_vec();

    let home = judge("python3 -c \"import shutil,os; shutil.rmtree(os.path.expanduser('~'))\"");
    assert_eq!(home.len(), 1, "{home:?}");
    assert_eq!(home[0].rule, Rule::Delete);
    assert_eq!(home[0].reason, "deletes your home directory");
    assert_eq!(home[0].target.as_deref(), Some("~"));

    let here = judge("python3 - <<'PY'\nimport shutil\nshutil.rmtree('/home/me')\nPY");
    assert_eq!(here.len(), 1, "{here:?}");
    assert_eq!(here[0].reason, "deletes your home directory");
    assert_eq!(here[0].target.as_deref(), Some("/home/me"));

    let unknown = judge("python3 -c \"exec(input())\"");
    assert_eq!(unknown.len(), 1, "{unknown:?}");
    assert_eq!(unknown[0].rule, Rule::Unknown);
    assert_eq!(unknown[0].reason, "runs code the guard does not read");
    assert_eq!(unknown[0].target.as_deref(), Some("exec(input())"));
}

#[test]
fn code_that_starts_code_is_read_to_a_limit() {
    let paths = posix();
    // Python that runs `python3 -c` that runs Python, each inside the last.
    let mut line = "rm -rf /tmp/x".to_string();
    for level in 1..=12 {
        line = nest(&line);
        let found = rules(&line, Shell::Posix, &paths);
        if level <= 3 {
            // Read through, so not unreadable; the `import os` of each level
            // is not read whole by the strict gate, so it is unknown.
            assert!(
                found.iter().all(|rule| *rule == Rule::Unknown),
                "level {level} is read: {found:?}"
            );
        }
    }
    let found = rules(&line, Shell::Posix, &paths);
    assert!(
        found.contains(&Rule::Unreadable),
        "nested past the limit: {found:?}"
    );

    let deep = format!(
        "python3 -c \"import os; os.remove({}1{})\"",
        "(".repeat(2000),
        ")".repeat(2000)
    );
    let found = rules(&deep, Shell::Posix, &paths);
    assert!(!found.is_empty(), "too deep to read must be risky");

    let deep = format!(
        "node -e \"require('fs').rmSync({}1{})\"",
        "(".repeat(2000),
        ")".repeat(2000)
    );
    let found = rules(&deep, Shell::Posix, &paths);
    assert!(!found.is_empty(), "too deep to read must be risky");
}

#[test]
fn long_inline_code_is_read_unless_it_nests_too_deep() {
    let (rows, chain) = long_code();
    for line in rows {
        assert!(line.len() <= 64 * 1024, "{}", line.len());
        // What nests too deeply to read is not safe, and the rest is read.
        //
        // The body of a quoted here-document is a literal to the shell, so the
        // shell's count of open parentheses does not see it. The reader of the
        // code does. Calls nested past what it reads are code it does not read.
        let assessment = judge(&line, Shell::Posix, &posix());
        let deep = assessment
            .findings()
            .iter()
            .any(|finding| finding.rule == Rule::Unreadable);
        assert_eq!(deep, line.contains(&chain), "{:?}", &line[..20]);
        if line.contains(&"f(".repeat(500)) {
            assert!(!assessment.is_safe(), "{:?}", &line[..20]);
        }
    }
}

#[test]
fn code_whose_parse_the_reader_stops_is_unknown() {
    // Code the reader does not read, up to the reader's length limit, is never
    // safe.
    //
    // The reader does not read code that meets an error, or whose reading is
    // stopped, as its `tests/parse_budget.rs` holds. The code is given with
    // `-c` or `-e`, on the input, or in a here-document. The answer is a
    // finding that the guard does not read it. The effect is unknown, never
    // reads-only.
    //
    // The three pieces of code are:
    // - one where tree-sitter-javascript's recovery goes round the last few
    //   tokens with no end;
    // - one in JavaScript that starts with an error, which the same recovery
    //   wraps again at each of its tokens;
    // - one in Python that starts with an error and goes over comments after
    //   it.
    //
    // Each is stopped where the recovery starts.
    let paths = posix();
    let round = "c(.c(''.(X%'''\"';c(=";
    // Each within the reader's length limit, 64 KiB.
    let javascript = format!("{}{round}", "x;\n".repeat(1_000));
    let python = format!("!=]0x ]{}", "\n#".repeat(1_400));
    let wrapped = format!("in {}", "%c=>; ".repeat(500));
    // Ruby that meets an error: an opener the code never closes, after a
    // run of statements.
    let ruby = format!("{}x = (\n", "x\n".repeat(1_400));
    for (interpreter, code) in [
        ("node", &javascript),
        ("node", &wrapped),
        ("python3", &python),
        ("ruby", &ruby),
    ] {
        let flag = if interpreter == "python3" { "-c" } else { "-e" };
        // The code as one double-quoted word of the line.
        let word = format!("\"{}\"", code.replace('\\', "\\\\").replace('"', "\\\""));
        for line in [
            format!("{interpreter} {flag} {word}"),
            format!("printf %s {word} | {interpreter}"),
            format!("{interpreter} <<'END'\n{code}\nEND"),
        ] {
            let at = format!("{:?}", &line[..line.len().min(30)]);
            assert!(line.len() <= 64 * 1024, "{at}: {}", line.len());
            let assessment = judge(&line, Shell::Posix, &paths);
            assert!(
                assessment
                    .findings()
                    .iter()
                    .any(|finding| finding.rule == Rule::Unknown
                        && finding.reason == "runs code the guard does not read"),
                "{at}: {assessment:?}"
            );
            assert_eq!(
                milo_guards_shell::effect(&line, Shell::Posix, &paths),
                milo_guards_shell::Effect::Unknown,
                "{at}"
            );
        }
    }
}

#[test]
fn many_calls_with_names_of_two_long_strings_are_risky_and_the_delete_after_them_is_found() {
    // Many calls that start a program, each with four names of two 3.8 KB
    // strings, then a delete of the home directory.
    //
    // The reader holds the bytes of the lists of all its calls. So the calls
    // past what the code may build are one list each. The reading goes on to
    // the delete, which is found as the path it is. The reader's
    // `tests/argument_lists.rs` holds the count. The code is given with `-c`,
    // `-e` or in a here-document.
    let paths = posix();
    for line in long_program_calls(64 * 1024) {
        let at = format!("{:?}", &line[..line.len().min(30)]);
        assert!(line.len() <= 64 * 1024, "{at}: {}", line.len());
        let assessment = judge(&line, Shell::Posix, &paths);
        assert!(!assessment.is_safe(), "{at}");
        let findings = assessment.findings();
        assert!(
            findings
                .iter()
                .any(|finding| finding.rule == Rule::Delete
                    && finding.target.as_deref() == Some("~")),
            "{at}: {assessment:?}"
        );
        assert_eq!(
            milo_guards_shell::effect(&line, Shell::Posix, &paths),
            milo_guards_shell::Effect::Changes,
            "{at}"
        );
    }
}

#[test]
fn what_comes_after_calls_that_spend_the_budget_of_lists_is_still_found() {
    // Calls that spend the budget of lists must not hide what the code does
    // after them.
    //
    // Calls with eight names of two strings among their words spend the
    // reader's budget of lists in some 16 calls. They also spend the line's
    // budget, one for every command of it. What the code does after them is
    // found as it is without them. That is a delete of the home directory, the
    // send of a key or a read of one. It holds in the same command and in a
    // later command of the line. The budget never stops the reading, so the
    // answer is never only `unknown`.
    let paths = posix();
    for (line, rule) in two_way_calls_then() {
        let at = format!("{:?}", &line[..line.len().min(60)]);
        assert!(line.len() <= 64 * 1024, "{at}: {}", line.len());
        let found = rules(&line, Shell::Posix, &paths);
        assert!(found.contains(&rule), "{at}: {found:?}");
    }
}

#[test]
fn a_key_a_bound_makes_a_word_only_known_when_it_runs_is_still_read() {
    // A key held by a word that a bound of the reader makes only known when the
    // code runs.
    //
    // The word is a name of two strings, a key and `/tmp/x`, among the words of
    // a call. It goes past a bound: the lists of one call, the paths read out
    // of names, or the budget of lists. A known key path too long to hold once
    // that budget is spent is a row too. The word is then only known when the
    // code runs. The key it held is still a read of one, not `unknown` alone.
    let paths = posix();
    for (line, rule) in collapsed_keys() {
        let at = format!("{:?}", &line[..line.len().min(60)]);
        let found = rules(&line, Shell::Posix, &paths);
        assert!(found.contains(&rule), "{at}: {found:?}");
    }
}

#[test]
fn long_inline_ruby_is_never_safe_unless_it_is_read() {
    // Ruby up to the reader's length limit, in the shapes above and the ones
    // the grammar reads two ways.
    //
    // Every line gets an answer, and the unread ones are not safe.
    let paths = posix();
    for line in long_ruby_code() {
        assert!(line.len() <= 64 * 1024, "{}", line.len());
        let assessment = judge(&line, Shell::Posix, &paths);
        let found = rules(&line, Shell::Posix, &paths);
        if line.contains(&"f(".repeat(500)) {
            assert!(!assessment.is_safe(), "{:?}: {found:?}", &line[..20]);
        }
    }
}

#[test]
fn code_up_to_the_readers_limit_is_read_and_longer_code_is_not() {
    // The reader reads code of at most 64 KiB (`MAX_LEN`), the line's own
    // limit.
    //
    // Inline code of at most the reader's limit on a line is read. It is safe
    // where it is written whole and does nothing. Longer code is not read. A
    // line past the line's own limit is not read at all
    // (`is too long to read`). That holds in each language, however the code is
    // given, and the answer is never safe.
    const MAX_LEN: usize = 64 * 1024;
    let paths = posix();
    let code = |interpreter: &str, filler: usize| match interpreter {
        "python3" => format!("x = '{}'\nprint(x)", "a".repeat(filler)),
        "node" => format!("let x = '{}'; console.log(x)", "a".repeat(filler)),
        _ => format!("x = '{}'\nputs x", "a".repeat(filler)),
    };
    for interpreter in ["python3", "node", "ruby"] {
        let flag = if interpreter == "python3" { "-c" } else { "-e" };
        for (filler, read) in [
            (2_000, true),
            (3_100, true),
            (16_000, true),
            (16_400, true),
            (40_000, true),
            (65_000, true),
            (65_600, false),
            (70_000, false),
        ] {
            let code = code(interpreter, filler);
            assert_eq!(code.len() <= MAX_LEN, read, "{interpreter}");
            for (whole, line) in [
                (true, format!("{interpreter} {flag} \"{code}\"")),
                (false, format!("{interpreter} <<'END'\n{code}\nEND")),
            ] {
                let found = format!("{interpreter} {filler}: {:?}", &line[..line.len().min(30)]);
                let assessment = judge(&line, Shell::Posix, &paths);
                let unread = assessment.findings().iter().any(|finding| {
                    finding.rule == Rule::Unreadable && finding.reason == "is too long to read"
                        || finding.rule == Rule::Unknown
                            && finding.reason == "runs code the guard does not read"
                });
                assert_eq!(unread, !read, "{found}: {assessment:?}");
                // A line is safe only for code written whole on it, and read.
                if read && whole {
                    assert!(assessment.is_safe(), "{found}: {assessment:?}");
                }
                if !read {
                    assert!(!assessment.is_safe(), "{found}: {assessment:?}");
                }
            }
        }
    }
}

// The reader's work is counted only where the guard reads inline code.
#[cfg(feature = "inline")]
#[test]
fn every_reading_of_a_line_s_code_draws_from_one_budget() {
    // The reader reads the code of a line, and the code `eval` and `exec` run
    // in it, within one budget.
    //
    // The budget is made for the line. So code nested four deep costs what the
    // line's length allows, not four times it. Each row is one of three shapes:
    // - one the reader stops on: an error after which a lexer goes over the
    //   same comments again, the round;
    // - one it finds too deep to read: a chain of calls;
    // - one it reads whole.
    //
    // Each is nested in `eval` or `exec` from none to four deep, given as a
    // here-document. Its work is held to the budget of the line, written out
    // (see the reader's `tests/parse_budget.rs`). The answer is never safe.
    use milo_guards_shell::testing::lexed;
    let paths = posix();
    let rows: [(&str, &str, String); 5] = [
        (
            "node",
            "eval",
            format!("/*xfrom  @catch{}", "@/*== ".repeat(250)),
        ),
        ("python3", "exec", format!("!=]0x ]{}", "\n#".repeat(700))),
        ("node", "eval", format!("x{}", "()".repeat(700))),
        (
            "node",
            "eval",
            format!("x;\n{}c(.c(''.(X%'''\"';c(=", "x;\n".repeat(450)),
        ),
        ("python3", "exec", "print(1); x = [1, 2, 3]\n".repeat(60)),
    ];
    for (interpreter, runs, code) in rows {
        let mut code = code;
        for depth in 0..=4 {
            let line = format!("{interpreter} - <<'END'\n{code}\nEND");
            let at = format!(
                "{interpreter} {depth} deep: {:?}",
                &code[..code.len().min(30)]
            );
            if line.len() > 64 * 1024 {
                break;
            }
            let read = lexed(&line, Shell::Posix, &paths);
            assert!(!read.answer.is_safe(), "{at}");
            let work = read.reader.unwrap_or_else(|| panic!("{at}: nothing read"));
            let len = line.len();
            // The bounds of a budget for the line, as the reader's own tests
            // write them, and what a count may go past one before it is seen.
            let bounds = [
                ("reports", work.reports, len / 6 + 64 + 1),
                ("quiet", work.quiet, 64 + 1),
                ("tangled", work.tangled, 384 + 16),
                ("selected", work.selected, 1024 + 4096),
                ("handed", work.handed, len * 64 + (16 << 20) + 259 * 12),
                ("walked", work.walked, len * 16 + (64 << 10) + len),
            ];
            for (what, count, most) in bounds {
                assert!(count <= most, "{at}: {what} {count}, over {most}");
            }
            code = format!("{runs}({code:?})");
        }
    }
}

// The reader's work is counted only where the guard reads inline code.
#[cfg(feature = "inline")]
#[test]
fn pieces_of_a_line_each_read_whole_are_held_together() {
    // Python that tree-sitter reads two ways at once, given in piece after
    // piece of one line.
    //
    // The versions are merged at each token, and built at the end way by way.
    // Each piece has stars where Python allows none, and is refused before it
    // is parsed. Pieces that each meet an error are each stopped where the
    // recovery starts. Every piece is code the guard does not read, and the
    // line is held to its reports.
    use milo_guards_shell::testing::lexed;
    let paths = posix();
    let rows = [
        ("+*a".repeat(256), 80, false),
        ("if/*a".repeat(512), 24, false),
        ("+*a".repeat(170), 110, false),
        // Lines of four at the top level, and `if` then `-*a`: Python with
        // stars where Python
        // allows none, refused before each is parsed.
        ("+*a+*a+*a+*a\n".repeat(60), 70, false),
        (format!("if{}", "-*a".repeat(260)), 70, false),
    ];
    for (code, pieces, stopped) in rows {
        let line = (0..pieces)
            .map(|piece| format!("python3 -c '{code}#{piece}'"))
            .collect::<Vec<_>>()
            .join(" ; ");
        let at = format!("{pieces} pieces of {:?}", &code[..6]);
        assert!(line.len() <= 64 * 1024, "{at}: {} bytes", line.len());
        let read = lexed(&line, Shell::Posix, &paths);
        assert!(!read.answer.is_safe(), "{at}");
        let work = read.reader.unwrap_or_else(|| panic!("{at}: nothing read"));
        assert_eq!(work.stopped, stopped, "{at}: {work:?}");
        if !stopped {
            assert_eq!(work.errors, pieces, "{at}: {work:?}");
        }
        // The bounds in all of a budget, as the reader's own tests write
        // them, and what a count may go past one before it is seen.
        let bounds = [
            ("quiet", work.quiet, 64 + 1),
            ("tangled", work.tangled, 384 + 16),
            ("selected", work.selected, 1024 + 4096),
            ("reports", work.reports, line.len() / 6 + 64 + 1),
        ];
        for (what, count, most) in bounds {
            assert!(count <= most, "{at}: {what} {count}, over {most}");
        }
    }
}
