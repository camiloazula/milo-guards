//! The rules that judge each unit.
//!
//! Each rule reads a unit's program, flags, operands and redirects. It judges
//! every path by where it resolves.
//!
//! `Checker` holds the state of one judging. This file holds it, the list
//! of rule files, and `judge_unit`, which calls one method per kind of rule.
//! The methods are spread over the files below, one `impl Checker` block
//! each. The code map (`docs/design/shell/code-map.md`) names the file of
//! every method, under "The methods of `Checker` and `Judging` by file".

mod archives;
mod compressors;
mod containers_and_ssh;
mod data;
mod editors;
mod elevation;
mod files;
mod git_and_embedded_code;
mod judge;
mod landings;
mod listings;
mod loads;
mod note_finding;
mod patches;
mod pipeline_input;
mod processes;
mod regex;
mod removes;
mod resources;
mod runs;
mod runs_its_input;
mod saves;
mod secrets;
mod send;
mod settings;
mod shell_starts;
mod system;
mod word_owners;
mod wording;
mod writes;
mod written_patterns;

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::finding_message::Message;
use crate::launch::Load;
use crate::located::{Ident, Owned};
use crate::path::{self, ShellResolver};
use crate::programs::downloaders::{
    certutil_trusts, certutil_writes, downloads_to, formats_from_files, logged_to, separators,
    DOWNLOADERS,
};
use crate::programs::written_files::{
    dd_outputs, or_here, sources_and_destination, COPY_VALUED, MAX_LANDING_BYTES,
};
use crate::unit::{Arg, Flagged, Split, Unit};
use crate::{Finding, Rule, Shell};

use judge::nested;
pub(crate) use judge::{findings, Judged};
use landings::beyond_workspace;
use listings::{hidden_matches, listed, passes_on, Pattern};
use runs::script_operand;
use shell_starts::{interactive, leaves_programs, respells, starts_no_shell, WINDOWS_EXTENSIONS};
use word_owners::{address, Current, Owners};
pub(crate) use wording::{hedged, UNREAD_OPTION};
use wording::{named, named_in_unknown_folder};
use writes::CONTENTS;
use written_patterns::WrittenPattern;

/// What an option list loads, or `None` when the guard cannot read it.
///
/// The commands that see the list share it ([`Checker::option_loads`]).
type Loads = Rc<Option<Vec<(Load, String)>>>;

/// How many option values of Ruby's tools a line keeps the loads of.
///
/// The count is of [`Checker::option_loads`], and it is more than a line notes
/// at once.
const MOST_OPTION_VALUES: usize = 32;

