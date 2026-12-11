//! The rules: each reads a unit's program, flags, operands and redirects,
//! and judges every path by where it resolves.

use crate::located::{Ident, Owned};
use crate::path::{self, Access, Place, Resolver};
use crate::said::Said;
use crate::startup;
use milo_guards_core::spelling::glob;

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::unit::{Arg, Flagged, Importing, Reads, Scope, Split, Unit};
use crate::{Finding, Rule, Shell};
use milo_guards_core::Flavour;

mod archives;

pub(crate) use archives::commands as archive_commands;
use downloads::{certutil_trusts, certutil_writes, downloads_to, remote_name, separators};
pub(crate) use editors::{reads_input as editor_reads_input, EDITORS};
use judge::nested;
pub(crate) use judge::{findings, Judged};
use listings::{hidden_matches, listed, lists_hidden, passes_on, Pattern};
pub(crate) use loads::{rubyopt_loads, Load};
use runs::script_operand;
pub(crate) use transfers::{aria2c_hooks, curl_long_names};
use transfers::{expanded, formats_from_files, logged_to};
pub(crate) use writes::written_by;
use writes::{
    dd_outputs, or_here, sources_and_destination, CONTENTS, COPY_VALUED, MAX_LANDING_BYTES,
};

mod code;
mod compressors;
mod data;
mod downloads;
mod editors;
mod elsewhere;
mod files;
mod judge;
mod listings;
mod loads;
mod patches;
mod processes;
mod regex;
mod removes;
mod resources;
mod runs;
mod saves;
mod secrets;
mod send;
mod settings;
mod system;
mod transfers;
mod writes;

/// Programs that run what they wrap as root or administrator.
const ELEVATORS: [&str; 12] = [
    "sudo",
    "sudoedit",
    "doas",
    "su",
    "pkexec",
    "gsudo",
    "runas",
    "run0",
    "systemd-run",
    "psexec",
    "psexec64",
    "paexec",
];

/// Whether a POSIX `sh` may be interactive, the only one that runs the file
/// `ENV` names: given `-i`, or given no `-c`, no script and no input of a
/// file or text (`sh`, `sh -s`), when it reads commands from a terminal.
fn interactive(unit: &Unit) -> bool {
    let mut command = false;
    let mut operand = false;
    let mut args = unit.args.iter();
    while let Some(arg) = args.next() {
        let Some(text) = arg.known() else {
            operand = true;
            break;
        };
        if text == "--" || text == "-" {
            operand |= args.next().is_some();
            break;
        }
        let Some(letters) = text.strip_prefix(['-', '+']) else {
            operand = true;
            break;
        };
        if text.starts_with('-') && letters.contains('i') {
            return true;
        }
        command |= text.starts_with('-') && letters.contains('c');
        // `-o posix` takes the next word.
        if letters.contains('o') {
            args.next();
        }
    }
    !command && !operand && unit.stdin.is_none()
}

/// Builtins that start no program: they print, test, move or set a variable,
/// so a `BASH_ENV` file is not run for them (one set in front of a special
/// builtin stays set for the rest of the line: see `startup::SPECIAL`).
pub(crate) const STARTS_NOTHING: [&str; 21] = [
    "echo", "printf", "true", "false", ":", "cd", "export", "unset", "set", "pwd", "test", "[",
    "read", "declare", "typeset", "local", "readonly", "shift", "exit", "return", "wait",
];

/// Programs that start no shell, whatever they are given: they read, list,
/// compare, copy or remove files and print what they find, so a `BASH_ENV`
/// or `ENV` file is not run for them either. Only these, named by a bare
/// name in a POSIX shell, and started directly or through a wrapper of
/// [`EXEC_WRAPPERS`] (not `env`, which may set `PATH`): a path names another
/// program, which may be a script.
/// Not here: a program that runs another one it is given (`sort
/// --compress-program`, `rg --pre`, `split --filter`, `find`, `xargs`),
/// one that runs code it is pointed at or that a project holds (`make`,
/// `cargo`, `git` and its hooks), a pager or editor (`less`), and a
/// program some systems ship as a script (`egrep`, `zcat`, `ldd`,
/// `which`).
const STARTS_NO_SHELL: [&str; 44] = [
    "ls",
    "cat",
    "head",
    "tail",
    "wc",
    "cut",
    "paste",
    "tr",
    "uniq",
    "nl",
    "rev",
    "tac",
    "comm",
    "cmp",
    "diff",
    "grep",
    "mkdir",
    "rmdir",
    "touch",
    "cp",
    "mv",
    "rm",
    "ln",
    "chmod",
    "stat",
    "du",
    "df",
    "basename",
    "dirname",
    "realpath",
    "readlink",
    "date",
    "whoami",
    "id",
    "uname",
    "sleep",
    "tee",
    "seq",
    "md5sum",
    "sha1sum",
    "sha256sum",
    "od",
    "jq",
    "mktemp",
];

/// Wrappers that start the program they wrap directly, never through a
/// shell, whatever their options.
const EXEC_WRAPPERS: [&str; 7] = [
    "command", "exec", "nohup", "nice", "timeout", "time", "stdbuf",
];

/// The extensions Windows runs a program by when its name has none.
const WINDOWS_EXTENSIONS: [&str; 4] = [".bat", ".cmd", ".com", ".exe"];

/// Programs that download, whose output piped into a shell is a downloaded
/// script.
pub(crate) const DOWNLOADERS: [&str; 10] = [
    "curl",
    "wget",
    "fetch",
    "http",
    "https",
    "xh",
    "aria2c",
    "invoke-webrequest",
    "invoke-restmethod",
    "start-bitstransfer",
];

