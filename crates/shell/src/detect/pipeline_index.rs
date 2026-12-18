//! The stages of a line's pipelines, indexed once for every rule.
//!
//! [`PipelineIndex`] is one of the two groups of [`Checker`](super::Checker)'s
//! fields. It is built when the checker is made, so each rule's question about
//! a pipeline is a lookup, not a scan of every unit. Two answers are worked
//! out the first time a rule asks, and kept: the `Get-Process` that starts a
//! pipeline, and the redirects on each descriptor.

use std::collections::HashMap;
use std::rc::Rc;

use super::listings::passes_on;
use super::processes::Pipeline;
use crate::programs::downloaders::DOWNLOADERS;
use crate::unit::{Split, Stage};

/// A pipeline stage, as the pipeline's number and the stage's index in it.
pub(super) type StageKey = (usize, usize);

/// The stages of the line's pipelines, and the answers kept about them.
///
/// The writer is [`PipelineIndex::of`], and the `keep_` methods for the
/// answers worked out later. Every other method reads.
#[derive(Default)]
pub(super) struct PipelineIndex {
    /// For each pipeline, the index of the first stage that downloads.
    first_download: HashMap<usize, usize>,
    /// The first unit at each stage, by its index in the split.
    first_units: HashMap<StageKey, usize>,
    /// Every unit at each stage, by its index in the split.
    ///
    /// A stage can be a group of several units.
    stage_units: HashMap<StageKey, Vec<usize>>,
    /// For each stage after the first, the index of the stage it is handed.
    ///
    /// It is the stage before, unless that stage only passes on some of
    /// what it is handed (see [`passes_on`]).
    sources: HashMap<StageKey, usize>,
    /// The number of stages of each pipeline.
    lengths: HashMap<usize, usize>,
    /// The `Get-Process` that starts each pipeline, kept once a rule asks.
    ///
    /// A `Stop-Process` asks for it first. The answer is `None` for a
    /// pipeline that does not start with one.
    get_process: HashMap<usize, Option<Rc<Pipeline>>>,
    /// The redirects on each descriptor, kept once a script is read from one.
    ///
    /// They are indexes in [`Split::descriptor_openings`], keyed by the
    /// descriptor's number. Each list holds the last redirect on one range of
    /// units and one width of what they are written on.
    descriptors: Option<HashMap<u64, Vec<usize>>>,
}

impl PipelineIndex {
    /// Indexes every unit of `split` by its pipeline stage.
    pub(super) fn of(split: &Split) -> Self {
        let mut index = Self::default();
        for (unit_index, unit) in split.units().iter().enumerate() {
            let Some(stage) = unit.stage else {
                continue;
            };
            if unit
                .key()
                .is_some_and(|key| DOWNLOADERS.contains(&key.as_str()))
            {
                index
                    .first_download
                    .entry(stage.pipeline)
                    .and_modify(|first| *first = (*first).min(stage.index))
                    .or_insert(stage.index);
            }
            index
                .first_units
                .entry((stage.pipeline, stage.index))
                .or_insert(unit_index);
            index
                .stage_units
                .entry((stage.pipeline, stage.index))
                .or_default()
                .push(unit_index);
            let length = index.lengths.entry(stage.pipeline).or_insert(0);
            *length = (*length).max(stage.index + 1);
        }
        index.link_sources(split);
        index
    }

    /// Notes for each stage the stage whose output it is handed.
    fn link_sources(&mut self, split: &Split) {
        // Each stage is handed the output of the one before, or of the one
        // that stage is handed, when it only passes on some of it.
        let lengths: Vec<(usize, usize)> = self
            .lengths
            .iter()
            .map(|(&pipeline, &length)| (pipeline, length))
            .collect();
        for (pipeline, length) in lengths {
            for index in 1..length {
                let before = index - 1;
                let passes = before > 0 && passes_on(split, self.units_at((pipeline, before)));
                let source = if passes {
                    self.sources
                        .get(&(pipeline, before))
                        .copied()
                        .unwrap_or(before)
                } else {
                    before
                };
                self.sources.insert((pipeline, index), source);
            }
        }
    }

    /// Returns whether a stage before `stage` in its pipeline downloads.
    pub(super) fn follows_download(&self, stage: Stage) -> bool {
        self.first_download
            .get(&stage.pipeline)
            .is_some_and(|&first| first < stage.index)
    }

    /// Returns the index of the first unit at `stage`.
    pub(super) fn first_unit_at(&self, stage: StageKey) -> Option<usize> {
        self.first_units.get(&stage).copied()
    }

    /// Returns the indexes of every unit at `stage`, in line order.
    pub(super) fn units_at(&self, stage: StageKey) -> &[usize] {
        self.stage_units.get(&stage).map_or(&[], Vec::as_slice)
    }

    /// Returns the index of the stage whose output `stage` is handed.
    ///
    /// It is `None` for the first stage of a pipeline.
    pub(super) fn source_of(&self, stage: Stage) -> Option<usize> {
        let before = stage.index.checked_sub(1)?;
        Some(
            self.sources
                .get(&(stage.pipeline, stage.index))
                .copied()
                .unwrap_or(before),
        )
    }

    /// Returns the number of stages of `pipeline`, or 0 for none.
    pub(super) fn length(&self, pipeline: usize) -> usize {
        self.lengths.get(&pipeline).copied().unwrap_or(0)
    }

    /// Returns the `Get-Process` kept for `pipeline`, if a rule asked before.
    pub(super) fn kept_get_process(&self, pipeline: usize) -> Option<Option<Rc<Pipeline>>> {
        self.get_process.get(&pipeline).cloned()
    }

    /// Keeps the `Get-Process` that starts `pipeline`, or `None` for none.
    pub(super) fn keep_get_process(&mut self, pipeline: usize, found: Option<Rc<Pipeline>>) {
        self.get_process.insert(pipeline, found);
    }

    /// Returns the redirects on descriptor `number`, by index in the split.
    ///
    /// The redirects of every descriptor are indexed the first time this is
    /// asked. So each later answer is a lookup, not a scan of every redirect.
    pub(super) fn redirects_on_descriptor(&mut self, split: &Split, number: u64) -> &[usize] {
        self.descriptors
            .get_or_insert_with(|| descriptor_index(split))
            .get(&number)
            .map_or(&[], Vec::as_slice)
    }
}

/// Returns the redirects that open each descriptor, by number.
///
/// For each command or group and width, it holds the last one, in line order.
fn descriptor_index(split: &Split) -> HashMap<u64, Vec<usize>> {
    let mut last: HashMap<u64, HashMap<(usize, usize, usize), usize>> = HashMap::new();
    for (at, opening) in split.descriptor_openings().iter().enumerate() {
        last.entry(opening.number)
            .or_default()
            .insert((opening.units.start, opening.units.end, opening.width), at);
    }
    last.into_iter()
        .map(|(number, ranges)| {
            let mut all: Vec<usize> = ranges.into_values().collect();
            all.sort_unstable();
            (number, all)
        })
        .collect()
}
