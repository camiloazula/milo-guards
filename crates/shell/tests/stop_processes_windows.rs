//! Stopping processes in PowerShell and cmd.
//!
//! The stoppers are `Stop-Process`, `taskkill`, `tskill`, `wmic`, a method such
//! as `.Kill()`, and WMI's `Terminate`. Each stops a process safely only when
//! the guard reads which one for sure. It must be a name that is not the
//! system's, a `Get-Process` listing of those, or an id in digits other than 0
//! and 1.
//!
//! A name, a filter or a listing that picks every process is `stop_system`. So
//! is one that picks a process the system needs: `explorer`, `svchost`, the
//! compositor, the remote login. An id, a variable, another cmdlet's listing, a
//! filter or a `-match` pattern the guard cannot read may be any process. It is
//! `stop_unknown`.
//!
//! The lines and their answers are in
//! `tests/cases/stop_processes_windows.cases`. Here are the listings nested
//! deep, and every form of a `-match` pattern, made from a list of patterns.
//! The time long patterns, pipelines and listings take is in `tests/timing/`.

use crate::common;

use common::lines::listing_chain;
use common::{check, windows};
use milo_guards_shell::{judge, Rule, Shell};

#[test]
fn every_case_holds() {
    common::cases::check("stop_processes_windows");
}

/// Checks that a deep listing is still found, and a deeper one is not safe.
///
/// The deeper one is past what the guard reads. The lines with no listing in
/// them are cases.
#[test]
fn a_nested_listing_is_one_finding_and_a_command_with_none_is_not_one() {
    let windows = windows();
    let line = listing_chain(40);
    let findings = judge(&line, Shell::PowerShell, &windows);
    let stops: Vec<_> = findings
        .findings()
        .iter()
        .filter(|finding| finding.rule == Rule::StopUnknown)
        .collect();
    assert!(!stops.is_empty(), "{line}");
    for line in [
        listing_chain(100),
        format!(
            "Stop-Process -InputObject {}x{}",
            "(Get-Process ".repeat(300),
            ")".repeat(300)
        ),
    ] {
        assert!(
            !judge(&line, Shell::PowerShell, &windows).is_safe(),
            "{} bytes",
            line.len()
        );
    }
}

/// Returns the forms a `-match` pattern is stopped through, one line each.
fn match_lines(pattern: &str) -> Vec<String> {
    vec![
        format!("Get-Process | Where-Object {{ $_.Name -match '{pattern}' }} | Stop-Process"),
        format!("Get-Process | Where-Object Name -match '{pattern}' | Stop-Process"),
        format!("Get-Process | ? {{ $_.ProcessName -match '{pattern}' }} | kill"),
        format!("Get-Process | Where-Object {{ $_.Name -match '{pattern}' }} | % Kill"),
        format!(
            "Get-Process | Where-Object {{ $_.Name -match '{pattern}' }} | ForEach-Object {{ $_.Kill() }}"
        ),
    ]
}

/// Checks that every form of each pattern breaks `rule`.
fn all_risky(patterns: &[&str], rule: Rule) {
    let lines: Vec<String> = patterns.iter().flat_map(|p| match_lines(p)).collect();
    let risky: Vec<(&str, Rule)> = lines.iter().map(|line| (line.as_str(), rule)).collect();
    check(Shell::PowerShell, &windows(), &[], &risky);
}

#[test]
fn every_form_of_a_dotnet_match_pattern_is_judged_alike() {
    all_risky(
        &[
            // A process name never holds a folder, so a `/` in a .NET
            // expression ends nothing; the quantifier after it still applies
            // to what it follows.
            "/?explorer",
            "/*explorer",
            "exp/?lorer",
            "svc/*host",
            "/{0}lsass",
            "sm/*ss",
            "smss/{0,}",
            // .NET accepts `^*x` and `$?x`: the anchor may be absent, so they
            // match like `x`.
            "^*explorer",
            "^?explorer",
            "^+explorer",
            "^{0,1}svchost",
            "${0}explorer",
            "$?explorer",
            "explorer$*",
            "lsass$?",
        ],
        Rule::StopSystem,
    );
    // `[.`, `[=` and `[:` that does not close with `word:]` are a plain `[`
    // to .NET, which closes the set at the next `]`; `[a-z-[0]]` is a set
    // minus another. The POSIX reading skips or splits them differently, so
    // the guard cannot tell which processes they pick.
    all_risky(
        &[
            "zz[[.]|.|.]]",
            "zz[[=]|.|=]]",
            "zz[[:]|.|:]]",
            "q[[:]|^|:]]",
            "e[a-z-[0]]",
            "s[a-z-[0-9]]",
            "ex[a-z-[q]]+",
            "sm[a-z-[x]]s",
            "w[a-z-[x]]nlogon",
            "w[^0-9-[x]]nlogon",
        ],
        Rule::StopUnknown,
    );
}
