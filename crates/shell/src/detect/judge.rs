//! Judging a unit against every rule.
//!
//! `judge` reads a unit's program, flags, operands and redirects against
//! every rule. It gathers what the rules say, with where each writes and what
//! it names.

use std::collections::{HashMap, HashSet};

use super::writes::writes_by_cmdlet;
use super::{data, Checker, WrittenRuns};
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
    /// The word is as the rule first said it (see [`Checker::idents`]). It is
    /// empty when the line is not read for its ranges.
    pub(crate) idents: HashMap<Finding, Option<Ident>>,
}

impl Judged {
    /// Adds every finding of `other` that these findings do not hold already.
    ///
    /// `other` is a judging of the same split. The findings are added for the
    /// line, for each unit and for each redirect. A finding `other` adds keeps
    /// where it came from and what its rule judged there. That is in `other`'s
    /// reading of the same split (see [`crate::located`]).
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

/// What the rules find in `split`, a line as the walk read it.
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

/// What the rules find in `split`, a program a database client runs.
///
/// The program is read as a line of its own, `nest` deep in such programs. It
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
    checker.data.nest = nest;
    if let Some(outer) = outer {
        checker.inherit_writes_from(outer);
    }
    checker.found = split.findings().to_vec();
    checker.note_writes();
    checker.flow = checker.trace_secrets();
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
            hidden: write.hidden,
            target: &write.target,
            in_other_folder: write.in_other_folder,
            other_folder_by_value: write.other_folder_by_value,
        }
    }
}

