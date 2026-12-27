//! Where the text a database client is given comes from.
//!
//! It may come from the stages of its pipeline, from a file redirected onto
//! it, or from the functions that call it.

use super::clients::ClientLanguage;
use super::echoed_text::{
    echo_output, printf_output, together, unique, write_output_text, OutputPiece, ProducerOutput,
    MAX_PRODUCERS, NOTHING_KNOWN, READINGS, TEXT_LIMIT,
};
use super::options::read_text;
use super::reader::{Program, SqlFindings};
use super::remote_deletes::Away;
use super::{MAX_UPSTREAM, MAX_WALK};
use crate::detect::Checker;
use crate::unit::{Arg, Dir, Unit};
use crate::Shell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

pub(super) use crate::detect::pipeline_index::StageKey;

/// What the line prints to its clients, worked out once for each stage.
///
/// It is reused for every client of the stage after it. A line may hold
/// thousands of clients. Each one reading again what every program of the
/// stage before prints would cost the clients times the programs.
#[derive(Default)]
pub(crate) struct Cache {
    /// What is kept about the other machines the line runs commands on.
    pub(super) away: Rc<Away>,
    /// What each stage prints, as texts.
    pub(super) stage_outputs: HashMap<StageKey, Rc<Vec<Arg>>>,
    /// What each of those texts does, for each language it is read in.
    stage_findings: HashMap<(StageKey, ClientLanguage), Rc<Vec<SqlFindings>>>,
    /// The stages and languages whose findings a client has already given.
    ///
    /// Another client of the same language finds the same.
    pub(super) judged: HashSet<(StageKey, ClientLanguage)>,
    /// The stages that pass on what the line does not show.
    ///
    /// Such input is a file, or the output of a program the rule does not read.
    pub(super) unseen: HashSet<StageKey>,
    /// For each unit, the innermost command it runs for, once worked out.
    ///
    /// Examples are a `sh -c` and a substitution.
    outer: Option<Vec<Option<usize>>>,
    /// For each unit, whether a file is redirected onto its input, once
    /// worked out.
    files_in: Option<Vec<bool>>,
    /// How many stages deep the text being worked out was passed on.
    depth: usize,
    /// For each unit, the innermost function whose body holds it, once worked out.
    ///
    /// The function is held by its index in
    /// [`crate::unit::Split::function_bodies`]. For each function, it also holds
    /// the units that call it.
    bodies: Option<Bodies>,
    /// The `exec`s with no program that redirect the shell's input, once worked out.
    ///
    /// Every unit after them reads that input.
    execs: Option<Vec<usize>>,
    /// How many commands deep the client being read runs.
    ///
    /// Each command is a container or a remote shell.
    pub(super) behind: usize,
    /// The input given to the command that runs this line elsewhere.
    ///
    /// It is for a line run in a container or on another machine. It is what the
    /// line's units read when nothing else on that line feeds them.
    pub(super) inherited: Option<Rc<Input>>,
    /// How deep the line is in the programs database clients run.
    ///
    /// It also holds what reading them has used of the line's budget.
    pub(crate) nest: Nest,
    /// The programs a client has run from where the line started, each
    /// judged once.
    pub(super) ran: HashSet<Program>,
    /// The programs a client runs whose writes have been noted, each once.
    pub(super) gathered: HashSet<Program>,
    /// What the line shows each shell reading its input is given, worked out once.
    shown: HashMap<usize, Rc<Vec<Arg>>>,
    /// The commands the line shows that have been judged, with their folders.
    pub(super) judged_shown: HashSet<(Dir, Vec<Arg>)>,
}

/// The most programs of database clients taken as lines of their own, per line.
///
/// The programs are as their text shows them. Past this count each is
/// `unknown`. Each is split and judged in full, so this bounds the work.
const MAX_PROGRAMS: usize = 16;

/// The most text of those programs read for one line, in bytes.
const MAX_PROGRAM_TEXT: usize = crate::unit::MAX_LEN;

/// How deep programs that clients run may nest before the next is `unknown`.
///
/// A program a client runs may itself start a client that runs a program, and
/// so on.
const MAX_PROGRAM_DEPTH: usize = 4;

