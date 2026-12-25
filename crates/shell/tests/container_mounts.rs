//! A container that mounts a path of this machine runs a command the line
//! hides.
//!
//! The command runs on the files the container mounts. What the line shows of
//! it is judged on the paths of this machine its arguments name.
//!
//! The mounts are `-v` and `--mount` of `docker`, `podman` and `nerdctl`, with
//! `run` or `create`, and compose's `run`. A path beyond the workspace, or a
//! dynamic one, is `unreadable`, as a bubblewrap bind is. The workspace, a
//! temporary folder, a named volume and a volume of the container's own are no
//! mount of the machine.
//!
//! The lines and their answers are in `tests/cases/container_mounts.cases`.

use crate::common;
use milo_guards_shell::{judge, Shell};

#[test]
fn every_case_holds() {
    common::cases::check("container_mounts");
}

#[test]
fn a_long_source_under_many_arguments_is_not_read_further() {
    // Each argument below the mount takes a copy of the source, so the bytes
    // mapped are bounded.
    let source = "a".repeat(30_000);
    let line = format!(
        "docker run -v /srv/{source}:/h alpine rm -rf{}",
        " /h".repeat(11_000)
    );
    let found = judge(&line, Shell::Posix, &common::posix());
    let reasons: Vec<&str> = found
        .findings()
        .iter()
        .map(|finding| finding.reason.as_str())
        .collect();
    assert!(
        reasons.contains(&"names too many paths to read"),
        "{reasons:?}"
    );
}
