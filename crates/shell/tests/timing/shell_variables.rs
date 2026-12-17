//! Timing of shell variables, escaped operators and LaTeX bodies.

use crate::common::lines::{
    latex_rows, names, operator_run, operator_run_is_code, LATEX_ROWS, OPERATOR_HOLDERS,
    OPERATOR_RUNS,
};
use crate::common::{at, posix, Maker};
use crate::{assert_linear, serial};
use milo_guards_shell::Shell;

// ---- shell variables ----

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_line_that_sets_bash_env_or_moves_over_and_over_is_read_in_linear_time() {
    let _serial = serial();
    // At 64 KB each line holds the counts written here (`at`), and at 16 KB a
    // quarter of them.
    //
    // The long one must take about four times as long as the short one, not
    // sixteen.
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
    // At 64 KB each line holds the counts written here (`at`), and at 16 KB a
    // quarter of them.
    //
    // The long one must take about four times as long as the short one, not
    // sixteen.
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
    // error.
    //
    // It sits in a here-document's body, which the grammar reads as code when
    // it starts with a backslash, or in plain words. Uncounted, the grammar's
    // recovery takes memory and time with the square of the stages: 4 GB and 4
    // s at the length limit.
    //
    // The pipes are counted before the parse (`MAX_PIPES` in
    // `pre_parse_limits.rs`). That count includes an escaped `|`, `;` and `&`.
    // So the line is stopped at once. The memory is held in `tests/memory.rs`,
    // and the answer beside the rules, in `here_documents.rs`.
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
    // Such a body is counted as code, and each row ends in `\\` and a real line
    // break.
    //
    // So the pipes of a row are a pipeline of their own. The body is read
    // whole, as the grammar reads it, at the cost of the text. If the line
    // break after `\\` joined the lines, the body would be one pipeline of
    // thousands of stages, and be stopped.
    let paths = posix();
    for sample in LATEX_ROWS {
        assert_linear(&format!("{:?}", sample.1), Shell::Posix, &paths, |size| {
            latex_rows(sample, size)
        });
    }
}
