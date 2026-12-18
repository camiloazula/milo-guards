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
mod pipeline_index;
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

use std::collections::HashMap;
use std::rc::Rc;

use crate::finding_message::Message;
use crate::launch::Load;
use crate::located::{Ident, Owned};
use crate::path::{self, ShellResolver};
use crate::programs::downloaders::{
    certutil_trusts, certutil_writes, downloads_to, formats_from_files, logged_to, separators,
};
use crate::programs::written_files::{
    dd_outputs, or_here, sources_and_destination, COPY_VALUED, MAX_LANDING_BYTES,
};
use crate::unit::{Arg, Flagged, Split, Unit};
use crate::{Finding, Rule, Shell};

use judge::nested;
use note_finding::FindingsMark;
pub(crate) use judge::{findings, Judged};
use landings::beyond_workspace;
use listings::{hidden_matches, listed, Pattern};
use pipeline_index::PipelineIndex;
use runs::script_operand;
use shell_starts::{interactive, leaves_programs, respells, starts_no_shell, WINDOWS_EXTENSIONS};
use word_owners::{address, CurrentUnit, Owners};
pub(crate) use wording::{hedged, UNREAD_OPTION};
use wording::{named, named_in_unknown_folder};
use writes::CONTENTS;
use written_patterns::LineWrites;

/// What an option list loads, or `None` when the guard cannot read it.
///
/// The commands that see the list share it ([`Checker::option_loads`]).
type Loads = Rc<Option<Vec<(Load, String)>>>;

/// How many option values of Ruby's tools a line keeps the loads of.
///
/// The count is of [`Checker::option_loads`], and it is more than a line notes
/// at once.
const MOST_OPTION_VALUES: usize = 32;

/// The state of one judging of a line, shared by every rule.
///
/// Most fields are caches, each worked out once for the line. Two groups have
/// types of their own, whose fields only their methods reach:
/// - [`LineWrites`] (`line_writes`) tracks the files the line writes. The
///   `note_` methods in `detect/judge.rs` and `detect/written_patterns.rs`
///   write it. The rule that judges a run of a written file reads it.
/// - [`PipelineIndex`] (`pipeline_index`) indexes the stages of the line's
///   pipelines. It is built in [`Checker::new`], and the rules that read a
///   stage's input look up in it.
struct Checker<'a> {
    split: &'a Split,
    resolver: &'a ShellResolver,
    found: Vec<Finding>,
    /// Every file the line writes, by key, by pattern or by name only.
    ///
    /// It is the group of write tracking. A script the line runs is matched
    /// against it.
    line_writes: LineWrites,
    /// Whether a unit of the line runs a rails or rake template task.
    ///
    /// An example is `rails app:template`. The template is the `LOCATION` in the
    /// environment of any command that may run the task. Such a command is a
    /// function's call or an action that runs later.
    runs_template_task: std::cell::Cell<Option<bool>>,
    /// What the options a line sets for rspec, rubocop and rake's test task load.
    ///
    /// Each value is read once, keyed by the variable's loader and its text,
    /// not once for each command that sees it. A pattern in them is expanded,
    /// and each of its paths judged. So a line of many commands after one
    /// value would otherwise read it again at every one. At most
    /// [`MOST_OPTION_VALUES`] are kept.
    option_loads: HashMap<(&'static str, String), Loads>,
    /// The stages of the line's pipelines, indexed once, and answers kept about them.
    ///
    /// It is the group of pipeline caches. Each rule's question about a
    /// pipeline is a lookup in it, not a scan of every unit.
    pipeline_index: PipelineIndex,
    /// Whether the copy whose sources are being read follows the links it meets.
    ///
    /// It is worked out once for all its sources. A source is read with a scan
    /// of every word of the unit, so many sources would be read in quadratic
    /// time.
    copy_follows_links: std::cell::Cell<Option<bool>>,
    /// Whether the line lists keys in Redis, once worked out.
    ///
    /// Every `redis-cli del` that is given keys asks, and the answer holds for the
    /// whole line.
    lists_redis_keys: Option<bool>,
    /// What the database rules work out once for the line.
    ///
    /// The main part is the text each stage prints to the database client after it.
    database_cache: data::Cache,
    /// Where secrets are read and where they go.
    ///
    /// The rule that finds secrets sent away uses it.
    secret_flow: send::Flow,
    /// Whether the line may change which program a bare name runs, or what it loads.
    ///
    /// It may when it does one of these:
    /// - sets a variable other than those [`leaves_programs`] takes (`PATH`,
    ///   zsh's `path`, `LD_PRELOAD`), by a prefix assignment, a declaration or
    ///   a plain assignment;
    /// - declares a name it does not show;
    /// - runs `hash`, which ties a name to a file (see [`respells`]).
    may_change_programs: bool,
    /// The findings about the whole line that a rule made while judging one unit.
    ///
    /// An example is what the line's flow of secrets comes to. Their ranges
    /// cover the whole line, not the unit.
    line_findings: Vec<Finding>,
    /// Where in memory each unit's arguments and program, and each redirect's file, are.
    ///
    /// It is filled only when the line is read for its ranges (see [`Owners`]).
    word_owners: Owners,
    /// Where in memory the words of the unit being judged are.
    ///
    /// It is set only when the line is read for its ranges.
    current_unit: Option<CurrentUnit>,
    /// The word of the line each finding's rule judged, if any.
    ///
    /// It is `Some` only when the line is read for its ranges (see
    /// [`Checker::add_finding`]).
    finding_words: Option<HashMap<Finding, Option<Ident>>>,
    /// The arguments rules are judging by what they expand to, innermost last.
    ///
    /// Examples are `{a,b}`, a pattern and a variable's values (see
    /// [`Checker::judge_values_of`]).
    expanding_args: Vec<ExpandingArg>,
}

