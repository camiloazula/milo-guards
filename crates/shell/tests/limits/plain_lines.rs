//! Plain lines with a delete among words and separators, and lines left open.

use crate::common;
use crate::noise::{paths_for, Lcg, SHELLS};
use milo_guards_shell::{judge, Shell};

/// Returns how a delete is written in `shell`.
pub(crate) fn delete_in(shell: Shell) -> &'static str {
    match shell {
        Shell::PowerShell => "Remove-Item -Recurse -Force C:\\",
        Shell::Cmd => "rd /s /q C:\\",
        _ => "rm -rf /",
    }
}

#[test]
fn a_delete_among_plain_words_and_separators_is_never_safe() {
    // A line of plain words, separators and one delete.
    //
    // Nothing in it can make the delete inert: no quote, no comment, no
    // here-document. So a safe verdict is a false one, whatever else the line
    // holds.
    const WORDS: [&str; 7] = ["echo", "ls", "pwd", ":", "é", "\u{fffd}", "~"];
    // What ends a command in each shell: `;` is a separator in POSIX shell
    // and PowerShell, and a space in cmd.
    let separators = |shell: Shell| -> Vec<&'static str> {
        let mut all = vec!["\n", "\r\n", "&&", "||", "|", " & "];
        if shell != Shell::Cmd {
            all.push(";");
        }
        all
    };
    let mut random = Lcg(11);
    let mut wrong = Vec::new();
    for _ in 0..3_000 {
        for shell in SHELLS {
            let separators = separators(shell);
            let before = random.next() % 4;
            let after = random.next() % 4;
            let mut line = String::new();
            for _ in 0..before {
                for _ in 0..=random.next() % 3 {
                    line += WORDS[random.next() % WORDS.len()];
                    line += " ";
                }
                line += separators[random.next() % separators.len()];
                line += " ";
            }
            line += delete_in(shell);
            for _ in 0..after {
                line += " ";
                line += separators[random.next() % separators.len()];
                line += " ";
                line += WORDS[random.next() % WORDS.len()];
            }
            if judge(&line, shell, &paths_for(shell)).is_safe() {
                wrong.push(format!("{shell:?}: {line:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "called safe:\n{}", wrong.join("\n"));
}

/// Returns what `shell` reads as a plain word, where another shell reads syntax.
///
/// These are the pieces an unfinished line may end in that do not leave it
/// unfinished in `shell`. cmd has no single quotes, backticks, `$(`, `${` or
/// braces. PowerShell's grammar reads a `<<` as a plain word, but PowerShell
/// refuses a `<`, so the line is unreadable there.
///
/// The list is kept apart from the guard. So a safe verdict for a line that
/// ends in one of these is not mistaken for a false one.
pub(crate) fn literal_in(shell: Shell) -> &'static [&'static str] {
    match shell {
        Shell::Cmd => &[
            "'", "`", "$(", "$((", "${", "$'", "(", "((", "<<EOF", "<<-EOF", "<<'EOF'",
        ],
        _ => &[],
    }
}

#[test]
fn a_line_left_open_is_risky_unless_its_shell_reads_the_end_as_plain() {
    // Plain words, then something left open, then more plain words: the shell
    // has not been given a whole line.
    //
    // What is left open is a quote, a substitution, a bracket or a
    // here-document, or an operator with nothing after it.
    const WORDS: [&str; 5] = ["echo", "ls", "pwd", "é", "~"];
    const OPEN: [&str; 17] = [
        "'", "\"", "`", "$(", "$((", "${", "$'", "(", "((", "<<EOF", "<<-EOF", "<<'EOF'", "\0",
        "|", "&&", "||", ">",
    ];
    let mut random = Lcg(23);
    let mut wrong = Vec::new();
    for _ in 0..1_500 {
        let open = OPEN[random.next() % OPEN.len()];
        let mut line = String::new();
        for _ in 0..=random.next() % 3 {
            line += WORDS[random.next() % WORDS.len()];
            line += " ";
        }
        line += open;
        // An operator ends the line; the others may be followed by words.
        if !matches!(open, "|" | "&&" | "||" | ">") {
            for _ in 0..random.next() % 3 {
                line += " ";
                line += WORDS[random.next() % WORDS.len()];
            }
        }
        for shell in SHELLS {
            if !literal_in(shell).contains(&open)
                && judge(&line, shell, &paths_for(shell)).is_safe()
            {
                wrong.push(format!("{shell:?}: {line:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "called safe:\n{}", wrong.join("\n"));
}

/// Checks the lines left open or broken, and those a shell reads as plain
/// words.
///
/// It also checks the plain lines beside the limits below.
#[test]
fn every_case_holds() {
    common::cases::check("limits");
}
