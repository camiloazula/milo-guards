//! Here-documents: where a body ends, and what in it the shell runs.
//!
//! The shell ends a body only at a line that is exactly its delimiter, after
//! leading tabs for `<<-`. The grammar also ends it at a line only near the
//! delimiter: ` PY`, `PY `, `PY #...` or `PY ;...`. It then judges the rest as
//! shell commands, while the program reads it as its input. So such a line is
//! Unreadable, not guessed at, in `"$(…)"` as outside it.
//!
//! Bash, sh and zsh join a backslash-newline in an unquoted body before they
//! look for the end line. The shell runs the `$(…)` and backtick substitutions
//! in such a body. Text before a here-document that only looks like one hides
//! nothing that follows. Neither does text whose quotes and brackets a plain
//! scan misreads.
//!
//! The lines and their answers are in `tests/cases/here_documents.cases`. Here
//! are the lines made for each quoted delimiter.

use crate::common;

use common::lines::{
    latex_rows, operator_run, operator_run_is_code, ESCAPED_REDIRECTS, LATEX_ROWS,
    OPERATOR_HOLDERS, OPERATOR_RUNS,
};
use common::{check, posix, reason};
use milo_guards_shell::{Rule, Shell};

#[test]
fn every_case_holds() {
    common::cases::check("here_documents");
}

/// Checks that a quoted delimiter is read through its closing quote, whatever
/// it holds.
///
/// So `<<'E;F'` is `E;F`.
///
/// Read short, it leaves the rest of the quote open. The body then copies
/// everything after it, so a backslash-newline in the lines below is never
/// joined.
#[test]
fn a_quoted_delimiter_with_an_operator_or_space_is_read_whole() {
    let tail = "\nr\\\nm -rf /home/me";
    let rows: Vec<(String, Rule)> = [
        ("'E;F'", "E;F"),
        ("'E O'", "E O"),
        ("\"E O\"", "E O"),
        ("'E)'", "E)"),
        ("'E&F'", "E&F"),
        ("'E>F'", "E>F"),
        ("'E(F'", "E(F"),
        ("'E|F'", "E|F"),
    ]
    .iter()
    .flat_map(|(quoted, word)| {
        [
            format!("echo \"$(cat <<{quoted}\nx\n{word}\n)\"{tail}"),
            format!("echo \"`cat <<{quoted}\nx\n{word}\n`\"{tail}"),
        ]
    })
    .map(|line| (line, Rule::Delete))
    .collect();
    let rows: Vec<(&str, Rule)> = rows
        .iter()
        .map(|(line, rule)| (line.as_str(), *rule))
        .collect();
    check(Shell::Posix, &posix(), &[], &rows);
}

/// Checks that a body of operator characters, counted before the parse, is
/// unreadable.
///
/// The bash grammar reads `\||` repeated as a pipeline of thousands of stages
/// that ends in an error. Uncounted, that takes memory with the square of the
/// line: 4 GB at the length limit. So the pipes are counted before the parse,
/// escaped ones too. The line is unreadable, with a reason that tells why, in
/// every shape of `common::lines` at the length limit. The time is held in
/// `timing/`, and the memory in `memory.rs`.
///
/// That includes the shapes where the body ends at a line that starts with the
/// delimiter: `MILOEOF` and the run, or after blanks, ` MILOEOF`. The grammar
/// reads that line, with what follows, as code. The shell reads the body on to
/// the delimiter. Uncounted, these cost:
/// - 4.9 s and 4.5 GB for `\||`;
/// - 11 s and 9 GB for `a|`;
/// - 14.6 s and 6.7 GB after a blank.
///
/// A run of text (`a|`) that is a body of its own is a literal, and is not
/// among them.
#[test]
fn a_body_of_escaped_operators_is_unreadable_for_the_count_of_its_pipes() {
    let mut counted = 0;
    for holder in OPERATOR_HOLDERS {
        for unit in OPERATOR_RUNS {
            if !operator_run_is_code(holder, unit) {
                continue;
            }
            counted += 1;
            let line = operator_run(holder, unit, 64 * 1024);
            assert!(line.len() <= 64 * 1024, "{}", line.len());
            // A carriage return is a finding of its own, which may come
            // first: the count's is among the findings.
            let found = common::judge_agreeing(&line, Shell::Posix, &posix());
            assert!(
                found.findings().iter().any(|f| f.rule == Rule::Unreadable
                    && f.reason == "chains too many commands to read"),
                "{unit:?} in {:?}: {:?}",
                holder.0,
                found.findings()
            );
        }
    }
    assert!(counted > 60, "{counted}");
}

