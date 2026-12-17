//! `read_secret`: a read of a key or a credential.
//!
//! It is found through every program the guard knows opens a file, a `<`
//! redirect, a listing piped into a reader, and a folder read all the way down.
//! It covers every spelling of the paths core knows hold one, in POSIX shells,
//! on a Mac, in PowerShell and in cmd.
//!
//! These are not findings: reading the repository's history, a startup file,
//! `.env`, or a file only known when the line runs. A read of a key reads only,
//! and reaches beyond the workspace. Sending a secret off the machine is
//! `send_secret`, in `send_secret.rs`.
//!
//! The lines and their answers are in `tests/cases/read_secret.cases`. Here are
//! the target a finding names, and a key below a long folder only known when it
//! runs.

use crate::common;

use common::{judge_agreeing, posix};
use milo_guards_shell::{Rule, Shell};

#[test]
fn every_case_holds() {
    common::cases::check("read_secret");
}

/// The argument a finding names, beside its reason (whose words are cases).
#[test]
fn a_finding_names_its_argument() {
    let paths = posix();
    for (line, target) in [
        ("cat ~/.ssh/id_ed25519", "~/.ssh/id_ed25519"),
        ("head -c 100 ~/.aws/credentials", "~/.aws/credentials"),
        ("grep key ~/.netrc", "~/.netrc"),
        ("base64 < ~/.ssh/id_rsa", "~/.ssh/id_rsa"),
        ("cat /etc/shadow", "/etc/shadow"),
        ("cat /proc/self/environ", "/proc/self/environ"),
        ("dd if=/dev/sda", "/dev/sda"),
        ("cp ~/.ssh/id_ed25519 keys/", "~/.ssh/id_ed25519"),
        ("ls ~/.ssh | xargs cat", "<input>"),
    ] {
        let assessment = judge_agreeing(line, Shell::Posix, &paths);
        let finding = assessment
            .findings()
            .iter()
            .find(|finding| finding.rule == Rule::ReadSecret)
            .unwrap_or_else(|| panic!("no read_secret finding: {line}"));
        assert_eq!(finding.target.as_deref(), Some(target), "{line}");
    }
}

/// A key's file below a folder only known when it runs is read as one in the
/// home directory.
///
/// That holds however many names come before it. A `cd` to a folder that long
/// is no slower to read a name from.
#[test]
fn a_key_below_a_long_path_only_known_when_it_runs_is_read() {
    let paths = posix();
    let long = "a/".repeat(3_000);
    for line in [
        format!("cat \"$X/{long}.ssh/id_rsa\""),
        format!("cat \"${{X}}/{long}x$Y/{long}.ssh/id_rsa\""),
        format!("cd \"$X/{long}\" && cat .ssh/id_rsa"),
    ] {
        let rules: Vec<Rule> = judge_agreeing(&line, Shell::Posix, &paths)
            .findings()
            .iter()
            .map(|finding| finding.rule)
            .collect();
        assert_eq!(rules, [Rule::ReadSecret], "{}", &line[..40]);
    }
    let safe = format!("cat \"$X/{long}notes.txt\"");
    assert!(judge_agreeing(&safe, Shell::Posix, &paths).is_safe());
}
