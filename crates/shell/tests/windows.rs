//! PowerShell and cmd lines, judged against a Windows machine's paths.
//!
//! The tests cover:
//! - risky PowerShell, `Invoke-Expression` of a download among it;
//! - trap and event actions;
//! - the aliases and functions a PowerShell line sets;
//! - risky cmd;
//! - the Windows spellings of a path, listed below;
//! - scripts run from a place the guard cannot read.
//!
//! The spellings of a path are case, `/dev`, providers, drive-relative paths, a
//! bare drive, and a drive's root. They are also trailing dots and spaces,
//! short names, stream suffixes, long paths, and the letters NTFS folds.
//!
//! Which names a wildcard matches is in `windows_wildcards.rs`. Protected paths
//! are in `protected.rs`. The everyday lines that stay safe are in the front
//! door's `tests/everyday.rs`.
//!
//! The lines and their answers are in `tests/cases/windows.cases`. The time the
//! shells and interpreters a cmd line starts take is in `tests/timing/`.

use crate::common;

use common::lines::{
    after, cmd_commands_read_again, cmd_nested_before_two_ways, names_set_many_times, CMD_CHAINS,
    CMD_JOINED_LINES,
};
use common::windows;
use milo_guards_shell::{judge, Rule, Shell};

#[test]
fn every_case_holds() {
    common::cases::check("windows");
}

#[test]
fn cmd_commands_read_again_are_not_safe() {
    // Each is read again as a statement of its own, holding the rest of the
    // line, and the line still deletes `C:\`. Their time is in
    // `tests/timing/`.
    for line in &cmd_commands_read_again() {
        assert!(
            !judge(line, Shell::Cmd, &windows()).is_safe(),
            "{:?}",
            &line[..40]
        );
    }
}

#[test]
fn cmd_texts_nested_before_a_line_read_two_ways_still_find_what_it_deletes() {
    // Each is read again inside the line, and read the way the line is read,
    // not both ways each time. Their time is in `tests/timing/`.
    for (what, line) in &cmd_nested_before_two_ways() {
        let assessment = judge(line, Shell::Cmd, &windows());
        assert!(
            assessment
                .findings()
                .iter()
                .any(|finding| finding.rule == Rule::Delete),
            "{what}: {assessment:?}"
        );
    }
}

#[test]
fn chains_of_cmd_lines_a_caret_and_line_break_join_still_find_what_follows() {
    // A chain of lines that hold only a label, a comment or a `rem` is read
    // once, and the line after it is found. Their time is in
    // `tests/timing/`.
    for (what, line) in CMD_CHAINS.into_iter().chain([CMD_JOINED_LINES]) {
        let assessment = judge(&line(4 * 1024), Shell::Cmd, &windows());
        assert!(
            assessment
                .findings()
                .iter()
                .any(|finding| finding.rule == Rule::Delete),
            "{what}: {assessment:?}"
        );
    }
}

#[test]
fn commands_of_a_name_the_line_sets_many_times_are_unreadable_or_unknown() {
    // Every command may run any of the targets the line sets its name to, so
    // the readings are bounded, and past the bound the line is unreadable.
    // Their time is in `tests/timing/`.
    for (head, unit, risky) in &names_set_many_times() {
        if !risky {
            continue;
        }
        let assessment = judge(&after(head, unit, 64 * 1024), Shell::PowerShell, &windows());
        assert!(
            assessment
                .findings()
                .iter()
                .any(|finding| matches!(finding.rule, Rule::Unreadable | Rule::Unknown)),
            "{}… {unit}…: {assessment:?}",
            &head[..20]
        );
    }
}