/// Whether setting the variable `name` leaves a program that starts no shell
/// as it is: `BASH_ENV` and `ENV`, which only a shell reads, and a variable
/// that sets a language or a display ([`crate::effect::harmless`]). Any
/// other may change which program a bare name runs (`PATH`) or load code
/// into the one it runs (`LD_PRELOAD`, `LD_LIBRARY_PATH`,
/// `DYLD_INSERT_LIBRARIES`), which may start a bash.
fn leaves_programs(name: &str) -> bool {
    ["BASH_ENV", startup::SH_ENV]
        .iter()
        .any(|known| known.eq_ignore_ascii_case(name))
        || crate::effect::harmless(name)
}

/// Whether `unit` may change which program a bare name runs, or what that
/// program loads: `hash`, and a declaration with a word that may set a
/// variable [`leaves_programs`] does not take: one whose name is not plain
/// as the word reads (`export "$v=./bin"`), or another variable (`command
/// export PATH=./bin`). A plain name alone (`export PATH`) sets nothing.
fn respells(unit: &Unit) -> bool {
    let plain = |name: &str| {
        name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    };
    match unit.key().as_deref() {
        Some("hash") => true,
        Some("export" | "declare" | "typeset" | "local" | "readonly") => {
            unit.args.iter().any(|arg| {
                let text = arg.text();
                if text.starts_with(['-', '+']) {
                    return false;
                }
                match text.split_once('=') {
                    Some((name, _)) => {
                        let name = name.strip_suffix('+').unwrap_or(name);
                        !plain(name) || !leaves_programs(name)
                    }
                    None => !plain(text),
                }
            })
        }
        _ => false,
    }
}

/// Whether `unit` runs a program that starts no shell ([`STARTS_NO_SHELL`]):
/// in a POSIX shell, named by a bare name, directly or through wrappers that
/// start it directly ([`EXEC_WRAPPERS`]). The line must not change which
/// program the name runs (see [`Checker::respelled`]).
fn starts_no_shell(unit: &Unit) -> bool {
    unit.shell == Shell::Posix
        && unit
            .wrappers
            .iter()
            .all(|wrapper| EXEC_WRAPPERS.contains(&wrapper.as_str()))
        && unit
            .program
            .known()
            .is_some_and(|program| STARTS_NO_SHELL.contains(&program))
}

/// What the reason of a finding judged from another folder a `cd` before it
/// may have left the line in ends with (see [`Unit::others`]).
const MOVED_OFF: &str = " if a cd before it failed or did not run";

/// The most distinct patterns the line is read for: each script the line
/// runs is matched against every one of them (and PowerShell tries a name
/// with each of the executable extensions), so the work of a line grows with
/// the patterns it writes by and the scripts it runs. Past this many, the
/// line is read as writing any file.
const MAX_PATTERNS: usize = 8;

/// The longest file name part of a pattern the line is read for: matching
/// costs the length of the pattern times the length of the name. A longer one
/// is read as writing any file.
const MAX_PATTERN_LEN: usize = 64;

/// The longest name of a script that is matched against the patterns, for
/// the same reason. No file has a longer one, but the guard does not rely on
/// that: a run of one is read as of a file the pattern may match.
const MAX_NAME_LEN: usize = 255;

/// A pattern the line writes by (`Set-Content *.ps1 x`): every file it
/// matches is written.
#[derive(Clone, PartialEq)]
struct WrittenPattern {
    /// The key of the folder it is in; `None` when that cannot be placed.
    folder: Option<String>,
    /// The file name part, which holds the wildcard.
    name: String,
    /// The shell that wrote it, which says how it is read.
    shell: Shell,
}

/// `path` as the folder it is in (the working folder, `.`, when it has no
/// separator) and its file name.
fn split_name(path: &str, shell: Shell) -> (String, &str) {
    match path.rsplit_once(separators(shell)) {
        Some(("", name)) => ("/".to_string(), name),
        Some((folder, name)) => (folder.to_string(), name),
        None => (".".to_string(), path),
    }
}

/// What an option list loads, or `None` for one the guard cannot read, shared
/// by the commands that see it ([`Checker::option_loads`]).
type Loads = Rc<Option<Vec<(Load, String)>>>;

/// How many values of the options of Ruby's tools a line keeps what they
/// load for ([`Checker::option_loads`]): more than a line notes at once.
const MOST_OPTION_VALUES: usize = 32;

