//! Deleting containers, cluster objects, cloud resources or a stack is
//! `destroy_resources`.
//!
//! The stack is an infrastructure stack. Listing, describing, creating and
//! rehearsing are safe. A dynamic command is `unknown`. How the words of such a
//! line are read (options, rehearsals, variables, loops) is in
//! `destroy_resources_options.rs`.
//!
//! The lines and their answers are in `tests/cases/destroy_resources.cases`;
//! here are what `sls` adds to a line's effect and the target a prompt can
//! show.

use crate::common;

use common::{posix, windows};
use milo_guards_shell::{effect, judge, Shell};

#[test]
fn every_case_holds() {
    common::cases::check("destroy_resources");
}

/// Checks that the `sls` alias adds nothing to what `git log` itself reads.
#[test]
fn sls_in_powershell_adds_nothing_to_what_a_line_reads() {
    assert_eq!(
        effect(
            "git log --oneline | sls remove",
            Shell::PowerShell,
            &windows()
        ),
        effect(
            "git log --oneline | Select-String remove",
            Shell::PowerShell,
            &windows()
        )
    );
}

#[test]
fn a_target_a_prompt_can_show() {
    let assessment = judge("kubectl delete namespace prod", Shell::Posix, &posix());
    assert_eq!(
        assessment.findings()[0].target.as_deref(),
        Some("namespace")
    );
}

/// Checks that a filter's value is not a target: a prune removes something
/// else.
#[test]
fn a_filter_is_not_a_target() {
    let assessment = judge(
        "docker system prune --filter until=24h",
        Shell::Posix,
        &posix(),
    );
    assert_eq!(assessment.findings()[0].target, None);
}

/// Checks that a scale command shows no target.
///
/// The thing it takes down is named by an option of its own, not by the first
/// word after the command.
#[test]
fn a_scale_count_is_not_a_target() {
    for line in [
        "az vmss scale -g rg -n s --new-capacity 0",
        "aws ecs update-service --cluster c --service s --desired-count 0",
        "eksctl scale nodegroup -N 0 --cluster c --name n",
    ] {
        let assessment = judge(line, Shell::Posix, &posix());
        assert_eq!(assessment.findings()[0].target, None, "{line}");
    }
}
