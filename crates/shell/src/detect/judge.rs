//! Judging a unit against every rule.
//!
//! `judge` reads a unit's program, flags, operands and redirects against
//! every rule. It gathers what the rules say, with where each writes and what
//! it names.

use std::collections::{HashMap, HashSet};

use super::writes::writes_by_cmdlet;
use super::{data, Checker, FindingsMark, WrittenRuns};
use crate::located::{Ident, Origin};
use crate::path::ShellResolver;
use crate::programs::written_files::{written_with, WrittenFiles};
use crate::unit::{Arg, Split, Unit, Write};
use crate::{Finding, Shell};

/// What the rules found in a split line.
///
/// It holds the findings of the whole line, and where each came from.
#[derive(Debug, Default)]
pub(crate) struct Judged {
    /// Every finding, each once: what `judge` answers.
    pub(crate) found: Vec<Finding>,
    /// What splitting itself found: what could not be read, scripts known
    /// only when they run.
    pub(crate) line: Vec<Finding>,
    /// What each unit produced, in the order of `Split::units`.
    pub(crate) units: Vec<Vec<Finding>>,
    /// What each redirect's write produced, in the order of `Split::writes`.
    pub(crate) writes: Vec<Vec<Finding>>,
    /// Where each of `found` came from, in step with it.
    ///
    /// It is kept when the line is read for its ranges (see [`crate::located`]).
    /// It is empty otherwise.
    pub(crate) origins: Vec<Origin>,
    /// For each finding, the word of the line its rule judged, if any.
    ///
    /// The word is the one the rule first pointed at (see
    /// [`Checker::finding_words`]). It is empty when the line is not read for
    /// its ranges.
    pub(crate) idents: HashMap<Finding, Option<Ident>>,
}

impl Judged {
    /// Adds every finding of `other` that these findings do not hold already.
    ///
    /// `other` is a judging of the same split. The findings are added for the
    /// line, for each unit and for each redirect. A finding `other` adds keeps
    /// where it came from and what its rule judged there. Both are as `other`
    /// read the same split (see [`crate::located`]).
    pub(crate) fn merge(&mut self, other: Self) {
        fn add(into: &mut Vec<Finding>, from: Vec<Finding>) {
            for finding in from {
                if !into.contains(&finding) {
                    into.push(finding);
                }
            }
        }
        let mut origins = other.origins.into_iter();
        for finding in other.found {
            let origin = origins.next();
            if !self.found.contains(&finding) {
                self.origins.extend(origin);
                if let Some(ident) = other.idents.get(&finding) {
                    self.idents.entry(finding.clone()).or_insert(*ident);
                }
                self.found.push(finding);
            }
        }
        add(&mut self.line, other.line);
        for (into, from) in self.units.iter_mut().zip(other.units) {
            add(into, from);
        }
        for (into, from) in self.writes.iter_mut().zip(other.writes) {
            add(into, from);
        }
    }
}

/// Returns what the rules find in `split`, a line as the walk read it.
///
/// This is the entry point of the rules.
///
/// Every reading of a line (`judge`, `effect`, `explain` and `locate`)
/// starts here. `resolver` places each path. A reading calls it once with
/// the caller's paths, and once more for each other set of paths the line
/// is also judged on. It runs the steps of the judging in order:
///
/// 1. note the files the line writes;
/// 2. trace what flows between units;
/// 3. judge each unit, then each read and each write;
/// 4. add what could not be read, and finish.
pub(crate) fn findings(split: &Split, resolver: &ShellResolver) -> Judged {
    judge(split, resolver, data::Nest::default(), None)
}

/// Returns what the rules find in `split`, a program a database client runs.
///
/// The program is taken as a line of its own, `nest` deep in such programs. It
/// runs where the line `outer` judges started, and after it. So a file that
/// line writes is one this program may run.
pub(super) fn nested(split: &Split, outer: &Checker<'_>, nest: data::Nest) -> Vec<Finding> {
    judge(split, outer.resolver, nest, Some(outer)).found
}

/// Runs every rule on `split`, the shared body of [`findings`] and [`nested`].
///
/// The argument `nest` says how deep the line is in programs database clients
/// run (see [`data::Nest`]). For the caller's own line it is the default. The
/// argument `outer` is the line whose client runs this one, if any.
fn judge(
    split: &Split,
    resolver: &ShellResolver,
    nest: data::Nest,
    outer: Option<&Checker<'_>>,
) -> Judged {
    let mut checker = Checker::new(split, resolver);
    checker.database_cache.nest = nest;
    if let Some(outer) = outer {
        checker.inherit_writes_from(outer);
    }
    checker.found = split.findings().to_vec();
    checker.note_writes();
    checker.secret_flow = checker.trace_secrets();
    let mut judging = Judging::new(split, checker);
    judging.judge_units();
    judging.judge_reads();
    judging.judge_writes();
    judging.add_unread();
    judging.into_judged()
}

