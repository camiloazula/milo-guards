//! Judges the files of this machine `docker cp` and its kin read and write.

use crate::detect::resources::{self, ENGINE_VALUES};
use crate::detect::Checker;
use crate::unit::{Arg, Unit};

impl Checker<'_> {
    /// Judges a copy from a container to this machine.
    ///
    /// `docker cp`, `podman cp` and `nerdctl cp`, and their `container` and
    /// `compose` forms, copy a file of the container to where they are told on
    /// this machine. The copy is judged as a write where it lands.
    pub(crate) fn judge_container_copy(&mut self, unit: &Unit, key: &str) {
        let (_, written) = container_copy(resources::read_as(key), &unit.args);
        for file in written {
            self.judge_content_write(unit.shell, unit.scope(), &file, "writes to");
        }
    }
}

/// Returns the operands of a command that copies a file between a container and here.
///
/// The programs are `docker`, `podman` and `nerdctl`. The operands come after
/// the command: `cp`, `container cp` and `compose cp`.
fn copy_operands<'a>(key: &str, args: &'a [Arg]) -> Option<&'a [Arg]> {
    if !matches!(key, "docker" | "podman" | "nerdctl") {
        return None;
    }
    let (command, rest) = resources::command(args, ENGINE_VALUES)?;
    match command.known()? {
        "cp" => Some(rest),
        "container" => {
            let (sub, rest) = resources::command(rest, &[])?;
            (sub.known()? == "cp").then_some(rest)
        }
        "compose" => {
            let (sub, rest) = resources::command(rest, resources::COMPOSE_VALUES)?;
            (sub.known()? == "cp").then_some(rest)
        }
        _ => None,
    }
}

/// Returns whether `arg`, an operand of `cp`, names a file of a container (`CONTAINER:PATH`).
///
/// It does as the engine reads it: a word with a colon after a name, which
/// is no path. A word is a path when a separator comes before the colon, or
/// when it starts with a dot or a root.
fn in_container(arg: &Arg) -> bool {
    arg.known().is_some_and(|text| {
        !text.starts_with(['/', '\\', '.'])
            && text
                .find(':')
                .is_some_and(|colon| colon > 0 && !text[..colon].contains(['/', '\\']))
    })
}

/// Returns the files of this machine a container copy reads, and the ones it writes.
///
/// They come as `(read, written)`. The operand after the container's file is
/// where it lands. The operand before it is read to go in. `-` (the input or
/// the output of a tar) is no file. A dynamic word may be either of the
/// container's or this machine's.
pub(crate) fn container_copy(key: &str, args: &[Arg]) -> (Vec<Arg>, Vec<Arg>) {
    let Some(rest) = copy_operands(key, args) else {
        return (Vec::new(), Vec::new());
    };
    let operands = crate::unit::operands(rest, &["--index"]);
    let (Some(from), Some(to)) = (operands.first(), operands.last()) else {
        return (Vec::new(), Vec::new());
    };
    if operands.len() < 2 {
        return (Vec::new(), Vec::new());
    }
    let local = |arg: &&Arg| arg.known() != Some("-");
    let (mut read, mut written) = (Vec::new(), Vec::new());
    match (in_container(from), in_container(to)) {
        (true, false) => written.extend(Some(*to).filter(local)),
        (false, true) => read.extend(Some(*from).filter(local)),
        (false, false) => {
            // A dynamic word may be the container's.
            if from.known().is_some() {
                read.extend(Some(*from).filter(local).filter(|_| to.known().is_none()));
            } else {
                written.extend(Some(*to).filter(local).filter(|_| from.known().is_none()));
            }
        }
        (true, true) => {}
    }
    (
        read.into_iter().cloned().collect(),
        written.into_iter().cloned().collect(),
    )
}
