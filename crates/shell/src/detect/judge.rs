//! Judging a unit: `judge` reads a unit's program, flags, operands and
//! redirects against every rule, and gathers what the rules say, with where each
//! writes and what it names.

use std::collections::{HashMap, HashSet};

use super::writes::{writes_by_cmdlet, written_with};
use super::{data, Checker};
use crate::located::{Ident, Origin};
use crate::path::Resolver;
use crate::unit::{Arg, Split};
use crate::{Finding, Shell};

/// What the rules found in a split line: the findings of the whole line,
/// and where each came from.
#[derive(Debug, Default)]
pub(crate) struct Judged {
    /// Every finding, each once: what `classify` answers.
    pub(crate) found: Vec<Finding>,
    /// What splitting itself found: what could not be read, scripts known
    /// only when they run.
    pub(crate) line: Vec<Finding>,
    /// What each unit produced, in the order of `Split::units`.
    pub(crate) units: Vec<Vec<Finding>>,
    /// What each redirect's write produced, in the order of `Split::writes`.
    pub(crate) writes: Vec<Vec<Finding>>,
    /// Where each of `found` came from, in step with it, when the line is
    /// read for its ranges (see [`crate::located`]); empty otherwise.
    pub(crate) origins: Vec<Origin>,
    /// For each finding, what its rule judged when that was a word of the
    /// line, as the rule first said it (see [`Checker::idents`]); empty
    /// when the line is not read for its ranges.
    pub(crate) idents: HashMap<Finding, Option<Ident>>,
}