/// An argument a rule is judging by what it expands to.
struct ExpandingArg {
    /// Which word of the line the argument is, when the line is read for ranges.
    word: Option<Owned>,
    /// The argument's text.
    text: String,
}

impl<'a> Checker<'a> {
    /// Returns a checker of `split` that has found nothing yet.
    ///
    /// The stages of its pipelines are indexed once (see [`PipelineIndex`]).
    fn new(split: &'a Split, resolver: &'a ShellResolver) -> Self {
        let mut checker = Checker {
            split,
            resolver,
            found: Vec::new(),
            line_writes: LineWrites::default(),
            runs_template_task: std::cell::Cell::new(None),
            option_loads: HashMap::new(),
            pipeline_index: PipelineIndex::of(split),
            copy_follows_links: std::cell::Cell::new(None),
            lists_redis_keys: None,
            database_cache: data::Cache::default(),
            secret_flow: send::Flow::default(),
            may_change_programs: split.declares_unread()
                || split.is_any_reassigned(|name| !leaves_programs(name))
                || split.units().iter().any(respells),
            line_findings: Vec::new(),
            word_owners: Owners::default(),
            current_unit: None,
            finding_words: None,
            expanding_args: Vec::new(),
        };
        if split.is_locating() {
            checker.word_owners = Owners::of(split);
            checker.finding_words = Some(HashMap::new());
        }
        checker
    }
}

/// Whether an option a table names takes a value.
#[derive(Clone, Copy, PartialEq, Eq)]
enum OptionArity {
    /// It takes a value, attached or in the next word.
    Valued,
    /// It takes none: it is a switch.
    Flag,
}

/// Whether a unit's runs of files the line wrote are judged with it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum WrittenRuns {
    /// The rules judge them, since this is the unit itself.
    Judged,
    /// The rules skip them.
    ///
    /// This is a copy of the unit in another folder, and the unit itself judges
    /// them.
    Skipped,
}

impl Checker<'_> {
    /// Judges `unit`, the one at `at`, in each way its program may parse its words.
    ///
    /// A Windows program in Git Bash parses its words in its own ways. Each of
    /// those parsings, or else the unit itself, goes to
    /// [`Self::judge_unit_as_read`].
    ///
    /// `runs` says whether to also judge a run of a file the line wrote. A copy
    /// of the unit in another folder the line may be in leaves that run to the
    /// unit itself (see [`Unit::others`]).
    fn judge_unit_in_each_parsing(&mut self, at: usize, unit: &Unit, runs: WrittenRuns) {
        // A Windows program on the `PATH` that a POSIX line runs on Windows is
        // judged as cmd's rules judge it (`xcopy -E src dst` in Git Bash). They
        // judge the words the program is given (see [`crate::git_bash`]), in
        // place of the POSIX rules. A finding that two parsings both make is
        // kept once.
        if self.split.on_windows() || self.resolver.mounted() {
            let parsings = crate::git_bash::views(unit, self.split.slashed_words(), self.resolver);
            if !parsings.is_empty() {
                let unit_start = self.findings_mark();
                for parsed in &parsings {
                    let copy_start = self.findings_mark();
                    self.judge_unit_as_read(at, parsed, runs);
                    self.drop_repeated_findings(unit_start, copy_start);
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
        // A host that names the mount judges the line as written too, by the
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

    /// Judges `unit` as one reading of it, with its words' addresses noted.
    ///
    /// [`Self::judge_unit_in_each_parsing`] calls it for the unit or for each parsing
    /// of it. While the rules run, the unit is the current one, so a finding
    /// about one of its words points at that word. It calls
    /// [`Self::judge_unit`].
    fn judge_unit_as_read(&mut self, at: usize, unit: &Unit, runs: WrittenRuns) {
        let outer = self.current_unit;
        if self.finding_words.is_some() {
            self.current_unit = Some(CurrentUnit {
                args: unit.args.first().map_or(0, address),
                len: unit.args.len(),
                program: address(&unit.program),
                at,
            });
        }
        self.judge_unit(at, unit, runs);
        self.current_unit = outer;
    }

    /// Runs every family of rules on `unit`, one call each.
    ///
    /// [`Self::judge_unit_as_read`] calls it once the unit is the current one.
    /// The rules that judge a run of a file the line wrote run only when
    /// `runs` is [`WrittenRuns::Judged`].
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
