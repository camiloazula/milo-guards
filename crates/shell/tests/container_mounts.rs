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

#[test]
fn every_case_holds() {
    common::cases::check("container_mounts");
}
