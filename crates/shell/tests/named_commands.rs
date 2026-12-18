//! A program that runs a command named in a variable or option runs it too.
//!
//! The line names that command.
//!
//! The variable is set in front of it, or with `env`, `export`, PowerShell's
//! `$env:` or cmd's `set`. The command is read as a line of the shell the
//! program hands it to, and judged by every rule. Examples:
//! - `GIT_SSH_COMMAND='…' git fetch`
//! - `PAGER='…' git log`
//! - `ssh -o ProxyCommand='…'`
//! - `git rebase -x '…'`
//! - `fd -x cmd`
//! - `sort --compress-program=prog`
//!
//! A value only known when it runs is a command only known when it runs.
//!
//! The lines and their answers are in `tests/cases/named_commands.cases`.

use crate::common;

#[test]
fn every_case_holds() {
    common::cases::check("named_commands");
}

const TOO_MANY: &str = "runs the command a variable sets too many times to read";

/// Whether the line is unreadable for running a command a variable sets too
/// often.
///
/// The variable is set more times, or with more values, than the guard reads.
fn too_many(line: &str) -> bool {
    common::judge_agreeing(line, milo_guards_shell::Shell::Posix, &common::posix())
        .findings()
        .iter()
        .any(|finding| finding.reason == TOO_MANY)
}

#[test]
fn a_program_is_read_with_at_most_sixty_four_values_of_its_variables() {
    let line = |values: usize| {
        let mut line = (0..values).fold(String::new(), |line, at| {
            line + "PAGER=a" + &at.to_string() + "; "
        });
        line.push_str("git log");
        line
    };
    assert!(!too_many(&line(64)));
    assert!(too_many(&line(65)));
    // The same value given again is one value.
    assert!(!too_many(&format!(
        "{}git log",
        "export PAGER=a; ".repeat(200)
    )));
}

#[test]
fn the_commands_variables_name_share_a_budget_of_readings() {
    // Each reading counts 64 bytes at the least against the longest line.
    let line = |programs: usize| format!("export GIT_PAGER=a; {}", "git log; ".repeat(programs));
    assert!(!too_many(&line(1_000)));
    assert!(too_many(&line(1_100)));
}

/// Checks that a value attached to a dynamic option word shows as the next
/// word.
///
/// The value is attached with `=`.
///
/// It is shown without the quote that opened the word.
#[test]
fn a_command_only_known_when_it_runs_keeps_its_value_as_the_target() {
    let target = |line: &str| {
        let assessment =
            common::judge_agreeing(line, milo_guards_shell::Shell::Posix, &common::posix());
        assessment.findings()[0].target.clone()
    };
    for line in [
        "sort \"--compress-program=$X\" x",
        "sort --compress-program=$X x",
        "sort --compress-program $X x",
    ] {
        assert_eq!(target(line).as_deref(), Some("$X"), "{line}");
    }
    assert_eq!(
        target("sort --compress-program=\"$X\" x").as_deref(),
        Some("\"$X\"")
    );
    assert_eq!(
        target("sort --compress-program \"$X\" x").as_deref(),
        Some("\"$X\"")
    );
    assert_eq!(
        target("ssh -o\"ProxyCommand=$X\" host").as_deref(),
        Some("\"ProxyCommand=$X\"")
    );
    assert_eq!(target("git rebase -x$CMD main").as_deref(), Some("$CMD"));
    assert_eq!(
        target("git rebase -ix\"$CMD\" main").as_deref(),
        Some("\"$CMD\"")
    );
    assert_eq!(
        target("git rebase \"-x$CMD\" main").as_deref(),
        Some("$CMD")
    );
    assert_eq!(
        target("git rebase \"-ix$CMD\" main").as_deref(),
        Some("$CMD")
    );
    // The same joined to the options of fd, git grep and git clone, whose
    // `=` after a short option is not part of the value for fd.
    for line in [
        "fd --exec=$X pattern",
        "fd --exec-batch=$X pattern",
        "fd -x$X pattern",
        "fd -Hx$X pattern",
        "fd -X=$X pattern",
        "git grep -O$X foo",
        "git grep --open-files-in-pager=$X foo",
        "git grep -iO$X foo",
    ] {
        assert_eq!(target(line).as_deref(), Some("$X"), "{line}");
    }
    assert_eq!(target("fd --exec==$X pattern").as_deref(), Some("=$X"));
    // A quote that closes before the value is no part of it.
    for (line, value) in [
        ("fd '-x'$X pattern", "$X"),
        ("fd '--exec='$X pattern", "$X"),
        ("git rebase '-x'$CMD main", "$CMD"),
        ("git rebase '--exec='$CMD main", "$CMD"),
        ("git grep '-O'$X foo", "$X"),
        ("git rebase -ix\"$CMD\" main", "\"$CMD\""),
        ("ssh -o Include=$X host", "$X"),
        ("ssh -F$X host", "$X"),
        ("ssh -F\"$X\" host", "\"$X\""),
        ("ssh -oInclude=$X host", "$X"),
        ("ssh -o'Include='$X host", "$X"),
        ("ssh -o \"Include=$X\" host", "$X"),
        ("ssh -o Include=\"$X\" host", "\"$X\""),
        ("ssh -o \"$OPT\" host", "\"$OPT\""),
        ("ssh -o\"$OPT\" host", "\"$OPT\""),
        ("fd --e\\xec=$X pattern", "$X"),
        ("fd --exec=a\\ $X pattern", "a\\ $X"),
    ] {
        assert_eq!(target(line).as_deref(), Some(value), "{line}");
    }
    assert_eq!(
        target("git clone --config=core.sshCommand=$X url").as_deref(),
        Some("core.sshCommand=$X")
    );
    assert_eq!(
        target("git clone -ccore.sshCommand=$X url").as_deref(),
        Some("core.sshCommand=$X")
    );
}

/// Checks that a dynamic setting of `sshfs -o` shows only itself.
///
/// It does not show the settings after it in the list.
#[test]
fn a_setting_of_a_list_shows_only_itself() {
    let assessment = common::judge_agreeing(
        "sshfs h:/ m -o Include=$Y,ssh_command=$X,b=$Z",
        milo_guards_shell::Shell::Posix,
        &common::posix(),
    );
    let targets: Vec<Option<String>> = assessment
        .findings()
        .iter()
        .map(|finding| finding.target.clone())
        .collect();
    assert!(targets.contains(&Some("$Y".to_string())), "{targets:?}");
    assert!(
        targets.contains(&Some("ssh_command=$X".to_string())),
        "{targets:?}"
    );
    assert!(
        targets
            .iter()
            .flatten()
            .all(|target| !target.contains(',') || target == "Include=$Y,ssh_command=$X,b=$Z"),
        "{targets:?}"
    );
}