/// How deep the line is in programs database clients run, and its budget.
///
/// The budget is what the whole line has read of those programs. It is one
/// budget for the line, however deep.
#[derive(Debug, Default, Clone)]
pub(crate) struct Nest {
    depth: usize,
    /// How many programs have been read, and how many bytes of them.
    pub(super) used: Rc<std::cell::Cell<(usize, usize)>>,
    /// The same, for the programs read for the files they write (see
    /// [`Checker::note_client_program_writes`]).
    pub(super) gathered: Rc<std::cell::Cell<(usize, usize)>>,
    /// The same, for the commands the line shows (see [`Checker::judge_shown`]).
    shown: Rc<std::cell::Cell<(usize, usize)>>,
    /// The same, for the texts remote shells read (see [`Checker::judge_remote_input`]).
    remote: Rc<std::cell::Cell<(usize, usize)>>,
}

impl Nest {
    /// Returns one level deeper, on the same budget.
    pub(super) fn deeper(&self) -> Self {
        Self {
            depth: self.depth + 1,
            used: Rc::clone(&self.used),
            gathered: Rc::clone(&self.gathered),
            shown: Rc::clone(&self.shown),
            remote: Rc::clone(&self.remote),
        }
    }

    /// Returns this level, on the budget for the commands the line shows.
    ///
    /// So they never take what the programs database clients run are read with.
    pub(super) fn for_shown(&self) -> Self {
        Self {
            used: Rc::clone(&self.shown),
            ..self.clone()
        }
    }

    /// Returns this level, on the budget for the texts remote shells read.
    ///
    /// So they never take what the commands the line shows are read with.
    pub(super) fn for_remote(&self) -> Self {
        Self {
            used: Rc::clone(&self.remote),
            ..self.clone()
        }
    }

    /// Returns whether a program of `len` bytes may be read.
    ///
    /// When it may, its length is taken from the budget.
    pub(super) fn take(&self, len: usize) -> bool {
        self.take_from(&self.used, len)
    }

    /// Returns whether a program of `len` bytes may be read for the files it writes.
    ///
    /// When it may, its length is taken from that budget.
    pub(super) fn take_gathered(&self, len: usize) -> bool {
        self.take_from(&self.gathered, len)
    }

    fn take_from(&self, used: &std::cell::Cell<(usize, usize)>, len: usize) -> bool {
        let (count, bytes) = used.get();
        let fits = self.depth < MAX_PROGRAM_DEPTH
            && count < MAX_PROGRAMS
            && bytes.saturating_add(len) <= MAX_PROGRAM_TEXT;
        if fits {
            used.set((count + 1, bytes + len));
        }
        fits
    }
}

/// Returns the stage whose output is the input of `unit`.
pub(crate) fn feeding(unit: &Unit) -> Option<StageKey> {
    let stage = unit.stage.filter(|stage| stage.index > 0)?;
    Some((stage.pipeline, stage.index - 1))
}

/// The function whose body holds each unit, and the calls of each function
/// (see [`Cache::bodies`]).
pub(super) type Bodies = (Vec<Option<usize>>, Vec<Vec<usize>>);

/// What a stage prints, and what each of its texts does.
pub(super) type StageReading = (Rc<Vec<Arg>>, Rc<Vec<SqlFindings>>);

/// The input a command is given.
///
/// It holds the texts the line shows. It also records whether the command is
/// given what the line does not show.
#[derive(Default)]
pub(super) struct Input {
    /// The texts the line shows the command is given.
    pub(super) texts: Vec<Arg>,
    /// Whether the command is also given what the line does not show.
    pub(super) unseen: bool,
}

/// Where the input of a unit comes from.
#[derive(Default)]
pub(super) struct Upstream {
    /// The stages whose output it reads.
    pub(super) stages: Vec<StageKey>,
    /// The text fed to a command it runs for (`sh -c psql <<EOF`).
    pub(super) texts: Vec<Arg>,
    /// Whether the command is given input the line does not show.
    ///
    /// Such input is a file redirected onto it, or onto a command it runs for.
    /// It is also input from a walk outward that went further than it is read.
    pub(super) unseen: bool,
}

/// Returns whether `target` is the null device, which holds nothing.
///
/// `target` is the file of a redirect or an option given in `shell`. The name
/// `nul` is the null device on Windows only. On POSIX it is a file like any
/// other.
fn null_device(target: &Arg, shell: Shell) -> bool {
    match target {
        Arg::Null => true,
        Arg::Known(text) => {
            text == "/dev/null" || (shell != Shell::Posix && text.eq_ignore_ascii_case("nul"))
        }
        _ => false,
    }
}

/// Returns whether a file a client runs statements from in `shell` is a real file.
///
/// It is not when it is the client's own input (`-f -`), which is read as its
/// input. It is not either when it is the null device.
pub(super) fn runs_file(file: &Arg, shell: Shell) -> bool {
    !(null_device(file, shell) || is_stdin(file))
}

