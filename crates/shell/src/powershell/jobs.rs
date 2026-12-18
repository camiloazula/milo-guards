//! The jobs a line starts and the runspace they run in.

use std::ops::Range;

use tree_sitter::Node;

use super::params::{parameter, Params};
use super::PowerShellWalker;
use crate::powershell::node_kinds;
use crate::unit::Arg;
use crate::{unit, Shell};

impl PowerShellWalker<'_> {
    /// Returns the folder a `Start-Job` among `own` starts its job in.
    ///
    /// It is its `-WorkingDirectory`, or where the line is when it names none.
    pub(super) fn job_folder(&self, own: Range<usize>) -> Option<Arg> {
        let unit = self
            .split
            .units()
            .get(own)?
            .iter()
            .find(|unit| unit.key().as_deref() == Some("start-job"))?;
        Params::read(&unit.args)
            .values(&["workingdirectory"])
            .first()
            .map(|folder| (*folder).clone())
    }

    /// Reads the script blocks of a `Start-Job`.
    ///
    /// They are the descendants of `node` with the ids in `blocks`. They run in
    /// a process of its own, which starts in `folder` when one is given. So a
    /// `cd` in them does not move the line. They are read after the rest of the
    /// command, as the session runs its arguments before the job starts. They
    /// are read together, in the order they are written. When one of several
    /// moves, the walk does not read which runs first. (An
    /// `-InitializationScript` runs before the block.) Every path in them is
    /// then dynamic.
    pub(super) fn job(
        &mut self,
        node: Node<'_>,
        blocks: &[usize],
        folder: Option<&Arg>,
        level: usize,
    ) {
        let mut found = Vec::new();
        unit::for_each_node(node, |inner| {
            if blocks.contains(&inner.id()) {
                found.push(inner);
            }
        });
        let outer = self.split.dir_snapshot();
        let began = self.split.begin_later();
        self.split.enter_subshells(1);
        // Its location stacks are its own, and empty.
        self.split.take_location_stacks();
        if let Some(folder) = folder {
            self.split.enter(folder, Shell::PowerShell);
        }
        for block in &found {
            self.walk(*block, None, level + 1);
        }
        self.split.leave_subshells(1);
        if found.len() > 1 && self.split.cds_read_so_far() != began.moved() {
            self.split.unplace(began);
        }
        self.split.restore_dir(outer);
    }

    /// Whether a command among `own` named `key` runs its blocks in its own
    /// runspace.
    ///
    /// These are `Start-ThreadJob`, and `ForEach-Object -Parallel`.
    pub(super) fn own_runspace(&self, key: Option<&str>, own: Range<usize>) -> bool {
        match key {
            Some("start-threadjob") => true,
            Some("foreach-object") => self.split.units().get(own).is_some_and(|units| {
                units
                    .iter()
                    .filter(|unit| unit.key().as_deref() == Some("foreach-object"))
                    .flat_map(|unit| &unit.args)
                    .filter_map(parameter)
                    .map(|name| name.trim_end_matches(':').to_ascii_lowercase())
                    .any(|name| name.len() > 1 && "parallel".starts_with(&name))
            }),
            _ => false,
        }
    }

    /// Notes that the loop or the function `node` has been read (see
    /// [`Split::end_body`]).
    ///
    /// Kept off the frame of [`Self::walk`], which the deepest nesting recurses
    /// through.
    #[inline(never)]
    pub(super) fn end_body(&mut self, node: Node<'_>) {
        let name = (node.kind() == node_kinds::FUNCTION_STATEMENT)
            .then(|| self.function_name(node))
            .flatten();
        self.split.end_body(name.as_deref());
    }
}