struct Checker<'a> {
    split: &'a Split,
    resolver: &'a Resolver,
    found: Vec<Finding>,
    /// Every file the line writes, by [`Resolver::file_key`]: redirects,
    /// downloads, copies, `tee`, `dd`.
    written: HashSet<String>,
    /// Whether the line writes a file it cannot place (a target known only
    /// when it runs, or after a `cd` to such a place): it has no key, but
    /// may be a script the line runs.
    unplaced_write: bool,
    /// The file name part of each pattern the line writes by (`*.ps1`), with
    /// the shell that wrote it: every file it matches is written.
    patterns: Vec<WrittenPattern>,
    /// The file name of each file the line writes where it may be in more
    /// than one folder (see [`Split::unsure_writes`]), in lower case: when a
    /// `cd` before it did not run, the file is in a folder the walk may no
    /// longer have, so a script of that name, in any folder, may be it.
    unsure_names: HashSet<String>,
    /// Whether the line writes a file that is any file: a name a write
    /// cmdlet takes only when it runs, or more patterns, or longer ones,
    /// than are read ([`MAX_PATTERNS`]). Any script the line runs may be it.
    anywhere: bool,
    /// Whether a unit of the line runs a template task of rails or rake
    /// (`rails app:template`): the `LOCATION` of the environment of any
    /// command that may run it (a function's call, an action that runs
    /// later) is the template.
    templates: std::cell::Cell<Option<bool>>,
    /// What the options a line sets for rspec, rubocop and rake's test task
    /// load, read once for each value (by the variable's loader and its
    /// text), not for each command that sees it: a pattern in them is
    /// expanded, and each of its paths judged, so a line of many commands
    /// after one value would read it again at every one. At most
    /// [`MOST_OPTION_VALUES`] are kept.
    option_loads: HashMap<(&'static str, String), Loads>,
    /// For each pipeline, the first stage that downloads.
    downloaders: HashMap<usize, usize>,
    /// The first unit at each pipeline stage, by its index in the split.
    producers: HashMap<(usize, usize), usize>,
    /// Every unit at each pipeline stage, by its index in the split: a stage
    /// can be a group of several.
    stages: HashMap<(usize, usize), Vec<usize>>,
    /// For each pipeline stage after the first, the index of the stage whose
    /// output it is handed (see [`Checker::source_stage`]), worked out once
    /// for the line.
    sources: HashMap<(usize, usize), usize>,
    /// Whether the unit a copy reads its sources of follows the links it
    /// meets, worked out once for all its sources: a source is read with a
    /// scan of every word of the unit, so many sources would be read in
    /// quadratic time.
    follows: std::cell::Cell<Option<bool>>,
    /// Whether the line lists keys in Redis, once worked out: every
    /// `redis-cli del` that is given keys asks, and the answer is the line's.
    scans_keys: Option<bool>,
    /// What the line says to its database clients, read once for each stage.
    data: data::Cache,
    /// The number of stages of each pipeline.
    lengths: HashMap<usize, usize>,
    /// The redirects on each descriptor number, by index in
    /// [`Split::openings`], the last of those on one range of units and one
    /// width of what they are written on: worked
    /// out once for the line, when a script is first read from a descriptor,
    /// so each is a lookup, not a scan of every redirect.
    descriptors: Option<HashMap<u64, Vec<usize>>>,
    /// The `Get-Process` that starts a pipeline, read when a `Stop-Process`
    /// first asks for it.
    pipelines: HashMap<usize, Option<Rc<processes::Pipeline>>>,
    /// Where secrets are read and where they go, for the rule that finds
    /// them sent away.
    flow: send::Flow,
    /// Whether the line may change which program a bare name runs, or what
    /// that program loads: it sets a variable other than those
    /// [`leaves_programs`] takes (`PATH`, zsh's `path`, `LD_PRELOAD`), by a
    /// prefix assignment, a declaration or a plain assignment, declares a
    /// name it does not show, or runs `hash`, which ties a name to a file
    /// (see [`respells`]).
    respelled: bool,
    /// The findings a unit's step says of the whole line (what its flow of
    /// secrets comes to), for their ranges: no unit of it.
    whole: Vec<Finding>,
    /// When the line is read for its ranges: where in memory each unit's
    /// arguments and program, and each redirect's file, are (see
    /// [`Owners`]), the unit being judged, and what each finding's rule
    /// judged (see [`Checker::add`]).
    owners: Owners,
    current: Option<Current>,
    idents: Option<HashMap<Finding, Option<Ident>>>,
    /// The arguments rules are judging by what they expand to (`{a,b}`, a
    /// pattern, a variable's values), innermost last, each with what it is
    /// (see [`Checker::judging`]).
    standing: Vec<(Option<Owned>, String)>,
}

/// The unit [`Checker::unit`] is judging, which may be a copy of the one at
/// `at` run from another folder: where its arguments and its program are
/// in memory.
#[derive(Clone, Copy)]
struct Current {
    args: usize,
    len: usize,
    program: usize,
    at: usize,
}

/// What an argument handed to a rule is, by where it is in memory: each
/// unit's arguments, each unit's program and each redirect's file of the
/// split, sorted by where they start. A rule hands on the argument it
/// judged by reference, so its address is that argument's, and no other
/// argument has it: no two equal words are told apart by what they read
/// as, but by which one the rule was handed.
#[derive(Default)]
struct Owners {
    /// Where each starts and ends, and what it is.
    spans: Vec<(usize, usize, Owner)>,
}

#[derive(Clone, Copy)]
enum Owner {
    Args(usize),
    Program(usize),
    Write(usize),
    Read(usize),
    Redirect(usize),
}

/// The size of an [`Arg`], which places one in a unit's arguments.
const ARG: usize = size_of::<Arg>();

/// Where `arg` is in memory.
pub(super) fn address(arg: &Arg) -> usize {
    std::ptr::from_ref(arg) as usize
}

impl Owners {
    fn of(split: &Split) -> Self {
        let mut spans = Vec::new();
        for (at, unit) in split.units.iter().enumerate() {
            if let (Some(first), false) = (unit.args.first(), unit.args.is_empty()) {
                let start = address(first);
                spans.push((start, start + unit.args.len() * ARG, Owner::Args(at)));
            }
            let program = address(&unit.program);
            spans.push((program, program + ARG, Owner::Program(at)));
        }
        for (at, write) in split.writes.iter().enumerate() {
            let target = address(&write.target);
            spans.push((target, target + ARG, Owner::Write(at)));
        }
        for (at, read) in split.reads.iter().enumerate() {
            let target = address(&read.target);
            spans.push((target, target + ARG, Owner::Read(at)));
        }
        for (at, redirect) in split.redirects.iter().enumerate() {
            let target = address(&redirect.target);
            spans.push((target, target + ARG, Owner::Redirect(at)));
        }
        spans.sort_by_key(|(start, _, _)| *start);
        Self { spans }
    }

    /// What the argument at `address` is, when it is one of the split's.
    fn ident(&self, address: usize) -> Option<Owned> {
        let at = self
            .spans
            .partition_point(|(start, _, _)| *start <= address);
        let (start, end, owner) = *self.spans.get(at.checked_sub(1)?)?;
        if address >= end || !(address - start).is_multiple_of(ARG) {
            return None;
        }
        Some(match owner {
            Owner::Args(unit) => Owned::Arg {
                unit,
                at: (address - start) / ARG,
            },
            Owner::Program(unit) => Owned::Program(unit),
            Owner::Write(at) => Owned::Write(at),
            Owner::Read(at) => Owned::Read(at),
            Owner::Redirect(at) => Owned::Redirect(at),
        })
    }
}

