//! What a pipeline stage is handed: the files the stage before it lists.

use super::listings::{listed, lists_hidden};
use super::Checker;
use crate::unit::{Arg, Unit};

/// The places an argument stands for, and how they were listed.
pub(super) struct PipelinePlaces {
    /// The places: the argument itself, or what the stage before lists.
    pub(super) places: Vec<Arg>,
    /// Whether the listing stage had wildcards match names that start with a dot.
    pub(super) listed_hidden: bool,
}

impl Checker<'_> {
    /// Returns the places `arg` stands for.
    ///
    /// A pipeline's input is the files the stage before it lists, when that
    /// stage lists files the guard can place. When the stage's first unit
    /// lists, so does each other listing at that stage. Such a listing is a
    /// second reading of the first (`ls -d .gi#t` as zsh reads it with
    /// `extendedglob` on), or another listing in its group.
    pub(super) fn pipeline_places(&self, unit: &Unit, arg: &Arg) -> PipelinePlaces {
        if *arg != Arg::Input {
            return PipelinePlaces {
                places: vec![arg.clone()],
                listed_hidden: false,
            };
        }
        let stage = self.feeding_stage(unit);
        let producer = stage
            .and_then(|stage| self.pipeline_index.first_unit_at(stage))
            .and_then(|first| self.split.unit(first));
        let mut hidden =
            producer.is_some_and(|producer| producer.standing.dotglob || lists_hidden(producer));
        let Some(mut found) = producer.and_then(listed) else {
            return PipelinePlaces {
                places: vec![Arg::Unknown("<input>".to_string())],
                listed_hidden: hidden,
            };
        };
        let others = stage
            .map(|stage| self.pipeline_index.units_at(stage))
            .unwrap_or_default()
            .iter()
            .skip(1)
            .filter_map(|&at| self.split.unit(at));
        for other in others {
            if let Some(more) = listed(other) {
                found.extend(more);
                hidden |= other.standing.dotglob || lists_hidden(other);
            }
        }
        PipelinePlaces {
            places: found,
            listed_hidden: hidden,
        }
    }

    /// Returns the stage whose output `unit` is handed, as its pipeline and index.
    ///
    /// It is the stage before `unit`. Stages between that only pass on some of
    /// the same objects they are handed are skipped: `Where-Object`,
    /// `Sort-Object`, a `Select-Object` that only picks, `Get-Unique`. So
    /// `Get-ChildItem src | Where-Object { … } | Remove-Item` deletes some of
    /// what `Get-ChildItem src` lists. `None` for a unit at no stage, or at the
    /// first.
    pub(super) fn feeding_stage(&self, unit: &Unit) -> Option<(usize, usize)> {
        let stage = unit.stage?;
        let index = self.pipeline_index.source_of(stage)?;
        Some((stage.pipeline, index))
    }
}