/// Returns whether `arg` names the standard input.
pub(super) fn is_stdin(arg: &Arg) -> bool {
    matches!(
        arg.known(),
        Some("-" | "/dev/stdin" | "/dev/fd/0" | "/proc/self/fd/0")
    )
}

/// What a program of a stage does with the text the client after it gets.
enum Producer {
    /// It prints a text of its own: `echo`, `printf`, `Write-Output`.
    Says,
    /// It passes on what it is given (`cat`, `tee`, `Out-String`).
    ///
    /// `changes` is set when it leaves some of it out or changes it (`grep`,
    /// `sed`), so that the client gets a text the line does not show. The flag
    /// `files` is set when it also passes on files.
    Passes { changes: bool, files: bool },
    /// It prints nothing: `true`, `test`, `sleep`.
    Silent,
    /// It prints what the line does not show.
    ///
    /// It prints files, a download, or anything the rule does not read.
    Unseen,
}

/// Returns what the program `unit` of a stage does with the text after it.
fn stage_kind(unit: &Unit) -> Producer {
    let Some(key) = unit.key() else {
        return Producer::Unseen;
    };
    let posix = unit.shell == Shell::Posix;
    let powershell = unit.shell == Shell::PowerShell;
    match key.as_str() {
        "cat" if posix => {
            let CatReads { input, files } = cat_reads(unit);
            if input {
                Producer::Passes {
                    changes: false,
                    files,
                }
            } else if files {
                Producer::Unseen
            } else {
                Producer::Silent
            }
        }
        "tee" if posix => Producer::Passes {
            changes: false,
            files: false,
        },
        "grep" | "egrep" | "fgrep" | "sed" | "gsed" if posix => Producer::Passes {
            changes: true,
            files: false,
        },
        "echo" if posix => Producer::Says,
        "printf" => Producer::Says,
        "out-string" | "tee-object" if powershell => Producer::Passes {
            changes: false,
            files: false,
        },
        "foreach-object" if powershell && hands_on_item(unit) => Producer::Passes {
            changes: false,
            files: false,
        },
        "echo" | "write-output" if powershell && unit.args.is_empty() => Producer::Passes {
            changes: false,
            files: false,
        },
        "echo" | "write-output" => Producer::Says,
        "true" | "false" | ":" | "[" | "test" | "sleep" | "wait" if posix => Producer::Silent,
        _ => Producer::Unseen,
    }
}

/// Returns whether a `ForEach-Object` passes on each item as it is.
///
/// It does when its one argument is the block `{ $_ }`.
fn hands_on_item(unit: &Unit) -> bool {
    let [block] = unit.args.as_slice() else {
        return false;
    };
    block
        .text()
        .strip_prefix('{')
        .and_then(|rest| rest.strip_suffix('}'))
        .is_some_and(|body| body.trim() == "$_")
}

/// What a POSIX `cat` reads, for [`cat_reads`].
struct CatReads {
    /// Whether it reads its input.
    input: bool,
    /// Whether it reads a file.
    files: bool,
}

/// Returns what a POSIX `cat` reads.
///
/// It reads its input when it has no file operand, or has `-` or `/dev/stdin`
/// among its operands. Its options do not change that, and none of them takes a
/// value. A dynamic operand may be either.
fn cat_reads(unit: &Unit) -> CatReads {
    let mut options = true;
    let mut input = false;
    let mut operands = false;
    let mut files = false;
    for arg in &unit.args {
        let Some(text) = arg.known() else {
            return CatReads {
                input: true,
                files: true,
            };
        };
        if options && text == "--" {
            options = false;
        } else if is_stdin(arg) {
            input = true;
        } else if !(options && text.starts_with('-')) {
            operands = true;
            files |= !null_device(arg, unit.shell);
        }
    }
    CatReads {
        input: input || !operands,
        files,
    }
}

/// Returns the text `unit` prints, as one program of its stage.
///
/// It is read as far as `left` of the stage's text allows.
fn producer_output(unit: &Unit, left: usize) -> ProducerOutput {
    match unit.key().as_deref() {
        Some("echo") if unit.shell == Shell::Posix => echo_output(unit),
        Some("printf") => printf_output(unit, left),
        _ => write_output_text(unit),
    }
}