impl Current {
    fn ident(self, address: usize) -> Option<Owned> {
        if address == self.program {
            return Some(Owned::Program(self.at));
        }
        let offset = address.checked_sub(self.args)?;
        (offset < self.len * ARG && offset.is_multiple_of(ARG)).then_some(Owned::Arg {
            unit: self.at,
            at: offset / ARG,
        })
    }
}

impl<'a> Checker<'a> {
    /// A checker of `split` that has found nothing yet, with the stages of
    /// its pipelines indexed once, so each unit's pipeline questions are
    /// lookups, not scans of every unit.
    fn new(split: &'a Split, resolver: &'a Resolver) -> Self {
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
            respelled: split.declares_unread
                || split.reassigned_any(|name| !leaves_programs(name))
                || split.units.iter().any(respells),
            whole: Vec::new(),
            owners: Owners::default(),
            current: None,
            idents: None,
            standing: Vec::new(),
        };
        if split.placing.is_some() {
            checker.owners = Owners::of(split);
            checker.idents = Some(HashMap::new());
        }
        for (at, unit) in split.units.iter().enumerate() {
            let Some(stage) = unit.stage else {
                continue;
            };
            if unit
                .key()
                .is_some_and(|key| DOWNLOADERS.contains(&key.as_str()))
            {
                checker
                    .downloaders
                    .entry(stage.pipeline)
                    .and_modify(|first| *first = (*first).min(stage.index))
                    .or_insert(stage.index);
            }
            checker
                .producers
                .entry((stage.pipeline, stage.index))
                .or_insert(at);
            checker
                .stages
                .entry((stage.pipeline, stage.index))
                .or_default()
                .push(at);
            let length = checker.lengths.entry(stage.pipeline).or_insert(0);
            *length = (*length).max(stage.index + 1);
        }
        // Each stage is handed the output of the one before, or of the one
        // that stage is handed, when it only passes on some of it.
        for (&pipeline, &length) in &checker.lengths {
            for index in 1..length {
                let before = index - 1;
                let source = if before > 0 && passes_on(split, &checker.stages, pipeline, before) {
                    checker
                        .sources
                        .get(&(pipeline, before))
                        .copied()
                        .unwrap_or(before)
                } else {
                    before
                };
                checker.sources.insert((pipeline, index), source);
            }
        }
        checker
    }
}

