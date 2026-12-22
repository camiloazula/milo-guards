//! What the walk collects of a line besides its units.
//!
//! It holds loops' bindings, redirects' reads and inline Python that imports.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use crate::located::LinePart;
use crate::unit::cd_target::{moves_to, Dir};
use crate::unit::split::{Began, Later};
use crate::unit::variables::{RubyValue, MOST_GRANTED, MOST_RUBY_VALUES};
use crate::unit::walk_types::{referenced, Assigned, NestedUnits};
use crate::unit::Split;
use crate::unit::{Arg, Certainty, Stage, Unit, Write};
use crate::{Finding, Shell};

/// A `for` variable and the words it takes, over the units of the body.
#[derive(Debug, Clone)]
pub(crate) struct Binding {
    pub(crate) variable: String,
    pub(crate) words: Vec<String>,
    /// What an unquoted expansion of the variable is split at.
    pub(crate) ifs: Rc<crate::variable_values::Splits>,
    /// The units added while the loop was read, by index in the split.
    pub(crate) units: Range<usize>,
    /// The redirects from a file added while it was read.
    pub(crate) reads: Range<usize>,
}

/// A read a redirect makes: `< file`.
#[derive(Debug, Clone)]
pub(crate) struct RedirectRead {
    pub(crate) shell: Shell,
    pub(crate) target: Arg,
    /// Gives the folder the write runs in, as [`Unit::dir`] does.
    pub(crate) dir: Dir,
    /// Whether dotglob is on for it, as [`Unit::standing`] gives for a unit.
    pub(crate) dotglob: bool,
    /// Gives where the write is in the line, as [`Write::line_part`] does.
    pub(crate) place: LinePart,
    /// Gives the word of the write's target, as [`Write::spot`] does.
    pub(crate) spot: Option<usize>,
}

/// Inline Python read whole that imports a module (see
/// [`Output::importing`]).
#[derive(Debug, Clone)]
pub(crate) struct Importing {
    /// The folder the line had moved to when the code ran.
    pub(crate) dir: Dir,
    /// When the code runs, which no one fact settles.
    pub(crate) runs: InlineCodeRuns,
    /// What it comes to when that folder is not the workspace's.
    pub(crate) finding: Finding,
    /// Gives where the code is in the line, as [`Unit::line_part`] does.
    pub(crate) place: LinePart,
    /// The shell the folder is written for.
    pub(crate) shell: Shell,
    /// Whether the code runs only on Windows.
    ///
    /// A Windows machine reads the names of variables in any case.
    ///
    /// It matters when the project is named by a variable written in another
    /// case.
    pub(crate) windows_only: bool,
    /// Whether the folder the code runs in matters.
    ///
    /// It does for Python's imports and a project file, not for code that
    /// imports nothing.
    pub(crate) folder: bool,
}

/// When inline code runs, besides where the line has it.
///
/// Each flag says one thing, and neither follows from the other.
#[derive(Debug, Clone, Copy)]
pub(crate) struct InlineCodeRuns {
    /// Whether the code sits in a function body or a loop.
    ///
    /// Such a body runs again after any `cd` of the line.
    pub(crate) repeated: bool,
    /// Whether the code is in a body that runs later.
    ///
    /// Such a body is a loop, a function or a trap.
    ///
    /// The environment it is given is then the line's last. So it is read
    /// whole only when the line sets none.
    pub(crate) late: bool,
}