struct Checker<'a> {
    split: &'a Split,
    resolver: &'a ShellResolver,
    found: Vec<Finding>,
    /// Every file the line writes, by [`ShellResolver::file_key`]: redirects,
    /// downloads, copies, `tee`, `dd`.
    written: HashSet<String>,
    /// Whether the line writes a file it cannot place.
    ///
    /// Its target is dynamic, or comes after a `cd` to a dynamic place. Such a
    /// file has no key, but may be a script the line runs.
    unplaced_write: bool,
    /// The file name part of each pattern the line writes by (`*.ps1`).
    ///
    /// Each comes with the shell that wrote it. Every file it matches is written.
    patterns: Vec<WrittenPattern>,
    /// The lower-case names of files the line writes that may be in several folders.
    ///
    /// See [`Split::unsure_writes`]. When a `cd` before the write did not
    /// run, the file is in a folder the walk may no longer have. So a script
    /// of that name, in any folder, may be it.
    unsure_names: HashSet<String>,
    /// Whether the line writes a file that may be any file.
    ///
    /// It does when a write cmdlet takes a dynamic name. It also does when there
    /// are more patterns, or longer ones, than are read
    /// ([`written_patterns::MAX_PATTERNS`]). Any script the line runs may be it.
    anywhere: bool,
    /// Whether a unit of the line runs a rails or rake template task.
    ///
    /// An example is `rails app:template`. The template is the `LOCATION` in the
    /// environment of any command that may run the task. Such a command is a
    /// function's call or an action that runs later.
    templates: std::cell::Cell<Option<bool>>,
    /// What the options a line sets for rspec, rubocop and rake's test task load.
    ///
    /// Each value is read once, keyed by the variable's loader and its text,
    /// not once for each command that sees it. A pattern in them is expanded,
    /// and each of its paths judged. So a line of many commands after one
    /// value would otherwise read it again at every one. At most
    /// [`MOST_OPTION_VALUES`] are kept.
    option_loads: HashMap<(&'static str, String), Loads>,
    /// For each pipeline, the first stage that downloads.
    downloaders: HashMap<usize, usize>,
    /// The first unit at each pipeline stage, by its index in the split.
    producers: HashMap<(usize, usize), usize>,
    /// Every unit at each pipeline stage, by its index in the split.
    ///
    /// A stage can be a group of several units.
    stages: HashMap<(usize, usize), Vec<usize>>,
    /// For each pipeline stage after the first, the stage whose output it is given.
    ///
    /// The stage is held by its index (see [`Checker::source_stage`]). It is
    /// worked out once for the line.
    sources: HashMap<(usize, usize), usize>,
    /// Whether the unit a copy reads its sources of follows the links it meets.
    ///
    /// It is worked out once for all its sources. A source is read with a scan
    /// of every word of the unit, so many sources would be read in quadratic
    /// time.
    follows: std::cell::Cell<Option<bool>>,
    /// Whether the line lists keys in Redis, once worked out.
    ///
    /// Every `redis-cli del` that is given keys asks, and the answer holds for the
    /// whole line.
    scans_keys: Option<bool>,
    /// What the line says to its database clients, read once for each stage.
    data: data::Cache,
    /// The number of stages of each pipeline.
    lengths: HashMap<usize, usize>,
    /// The redirects on each descriptor number, by index in [`Split::descriptor_openings`].
    ///
    /// Each list holds the last of those on one range of units and one width
    /// of what they are written on. It is worked out once for the line, when a
    /// script is first read from a descriptor. So each is a lookup, not a scan
    /// of every redirect.
    descriptors: Option<HashMap<u64, Vec<usize>>>,
    /// The `Get-Process` that starts a pipeline, read when a `Stop-Process`
    /// first asks for it.
    pipelines: HashMap<usize, Option<Rc<processes::Pipeline>>>,
    /// Where secrets are read and where they go.
    ///
    /// The rule that finds secrets sent away uses it.
    flow: send::Flow,
    /// Whether the line may change which program a bare name runs, or what it loads.
    ///
    /// It may when it does one of these:
    /// - sets a variable other than those [`leaves_programs`] takes (`PATH`,
    ///   zsh's `path`, `LD_PRELOAD`), by a prefix assignment, a declaration or
    ///   a plain assignment;
    /// - declares a name it does not show;
    /// - runs `hash`, which ties a name to a file (see [`respells`]).
    respelled: bool,
    /// The findings a unit's step says of the whole line.
    ///
    /// An example is what its flow of secrets comes to. They are kept for their
    /// ranges, which cover no single unit.
    whole: Vec<Finding>,
    /// What is kept when the line is read for its ranges:
    ///
    /// - where in memory each unit's arguments and program, and each redirect's
    ///   file, are (see [`Owners`])
    /// - the unit being judged
    /// - what each finding's rule judged (see [`Checker::add_finding`])
    owners: Owners,
    current: Option<Current>,
    idents: Option<HashMap<Finding, Option<Ident>>>,
    /// The arguments rules are judging by what they expand to, innermost last.
    ///
    /// Examples are `{a,b}`, a pattern and a variable's values. Each comes with
    /// what it is (see [`Checker::judge_values_of`]).
    standing: Vec<(Option<Owned>, String)>,
}

impl<'a> Checker<'a> {
    /// A checker of `split` that has found nothing yet.
    ///
    /// The stages of its pipelines are indexed once. Each unit's pipeline
    /// questions are then lookups, not scans of every unit.
    fn new(split: &'a Split, resolver: &'a ShellResolver) -> Self {
        let mut checker = Checker {
            split,
            resolver,
            found: Vec::new(),
            written: HashSet::new(),
            unplaced_write: false,
            patterns: Vec::new(),
            unsure_names: HashSet::new(),
            anywhere: false,
            templates: std::cell::Cell::new(None),
            option_loads: HashMap::new(),
            downloaders: HashMap::new(),
            producers: HashMap::new(),
            stages: HashMap::new(),
            sources: HashMap::new(),
            follows: std::cell::Cell::new(None),
            scans_keys: None,
            data: data::Cache::default(),
            lengths: HashMap::new(),
            descriptors: None,
            pipelines: HashMap::new(),
            flow: send::Flow::default(),
            respelled: split.declares_unread()
                || split.is_any_reassigned(|name| !leaves_programs(name))
                || split.units().iter().any(respells),
            whole: Vec::new(),
            owners: Owners::default(),
            current: None,
            idents: None,
            standing: Vec::new(),
        };
        if split.is_locating() {
            checker.owners = Owners::of(split);
            checker.idents = Some(HashMap::new());
        }
        checker.index_stages();
        checker.link_sources();
        checker
    }

    /// Index each unit by the stage of its pipeline.
    ///
    /// The index holds the first downloader of each pipeline, and the first unit
    /// and every unit of each stage. It also holds the length of each pipeline.
    fn index_stages(&mut self) {
        for (at, unit) in self.split.units().iter().enumerate() {
            let Some(stage) = unit.stage else {
                continue;
            };
            if unit
                .key()
                .is_some_and(|key| DOWNLOADERS.contains(&key.as_str()))
            {
                self.downloaders
                    .entry(stage.pipeline)
                    .and_modify(|first| *first = (*first).min(stage.index))
                    .or_insert(stage.index);
            }
            self.producers
                .entry((stage.pipeline, stage.index))
                .or_insert(at);
            self.stages
                .entry((stage.pipeline, stage.index))
                .or_default()
                .push(at);
            let length = self.lengths.entry(stage.pipeline).or_insert(0);
            *length = (*length).max(stage.index + 1);
        }
    }