impl Checker<'_> {
    /// Whether inline Python that imports runs in a workspace folder: where
    /// the folder the line had moved to is, or the working directory when it
    /// had not. A code in a function body or a loop runs again after any
    /// `cd` of the line, so the folder is not known when the line has one.
    fn imports_in_workspace(&self, code: &Importing) -> bool {
        // A project a variable names in another case than a POSIX machine
        // reads is none there.
        if code.windows_only && code.shell == Shell::Posix && !self.resolver.windows_machine() {
            return true;
        }
        // Code in a body that runs later is given the environment the whole
        // line sets, not the one before it.
        if code.late && self.split.environment_set_later() {
            return false;
        }
        if !code.folder {
            return true;
        }
        let moved = Arg::Unknown("where the line moves to".to_string());
        let dir = if code.repeated && self.split.ever_moves() {
            Some(&moved)
        } else {
            code.dir.as_deref()
        };
        matches!(
            self.resolver.place(
                dir,
                &Arg::Known(".".to_string()),
                code.shell,
                false,
                Access::Item
            ),
            Place::Inside | Place::Workspace { exact: true }
        )
    }

    /// Note a file the line writes, from `dir`.
    fn written(&mut self, dir: Option<&Arg>, target: &Arg, shell: Shell) {
        if let Some(key) = self.resolver.file_key(dir, target, shell) {
            self.written.insert(key);
        } else if self.resolver.unplaced(dir, target, shell) {
            self.unplaced_write = true;
        } else if let Arg::Known(text) = target {
            // A pattern writes every file it matches: a script of that
            // name is one the line may write.
            if glob::has_wildcard(text) {
                let (folder, name) = split_name(text, shell);
                // A folder that cannot be placed (a pattern in it too) is
                // any folder.
                let folder = self.resolver.file_key(dir, &Arg::Known(folder), shell);
                self.add_pattern(WrittenPattern {
                    folder,
                    name: name.to_string(),
                    shell,
                });
            }
        }
    }

    /// Note a file the line writes from a folder it may not have when a
    /// later run is read (see [`Split::unsure_writes`]): a script of that
    /// name, in any folder, may be it.
    fn written_anywhere(&mut self, target: &Arg, shell: Shell) {
        let Arg::Known(text) = target else {
            return;
        };
        let (_, name) = split_name(text, shell);
        if name.is_empty() {
            return;
        }
        if glob::has_wildcard(name) {
            self.add_pattern(WrittenPattern {
                folder: None,
                name: name.to_string(),
                shell,
            });
        } else {
            self.unsure_names.insert(name.to_lowercase());
        }
    }

    /// Note a pattern the line writes by: the same pattern again adds
    /// nothing; too many, or one too long to match cheaply, is any file.
    fn add_pattern(&mut self, pattern: WrittenPattern) {
        if pattern.name.len() > MAX_PATTERN_LEN {
            self.anywhere = true;
        } else if !self.patterns.contains(&pattern) {
            if self.patterns.len() < MAX_PATTERNS {
                self.patterns.push(pattern);
            } else {
                self.anywhere = true;
            }
        }
    }

    /// Whether the line may write the file `script` names from `dir`, other
    /// than by a name it can read: it writes any file (see
    /// [`Self::anywhere`]), a file of its name from a folder it may not have
    /// (see [`Self::unsure_names`]), or by a pattern whose folder is the
    /// script's and whose name matches its name. Each call costs a bounded amount: at most
    /// [`MAX_PATTERNS`] matches of at most [`MAX_PATTERN_LEN`] bytes against
    /// a name of at most [`MAX_NAME_LEN`].
    fn pattern_written(&self, dir: Option<&Arg>, script: &str, shell: Shell) -> bool {
        if self.anywhere {
            return true;
        }
        let (folder, name) = split_name(script, shell);
        if self.unsure_names.contains(&name.to_lowercase()) {
            return true;
        }
        if self.patterns.is_empty() {
            return false;
        }
        if name.len() > MAX_NAME_LEN {
            return true;
        }
        let folder = self.resolver.file_key(dir, &Arg::Known(folder), shell);
        self.patterns.iter().any(|pattern| {
            let flavour = if pattern.shell == Shell::Posix {
                Flavour::Posix
            } else {
                Flavour::Windows
            };
            (pattern.folder.is_none() || folder.is_none() || pattern.folder == folder)
                && glob::matches(&pattern.name, name, flavour, true)
        })
    }

    /// Note a finding of `rule` about the whole line, which the step of a
    /// unit says (see [`Checker::whole`]).
    fn add_whole(&mut self, rule: Rule, said: impl Into<Said>) {
        let finding = said.into().finding(rule, None);
        self.whole.push(finding.clone());
        self.found.push(finding);
    }

    /// Note a finding of `rule` about `target`: its reason, and what to do
    /// instead where there is a real way out (see [`Said`]). When the line
    /// is read for its ranges, `target` is told by where it is in memory:
    /// an argument, the program or a redirect's file of the split, or of
    /// the unit being judged (see [`Owners`]); anything else (a value the
    /// rule made) is no word of the line.
    fn add(&mut self, rule: Rule, said: impl Into<Said>, target: Option<&Arg>) {
        let finding = said
            .into()
            .finding(rule, target.map(|arg| arg.text().to_string()));
        if let Some(idents) = self.idents.as_mut() {
            let ident = target.and_then(|arg| {
                let at = address(arg);
                self.current
                    .and_then(|current| current.ident(at))
                    .or_else(|| self.owners.ident(at))
                    .map(Ident::Is)
                    .or_else(|| {
                        // A value the argument being judged expands to: that
                        // argument, which holds it, or is it.
                        let (ident, text) = self.standing.last()?;
                        let ident = (*ident)?;
                        Some(if text == arg.text() {
                            Ident::Is(ident)
                        } else {
                            Ident::Holds(ident)
                        })
                    })
            });
            idents.entry(finding.clone()).or_insert(ident);
        }
        self.found.push(finding);
    }

    /// What `arg` is, by where it is in memory, when the line is read for
    /// its ranges.
    fn ident_of(&self, arg: &Arg) -> Option<Owned> {
        self.idents.as_ref()?;
        let at = address(arg);
        self.current
            .and_then(|current| current.ident(at))
            .or_else(|| self.owners.ident(at))
    }

    /// Run `judge`, which judges `arg` by what it expands to: a finding about
    /// one of those values is about `arg` (see [`Checker::add`]).
    fn judging<R>(&mut self, arg: &Arg, judge: impl FnOnce(&mut Self) -> R) -> R {
        if self.idents.is_none() {
            return judge(self);
        }
        let ident = self.ident_of(arg);
        self.standing.push((ident, arg.text().to_string()));
        let result = judge(self);
        self.standing.pop();
        result
    }

    /// [`Checker::add`] of a finding about `target`, a value read from the
    /// argument `owned` (a secret a flow traced from the word that names
    /// it, told when the flow read it): that argument is what it judged.
    fn add_from(&mut self, rule: Rule, said: impl Into<Said>, target: &Arg, owned: Option<Owned>) {
        let finding = said.into().finding(rule, Some(target.text().to_string()));
        if let Some(idents) = self.idents.as_mut() {
            let at = self.current.map(|current| current.at);
            // The flow says which word it read the secret from, but not that
            // the command it belongs to reads it (it takes a program's
            // operands for what it reads): a word of the sending command, or
            // a redirect's file, is that word; one of another command places
            // the finding at both commands.
            let ident = owned.map(|owned| match owned {
                Owned::Arg { unit, .. } | Owned::Program(unit) if Some(unit) != at => {
                    Ident::Spans(unit)
                }
                owned => Ident::Is(owned),
            });
            idents.entry(finding.clone()).or_insert(ident);
        }
        self.found.push(finding);
    }

    /// `changed`, what a finding became, keeps what `was` judged.
    fn same_ident(&mut self, was: &Finding, changed: &Finding) {
        if let Some(idents) = self.idents.as_mut() {
            let ident = idents.get(was).copied().flatten();
            idents.entry(changed.clone()).or_insert(ident);
        }
    }

    /// Say of each finding from `before` on that only an option the line
    /// does not show makes the program do it (see [`hedged`]).
    fn hedge(&mut self, before: usize) {
        let mut changes = Vec::new();
        for finding in self.found.iter_mut().skip(before) {
            let was = self.idents.is_some().then(|| finding.clone());
            finding.reason = hedged(&finding.reason);
            changes.extend(was.map(|was| (was, finding.clone())));
        }
        for (was, changed) in changes {
            self.same_ident(&was, &changed);
        }
    }

    /// What `act` finds, when an option that turns it on is given: as
    /// found when it is written out, said as what the program may do when
    /// only an argument only known when it runs may be it (see [`hedged`]).
    fn flagged(&mut self, flagged: Flagged, act: impl FnOnce(&mut Self)) {
        let before = self.found.len();
        match flagged {
            Flagged::Absent => {}
            Flagged::Written => act(self),
            Flagged::Unread => {
                act(self);
                self.hedge(before);
            }
        }
    }

    /// The unit at `at` reads a file the code names without the guard
    /// knowing the whole path (see [`Split::loose`]): it is `unknown`, unless
    /// the unit found a key in the part that is known, from `before` on.
    fn loose(&mut self, at: usize, before: usize) {
        let Some(finding) = self.split.loose.get(&at) else {
            return;
        };
        if !self.found[before..]
            .iter()
            .any(|found| found.rule == Rule::ReadSecret)
        {
            self.found.push(finding.clone());
        }
    }

    /// The findings from `own` on were judged from another folder a `cd`
    /// before the unit may have left the line in (see [`Unit::others`]): one
    /// the unit made from where the walk has the line (from `before`) is
    /// that one, and any other says where it comes from, so a caller sees
    /// what to change (`&&` after the `cd`, or `|| exit`).
    fn moved_off(&mut self, before: usize, own: usize) {
        let mine = self.found[before..own].to_vec();
        self.moved_off_from(&mine, own);
    }

    /// Keep each finding from `mine` on once: drop the ones already found
    /// from `before` on.
    fn once(&mut self, before: usize, mine: usize) {
        let found = self.found.split_off(mine);
        for finding in found {
            if !self.found[before..].contains(&finding) {
                self.found.push(finding);
            }
        }
    }

    /// As [`Self::moved_off`], with what was found from where the walk has
    /// the line given as `mine`.
    fn moved_off_from(&mut self, mine: &[Finding], own: usize) {
        let others = self.found.split_off(own);
        for mut finding in others {
            if mine.contains(&finding) {
                continue;
            }
            let was = self.idents.is_some().then(|| finding.clone());
            finding.reason.push_str(MOVED_OFF);
            if let Some(was) = was {
                self.same_ident(&was, &finding);
            }
            if !self.found[own..].contains(&finding) {
                self.found.push(finding);
            }
        }
    }

    /// Judge `unit`, the one at `at`; `runs` says whether to judge a run of
    /// a file the line wrote too, which a copy of it in another folder the
    /// line may be in leaves to the unit itself (see [`Unit::others`]).
    fn unit(&mut self, at: usize, unit: &Unit, runs: bool) {
        // A Windows program on the `PATH` that a POSIX line runs on Windows
        // (`xcopy -E src dst` in Git Bash) is judged as cmd's rules judge
        // it, on the words the program is given (see [`crate::gitbash`]),
        // in place of the POSIX rules; what one reading finds that another
        // found too is said once.
        if self.split.on_windows() || self.resolver.mounted() {
            let views = crate::gitbash::views(unit, &self.split.slashed, self.resolver);
            if !views.is_empty() {
                let before = self.found.len();
                for view in &views {
                    let mine = self.found.len();
                    self.unit_as_read(at, view, runs);
                    self.once(before, mine);
                }
                return;
            }
        }
        // `robocopy -E -MOVE` and `schtasks -delete` in cmd or PowerShell take
        // `-` for the `/` that starts an option, as the program does.
        if let Some(read) = crate::gitbash::dashes(unit) {
            self.unit_as_read(at, &read, runs);
            return;
        }
        // A host that names the mount judges the line as spelled too, by the
        // POSIX rules, which read a word `//E` of such a program as the
        // option it is to the program (and not as a folder of a share).
        if self.split.mounted() {
            if let Some(read) = crate::gitbash::switches(unit) {
                self.unit_as_read(at, &read, runs);
                return;
            }
        }
        self.unit_as_read(at, unit, runs);
    }

    /// [`Self::unit`] of `unit` as it is read, not as a view of it.
    fn unit_as_read(&mut self, at: usize, unit: &Unit, runs: bool) {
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

    /// [`Self::unit`], once the unit is the one being judged.
    fn judge_unit(&mut self, at: usize, unit: &Unit, runs: bool) {
        self.called(unit);
        let Some(key) = unit.key() else {
            // A program only known when it runs may be a shell, or start one.
            if runs {
                self.startup_then_run(at, unit, None);
            }
            return;
        };
        self.elevated(unit, &key);
        self.reads(unit, unit.reads);
        self.secrets(at, unit, &key);
        if runs {
            self.ruby_loaders(unit, &key);
            self.write_then_run(at, unit, &key);
            self.program_then_run(unit);
            self.startup_then_run(at, unit, Some(&key));
        }
        self.files(unit, &key);
        self.send(at, unit, &key);
        self.data(at, unit, &key);
        self.resources(unit, &key);
        self.mounts(unit, &key);
        self.builds(unit, &key);
        self.container_copy(unit, &key);
        self.ssh_configuration(unit, &key);
        self.system(unit, &key);
        self.settings(at, unit, &key);
        self.code(unit, &key);
    }

    fn elevated(&mut self, unit: &Unit, key: &str) {
        let elevator = unit
            .wrappers
            .iter()
            .map(String::as_str)
            .chain(std::iter::once(key))
            .find(|name| ELEVATORS.contains(name));
        if let Some(elevator) = elevator {
            let administrator = unit.shell != Shell::Posix
                || matches!(
                    elevator,
                    "runas" | "gsudo" | "psexec" | "psexec64" | "paexec"
                );
            let reason = if administrator {
                "runs as administrator"
            } else {
                "runs as root"
            };
            self.add(
                Rule::Elevated,
                reason,
                Some(&Arg::Known(elevator.to_string())),
            );
        }
    }

    /// A shell or an interpreter reading what to run from its input: a
    /// download piped into it is a downloaded script.
    fn reads(&mut self, unit: &Unit, reads: Reads) {
        let downloaded = unit.stage.is_some_and(|stage| {
            self.downloaders
                .get(&stage.pipeline)
                .is_some_and(|&first| first < stage.index)
        });
        match (reads, downloaded) {
            (Reads::Shell | Reads::Interpreter, true) => {
                self.add(Rule::RunDownloaded, Said::downloaded_script(), None);
            }
            (Reads::Shell, false) => {
                self.add(Rule::RunInput, "runs commands read from its input", None);
            }
            (Reads::Interpreter, false) => {
                self.add(Rule::Unknown, "runs code the guard does not read", None);
            }
            (Reads::Nothing, _) => {}
        }
    }

    /// The places `arg` stands for: a pipeline's input is the files the
    /// stage before it lists, when that stage lists files the guard can place.
    /// Also whether the stage that listed them had wildcards match hidden
    /// names. When the stage's first unit lists, so does each other listing
    /// at that stage: a second reading of it (`ls -d .gi#t` as zsh reads it
    /// with `extendedglob` on) or another listing in its group.
    fn expand(&self, unit: &Unit, arg: &Arg) -> (Vec<Arg>, bool) {
        if *arg != Arg::Input {
            return (vec![arg.clone()], false);
        }
        let stage = self.source_stage(unit);
        let producer = stage
            .and_then(|stage| self.producers.get(&stage))
            .and_then(|&at| self.split.units.get(at));
        let mut hidden = producer.is_some_and(|producer| producer.hidden || lists_hidden(producer));
        let Some(mut found) = producer.and_then(listed) else {
            return (vec![Arg::Unknown("<input>".to_string())], hidden);
        };
        let others = stage
            .and_then(|stage| self.stages.get(&stage))
            .into_iter()
            .flatten()
            .skip(1)
            .filter_map(|&at| self.split.units.get(at));
        for other in others {
            if let Some(more) = listed(other) {
                found.extend(more);
                hidden |= other.hidden || lists_hidden(other);
            }
        }
        (found, hidden)
    }

    /// The stage whose output `unit` is handed, as its pipeline and index:
    /// the one before it, or before the stages between that only hand on
    /// some of what they are handed, the same objects (`Where-Object`,
    /// `Sort-Object`, a `Select-Object` that only picks, `Get-Unique`), so
    /// `Get-ChildItem src | Where-Object { … } | Remove-Item` deletes some of
    /// what `Get-ChildItem src` lists. `None` for a unit at no stage, or at
    /// the first.
    fn source_stage(&self, unit: &Unit) -> Option<(usize, usize)> {
        let stage = unit.stage.filter(|stage| stage.index > 0)?;
        let index = self
            .sources
            .get(&(stage.pipeline, stage.index))
            .copied()
            .unwrap_or(stage.index - 1);
        Some((stage.pipeline, index))
    }

    /// Where `arg` lands, run from `dir` where a `cd` moved.
    fn place(&self, shell: Shell, scope: Scope<'_>, arg: &Arg, access: Access) -> Place {
        self.resolver
            .place(scope.dir, arg, shell, scope.hidden, access)
    }

    /// The caller's words for a protected path that a program which picks
    /// the files it changes in `folder` itself (the files a patch names, an
    /// archive holds, a recursive copy brings) can reach: one the folder is,
    /// is under or holds. Only where the folder's own place is the agent's,
    /// the workspace or a temporary folder itself included: a place that is
    /// already risky keeps its own words.
    fn protected_in(&self, shell: Shell, scope: Scope<'_>, folder: &Arg) -> Option<&'static str> {
        match self.place(shell, scope, folder, Access::Item) {
            Place::Protected(words) => Some(words),
            place
                if place.harmless()
                    || matches!(
                        place,
                        Place::Workspace { exact: true } | Place::Temp { exact: true }
                    ) =>
            {
                self.resolver
                    .holds_protected(scope.dir, folder, shell, scope.hidden)
            }
            _ => None,
        }
    }

    /// A program that changes files in `folder` the line does not name
    /// (a patch, an archive): when the folder can hold a protected path, it
    /// may change it, and a folder only known when it runs can hold any.
    fn changes_in(&mut self, shell: Shell, scope: Scope<'_>, folder: &Arg) {
        let words = match self.place(shell, scope, folder, Access::Item) {
            Place::Unknown => self.resolver.any_protected(),
            _ => self.protected_in(shell, scope, folder),
        };
        if let Some(words) = words {
            self.add_once(Rule::Overwrite, format!("may change {words}"), folder);
        }
    }

    /// As [`place`](Self::place), for a path something is written into.
    fn place_into(&self, shell: Shell, scope: Scope<'_>, arg: &Arg, access: Access) -> Place {
        self.resolver
            .place_into(scope.dir, arg, shell, scope.hidden, access)
    }

    /// The words of a file a tool runs on its own that a write to `arg` is,
    /// run from `dir` where a `cd` moved; with `below`, one that a recursive
    /// copy to it can replace.
    fn startup(
        &self,
        shell: Shell,
        scope: Scope<'_>,
        arg: &Arg,
        below: bool,
    ) -> Option<&'static str> {
        self.resolver.startup(
            &path::within(scope.dir, arg, shell),
            shell,
            scope.hidden,
            below,
        )
    }

    /// A folder made at `target`: as a write, except that an empty folder is
    /// no code, so one on the list of what a tool runs on its own is not a
    /// finding (`mkdir -p .github/workflows`); what is written into it is.
    fn make_folder(&mut self, shell: Shell, scope: Scope<'_>, target: &Arg, access: Access) {
        if self.startup(shell, scope, target, false).is_none() {
            self.write_as(shell, scope, target, "creates", access);
        }
    }

    fn permissions(&mut self, unit: &Unit, targets: &[&Arg], verb: &str) {
        // `chown -RL` and `chmod -RL` follow the links they meet: a folder
        // holds what the links below it land on. Without `-L` they change
        // the links, not what they point to.
        let follows = unit.shell == Shell::Posix
            && crate::effect::flagged(&unit.args, 'L', &["dereference"])
            && crate::effect::flagged(&unit.args, 'R', &["recursive"]);
        for target in targets {
            if follows {
                if let Some(words) = self
                    .resolver
                    .linked(unit.dir.as_deref(), target, unit.shell)
                {
                    self.add(Rule::Permissions, format!("{verb} {words}"), Some(target));
                    continue;
                }
            }
            match self.place(unit.shell, unit.scope(), target, Access::Item) {
                place if place.harmless() => {}
                Place::Workspace { exact: true } => {}
                Place::Registry => {
                    self.add(Rule::SystemSettings, "changes the registry", Some(target));
                }
                place => self.add(
                    Rule::Permissions,
                    format!("{verb} {}", place.words()),
                    Some(target),
                ),
            }
        }
    }
}