/// Checks that the count stopping them reads a body as a literal, as shells do.
///
/// The body is code only when the grammar reads it as code.
///
/// So a long body of the same characters that starts with a line of text is
/// safe.
#[test]
fn a_long_body_of_operators_that_starts_with_text_is_a_literal() {
    for unit in OPERATOR_RUNS {
        let line = operator_run(("cat <<'MILOEOF'\nq\n", "\nMILOEOF"), unit, 64 * 1024);
        let found = common::judge_agreeing(&line, Shell::Posix, &posix());
        assert!(found.is_safe(), "{unit:?}: {:?}", found.findings());
    }
}

/// Checks that a LaTeX body written through `<<'EOF'` is counted as code.
///
/// Its body starts with a backslash.
///
/// A row of it ends in `\\` and a line break. That line break is a real one and
/// ends the pipeline, so the pipes of each row are counted for the row. After
/// one backslash it would join the lines. Each line is safe and takes no more
/// than the text does (`timing/`).
#[test]
fn a_latex_body_whose_rows_end_in_two_backslashes_is_safe() {
    for sample in LATEX_ROWS {
        for size in [4 * 1024, 16 * 1024, 64 * 1024] {
            let line = latex_rows(sample, size);
            assert!(line.len() <= 64 * 1024, "{}", line.len());
            let found = common::judge_agreeing(&line, Shell::Posix, &posix());
            assert!(
                found.is_safe(),
                "{sample:?} at {size}: {:?}",
                found.findings()
            );
        }
    }
}

/// Checks that an escaped `|`, `<` or `>` does not start `|&`, `<&` or `>&`.
///
/// So the `&` after it ends the pipeline and runs it in the background. A line
/// of such pipelines of 20 stages is as safe as one of plain pipelines. The
/// grammar reads it whole, up to the pipes a line is read for in all
/// (`MAX_LINE_PIPES` in `pre_parse_limits.rs`).
#[test]
fn an_ampersand_after_an_escaped_redirect_character_ends_the_pipeline() {
    for end in ESCAPED_REDIRECTS {
        let unit = format!("{}echo a{end}", "echo a|".repeat(20));
        let line = format!("echo {}", common::filled(&unit, 24 * 1024, 5));
        let found = common::judge_agreeing(&line, Shell::Posix, &posix());
        assert!(found.is_safe(), "{end:?}: {:?}", found.findings());
        // Where the character is not escaped it is a redirect, the
        // pipeline goes on, and the line is stopped.
        let plain = unit.replace('\\', "");
        let line = format!("echo {}", common::filled(&plain, 24 * 1024, 5));
        assert_eq!(
            reason(&line, Shell::Posix, &posix(), Rule::Unreadable).as_deref(),
            Some("chains too many commands to read"),
            "{end:?}"
        );
        // Past the pipes a line is read for, the grammar is not asked. Asked,
        // it takes just over a quarter of a second over 64 KiB of them.
        let line = format!("echo {}", common::filled(&unit, 64 * 1024, 5));
        assert_eq!(
            reason(&line, Shell::Posix, &posix(), Rule::Unreadable).as_deref(),
            Some("chains too many commands to read"),
            "{end:?}"
        );
    }
}
