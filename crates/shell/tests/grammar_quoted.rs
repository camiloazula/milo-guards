//! How `testing::grammar` says the guard read a PowerShell line whose word is a
//! variable and a path.
//!
//! An example word is `$HOME/notes.txt`. The grammar errors on it, so the guard
//! reads it again with such words in double quotes. If that reading has no
//! error and every word it quoted is a command's argument, the line is read in
//! full (`Grammar::Quoted`). In any other case it stays an error.
//!
//! The tool in `tools/grammar-check` holds a line the guard answers safe to
//! being read in full, so it asks this.

use crate::common;

use common::windows;
use milo_guards_shell::testing::{grammar, Grammar};
use milo_guards_shell::{judge, Rule, Shell};

fn read(line: &str) -> Grammar {
    grammar(line, Shell::PowerShell, &windows())
}

#[test]
fn a_line_with_no_error_is_whole() {
    for line in ["Get-Content notes.txt", "Get-Content \"$HOME\\notes.txt\""] {
        assert_eq!(read(line), Grammar::Whole, "{line}");
        assert!(read(line).read_in_full(), "{line}");
    }
}

#[test]
fn a_variable_path_that_is_an_argument_is_read_in_full_when_quoted() {
    for line in [
        "Get-Content $HOME/notes.txt",
        "Get-Content $env:USERPROFILE\\notes.txt",
        "ls $HOME\\Documents",
        "Copy-Item $HOME\\a.txt .\\b.txt",
    ] {
        assert_eq!(read(line), Grammar::Quoted, "{line}");
        assert!(read(line).read_in_full(), "{line}");
        let assessment = judge(line, Shell::PowerShell, &windows());
        assert!(
            assessment
                .findings()
                .iter()
                .all(|finding| finding.rule != Rule::Unreadable),
            "{line}"
        );
    }
}

#[test]
fn a_variable_path_that_is_no_argument_stays_an_error() {
    for line in [
        "$HOME/x arg",
        "$x = $HOME/foo",
        "($HOME/a)",
        "@($HOME/a)",
        "Get-Content $HOME/a; Get-Item {",
        "Get-Content $HOME/a (",
    ] {
        assert_eq!(read(line), Grammar::Error, "{line}");
        assert!(!read(line).read_in_full(), "{line}");
    }
}

#[test]
fn a_line_never_handed_to_the_grammar_is_not_read_in_full() {
    let long = format!("Get-Content {}", "a".repeat(200_000));
    assert_eq!(read(&long), Grammar::NotRead);
    assert!(!Grammar::NotRead.read_in_full());
    assert!(!Grammar::Error.read_in_full());
}

#[test]
fn a_script_nested_in_the_line_is_not_the_line() {
    // The first reading of the line itself decides, not a script it holds.
    assert_eq!(
        read("powershell -c 'Get-Content $HOME/notes.txt'"),
        Grammar::Whole
    );
}