/// What the walk collects from the line.
///
/// It holds its units, the files they write and read, and what it found.
#[derive(Debug, Default)]
pub(crate) struct Output {
    /// The programs the line runs, in the order the walk read them.
    pub(in crate::unit) units: Vec<Unit>,
    /// The files the line's redirects write, in the order the walk read them.
    pub(in crate::unit) writes: Vec<Write>,
    /// The redirects' writes made where the line may be in more than one folder.
    ///
    /// A `cd` before them may not have run (see [`Locations::elsewhere`]). When
    /// it did not, the file is in a folder the walk may no longer have once a
    /// later `cd` moves the line on. So a later run of a script of its name,
    /// from any folder, may be it. Only that judgement reads these.
    pub(in crate::unit) unsure_writes: Vec<Write>,
    /// The files redirected from (`< file`), where the line was.
    pub(in crate::unit) reads: Vec<RedirectRead>,
    /// The words of file tests that may name a share, and where the line was.
    ///
    /// An example is `//host/share/x` in `[ -f //host/share/x ]`. A test is no
    /// unit, so only `effect` asks about them.
    pub(in crate::unit) tested: Vec<(Dir, Arg)>,
    /// What runs for a command inside its own arguments.
    pub(in crate::unit) nested: Vec<NestedUnits>,
    /// The variables set from a substitution.
    pub(in crate::unit) assigned: Vec<Assigned>,
    /// The `for` loops over words written out, whose variable the body does not
    /// set.
    ///
    /// A rule reads the body with each word in place.
    pub(in crate::unit) bindings: Vec<Binding>,
    /// What splitting itself found: what could not be read, and dynamic
    /// scripts.
    pub(in crate::unit) findings: Vec<Finding>,
    /// The finding for a unit that reads a file whose whole path is unknown.
    ///
    /// The code names the file without the guard knowing the whole path
    /// (`open(n + '/x')`). The key is the unit's index in `units`. The
    /// finding stands unless the unit finds a key in the part of the path
    /// that is known. Then `read_secret` says it more exactly.
    pub(in crate::unit) loose_reads: HashMap<usize, Finding>,
    /// What inline code the guard found nothing in comes to when not read
    /// whole.
    ///
    /// See [`crate::inline_code`].
    ///
    /// It is `unknown`, said once. It is said only when the line has no
    /// finding of its own, which already asks.
    pub(in crate::unit) unread: Vec<Finding>,
    /// The inline Python read whole that imports a module, with its folder.
    ///
    /// Python puts the folder it runs in first where an import looks. So
    /// outside the workspace, or where the folder is not known, a `json.py`
    /// there is what `import json` loads. Judged with the directories, where
    /// the line is judged.
    pub(in crate::unit) importing: Vec<Importing>,
    /// The process substitutions of the line whose commands download, as
    /// written.
    ///
    /// An example is `<(curl -s https://x)`. Run as a script, each is a
    /// download.
    pub(in crate::unit) downloads: HashSet<String>,
    /// How many pipelines the walk has read.
    pub(in crate::unit) pipeline_count: usize,
    /// The stage of an outer pipeline that a pipeline runs in.
    ///
    /// It is set when the pipeline runs in a stage of another.
    ///
    /// So `(a | b) | c` runs `a | b` in the first stage.
    pub(in crate::unit) pipeline_parents: HashMap<usize, Stage>,
}

/// What the rest of the crate reads of [`Output`]: it only reads, through
/// `&self`.
///
/// The walk adds to it through the `&mut self` methods below.
impl Output {
    /// Returns the programs the line runs, in the order the walk read them.
    pub(in crate::unit) fn units(&self) -> &[Unit] {
        &self.units
    }

    /// Returns the unit at `at`, the place it has in [`Self::units`].
    pub(in crate::unit) fn unit(&self, at: usize) -> Option<&Unit> {
        self.units.get(at)
    }

    /// Returns the place in [`Self::units`] the next unit added takes.
    ///
    /// It is a mark taken before a walk step, so the units the step adds are
    /// `mark..next_unit()`.
    pub(in crate::unit) fn next_unit(&self) -> usize {
        self.units.len()
    }

    /// Returns the files the line's redirects write, in the order the walk read them.
    pub(in crate::unit) fn writes(&self) -> &[Write] {
        &self.writes
    }

    /// Returns the writes made where the line may be in more than one folder.
    pub(in crate::unit) fn unsure_writes(&self) -> &[Write] {
        &self.unsure_writes
    }

    /// Returns the files redirected from (`< file`).
    pub(in crate::unit) fn reads(&self) -> &[RedirectRead] {
        &self.reads
    }

    /// Returns the words of file tests that may name a share.
    pub(in crate::unit) fn tested(&self) -> &[(Dir, Arg)] {
        &self.tested
    }