/// The word `arg` with each folder only known when it runs taken off the
/// front of a name the line wrote out (`"$PWD/.env"` after a `cd` to a name
/// that may hold code, `"$x/.env"`): the name, as the rules that follow a
/// secret read it, since a secret is named by its file name wherever the
/// folder is. `None` when no name is left to read or the word holds another
/// expansion past the last folder.
fn named_in_unknown_folder(arg: &Arg) -> Option<Arg> {
    let Arg::Template { text, .. } = arg else {
        return None;
    };
    // A share of a server only known when it runs may be this machine's
    // disk, which its name says (`//$HOST/C$/x`): the word stays as it is
    // for the path model to read.
    if path::on_admin_share(text) {
        return Some(Arg::Known(text.clone()));
    }
    let folder = format!("{}/", crate::posix::OPAQUE);
    if !text.contains(&folder) {
        return None;
    }
    // A folder is a whole part of the path: a value after other text of a
    // part below a folder written out (`~/.ssh$Y/id_rsa`) is in the name of
    // a folder the word names. What stands before the first separator may be
    // an option or a field (`-T$X/.env`, `f=@$X/.env`).
    if text
        .match_indices(&folder)
        .any(|(at, _)| text[..at].rfind('/').is_some_and(|slash| slash + 1 < at))
    {
        return None;
    }
    let name = text.replace(&folder, "");
    if name.contains(crate::posix::OPAQUE) {
        return None;
    }
    // A `..` after a folder only known when it runs may leave it for any
    // other: what stays a name is the file the word ends in (`"$x/../.env"`
    // is `.env`), a name of one part.
    // A `name/..` pair of the word goes first.
    let mut parts: Vec<&str> = Vec::new();
    for part in name
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
    {
        if part == ".." && parts.last().is_some_and(|last| *last != "..") {
            parts.pop();
        } else {
            parts.push(part);
        }
    }
    if let Some((last, folders)) = parts.split_last() {
        if !folders.is_empty() && *last != ".." && folders.iter().all(|part| *part == "..") {
            return Some(Arg::Known((*last).to_string()));
        }
    }
    Some(Arg::Known(name))
}