    /// Note for each stage the stage whose output it is handed.
    fn link_sources(&mut self) {
        let Self {
            split,
            lengths,
            stages,
            sources,
            ..
        } = self;
        // Each stage is handed the output of the one before, or of the one
        // that stage is handed, when it only passes on some of it.
        for (&pipeline, &length) in lengths.iter() {
            for index in 1..length {
                let before = index - 1;
                let source = if before > 0 && passes_on(split, stages, pipeline, before) {
                    sources.get(&(pipeline, before)).copied().unwrap_or(before)
                } else {
                    before
                };
                sources.insert((pipeline, index), source);
            }
        }
    }
}

/// Whether a unit's runs of files the line wrote are judged with it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum WrittenRuns {
    /// The rules judge them, since this is the unit itself.
    Judged,
    /// The rules do not judge them.
    ///
    /// This is a copy of the unit in another folder, and the unit itself judges
    /// them.
    LeftToUnit,
}

impl Checker<'_> {
    /// Judge `unit`, the one at `at`.
    ///
    /// `runs` says whether to also judge a run of a file the line wrote. A copy
    /// of the unit in another folder the line may be in leaves that run to the
    /// unit itself (see [`Unit::others`]).
    fn judge_unit_with_views(&mut self, at: usize, unit: &Unit, runs: WrittenRuns) {
        // A Windows program on the `PATH` that a POSIX line runs on Windows is
        // judged as cmd's rules judge it (`xcopy -E src dst` in Git Bash). They
        // judge the words the program is given (see [`crate::git_bash`]), in
        // place of the POSIX rules. What one reading finds that another found
        // too is said once.
        if self.split.on_windows() || self.resolver.mounted() {
            let views = crate::git_bash::views(unit, self.split.slashed_words(), self.resolver);
            if !views.is_empty() {
                let before = self.found.len();
                for view in &views {
                    let mine = self.found.len();
                    self.judge_unit_as_read(at, view, runs);
                    self.keep_new_findings_once(before, mine);
                }
                return;
            }
        }
        // `robocopy -E -MOVE` and `schtasks -delete` in cmd or PowerShell take
        // `-` for the `/` that starts an option, as the program does.
        if let Some(read) = crate::git_bash::dashes(unit) {
            self.judge_unit_as_read(at, &read, runs);
            return;
        }
        // A host that names the mount judges the line as spelled too, by the
        // POSIX rules. They read a word `//E` of such a program as the option it
        // is to the program, not as a folder of a share.
        if self.split.drives_mounted() {
            if let Some(read) = crate::git_bash::switches(unit) {
                self.judge_unit_as_read(at, &read, runs);
                return;
            }
        }
        self.judge_unit_as_read(at, unit, runs);
    }

    /// Runs [`Self::judge_unit_with_views`] for `unit` as it is read, not a view of it.
    fn judge_unit_as_read(&mut self, at: usize, unit: &Unit, runs: WrittenRuns) {
        let outer = self.current;
        if self.idents.is_some() {
            self.current = Some(Current {
                args: unit.args.first().map_or(0, address),
                len: unit.args.len(),
                program: address(&unit.program),
                at,
            });
        }
        self.judge_unit(at, unit, runs);
        self.current = outer;
    }

    /// [`Self::judge_unit_with_views`], once the unit is the one being judged.
    fn judge_unit(&mut self, at: usize, unit: &Unit, runs: WrittenRuns) {
        self.judge_powershell_program_secret(unit);
        let Some(key) = unit.key() else {
            // A dynamic program may be a shell, or start one.
            if runs == WrittenRuns::Judged {
                self.judge_startup_then_run(at, unit, None);
            }
            return;
        };
        self.judge_elevated(unit, &key);
        self.judge_runs_its_input(unit, unit.reads);
        self.judge_secrets(at, unit, &key);
        if runs == WrittenRuns::Judged {
            self.judge_ruby_loaders(unit, &key);
            self.judge_write_then_run(at, unit, &key);
            self.judge_program_then_run(unit);
            self.judge_startup_then_run(at, unit, Some(&key));
        }
        self.judge_file_ops(unit, &key);
        self.judge_secrets_sent(at, unit, &key);
        self.judge_databases(at, unit, &key);
        self.judge_resources(unit, &key);
        self.judge_mounts(unit, &key);
        self.judge_builds(unit, &key);
        self.judge_container_copy(unit, &key);
        self.judge_ssh_configuration(unit, &key);
        self.judge_disks_permissions_and_power(unit, &key);
        self.judge_macos_and_linux_settings(at, unit, &key);
        self.judge_git_and_embedded_code(unit, &key);
    }
}