/// A redirect as it is judged from one folder.
///
/// The same file from the same folder is judged once.
#[derive(Hash, PartialEq, Eq)]
struct WriteKey<'s> {
    shell: Shell,
    dir: Option<&'s Arg>,
    hidden: bool,
    target: &'s Arg,
    in_other_folder: bool,
    other_folder_by_value: bool,
}

impl<'s> WriteKey<'s> {
    fn of(write: &'s Write) -> Self {
        Self {
            shell: write.shell,
            dir: write.dir.as_deref(),
            hidden: write.dotglob,
            target: &write.target,
            in_other_folder: write.in_other_folder,
            other_folder_by_value: write.other_folder_by_value,
        }
    }
}

/// What the redirects judged so far found, so none is judged twice.
///
/// Each redirect is judged once from each folder. The memo also keeps what the
/// current redirect found from the folders the walk placed the line in. A
/// redirect's writes come together, and those folders come first. A later
/// write of it, from a folder a failed `cd` may have left, can find the same
/// thing. That finding is then not marked as found from another folder.
#[derive(Default)]
struct WriteMemo<'s> {
    judged: HashMap<WriteKey<'s>, Vec<Finding>>,
    /// The target of the redirect being read.
    plain_target: Option<&'s Arg>,
    /// What it found from the folders the walk has the line in.
    plain: Vec<Finding>,
}

/// The state of judging one line.
///
/// It holds the checker. It also holds what each step has added to the
/// findings of the line, each unit and each redirect.
struct Judging<'a> {
    split: &'a Split,
    checker: Checker<'a>,
    /// Where each finding came from, in step with the checker's findings.
    ///
    /// It is kept when the line is read for its ranges. Each step only adds to
    /// the end of `found`, so what it added is its own.
    origins: Origins,
    /// The findings of the whole line.
    ///
    /// What each step adds to `found` is what that step found. The findings from
    /// `split.findings` come first, and are the line's own.
    line: Vec<Finding>,
    units: Vec<Vec<Finding>>,
    writes: Vec<Vec<Finding>>,
}

impl<'a> Judging<'a> {
    fn new(split: &'a Split, checker: Checker<'a>) -> Self {
        let mut origins = Origins::new(split.is_locating());
        origins.mark(&checker.found, Origin::Line);
        Self {
            split,
            line: checker.found.clone(),
            units: Vec::with_capacity(split.units().len()),
            writes: Vec::with_capacity(split.writes().len()),
            origins,
            checker,
        }
    }

    /// Judges each unit from every folder it may be run from.
    ///
    /// The folders are the one the walk has it in, and every other folder.
    fn judge_units(&mut self) {
        let split = self.split;
        let mut found_so_far: HashSet<Finding> = self.checker.found.iter().cloned().collect();
        for (at, unit) in split.units().iter().enumerate() {
            let unit_start = self.checker.findings_mark();
            self.checker
                .judge_unit_in_each_parsing(at, unit, WrittenRuns::Judged);
            self.judge_other_folders(at, unit, unit_start);
            self.checker.judge_read_of_unknown_path(at, unit_start);
            // A unit may be a second reading of a command, with the words its
            // brace list expands to. A finding the command as written already
            // made is dropped from it, so it is reported once.
            if unit.read_as.spelled {
                let own: Vec<Finding> = self
                    .checker
                    .take_findings_since(unit_start)
                    .into_iter()
                    .filter(|found| !found_so_far.contains(found))
                    .collect();
                self.checker.found.extend(own);
            }
            let unit_findings = self.checker.findings_since(unit_start);
            found_so_far.extend(unit_findings.iter().cloned());
            self.origins.mark(&self.checker.found, |_| Origin::Unit(at));
            self.units.push(unit_findings.to_vec());
        }
    }

    /// Judges `unit` from the other folders the line may be in.
    ///
    /// Its own findings start at `unit_start` (see [`FindingsMark`]).
    fn judge_other_folders(&mut self, at: usize, unit: &Unit, unit_start: FindingsMark) {
        // A `cd` before it that may not have run, or may have failed, may
        // have left the line in another folder: its paths are judged from
        // there too. A run of a file the line wrote is judged from each of
        // them already.
        let others_start = self.checker.findings_mark();
        // Some other folders are not left by a failed `cd`. The line is in
        // them only in the reading that gives variables their values. A
        // finding from such a folder is kept as it is, with no note that a
        // `cd` failed.
        let by_value = self.split.is_elsewhere_only_as_written(at);
        let (quiet, moved): (Vec<_>, Vec<_>) = unit
            .moved_off()
            .into_iter()
            .partition(|dir| by_value && unit.elsewhere.contains(dir));
        for dir in moved {
            self.checker
                .judge_unit_in_each_parsing(at, &unit.in_folder(dir), WrittenRuns::Skipped);
        }
        self.checker.note_failed_cd_since(unit_start, others_start);
        // A loop or a function body may run it again from another folder, one
        // the walk knows or a dynamic one. What that finds is kept as it is.
        for dir in quiet.into_iter().chain(unit.again()) {
            let copy_start = self.checker.findings_mark();
            self.checker
                .judge_unit_in_each_parsing(at, &unit.in_folder(dir), WrittenRuns::Skipped);
            self.checker.drop_repeated_findings(unit_start, copy_start);
        }
    }