/// `unit` with its words read by the name they end in, for the rules that
/// follow a secret (`secret_read`, `send`, `secrets`): `curl -T "$PWD/.env"`
/// sends `.env` from wherever `$PWD` is. The words of any other rule stay as
/// the line wrote them, only known when it runs.
fn named(unit: &Unit) -> Cow<'_, Unit> {
    if unit.shell != Shell::Posix {
        return Cow::Borrowed(unit);
    }
    let names: Vec<Option<Arg>> = unit.args.iter().map(named_in_unknown_folder).collect();
    if names.iter().all(Option::is_none) {
        return Cow::Borrowed(unit);
    }
    let args = unit
        .args
        .iter()
        .zip(names)
        .map(|(arg, name)| name.unwrap_or_else(|| arg.clone()))
        .collect();
    Cow::Owned(Unit {
        args,
        ..Unit::clone(unit)
    })
}

/// How a reason ends when only an option the line does not show, an
/// argument only known when it runs that may be it, makes the program do
/// what it says: `may force a push with an option only known when it runs`.
/// `effect` reads such a finding as not understood, not as a change.
pub(crate) const UNREAD_OPTION: &str = " with an option only known when it runs";

/// The verbs a reason may join to its first with `and` or `or` (`rewrites
/// or deletes`), which [`hedged`] puts in their plain form too.
const JOINED_VERBS: [&str; 6] = [
    "deletes",
    "recreates",
    "removes",
    "destroys",
    "writes",
    "throws",
];