    /// Returns what runs for a command inside its own arguments.
    pub(in crate::unit) fn nested(&self) -> &[NestedUnits] {
        &self.nested
    }

    /// Returns the variables set from a substitution.
    pub(in crate::unit) fn assigned(&self) -> &[Assigned] {
        &self.assigned
    }

    /// Returns the `for` loops over words written out, whose variable the body does
    /// not set.
    pub(in crate::unit) fn bindings(&self) -> &[Binding] {
        &self.bindings
    }

    /// Returns what the walk itself found: what could not be read, and dynamic scripts.
    pub(in crate::unit) fn findings(&self) -> &[Finding] {
        &self.findings
    }

    /// Returns what inline code that is not read whole comes to.
    pub(in crate::unit) fn unread(&self) -> &[Finding] {
        &self.unread
    }

    /// Returns the inline Python read whole that imports a module.
    pub(in crate::unit) fn importing(&self) -> &[Importing] {
        &self.importing
    }

    /// Whether `text`, a process substitution as written, downloads.
    pub(in crate::unit) fn is_download(&self, text: &str) -> bool {
        self.downloads.contains(text)
    }

    /// Returns the finding for the unit at `at`, when it reads a loosely known file.
    ///
    /// The file's whole path is unknown.
    pub(in crate::unit) fn loose_read(&self, at: usize) -> Option<&Finding> {
        self.loose_reads.get(&at)
    }

    /// Returns the stage of an outer pipeline that each pipeline runs in, by
    /// pipeline number.
    pub(in crate::unit) fn pipeline_parents(&self) -> &HashMap<usize, Stage> {
        &self.pipeline_parents
    }

    /// Returns the stage of an outer pipeline that pipeline `pipeline` runs in.
    pub(in crate::unit) fn pipeline_parent(&self, pipeline: usize) -> Option<Stage> {
        self.pipeline_parents.get(&pipeline).copied()
    }
}

/// The distinct values of a list of grants, and the ones each grant holds.
struct GrantValues {
    /// The distinct values of every grant, as far as they are kept.
    ///
    /// The first is the dynamic value, which a grant of more is given.
    distinct: Vec<RubyValue>,
    /// For each grant, the places in `distinct` of the values it holds.
    held: Vec<Vec<usize>>,
}

/// Returns the values of `grants`, as [`Output::give_granted`] counts them.
fn grant_values(grants: &[(Range<usize>, Vec<RubyValue>)]) -> GrantValues {
    // The distinct values of every grant, as far as they are kept; a
    // grant of more is given the dynamic value.
    let unknown: RubyValue = (
        "RUBYOPT".to_string(),
        Arg::Unknown("variables set past what is read".to_string()),
    );
    let mut distinct: Vec<RubyValue> = vec![unknown];
    let mut held: Vec<Vec<usize>> = Vec::with_capacity(grants.len());
    for (_, values) in grants {
        let mut indexes = Vec::new();
        for value in values {
            let at = match distinct.iter().position(|seen| seen == value) {
                Some(at) => at,
                None if distinct.len() < MOST_GRANTED => {
                    distinct.push(value.clone());
                    distinct.len() - 1
                }
                None => 0,
            };
            if !indexes.contains(&at) {
                indexes.push(at);
            }
        }
        held.push(indexes);
    }
    GrantValues { distinct, held }
}

/// Returns where each of `grants` starts and ends among the `end` units, in order.
///
/// Each entry is the place, whether the grant starts there, and which grant it
/// is.
fn grant_events(
    grants: &[(Range<usize>, Vec<RubyValue>)],
    end: usize,
) -> Vec<(usize, bool, usize)> {
    let mut events: Vec<(usize, bool, usize)> = Vec::with_capacity(grants.len() * 2);
    for (at, (range, _)) in grants.iter().enumerate() {
        let (from, to) = (range.start.min(end), range.end.min(end));
        if from < to {
            events.push((from, true, at));
            events.push((to, false, at));
        }
    }
    events.sort_unstable_by_key(|&(position, adds, _)| (position, adds));
    events
}