    /// Judges each read through `<`, which belongs to the line, not to a unit.
    fn judge_reads(&mut self) {
        let before = self.checker.found.len();
        for at in 0..self.split.redirect_reads().len() {
            self.checker.judge_redirected_read(at);
            self.origins.mark(&self.checker.found, |_| Origin::Read(at));
        }
        self.line.extend_from_slice(&self.checker.found[before..]);
    }

    /// Judges each redirect, from each folder the line may be in.
    ///
    /// A folder a `cd` that may have failed left the line in stays one of
    /// them for the units after it. The same file from the same folder is
    /// judged once.
    fn judge_writes(&mut self) {
        let split = self.split;
        let mut memo = WriteMemo::default();
        for write in split.writes() {
            let found = self.redirect_write_findings(write, &mut memo);
            self.writes.push(found);
            let at = self.writes.len() - 1;
            self.origins
                .mark(&self.checker.found, |_| Origin::Write(at));
        }
    }

    /// Returns what one redirect finds, from the folder it is written from.
    fn redirect_write_findings(
        &mut self,
        write: &'a Write,
        memo: &mut WriteMemo<'a>,
    ) -> Vec<Finding> {
        if !write.in_other_folder && memo.plain_target != Some(&write.target) {
            memo.plain_target = Some(&write.target);
            memo.plain = Vec::new();
        }
        let key = WriteKey::of(write);
        let found = if let Some(found) = memo.judged.get(&key) {
            self.checker.found.extend_from_slice(found);
            found.clone()
        } else {
            let found = self.fresh_write_findings(write, &mut memo.plain);
            memo.judged.insert(key, found.clone());
            found
        };
        if !write.in_other_folder {
            memo.plain.extend_from_slice(&found);
        }
        found
    }

    /// Returns what a redirect not judged from this folder before finds.
    ///
    /// `plain` is what the same redirect found from the folders the walk has the
    /// line in.
    fn fresh_write_findings(&mut self, write: &Write, plain: &mut Vec<Finding>) -> Vec<Finding> {
        let write_start = self.checker.findings_mark();
        self.checker
            .judge_content_write(write.shell, write.scope(), &write.target, "writes to");
        if write.other_folder_by_value {
            // The folder is only the one a value of a `cd` leads to, not one a
            // `cd` that failed left the line in. What is found there is kept as
            // it is.
            let others = self.checker.take_findings_since(write_start);
            for finding in others {
                if !plain.contains(&finding)
                    && !self.checker.findings_since(write_start).contains(&finding)
                {
                    self.checker.found.push(finding);
                }
            }
        } else if write.in_other_folder {
            let walk_findings = std::mem::take(plain);
            self.checker
                .note_failed_cd_except(&walk_findings, write_start);
            *plain = walk_findings;
        }
        self.checker.findings_since(write_start).to_vec()
    }

    /// Notes inline code the guard did not read whole as `unknown`.
    ///
    /// It does so only where nothing else was found. A line that already asks, or
    /// that the guard is certain of (a delete, a write, a key), says so.
    fn add_unread(&mut self) {
        if !self.checker.found.is_empty() {
            return;
        }
        let split = self.split;
        let mut unread = split.unread_findings().to_vec();
        let mut importing = None;
        // Code that imports is read whole only where Python looks first for
        // what it imports: the workspace's own folders.
        if unread.is_empty() {
            importing = split
                .importing_code()
                .iter()
                .position(|code| !self.checker.imports_in_workspace(code));
            unread.extend(
                importing
                    .and_then(|at| split.importing_code().get(at))
                    .map(|code| code.finding.clone()),
            );
        }
        self.line.extend_from_slice(&unread);
        self.checker.found.extend_from_slice(&unread);
        match importing {
            Some(at) => self
                .origins
                .mark(&self.checker.found, |_| Origin::Importing(at)),
            None => self.origins.mark(&self.checker.found, Origin::Unread),
        }
    }

