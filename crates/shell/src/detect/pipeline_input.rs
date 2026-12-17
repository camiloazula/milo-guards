//! What a pipeline stage is handed: the files the stage before it lists.

use super::listings::{listed, lists_hidden};
use super::Checker;
use crate::unit::{Arg, Unit};

impl Checker<'_> {
    /// The places `arg` stands for.
    ///
    /// A pipeline's input is the files the stage before it lists, when that
    /// stage lists files the guard can place. Also whether the stage that
    /// listed them had wildcards match hidden names. When the stage's first
    /// unit lists, so does each other listing at that stage. That is a second
    /// reading of it (`ls -d .gi#t` as zsh reads it with `extendedglob` on), or
    /// another listing in its group.
    pub(super) fn expand(&self, unit: &Unit, arg: &Arg) -> (Vec<Arg>, bool) {
        if *arg != Arg::Input {
            return (vec![arg.clone()], false);
        }
        let stage = self.source_stage(unit);
        let producer = stage
            .and_then(|stage| self.producers.get(&stage))
            .and_then(|&at| self.split.output.units.get(at));
        let mut hidden =
            producer.is_some_and(|producer| producer.standing.hidden || lists_hidden(producer));
        let Some(mut found) = producer.and_then(listed) else {
            return (vec![Arg::Unknown("<input>".to_string())], hidden);
        };
        let others = stage
            .and_then(|stage| self.stages.get(&stage))
            .into_iter()
            .flatten()
            .skip(1)
            .filter_map(|&at| self.split.output.units.get(at));
        for other in others {
            if let Some(more) = listed(other) {
                found.extend(more);
                hidden |= other.standing.hidden || lists_hidden(other);
            }
        }
        (found, hidden)
    }

    /// The stage whose output `unit` is handed, as its pipeline and index.
    ///
    /// It is the stage before `unit`. Stages between that only hand on some of
    /// the same objects they are handed are skipped: `Where-Object`,
    /// `Sort-Object`, a `Select-Object` that only picks, `Get-Unique`. So
    /// `Get-ChildItem src | Where-Object { … } | Remove-Item` deletes some of
    /// what `Get-ChildItem src` lists. `None` for a unit at no stage, or at the
    /// first.
    pub(super) fn source_stage(&self, unit: &Unit) -> Option<(usize, usize)> {
        let stage = unit.stage.filter(|stage| stage.index > 0)?;
        let index = self
            .sources
            .get(&(stage.pipeline, stage.index))
            .copied()
            .unwrap_or(stage.index - 1);
        Some((stage.pipeline, index))
    }
}