/// How the walk adds to [`Output`].
impl Output {
    /// Returns a new pipeline's number; `parent` is the stage of another pipeline it
    /// runs in.
    pub(in crate::unit) fn pipeline(&mut self, parent: Option<Stage>) -> usize {
        self.pipeline_count += 1;
        if let Some(parent) = parent {
            self.pipeline_parents.insert(self.pipeline_count, parent);
        }
        self.pipeline_count
    }

    /// Shows `source` where a placeholder would name what a finding is about.
    ///
    /// This is for an action read from text with its expansions replaced by a
    /// placeholder. It shows `source`, as written.
    pub(in crate::unit) fn show_source(&mut self, began: Began, source: &str) {
        let shown = |arg: &mut Arg| {
            if arg.text().contains(crate::arg::OPAQUE) {
                *arg = Arg::Unknown(source.to_string());
            }
        };
        for unit in self.units.get_mut(began.units..).unwrap_or_default() {
            shown(&mut unit.program);
            unit.args.iter_mut().for_each(shown);
        }
        for write in self.writes.get_mut(began.writes..).unwrap_or_default() {
            shown(&mut write.target);
        }
        for read in self.reads.get_mut(began.reads..).unwrap_or_default() {
            shown(&mut read.target);
        }
        for finding in self.findings.get_mut(began.findings..).unwrap_or_default() {
            if finding
                .target
                .as_deref()
                .is_some_and(|target| target.contains(crate::arg::OPAQUE))
            {
                finding.target = Some(source.to_string());
            }
        }
    }

    /// Reads an action that runs later from somewhere unknown.
    pub(in crate::unit::split) fn move_later(&mut self, later: &Later) {
        let moved = Rc::new(Arg::Unknown("where the line moves to".to_string()));
        for unit in self.units.get_mut(later.units.clone()).unwrap_or_default() {
            unit.dir = Some(moved.clone());
        }
        for write in self
            .writes
            .get_mut(later.writes.clone())
            .unwrap_or_default()
        {
            write.dir = Some(moved.clone());
        }
        for read in self.reads.get_mut(later.reads.clone()).unwrap_or_default() {
            read.dir = Some(moved.clone());
        }
        for code in self
            .importing
            .get_mut(later.importing.clone())
            .unwrap_or_default()
        {
            code.dir = Some(moved.clone());
        }
    }

    /// Gives each unit the values of the grants that reach it.
    ///
    /// A grant is a range of units, and the values each of them holds. They are
    /// given as values the line may give the unit. A unit is given no more than
    /// [`MOST_RUBY_VALUES`] of them, and a dynamic value past that. So the work
    /// is that of the units and the grants, whatever the number of grants a
    /// unit is in.
    pub(in crate::unit) fn give_granted(&mut self, grants: &[(Range<usize>, Vec<RubyValue>)]) {
        let GrantValues { distinct, held } = grant_values(grants);
        let end = self.units.len();
        let events = grant_events(grants, end);
        // How many of the grants in force hold each distinct value.
        let mut counts = vec![0usize; distinct.len()];
        let mut at = 0;
        while at < events.len() {
            let position = events[at].0;
            while let Some(&(_, adds, grant)) = events.get(at).filter(|event| event.0 == position) {
                for &index in &held[grant] {
                    if adds {
                        counts[index] += 1;
                    } else {
                        counts[index] -= 1;
                    }
                }
                at += 1;
            }
            let next = events.get(at).map_or(end, |event| event.0);
            let mut current: Vec<RubyValue> = counts
                .iter()
                .zip(&distinct)
                .filter(|(count, _)| **count > 0)
                .map(|(_, value)| value.clone())
                .collect();
            if current.len() > MOST_RUBY_VALUES {
                current.truncate(MOST_RUBY_VALUES);
                current.push(distinct[0].clone());
            }
            self.give_values(position..next, &current);
        }
    }