    /// Returns the answer: each finding once, with where its first one came from.
    fn into_judged(self) -> Judged {
        let Self {
            mut checker,
            origins,
            line,
            units,
            writes,
            ..
        } = self;
        let mut seen = HashSet::new();
        let mut origins = origins.list.into_iter();
        let mut kept = Vec::new();
        let line_findings = std::mem::take(&mut checker.line_findings);
        let idents = checker.finding_words.take_words();
        checker.found.retain(|finding| {
            let origin = origins.next();
            let first = seen.insert(finding.clone());
            if first {
                kept.extend(origin.map(|origin| {
                    if line_findings.contains(finding) {
                        Origin::Whole
                    } else {
                        origin
                    }
                }));
            }
            first
        });
        Judged {
            found: checker.found,
            line,
            units,
            writes,
            origins: kept,
            idents,
        }
    }
}

/// Where each finding of a line came from, in step with the findings.
///
/// Each step of [`judge`] adds them (see [`crate::located`]).
struct Origins {
    /// Whether they are kept: only when the line is read for its ranges.
    on: bool,
    list: Vec<Origin>,
}

impl Origins {
    fn new(on: bool) -> Self {
        Self {
            on,
            list: Vec::new(),
        }
    }

    /// Marks where the findings past those already marked came from.
    ///
    /// They came from the step that just ran. Each gets `origin` of its position in
    /// that step's list. A step only ever adds to the end of `found`.
    fn mark(&mut self, found: &[Finding], origin: impl Fn(usize) -> Origin) {
        if !self.on {
            return;
        }
        let first = self.list.len().min(found.len());
        self.list.truncate(first);
        for at in first..found.len() {
            self.list.push(origin(at - first));
        }
    }
}

impl Checker<'_> {
    /// Notes every file the line writes, for a script it then runs.
    ///
    /// - What its units write: a download, a copy, `tee`, a write cmdlet.
    /// - What a database client writes, and what the programs it runs do.
    /// - What its redirects write.
    pub(super) fn note_writes(&mut self) {
        let split = self.split;
        for unit in split.units() {
            let by_cmdlet = writes_by_cmdlet(unit);
            let handed = || self.handed_files(unit);
            let WrittenFiles {
                files: targets,
                unnamed,
            } = written_with(unit, Some(&handed));
            // A copy of items the guard cannot name may be any file.
            if unnamed {
                self.line_writes.note_any_file();
            }
            for target in targets {
                self.note_written(unit.dir.as_deref(), &target, unit.shell);
                // Written where a `cd` that may not have run may have left the
                // line, as for a redirect (see [`Split::unsure_writes`]).
                if !unit.elsewhere.is_empty() {
                    self.note_written_anywhere(&target, unit.shell);
                }
                // A dynamic file a write cmdlet names may be any file, and a
                // script the line runs may be it. An example is `$x` in
                // `Set-Content a.txt,$x y`, which is not told from the value of
                // `Set-Content a.txt $x`.
                if by_cmdlet && matches!(target, Arg::Unknown(_) | Arg::Template { .. }) {
                    self.line_writes.note_any_file();
                }
            }
        }
        // A file a database client writes (`psql -o`, `\o`, `.output`) is
        // written as a redirect's is. The client may first move to a folder the
        // line does not say (`\cd`). A file written after that may be any file
        // of its name.
        let moved = Arg::Unknown("the folder a database client moves to".to_string());
        for (at, unit) in split.units().iter().enumerate() {
            for written in self.files_client_writes(at, unit) {
                let dir = if written.after_unseen_cd {
                    Some(&moved)
                } else {
                    unit.dir.as_deref()
                };
                self.note_written(dir, &written.file, unit.shell);
                if written.after_unseen_cd || !unit.elsewhere.is_empty() {
                    self.note_written_anywhere(&written.file, unit.shell);
                }
            }
        }
        // The text the line shows a shell reads from its input writes as the
        // line does (`echo 'curl -o a.sh URL' | sh; sh a.sh`).
        for (at, unit) in split.units().iter().enumerate() {
            self.note_input_writes(at, unit);
        }
        // A write placed from another folder the line may be in is read for a
        // later run from that folder already (see [`Unit::others`]).
        for write in split.writes().iter().filter(|write| !write.in_other_folder) {
            self.note_written(write.dir.as_deref(), &write.target, write.shell);
        }
        for write in split.unsure_writes() {
            self.note_written_anywhere(&write.target, write.shell);
        }
    }

    /// Starts from what `outer`, the line that runs this one, has written.
    ///
    /// A file it writes is one this line may run.
    pub(super) fn inherit_writes_from(&mut self, outer: &Checker<'_>) {
        self.line_writes.clone_from(&outer.line_writes);
    }

    /// Notes the files that `other` writes as the line's own.
    ///
    /// `other` is the line of a program this line runs from where it started.
    pub(super) fn take_writes_from(&mut self, other: Checker<'_>) {
        self.line_writes.take(other.line_writes);
    }
}