impl Judged {
    /// These findings with every finding of `other`, a judging of the same
    /// split, that they do not hold already: for the line, for each unit and
    /// for each redirect. A finding `other` adds keeps where it came from
    /// and what its rule judged there, in `other`'s reading of the same
    /// split (see [`crate::located`]).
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

pub(crate) fn findings(split: &Split, resolver: &Resolver) -> Judged {
    judge(split, resolver, data::Nest::default(), None)
}

/// What the rules find in `split`, a program a database client runs, read
/// as a line of its own `nest` deep in such programs. It runs where the
/// line `outer` judges started, and after it: a file that line writes is
/// one this program may run.
pub(super) fn nested(split: &Split, outer: &Checker<'_>, nest: data::Nest) -> Vec<Finding> {
    judge(split, outer.resolver, nest, Some(outer)).found
}

/// [`findings`], for a line `nest` deep in the programs database clients
/// run (see [`data::Nest`]), and run by the line `outer` judges.
#[expect(
    clippy::too_many_lines,
    reason = "logic over the line limit, to be split into named steps"
)]
fn judge(
    split: &Split,
    resolver: &Resolver,
    nest: data::Nest,
    outer: Option<&Checker<'_>>,
) -> Judged {
    let mut checker = Checker::new(split, resolver);
    checker.data.nest = nest;
    if let Some(outer) = outer {
        checker.written.clone_from(&outer.written);
        checker.unplaced_write = outer.unplaced_write;
        checker.patterns.clone_from(&outer.patterns);
        checker.unsure_names.clone_from(&outer.unsure_names);
        checker.anywhere = outer.anywhere;
    }
    checker.found.clone_from(&split.findings);
    checker.note_writes();
    checker.flow = checker.trace();
    // Where each finding came from, when the line is read for its ranges:
    // each step only adds to the end of `found`, so what it added is its.
    let mut origins = Origins::new(split.placing.is_some());
    origins.mark(&checker.found, Origin::Line);
    // What each step adds to `found` is what that step found: the findings
    // from `split.findings` come first, and are the line's own.
    let mut line = checker.found.clone();
    let mut units = Vec::with_capacity(split.units.len());
    let mut said: HashSet<Finding> = checker.found.iter().cloned().collect();
    for (at, unit) in split.units.iter().enumerate() {
        let before = checker.found.len();
        checker.unit(at, unit, true);
        // A `cd` before it that may not have run, or may have failed, may
        // have left the line in another folder: its paths are judged from
        // there too. A run of a file the line wrote is judged from each of
        // them already.
        let own = checker.found.len();
        // The other folder the line may be in only because the command as
        // written leads somewhere a reading with a value leads to as well is
        // not one a `cd` that failed left it in: what is found there is
        // said as it is.
        let valued = split.valued_others.contains(&at);
        let (quiet, moved): (Vec<_>, Vec<_>) = unit
            .moved_off()
            .into_iter()
            .partition(|dir| valued && unit.elsewhere.contains(dir));
        for dir in moved {
            checker.unit(at, &unit.in_folder(dir), false);
        }
        checker.moved_off(before, own);
        for dir in quiet {
            let mine = checker.found.len();
            checker.unit(at, &unit.in_folder(dir), false);
            checker.once(before, mine);
        }
        // A loop or a function body may run it again from another folder,
        // one the walk knows or one only known when it runs: what that finds
        // is said as it is.
        for dir in unit.again() {
            let mine = checker.found.len();
            checker.unit(at, &unit.in_folder(dir), false);
            checker.once(before, mine);
        }
        checker.loose(at, before);
        // What a reading with the words a brace list makes finds that the
        // command as written found too is said once.
        if unit.spelled {
            let own: Vec<Finding> = checker
                .found
                .drain(before..)
                .filter(|found| !said.contains(found))
                .collect();
            checker.found.extend(own);
        }
        said.extend(checker.found[before..].iter().cloned());
        origins.mark(&checker.found, |_| Origin::Unit(at));
        units.push(checker.found[before..].to_vec());
    }
    // A read through `<` is not a unit's: it belongs to the line.
    let before = checker.found.len();
    for at in 0..split.reads.len() {
        checker.redirected_read(at);
        origins.mark(&checker.found, |_| Origin::Read(at));
    }
    line.extend_from_slice(&checker.found[before..]);
    let mut writes: Vec<Vec<Finding>> = Vec::with_capacity(split.writes.len());
    // A redirect is written from each folder the line may be in, and a
    // folder a `cd` that may have failed left the line in stays one of them
    // for the units after it: the same file from the same folder is judged
    // once.
    type Key<'s> = (Shell, Option<&'s Arg>, bool, &'s Arg, bool, bool);
    let mut judged: HashMap<Key<'_>, Vec<Finding>> = HashMap::new();
    // What the redirect being read found from the folders the walk has the
    // line in (the writes of one redirect come together, those first): from
    // another folder the line may be in, the same finding is that one.
    let mut plain: (Option<&Arg>, Vec<Finding>) = (None, Vec::new());
    for write in &split.writes {
        if !write.also && plain.0 != Some(&write.target) {
            plain = (Some(&write.target), Vec::new());
        }
        let key = (
            write.shell,
            write.dir.as_deref(),
            write.hidden,
            &write.target,
            write.also,
            write.valued,
        );
        let found = if let Some(found) = judged.get(&key) {
            checker.found.extend_from_slice(found);
            found.clone()
        } else {
            let before = checker.found.len();
            checker.write(write.shell, write.scope(), &write.target, "writes to");
            if write.valued {
                // The folder is only the one a value of a `cd` leads to,
                // not one a `cd` that failed left the line in: what is
                // found there is said as it is.
                let others = checker.found.split_off(before);
                for finding in others {
                    if !plain.1.contains(&finding) && !checker.found[before..].contains(&finding) {
                        checker.found.push(finding);
                    }
                }
            } else if write.also {
                let mine = std::mem::take(&mut plain.1);
                checker.moved_off_from(&mine, before);
                plain.1 = mine;
            }
            let found = checker.found[before..].to_vec();
            judged.insert(key, found.clone());
            found
        };
        if !write.also {
            plain.1.extend_from_slice(&found);
        }
        writes.push(found);
        let at = writes.len() - 1;
        origins.mark(&checker.found, |_| Origin::Write(at));
    }
    // Inline code the guard did not read whole is `unknown`, but only where
    // nothing else was found: a line that already asks, or that the guard is
    // certain of (a delete, a write, a key), says so.
    if checker.found.is_empty() {
        let mut unread = split.unread.clone();
        let mut importing = None;
        // Code that imports is read whole only where Python looks first for
        // what it imports: the workspace's own folders.
        if unread.is_empty() {
            importing = split
                .importing
                .iter()
                .position(|code| !checker.imports_in_workspace(code));
            unread.extend(
                importing
                    .and_then(|at| split.importing.get(at))
                    .map(|code| code.finding.clone()),
            );
        }
        line.extend_from_slice(&unread);
        checker.found.extend_from_slice(&unread);
        match importing {
            Some(at) => origins.mark(&checker.found, |_| Origin::Importing(at)),
            None => origins.mark(&checker.found, Origin::Unread),
        }
    }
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

/// Where each finding of a line came from, in step with the findings, as
/// each step of [`judge`] adds them (see [`crate::located`]).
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

    /// The findings of `found` past those already marked came from the step
    /// that just ran: `origin` of each one's place in that step's list. A
    /// step only ever adds to the end of `found`.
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
    /// Note every file the line writes, for a script it then runs: what its
    /// units write (a download, a copy, `tee`, a write cmdlet), what a
    /// database client writes and what the programs it runs do, and what
    /// its redirects write.
    pub(super) fn note_writes(&mut self) {
        let split = self.split;
        for unit in &split.units {
            let by_cmdlet = writes_by_cmdlet(unit);
            let handed = || self.handed_files(unit);
            let (targets, unnamed) = written_with(unit, Some(&handed));
            // A copy of items the guard cannot name may be any file.
            self.anywhere |= unnamed;
            for target in targets {
                self.written(unit.dir.as_deref(), &target, unit.shell);
                // Written where a `cd` that may not have run may have left the
                // line, as for a redirect (see [`Split::unsure_writes`]).
                if !unit.elsewhere.is_empty() {
                    self.written_anywhere(&target, unit.shell);
                }
                // A file a write cmdlet names only when it runs (`$x` in `Set-Content
                // a.txt,$x y`, which is not told from the value of `Set-Content a.txt
                // $x`) may be any file: a script the line runs may be it.
                if by_cmdlet && matches!(target, Arg::Unknown(_) | Arg::Template { .. }) {
                    self.anywhere = true;
                }
            }
        }
        // A file a database client writes (`psql -o`, `\o`, `.output`) is
        // written as a redirect's is; one written after the client moved to a
        // folder the line does not say (`\cd`) may be any file of its name.
        let moved = Arg::Unknown("the folder a database client moves to".to_string());
        for (at, unit) in split.units.iter().enumerate() {
            for (target, moves) in self.client_writes(at, unit) {
                let dir = if moves {
                    Some(&moved)
                } else {
                    unit.dir.as_deref()
                };
                self.written(dir, &target, unit.shell);
                if moves || !unit.elsewhere.is_empty() {
                    self.written_anywhere(&target, unit.shell);
                }
            }
        }
        // A write placed from another folder the line may be in is read for a
        // later run from that folder already (see [`Unit::others`]).
        for write in split.writes.iter().filter(|write| !write.also) {
            self.written(write.dir.as_deref(), &write.target, write.shell);
        }
        for write in &split.unsure_writes {
            self.written_anywhere(&write.target, write.shell);
        }
    }

    /// Note as the line's own the files `other`, the line of a program it
    /// runs from where it started, writes.
    pub(super) fn absorb(&mut self, other: Checker<'_>) {
        self.written.extend(other.written);
        self.unplaced_write |= other.unplaced_write;
        for pattern in other.patterns {
            self.add_pattern(pattern);
        }
        self.unsure_names.extend(other.unsure_names);
        self.anywhere |= other.anywhere;
    }
}