    /// Gives each unit in `units` the values `values` among those it holds.
    ///
    /// They are given as values the line may give it (`sure` is false). The
    /// units are those of a body that runs again, or later, than the line
    /// gives them.
    fn give_values(&mut self, units: Range<usize>, values: &[RubyValue]) {
        if values.is_empty() {
            return;
        }
        for unit in self.units.get_mut(units).unwrap_or_default() {
            for (name, value) in values {
                unit.argument_variables
                    .push(name.clone(), value.clone(), Certainty::Unsure);
            }
        }
    }

    /// Whether any of `units` moves the line (`cd`, `pushd`, `Set-Location`).
    pub(in crate::unit) fn moves_in(&self, units: Range<usize>) -> bool {
        self.units
            .get(units)
            .into_iter()
            .flatten()
            .any(|unit| moves_to(unit).is_some())
    }

    /// Notes that the variable `name` is set from what runs in `inside`.
    ///
    /// It is also set from the variables `value` names.
    pub(in crate::unit) fn assign(&mut self, name: &str, inside: Range<usize>, value: &str) {
        self.assign_uses(name, inside, referenced(value));
    }

    /// Notes that the variable `name` is set from what runs in `inside`.
    ///
    /// It is also set from the variables `uses`.
    ///
    /// It works as [`Self::assign`] does, with the names already read from
    /// the value, as PowerShell reads them, for example.
    pub(in crate::unit) fn assign_uses(
        &mut self,
        name: &str,
        inside: Range<usize>,
        uses: Vec<String>,
    ) {
        if !inside.is_empty() || !uses.is_empty() {
            self.assigned.push(Assigned {
                name: name.to_string(),
                inside,
                uses,
            });
        }
    }

    /// Returns where `mover`, a unit that moves the line, moves it to.
    ///
    /// The move is from where the line is now, as a path of its shell.
    pub(in crate::unit::split) fn moved_on_to(&self, mover: usize) -> Option<(Arg, Shell)> {
        let unit = self.units.get(mover)?;
        let target = moves_to(unit)?;
        // Where a `Pop-Location` goes back to was taken from its stack
        // where it was first read.
        let popped = unit.key().as_deref() == Some("pop-location");
        Some((
            if popped {
                Arg::Unknown(unit.program.text().to_string())
            } else {
                target
            },
            unit.shell,
        ))
    }

    /// Notes that `inside`, a run of units, ran for one command.
    ///
    /// The command's own units are `command`.
    pub(in crate::unit) fn nest(&mut self, command: Range<usize>, inside: Range<usize>) {
        if !inside.is_empty() && !command.is_empty() {
            self.nested.push(NestedUnits { command, inside });
        }
    }

    /// Notes that `text`, a process substitution as written, downloads.
    pub(in crate::unit) fn note_download(&mut self, text: &str) {
        self.downloads.insert(text.to_string());
    }

    /// Notes `finding` for the unit at `at`.
    ///
    /// That unit reads a file whose whole path is unknown.
    #[cfg_attr(
        not(feature = "inline"),
        allow(dead_code, reason = "only the reader of inline code notes one")
    )]
    pub(in crate::unit) fn note_loose_read(&mut self, at: usize, finding: Finding) {
        self.loose_reads.insert(at, finding);
    }
}

/// What the rest of the crate may read and change of the group `output`.
impl Split {
    /// Notes that `name` is set from what runs in `inside` and the variables `value` names.
    pub(crate) fn assign_from(&mut self, name: &str, inside: Range<usize>, value: &str) {
        self.output.assign(name, inside, value);
    }

    /// Notes that `name` is set from what runs in `inside` and the variables `uses`.
    pub(crate) fn assign_uses_from(&mut self, name: &str, inside: Range<usize>, uses: Vec<String>) {
        self.output.assign_uses(name, inside, uses);
    }

    /// Returns what the walk itself found, such as what it could not read.
    pub(crate) fn findings(&self) -> &[Finding] {
        self.output.findings()
    }

    /// Returns the inline Python read whole that imports a module.
    pub(crate) fn importing_code(&self) -> &[Importing] {
        self.output.importing()
    }

    /// Whether `text`, a process substitution as written, downloads.
    pub(crate) fn is_download(&self, text: &str) -> bool {
        self.output.is_download(text)
    }