/// What to do instead of deleting a place beyond the workspace.
const DELETE_INSIDE: &str = "delete inside the workspace, or ask the user";

/// Whether `place` is beyond the workspace: the home directory, a top-level
/// or system folder, a folder holding the workspace, or anywhere else
/// outside it. Not the workspace itself, nor a sensitive or protected path,
/// which may sit inside it, nor a place only known when the line runs.
fn beyond_workspace(place: Place) -> bool {
    matches!(
        place,
        Place::Outside | Place::Home { .. } | Place::Top(_) | Place::Workspace { exact: false }
    )
}

/// `reason`, a finding's, said of what a program may do when only an
/// option the line does not show turns it on: `deletes a tag` becomes `may
/// delete a tag with an option only known when it runs`.
pub(crate) fn hedged(reason: &str) -> String {
    if reason.ends_with(UNREAD_OPTION) {
        return reason.to_string();
    }
    let mut out = String::from("may");
    let mut joined = false;
    for (at, word) in reason.split(' ').enumerate() {
        out.push(' ');
        if at == 0 || (joined && JOINED_VERBS.contains(&word)) {
            out.push_str(&plain_verb(word));
        } else {
            out.push_str(word);
        }
        joined = matches!(word, "and" | "or");
    }
    // A reason with a comma in it (`leaves a swarm, even as its last
    // manager`) takes one before the option too.
    if reason.contains(',') {
        out.push(',');
    }
    out.push_str(UNREAD_OPTION);
    out
}

/// A verb of the third person in its plain form: `deletes` is `delete`,
/// `pushes` `push` and `empties` `empty`.
fn plain_verb(word: &str) -> Cow<'_, str> {
    if let Some(stem) = word.strip_suffix("ies") {
        return Cow::Owned(format!("{stem}y"));
    }
    if let Some(stem) = word
        .strip_suffix("es")
        .filter(|stem| stem.ends_with("sh") || stem.ends_with("ch") || stem.ends_with("ss"))
    {
        return Cow::Borrowed(stem);
    }
    Cow::Borrowed(word.strip_suffix('s').unwrap_or(word))
}