/// Returns what an `echo` or `printf` prints, when every shell agrees.
pub(in crate::detect) fn printed_text(unit: &Unit) -> Option<String> {
    if !matches!(unit.key().as_deref(), Some("echo" | "printf")) {
        return None;
    }
    let printed = producer_output(unit, TEXT_LIMIT);
    match unique(printed.texts.iter()).as_slice() {
        [text] if !printed.over && !printed.runs => text.known().map(str::to_string),
        _ => None,
    }
}

/// Returns the texts the programs of a stage print, each alone and all together.
///
/// What they print one after the other can be a statement that none prints alone,
/// in each reading the same way.
fn output_texts(printed: &[ProducerOutput]) -> Vec<Arg> {
    let mut found = Vec::new();
    for each in printed {
        found.extend(unique(each.texts.iter()).into_iter().cloned());
    }
    if printed.len() > 1 {
        let whole: Vec<Arg> = (0..READINGS)
            .map(|reading| {
                together(printed.iter().filter_map(|each| {
                    each.texts.get(reading).map(|text| OutputPiece {
                        text,
                        newline: each.newline,
                    })
                }))
            })
            .collect();
        found.extend(unique(whole.iter()).into_iter().cloned());
    }
    found
}

impl Checker<'_> {
    /// Returns the text a stage prints to the stage after it.
    ///
    /// It is what the `echo`, `printf` and `Write-Output` of every program of
    /// the stage print (`{ echo 'BEGIN;'; echo 'DELETE FROM t;'; } | psql`). It
    /// is also what a `cat`, `tee` or `Out-String` passes on. The stage may also
    /// pass on what the line does not show: a file, or the output of a program
    /// the rule does not read.
    fn read_stage_output(&mut self, key: StageKey) -> Input {
        let producers = self.pipeline_index.units_at(key).to_vec();
        // A group too large to read is not read.
        if producers.len() > MAX_PRODUCERS {
            return Input {
                texts: vec![NOTHING_KNOWN],
                unseen: false,
            };
        }
        let mut found = Vec::new();
        let mut printed = Vec::new();
        let mut unseen = false;
        // The programs that pass on what they are given.
        let mut passes = 0usize;
        // What the stage may still print; once it has printed more the rest is
        // not decoded.
        let mut left = TEXT_LIMIT;
        let mut over = false;
        for producer in producers {
            let Some(unit) = self.split.unit(producer) else {
                continue;
            };
            match stage_kind(unit) {
                Producer::Says => {}
                Producer::Silent => continue,
                Producer::Unseen => {
                    unseen = true;
                    continue;
                }
                Producer::Passes { changes, files } => {
                    passes += 1;
                    unseen |= changes || files;
                    let passed = self.input_passed_through(producer);
                    found.extend(passed.texts);
                    unseen |= passed.unseen;
                    continue;
                }
            }
            if over {
                continue;
            }
            let each = producer_output(unit, left);
            let size: usize = unique(each.texts.iter())
                .iter()
                .map(|text| text.text().len())
                .sum();
            if each.over || size > left {
                over = true;
                continue;
            }
            left -= size;
            printed.push(each);
        }
        // What one program passes on and another prints, one after the other, is
        // a text that is not taken as one.
        if passes > 0 && passes + printed.len() > 1 {
            unseen = true;
        }
        if over || printed.iter().any(|each| each.runs) {
            found.push(NOTHING_KNOWN);
        }
        if !over {
            found.extend(output_texts(&printed));
        }
        Input {
            texts: found,
            unseen,
        }
    }

    /// Returns what a program that passes on its input (`cat`, `tee`) is given.
    ///
    /// It is the text fed to it, and what the stage before it prints. That may be
    /// more than the line shows.
    pub(super) fn input_passed_through(&mut self, producer: usize) -> Input {
        let mut texts: Vec<Arg> = self.split.text_fed_to(producer).cloned().collect();
        let up = self.input_source(producer);
        texts.extend(up.texts);
        let mut unseen = up.unseen;
        for key in up.stages {
            if self.database_cache.depth >= MAX_UPSTREAM {
                unseen = true;
            } else {
                self.database_cache.depth += 1;
                let printed = self.stage_output(key);
                self.database_cache.depth -= 1;
                unseen |= self.database_cache.unseen.contains(&key);
                texts.extend(printed.iter().cloned());
            }
        }
        Input { texts, unseen }
    }

    /// Returns what the stage `key` prints, worked out once.
    pub(crate) fn stage_output(&mut self, key: StageKey) -> Rc<Vec<Arg>> {
        if let Some(printed) = self.database_cache.stage_outputs.get(&key) {
            return Rc::clone(printed);
        }
        let Input { texts, unseen } = self.read_stage_output(key);
        let printed = Rc::new(texts);
        self.database_cache
            .stage_outputs
            .insert(key, Rc::clone(&printed));
        if unseen {
            self.database_cache.unseen.insert(key);
        }
        printed
    }

    /// Returns the texts the line shows the unit at `at` reads from its input.
    ///
    /// They are the text of its here-documents and here-strings, and what the
    /// stages before it print. They are worked out once, for as many units as a
    /// line has programs read. It is `None` for a unit past that count.
    pub(in crate::detect) fn shown_input(&mut self, at: usize) -> Option<Rc<Vec<Arg>>> {
        if let Some(texts) = self.database_cache.shown.get(&at) {
            return Some(Rc::clone(texts));
        }
        if self.database_cache.shown.len() >= MAX_PROGRAMS {
            return None;
        }
        let mut texts = Vec::new();
        let up = self.add_statements_fed_to(at, &mut texts);
        for key in up.stages {
            texts.extend(self.stage_output(key).iter().cloned());
        }
        let texts = Rc::new(texts);
        self.database_cache.shown.insert(at, Rc::clone(&texts));
        Some(texts)
    }

    /// Returns whether the stage `key` passes on what the line does not show.
    pub(super) fn stage_prints_unseen_text(&mut self, key: StageKey) -> bool {
        self.stage_output(key);
        self.database_cache.unseen.contains(&key)
    }

    /// Returns the innermost command the unit at `at` runs for.
    ///
    /// Examples are the `sh` of `sh -c psql` and the command of a substitution.
    /// The unit is handed that command's input.
    fn enclosing_command(&mut self, at: usize) -> Option<usize> {
        let split = self.split;
        let outer = self.database_cache.outer.get_or_insert_with(|| {
            let mut outer: Vec<Option<(usize, usize)>> = vec![None; split.units().len()];
            for nested in split.nested_runs() {
                let size = nested.inside.len();
                for inside in nested.inside.clone() {
                    if let Some(slot) = outer.get_mut(inside) {
                        if slot.is_none_or(|(_, known)| size < known) {
                            *slot = Some((nested.command.start, size));
                        }
                    }
                }
            }
            outer
                .into_iter()
                .map(|slot| slot.map(|(command, _)| command))
                .collect()
        });
        outer.get(at).copied().flatten()
    }

    /// Returns whether a file is redirected onto the input of the unit at `at`.
    fn is_fed_a_file(&mut self, at: usize) -> bool {
        let split = self.split;
        let fed = self.database_cache.files_in.get_or_insert_with(|| {
            let mut fed = vec![false; split.units().len()];
            for redirect in split.redirects() {
                let shell = split
                    .unit(redirect.units.start)
                    .map_or(Shell::Posix, |unit| unit.shell);
                if redirect.input && !redirect.text && !null_device(&redirect.target, shell) {
                    for unit in redirect.units.clone() {
                        if let Some(slot) = fed.get_mut(unit) {
                            *slot = true;
                        }
                    }
                }
            }
            fed
        });
        fed.get(at).copied().unwrap_or_default()
    }

    /// Returns the units that call the innermost function whose body holds the unit at `at`.
    ///
    /// A call hands the body its input.
    fn callers_of_enclosing_body(&mut self, at: usize) -> Vec<usize> {
        let split = self.split;
        let (inside, calls) = self.database_cache.bodies.get_or_insert_with(|| {
            let mut inside: Vec<Option<(usize, usize)>> = vec![None; split.units().len()];
            let mut names: HashMap<String, usize> = HashMap::new();
            for (index, (name, body)) in split.function_bodies().iter().enumerate() {
                names.insert(crate::unit::key(name, Shell::Posix), index);
                for unit in body.clone() {
                    if let Some(slot) = inside.get_mut(unit) {
                        if slot.is_none_or(|(_, size)| body.len() < size) {
                            *slot = Some((index, body.len()));
                        }
                    }
                }
            }
            let mut calls = vec![Vec::new(); split.function_bodies().len()];
            for (at, unit) in split.units().iter().enumerate() {
                let called = unit
                    .key()
                    .filter(|_| unit.shell == Shell::Posix)
                    .and_then(|key| names.get(&key));
                if let Some(calls) = called.and_then(|&index| calls.get_mut(index)) {
                    calls.push(at);
                }
            }
            let inside = inside
                .into_iter()
                .map(|slot| slot.map(|(index, _)| index))
                .collect();
            (inside, calls)
        });
        inside
            .get(at)
            .copied()
            .flatten()
            .and_then(|index| calls.get(index))
            .cloned()
            .unwrap_or_default()
    }

    /// Returns the `exec`s with no program that redirect the shell's own input.
    ///
    /// Examples are `exec < f` and `exec <<EOF`. A unit that runs after one
    /// reads that input.
    fn input_redirecting_execs(&mut self) -> &[usize] {
        let split = self.split;
        self.database_cache.execs.get_or_insert_with(|| {
            let mut fed: HashSet<usize> = HashSet::new();
            for redirect in split.redirects().iter().filter(|redirect| redirect.input) {
                fed.extend(redirect.units.clone());
            }
            split
                .units()
                .iter()
                .enumerate()
                .filter(|(at, unit)| {
                    unit.form.bare_exec
                        && (fed.contains(at) || split.text_fed_to(*at).next().is_some())
                })
                .map(|(at, _)| at)
                .collect()
        })
    }

    /// Adds the line's input to what the unit at `at` reads.
    ///
    /// It is what an `exec` before it redirected, or what the command that runs
    /// this line in a container or on another machine is given.
    fn add_line_input(&mut self, at: usize, up: &mut Upstream) {
        let execs: Vec<usize> = self
            .input_redirecting_execs()
            .iter()
            .copied()
            .take_while(|exec| *exec < at)
            .collect();
        for exec in execs {
            up.unseen |= self.is_fed_a_file(exec);
            up.texts.extend(self.split.text_fed_to(exec).cloned());
        }
        if let Some(inherited) = &self.database_cache.inherited {
            up.texts.extend(inherited.texts.iter().cloned());
            up.unseen |= inherited.unseen;
        }
    }

    /// Returns where the input of the unit at `at` comes from.
    ///
    /// It is one of these, in order:
    /// - the stage before it;
    /// - for the first stage of a pipeline, the stage the pipeline runs in;
    /// - the input of the command it runs for (`echo … | sh -c psql`);
    /// - the input of each call of the function it runs in (`echo … | f`);
    /// - the line's own input.
    ///
    /// A file redirected onto it, or onto a command it runs for, is not shown
    /// by the line.
    pub(super) fn input_source(&mut self, at: usize) -> Upstream {
        let mut up = Upstream::default();
        let mut todo = vec![at];
        let mut seen = HashSet::from([at]);
        let mut steps = 0;
        while let Some(mut current) = todo.pop() {
            loop {
                steps += 1;
                if steps > MAX_WALK {
                    up.unseen = true;
                    return up;
                }
                if self.is_fed_a_file(current) {
                    up.unseen = true;
                }
                if current != at {
                    up.texts.extend(self.split.text_fed_to(current).cloned());
                }
                let mut stage = self.split.unit(current).and_then(|unit| unit.stage);
                let mut hops = 0;
                let mut before = None;
                while let Some(here) = stage {
                    if here.index > 0 {
                        before = Some((here.pipeline, here.index - 1));
                        break;
                    }
                    hops += 1;
                    if hops > MAX_UPSTREAM {
                        up.unseen = true;
                        return up;
                    }
                    stage = self.split.pipeline_parent(here.pipeline);
                }
                if let Some(key) = before {
                    if !up.stages.contains(&key) {
                        up.stages.push(key);
                    }
                    break;
                }
                if let Some(command) = self
                    .enclosing_command(current)
                    .filter(|command| *command != current)
                {
                    current = command;
                    continue;
                }
                let callers = self.callers_of_enclosing_body(current);
                if callers.is_empty() {
                    self.add_line_input(current, &mut up);
                }
                for caller in callers {
                    if seen.insert(caller) {
                        todo.push(caller);
                    }
                }
                break;
            }
        }
        up
    }

    /// Returns what each text the stage `key` prints does when read in `language`.
    ///
    /// It is worked out once.
    pub(super) fn stage_output_findings(
        &mut self,
        key: StageKey,
        language: ClientLanguage,
    ) -> Rc<Vec<SqlFindings>> {
        if let Some(readings) = self.database_cache.stage_findings.get(&(key, language)) {
            return Rc::clone(readings);
        }
        let readings: Vec<SqlFindings> = self
            .stage_output(key)
            .iter()
            .map(|text| read_text(language, text))
            .collect();
        let readings = Rc::new(readings);
        self.database_cache
            .stage_findings
            .insert((key, language), Rc::clone(&readings));
        readings
    }
}