    /// Returns the `for` loops over words written out, whose variable the body does not set.
    pub(crate) fn loop_bindings(&self) -> &[Binding] {
        self.output.bindings()
    }

    /// Returns the finding for the unit at `at` if it reads an unknown file.
    pub(crate) fn loose_read(&self, at: usize) -> Option<&Finding> {
        self.output.loose_read(at)
    }

    /// Whether any of `units` moves the line (`cd`, `pushd`, `Set-Location`).
    pub(crate) fn moves_in(&self, units: Range<usize>) -> bool {
        self.output.moves_in(units)
    }

    /// Notes that the units `inside` ran for the command whose units are `command`.
    pub(crate) fn nest(&mut self, command: Range<usize>, inside: Range<usize>) {
        self.output.nest(command, inside);
    }

    /// Returns what runs for a command inside its own arguments.
    pub(crate) fn nested_runs(&self) -> &[NestedUnits] {
        self.output.nested()
    }

    /// Returns a new pipeline's number; `parent` is the stage of another pipeline it runs in.
    pub(crate) fn new_pipeline(&mut self, parent: Option<Stage>) -> usize {
        self.output.pipeline(parent)
    }

    /// Returns the index the next unit added takes, a mark for a step's units.
    pub(crate) fn next_unit(&self) -> usize {
        self.output.next_unit()
    }

    /// Notes that `text`, a process substitution as written, downloads.
    pub(crate) fn note_download(&mut self, text: &str) {
        self.output.note_download(text);
    }

    /// Notes `finding` for the unit at `at`, which reads a file of unknown path.
    #[cfg_attr(
        not(feature = "inline"),
        allow(dead_code, reason = "only the reader of inline code notes one")
    )]
    pub(crate) fn note_loose_read(&mut self, at: usize, finding: Finding) {
        self.output.note_loose_read(at, finding);
    }

    /// Returns the stage of an outer pipeline that pipeline `pipeline` runs in.
    pub(crate) fn pipeline_parent(&self, pipeline: usize) -> Option<Stage> {
        self.output.pipeline_parent(pipeline)
    }

    /// Returns the outer pipeline stage each pipeline runs in, by pipeline number.
    pub(crate) fn pipeline_parents(&self) -> &HashMap<usize, Stage> {
        self.output.pipeline_parents()
    }

    /// Returns the files redirected from (`< file`).
    pub(crate) fn redirect_reads(&self) -> &[RedirectRead] {
        self.output.reads()
    }

    /// Shows `source`, as written, where a placeholder would name a finding's target.
    pub(crate) fn show_source(&mut self, began: Began, source: &str) {
        self.output.show_source(began, source);
    }

    /// Returns the variables set from a substitution.
    pub(crate) fn substitution_assignments(&self) -> &[Assigned] {
        self.output.assigned()
    }

    /// Returns the unit at `at`, the place it has in [`Split::units`].
    pub(crate) fn unit(&self, at: usize) -> Option<&Unit> {
        self.output.unit(at)
    }

    /// Returns the programs the line runs, in the order the walk read them.
    pub(crate) fn units(&self) -> &[Unit] {
        self.output.units()
    }

    /// Returns the words of file tests that may name a share.
    ///
    /// Each comes with the folder the line was in.
    pub(crate) fn tested(&self) -> &[(Dir, Arg)] {
        self.output.tested()
    }

    /// Notes `word`, which a file test looks up, where the line is.
    pub(crate) fn note_tested(&mut self, word: Arg) {
        let dir = self.locations.dir.clone();
        self.output.tested.push((dir, word));
    }

    /// Returns what inline code that is not read whole comes to.
    pub(crate) fn unread_findings(&self) -> &[Finding] {
        self.output.unread()
    }

    /// Returns the writes made where the line may be in more than one folder.
    pub(crate) fn unsure_writes(&self) -> &[Write] {
        self.output.unsure_writes()
    }

    /// Returns the files the line's redirects write, in the order the walk read them.
    pub(crate) fn writes(&self) -> &[Write] {
        self.output.writes()
    }
}