/// What the redirects judged so far remember.
///
/// Each is judged once from each folder. It also keeps what the redirect
/// being read found from the folders the walk has the line in. The writes of
/// one redirect come together, those first. A finding from another folder the
/// line may be in that equals one of those is the same finding.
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

    /// Judge each unit from every folder it may be run from.
    ///
    /// That is the folder the walk has it in, and every other folder.
    fn judge_units(&mut self) {
        let split = self.split;
        let mut said: HashSet<Finding> = self.checker.found.iter().cloned().collect();
        for (at, unit) in split.units().iter().enumerate() {
            let before = self.checker.found.len();
            self.checker
                .judge_unit_with_views(at, unit, WrittenRuns::Judged);
            self.judge_other_folders(at, unit, before);
            self.checker.judge_loose_read(at, before);
            // What a reading with the words a brace list makes finds that the
            // command as written found too is said once.
            if unit.read_as.spelled {
                let own: Vec<Finding> = self
                    .checker
                    .found
                    .drain(before..)
                    .filter(|found| !said.contains(found))
                    .collect();
                self.checker.found.extend(own);
            }
            said.extend(self.checker.found[before..].iter().cloned());
            self.origins.mark(&self.checker.found, |_| Origin::Unit(at));
            self.units.push(self.checker.found[before..].to_vec());
        }
    }

    /// Judge `unit` from the other folders the line may be in.
    ///
    /// Its own findings start at `before`.
    fn judge_other_folders(&mut self, at: usize, unit: &Unit, before: usize) {
        // A `cd` before it that may not have run, or may have failed, may
        // have left the line in another folder: its paths are judged from
        // there too. A run of a file the line wrote is judged from each of
        // them already.
        let own = self.checker.found.len();
        // Some other folders the line may be in are not ones a failed `cd`
        // left it in. The line is only there because the command as written
        // leads somewhere a reading with a value leads to as well. What is
        // found there is said as it is.
        let valued = self.split.in_valued_other(at);
        let (quiet, moved): (Vec<_>, Vec<_>) = unit
            .moved_off()
            .into_iter()
            .partition(|dir| valued && unit.elsewhere.contains(dir));
        for dir in moved {
            self.checker
                .judge_unit_with_views(at, &unit.in_folder(dir), WrittenRuns::LeftToUnit);
        }
        self.checker.mark_moved_off(before, own);
        // A loop or a function body may run it again from another folder, one
        // the walk knows or a dynamic one. What that finds is said as it is.
        for dir in quiet.into_iter().chain(unit.again()) {
            let mine = self.checker.found.len();
            self.checker
                .judge_unit_with_views(at, &unit.in_folder(dir), WrittenRuns::LeftToUnit);
            self.checker.keep_new_findings_once(before, mine);
        }
    }

    /// A read through `<` is not a unit's: it belongs to the line.
    fn judge_reads(&mut self) {
        let before = self.checker.found.len();
        for at in 0..self.split.redirect_reads().len() {
            self.checker.judge_redirected_read(at);
            self.origins.mark(&self.checker.found, |_| Origin::Read(at));
        }
        self.line.extend_from_slice(&self.checker.found[before..]);
    }

    /// Judge each redirect, from each folder the line may be in.
    ///
    /// A folder a `cd` that may have failed left the line in stays one of
    /// them for the units after it. The same file from the same folder is
    /// judged once.
    fn judge_writes(&mut self) {
        let split = self.split;
        let mut memo = WriteMemo::default();
        for write in split.writes() {
            let found = self.judge_redirect_write(write, &mut memo);
            self.writes.push(found);
            let at = self.writes.len() - 1;
            self.origins
                .mark(&self.checker.found, |_| Origin::Write(at));
        }
    }

    /// What one redirect finds, from the folder it is written from.
    fn judge_redirect_write(&mut self, write: &'a Write, memo: &mut WriteMemo<'a>) -> Vec<Finding> {
        if !write.in_other_folder && memo.plain_target != Some(&write.target) {
            memo.plain_target = Some(&write.target);
            memo.plain = Vec::new();
        }
        let key = WriteKey::of(write);
        let found = if let Some(found) = memo.judged.get(&key) {
            self.checker.found.extend_from_slice(found);
            found.clone()
        } else {
            let found = self.judge_write_afresh(write, &mut memo.plain);
            memo.judged.insert(key, found.clone());
            found
        };
        if !write.in_other_folder {
            memo.plain.extend_from_slice(&found);
        }
        found
    }

    /// Judge a redirect not judged from this folder before.
    ///
    /// `plain` is what the same redirect found from the folders the walk has the
    /// line in.
    fn judge_write_afresh(&mut self, write: &Write, plain: &mut Vec<Finding>) -> Vec<Finding> {
        let before = self.checker.found.len();
        self.checker
            .judge_content_write(write.shell, write.scope(), &write.target, "writes to");
        if write.other_folder_by_value {
            // The folder is only the one a value of a `cd` leads to, not one a
            // `cd` that failed left the line in. What is found there is said as
            // it is.
            let others = self.checker.found.split_off(before);
            for finding in others {
                if !plain.contains(&finding) && !self.checker.found[before..].contains(&finding) {
                    self.checker.found.push(finding);
                }
            }
        } else if write.in_other_folder {
            let mine = std::mem::take(plain);
            self.checker.mark_moved_off_except(&mine, before);
            *plain = mine;
        }
        self.checker.found[before..].to_vec()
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

    /// The answer: each finding once, with where its first one came from.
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
        let whole = std::mem::take(&mut checker.whole);
        let idents = checker.idents.take().unwrap_or_default();
        checker.found.retain(|finding| {
            let origin = origins.next();
            let first = seen.insert(finding.clone());
            if first {
                kept.extend(origin.map(|origin| {
                    if whole.contains(finding) {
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
    /// They came from the step that just ran. Each gets `origin` of its place in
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
    /// Note every file the line writes, for a script it then runs.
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
            self.anywhere |= unnamed;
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
                    self.anywhere = true;
                }
            }
        }
        // A file a database client writes (`psql -o`, `\o`, `.output`) is
        // written as a redirect's is. The client may first move to a folder the
        // line does not say (`\cd`). A file written after that may be any file
        // of its name.
        let moved = Arg::Unknown("the folder a database client moves to".to_string());
        for (at, unit) in split.units().iter().enumerate() {
            for (target, moves) in self.files_client_writes(at, unit) {
                let dir = if moves {
                    Some(&moved)
                } else {
                    unit.dir.as_deref()
                };
                self.note_written(dir, &target, unit.shell);
                if moves || !unit.elsewhere.is_empty() {
                    self.note_written_anywhere(&target, unit.shell);
                }
            }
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

    /// Start from what `outer`, the line that runs this one, has written.
    ///
    /// A file it writes is one this line may run.
    pub(super) fn inherit_writes_from(&mut self, outer: &Checker<'_>) {
        self.written.clone_from(&outer.written);
        self.unplaced_write = outer.unplaced_write;
        self.patterns.clone_from(&outer.patterns);
        self.unsure_names.clone_from(&outer.unsure_names);
        self.anywhere = outer.anywhere;
    }

    /// Note the files that `other` writes as the line's own.
    ///
    /// `other` is the line of a program this line runs from where it started.
    pub(super) fn take_writes_from(&mut self, other: Checker<'_>) {
        self.written.extend(other.written);
        self.unplaced_write |= other.unplaced_write;
        for pattern in other.patterns {
            self.note_written_pattern(pattern);
        }
        self.unsure_names.extend(other.unsure_names);
        self.anywhere |= other.anywhere;
    }
}
