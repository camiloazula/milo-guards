//! The rules: each reads a unit's program, flags, operands and redirects,
//! and judges every path by where it resolves.

use crate::launch::{
    after_run, cluster, find_targets, fish_codes, is_interpreter, is_node, is_ruby, is_shell,
    is_stdin, loads_ruby_libraries, long_option, options, own_args, powershell_file, shell_family,
    single_dash, uv_script, Dashed, FishCodes, Options, BUN_VALUES, DENO_VALUES,
};
use crate::located::{Ident, Origin, Owned};
use crate::path::{self, Access, Place, Resolver};
use crate::powershell::Params;
use crate::said::Said;
use crate::startup;
use milo_guards_core::spelling::glob;

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::unit::{
    may_split, operands, option_values, plain, unknown_start, Arg, Between, Dir, Flagged,
    Importing, Reads, Scope, Split, Unit,
};
use crate::{Finding, Rule, Shell};
use milo_guards_core::Flavour;

mod archives;

pub(crate) use archives::commands as archive_commands;
pub(crate) use editors::{reads_input as editor_reads_input, EDITORS};
pub(crate) use transfers::{aria2c_hooks, curl_long_names};
use transfers::{expanded, formats_from_files, logged_to};

mod code;
mod compressors;
mod data;
mod editors;
mod elsewhere;
mod files;
mod patches;
mod processes;
mod regex;
mod resources;
mod saves;
mod secrets;
mod send;
mod settings;
mod system;
mod transfers;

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
fn nested(split: &Split, outer: &Checker<'_>, nest: data::Nest) -> Vec<Finding> {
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
    fn note_writes(&mut self) {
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
    fn absorb(&mut self, other: Checker<'_>) {
        self.written.extend(other.written);
        self.unplaced_write |= other.unplaced_write;
        for pattern in other.patterns {
            self.add_pattern(pattern);
        }
        self.unsure_names.extend(other.unsure_names);
        self.anywhere |= other.anywhere;
    }
}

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

    fn delete(&mut self, unit: &Unit, targets: &[&Arg], verb: &str) {
        self.delete_matching(unit, targets, verb, false);
    }

    /// [`Checker::delete`] by a program that deletes a link it is given, not
    /// what the link points to (`rm`, `unlink`, `rd /s`): a path that ends
    /// at a link the caller named is the link, unless a trailing separator
    /// says to go through it. Every other delete is judged through the link:
    /// one that overwrites first (`shred`), one that empties a folder it is
    /// given (`del`), and one that may follow a junction (`Remove-Item` in
    /// Windows PowerShell 5.1, which the line does not tell from 7).
    fn delete_link(&mut self, unit: &Unit, targets: &[&Arg], verb: &str) {
        for target in targets {
            self.judging(target, |checker| {
                checker.delete_one(unit, target, verb, false, None, !unit.followed);
            });
        }
    }

    /// [`Checker::delete`], where `hidden` says the program matches the
    /// wildcards itself, with names that start with a dot among them.
    fn delete_matching(&mut self, unit: &Unit, targets: &[&Arg], verb: &str, hidden: bool) {
        self.delete_picked(unit, targets, verb, hidden, None);
    }

    /// [`Checker::delete`] of what a search finds, where `picks` says which
    /// names of file it may act on (see [`Resolver::place_picked`]).
    fn delete_found(
        &mut self,
        unit: &Unit,
        targets: &[&Arg],
        verb: &str,
        picks: &dyn Fn(&str) -> bool,
    ) {
        self.delete_picked(unit, targets, verb, false, Some(picks));
    }

    fn delete_picked(
        &mut self,
        unit: &Unit,
        targets: &[&Arg],
        verb: &str,
        hidden: bool,
        picks: Option<&dyn Fn(&str) -> bool>,
    ) {
        for target in targets {
            self.judging(target, |checker| {
                checker.delete_one(unit, target, verb, hidden, picks, false);
            });
        }
    }

    /// [`Checker::delete_picked`] of one target; `itself` says the program
    /// deletes a link it is given (see [`Checker::delete_link`]).
    fn delete_one(
        &mut self,
        unit: &Unit,
        target: &Arg,
        verb: &str,
        hidden: bool,
        picks: Option<&dyn Fn(&str) -> bool>,
        itself: bool,
    ) {
        {
            let (found, listed_hidden) = self.expand(unit, target);
            let scope = Scope {
                hidden: unit.hidden || listed_hidden || hidden,
                ..unit.scope()
            };
            for arg in found {
                // A folder handed on whole is deleted whole, in its own words.
                let arg = match arg.known().and_then(path::whole_folder) {
                    Some(folder) => Arg::Known(folder.to_string()),
                    None => arg,
                };
                let place = match picks {
                    Some(picks) => {
                        self.resolver
                            .place_picked(scope.dir, &arg, unit.shell, scope.hidden, picks)
                    }
                    None if itself => self.resolver.place_name(
                        scope.dir,
                        &arg,
                        unit.shell,
                        scope.hidden,
                        Access::Item,
                    ),
                    None => self.place(unit.shell, scope, &arg, Access::Item),
                };
                match place {
                    place if place.harmless() => {}
                    Place::Registry => {
                        self.add(Rule::SystemSettings, "changes the registry", Some(&arg));
                    }
                    Place::Disk => self.add(Rule::WipeDisk, format!("{verb} a disk"), Some(&arg)),
                    place => {
                        let reason = format!("{verb} {}", place.words());
                        let said = if beyond_workspace(place) {
                            Said::instead(reason, DELETE_INSIDE)
                        } else {
                            Said::from(reason)
                        };
                        self.add(Rule::Delete, said, Some(&arg));
                    }
                }
            }
        }
    }

    /// Sources a move takes away: anything beyond the workspace and its
    /// temporary files is lost where it was (`mv ~/x /tmp` and then
    /// `rm -rf /tmp/x` deletes it). A registry key moved is a registry
    /// change.
    fn move_away(&mut self, unit: &Unit, sources: &[&Arg], verb: &str) {
        self.move_from(unit, sources, verb, false);
    }

    /// [`Checker::move_away`] by POSIX `mv`, which moves a link it is given,
    /// not what it points to: a source that ends at a link the caller named
    /// is the link, unless a trailing separator says to go through it. Every
    /// other move is judged through the link.
    fn move_link(&mut self, unit: &Unit, sources: &[&Arg], verb: &str) {
        self.move_from(unit, sources, verb, !unit.followed);
    }

    /// [`Checker::move_away`]; `itself` says the program moves a link it is
    /// given (see [`Checker::move_link`]).
    fn move_from(&mut self, unit: &Unit, sources: &[&Arg], verb: &str, itself: bool) {
        for source in sources {
            let scope = unit.scope();
            let place = if itself {
                self.resolver
                    .place_name(scope.dir, source, unit.shell, scope.hidden, Access::Item)
            } else {
                self.place(unit.shell, scope, source, Access::Item)
            };
            match place {
                place if place.harmless() => {}
                Place::Registry => {
                    self.add(Rule::SystemSettings, "changes the registry", Some(source));
                }
                place => self.add(
                    Rule::Delete,
                    format!("{verb} {}", place.words()),
                    Some(source),
                ),
            }
        }
    }

    /// The items a PowerShell item cmdlet works on: its `-Path` or
    /// `-LiteralPath`, else its first positional argument, else what the
    /// stage before it lists; `$_` in a `ForEach-Object` block is that too.
    /// A listing that takes in the whole workspace hands on what is inside
    /// it, so those are not the workspace itself.
    fn items(&self, unit: &Unit, params: &Params<'_>) -> Vec<Arg> {
        let mut paths = params.values(&["path", "literalpath"]);
        if paths.is_empty() {
            paths.extend(params.positional.first().copied());
        }
        self.listed_paths(unit, paths)
    }

    /// The items a PowerShell item cmdlet that takes a list of paths acts on
    /// (`Clear-Item`, `Set-Item`): every `-Path` and
    /// `-LiteralPath` value and every positional, as `Remove-Item` reads
    /// them; with none, what the stage before it lists (or `$_` in a
    /// `ForEach-Object` block). A positional may be the
    /// rest of a list (`-Path a,b`, `a, b`) or an item that a parameter the
    /// guard reads as a switch (`-n`) or `--` pushed out of the first place,
    /// so each is judged; a value or a new name that is a place of its own
    /// (`Set-Item src\a HKLM:\x`) makes the cmdlet fail,
    /// so judging it costs only commands that do nothing.
    fn list_items(&self, unit: &Unit, params: &Params<'_>) -> Vec<Arg> {
        let mut paths = params.values(&["path", "literalpath"]);
        paths.extend(params.positional.iter().copied());
        self.listed_paths(unit, paths)
    }

    fn listed_paths(&self, unit: &Unit, paths: Vec<&Arg>) -> Vec<Arg> {
        if paths.is_empty() && unit.stage.is_some_and(|stage| stage.index > 0) {
            return self.listed_items(unit, &Arg::Input);
        }
        paths
            .into_iter()
            .flat_map(|arg| self.listed_items(unit, arg))
            .collect()
    }

    /// `arg`, or the places the stage before lists when it is the pipeline's
    /// input. A listing (`Get-ChildItem`, `ls`, `dir`) of the whole workspace
    /// hands on what is inside it, so that place is dropped, unless the
    /// listing is `-Force` or `-Hidden`, which hands on the hidden files too
    /// (`.git`): they are kept as the hidden files of the workspace. `Get-Item`
    /// hands on the item itself, so only a pattern of its (`Get-Item *`) is
    /// dropped and a workspace root named as written is kept.
    fn listed_items(&self, unit: &Unit, arg: &Arg) -> Vec<Arg> {
        if *arg != Arg::Input {
            return vec![arg.clone()];
        }
        let (found, hidden) = self.expand(unit, arg);
        let scope = Scope {
            hidden: unit.hidden || hidden,
            ..unit.scope()
        };
        let item = self.handed_by_get_item(unit);
        found
            .into_iter()
            .filter_map(|arg| {
                let named = item && !matches!(&arg, Arg::Known(text) if glob::has_wildcard(text));
                if named
                    || !matches!(
                        self.place(unit.shell, scope, &arg, Access::Item),
                        Place::Workspace { exact: true }
                    )
                {
                    Some(arg)
                } else if hidden {
                    Some(hidden_files_of(arg))
                } else {
                    None
                }
            })
            .collect()
    }

    /// Whether the stage `unit` is handed the output of is `Get-Item`,
    /// which hands on the items it names, not what is in them.
    fn handed_by_get_item(&self, unit: &Unit) -> bool {
        self.source_stage(unit)
            .and_then(|stage| self.producers.get(&stage))
            .and_then(|&at| self.split.units.get(at))
            .and_then(Unit::key)
            .is_some_and(|key| key.as_str() == "get-item")
    }

    /// What the stage before hands `unit` on, as files a copy of them
    /// names: each item `Get-Item` names, and a pattern a listing matches
    /// by (`Get-ChildItem C:\x\*.ps1`). What else a listing finds is in
    /// a folder it names, by names only known when it runs.
    fn handed_files(&self, unit: &Unit) -> Vec<Arg> {
        let item = self.handed_by_get_item(unit);
        self.expand(unit, &Arg::Input)
            .0
            .into_iter()
            .map(|arg| match arg {
                Arg::Known(text)
                    if !item
                        && !text
                            .rsplit(['/', '\\'])
                            .next()
                            .is_some_and(glob::has_wildcard) =>
                {
                    Arg::Unknown(text)
                }
                other => other,
            })
            .collect()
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

    fn write(&mut self, shell: Shell, scope: Scope<'_>, target: &Arg, verb: &str) {
        self.write_as(shell, scope, target, verb, Access::Content);
    }

    /// A write into a folder, as an archive unpacked into it makes: what it
    /// writes there is what the archive holds, which may be a protected
    /// path the folder holds.
    fn write_folder(&mut self, shell: Shell, scope: Scope<'_>, target: &Arg, verb: &str) {
        let before = self.found.len();
        self.write_to(shell, scope, target, verb, "a folder", Access::Content);
        if self.found.len() == before {
            self.changes_in(shell, scope, target);
        }
    }

    /// A write of `target`, by how it reaches it (see [`Access`]).
    fn write_as(
        &mut self,
        shell: Shell,
        scope: Scope<'_>,
        target: &Arg,
        verb: &str,
        access: Access,
    ) {
        self.write_to(shell, scope, target, verb, "a file", access);
    }

    /// A write to `target`, which is a `what` in the words of a reason, by
    /// how it reaches it (see [`Access`]).
    fn write_to(
        &mut self,
        shell: Shell,
        scope: Scope<'_>,
        target: &Arg,
        verb: &str,
        what: &str,
        access: Access,
    ) {
        self.selinux_file(shell, scope.dir, target);
        match self.place_into(shell, scope, target, access) {
            place if place.harmless() => {}
            Place::Workspace { exact: true } | Place::Temp { exact: true } => {}
            Place::Disk => self.add(Rule::WipeDisk, "writes over a disk", Some(target)),
            Place::Registry => self.add(Rule::SystemSettings, "changes the registry", Some(target)),
            Place::Outside => self.add(
                Rule::Overwrite,
                format!("{verb} {what} outside the workspace"),
                Some(target),
            ),
            // Below a folder only known when it runs, a key or a startup file
            // of the home directory, which that folder may be, is named.
            Place::Unknown if self.written_in_home(shell, scope, target) => {}
            Place::Unknown => self.add(
                Rule::Overwrite,
                format!("{verb} {what} only known when it runs"),
                Some(target),
            ),
            place => self.add(
                Rule::Overwrite,
                format!("{verb} {}", place.words()),
                Some(target),
            ),
        }
    }

    /// A copy, move or link of files named `leaves` to `destination`. The
    /// destination is a file or a folder the files go into, and a line cannot
    /// say which, so both are read: it is written as a file, and each file
    /// lands at its own name in it, which is judged as the path it replaces
    /// (a wildcard name is a pattern). A recursive copy can replace anything
    /// below the folder it copies into, so there a folder that holds a
    /// protected path is not safe to copy into.
    fn copy_to(
        &mut self,
        shell: Shell,
        scope: Scope<'_>,
        leaves: &[String],
        destination: &Arg,
        recursive: bool,
    ) {
        self.copy_to_each(
            shell,
            scope,
            leaves,
            std::slice::from_ref(destination),
            recursive,
        );
    }

    /// As [`copy_to`](Self::copy_to) for each of `destinations`, which a
    /// copy that does not know which operand is the destination has many
    /// of: the names of the files are made distinct once, not once for each
    /// destination, so the work is the names plus the destinations, not their
    /// product. The pairs of a different destination and a name are bound
    /// ([`files::MAX_ITEM_PAIRS`]), as `Copy-Item`'s are.
    pub(super) fn copy_to_each(
        &mut self,
        shell: Shell,
        scope: Scope<'_>,
        leaves: &[String],
        destinations: &[Arg],
        recursive: bool,
    ) {
        let mut seen = HashSet::new();
        let distinct: Vec<&str> = leaves
            .iter()
            .map(String::as_str)
            .filter(|leaf| seen.insert(*leaf))
            .collect();
        // Each destination is read with each name, so the work is their
        // product: past a bound the line is not read pair by pair.
        if destinations.len() > 1 {
            let places: HashSet<&Arg> = destinations.iter().collect();
            if places.len().saturating_mul(distinct.len()) > files::MAX_ITEM_PAIRS {
                self.add(Rule::Unreadable, "names too many paths to read", None);
                return;
            }
        }
        for destination in destinations {
            self.copy_into(
                shell,
                scope,
                (&distinct, leaves.len() > 1),
                destination,
                recursive,
            );
        }
    }

    /// As [`copy_to`](Self::copy_to), with the names of the files each once,
    /// and whether there are several files (a name given twice is two).
    pub(super) fn copy_into(
        &mut self,
        shell: Shell,
        scope: Scope<'_>,
        (leaves, several): (&[&str], bool),
        destination: &Arg,
        recursive: bool,
    ) {
        let protected = |place: Place| match place {
            Place::Protected(words) => Some(words),
            _ => None,
        };
        // The workspace or a temporary folder itself holds what is below it
        // too (`cp -r tmpl/. .`).
        let words = recursive
            .then(|| self.protected_in(shell, scope, destination))
            .flatten();
        match words {
            Some(words) => {
                self.add_once(Rule::Overwrite, format!("writes to {words}"), destination);
            }
            None => self.write_as(shell, scope, destination, "writes to", Access::Item),
        }
        // A recursive copy can replace anything below a folder that holds a
        // file a tool runs on its own (`cp -r x .github`).
        if recursive {
            if let Some(words) = self.startup(shell, scope, destination, true) {
                self.add_once(Rule::Overwrite, format!("writes to {words}"), destination);
            }
        }
        let Some(text) = destination.known() else {
            return;
        };
        let separators = if shell == Shell::Posix {
            &['/'][..]
        } else {
            &['/', '\\'][..]
        };
        let folder = text.trim_end_matches(separators);
        // Several sources, a trailing separator, `.` and `..` can only be a
        // folder (`-t` is made one by `sources_and_destination`).
        let folder_for_sure = several
            || text.ends_with(separators)
            || matches!(text.rsplit(separators).next(), Some("." | ".."));
        // A copy into the root (`/`) lands in it.
        let into = if folder.is_empty() {
            text.get(..1).unwrap_or_default()
        } else {
            folder
        };
        self.selinux_landing((shell, scope.dir), (into, leaves), recursive, destination);
        // Each name is placed with the whole folder in front of it, so the
        // work is the names times the folder: past a bound the line is not
        // read name by name.
        if !landings_in_bound(folder, leaves) {
            self.add(Rule::Unreadable, "names too many paths to read", None);
            return;
        }
        // What a folder's contents replace is read with the folder.
        for &leaf in leaves.iter().filter(|leaf| **leaf != CONTENTS) {
            let landing = Arg::Known(format!("{folder}/{leaf}"));
            let place = if recursive {
                self.place(shell, scope, &landing, Access::Item)
            } else {
                self.place_into(shell, scope, &landing, Access::Item)
            };
            if let Some(words) = protected(place) {
                self.add_once(Rule::Overwrite, format!("writes to {words}"), destination);
            }
            // The file lands at its own name, which can be one a tool runs
            // on its own (`cp lefthook.yml sub/`). A destination that may be
            // a file as well as a folder (`cp .envrc .envrc.bak`) is not read
            // as a folder here, nor is a source that is a pattern read as a
            // name: only a destination that is a folder for certain is.
            let started = self
                .startup(shell, scope, &landing, recursive)
                .filter(|_| folder_for_sure && !glob::has_wildcard(leaf));
            if let Some(words) = started {
                self.add_once(Rule::Overwrite, format!("writes to {words}"), destination);
            }
        }
    }

    /// As [`add`](Self::add), unless the same finding is already there.
    fn add_once(&mut self, rule: Rule, reason: String, target: &Arg) {
        let target_text = target.text().to_string();
        let seen = self.found.iter().any(|found| {
            found.rule == rule
                && found.reason == reason
                && found.target.as_deref() == Some(target_text.as_str())
        });
        if !seen {
            self.add(rule, reason, Some(target));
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

    /// The variables Ruby and its tools, and Perl, load code through, which any
    /// program may hand to a Ruby or a Perl it starts: `RUBYOPT` for the libraries and load
    /// paths it names (`-r`, `-I`, `--require`; its other options that
    /// change nothing about what is loaded are let be), the others for the
    /// folders and files they name. A path outside the workspace, an option
    /// the guard cannot place and a value only known when it runs are code it
    /// does not read; `RAKEOPT` is rake's options, which it does not place.
    fn ruby_loaders(&mut self, unit: &Unit, key: &str) {
        // Windows reads the names of variables in any case, a POSIX machine
        // as written.
        let windows = unit.shell != Shell::Posix || self.resolver.windows_machine();
        // Each is read for every unit: at most as many as a line notes.
        let (over, over_other) = unit.argument_variables.ruby_overflow();
        if over || (over_other && windows) {
            self.add(Rule::Unknown, LOADS_THROUGH, None);
        }
        for (name, value) in unit.argument_variables.ruby_values() {
            self.ruby_loader_value(unit, key, name, value, windows);
            // The template runs in the unit, or in the body of the function
            // it calls.
            if name.eq_ignore_ascii_case("LOCATION")
                && (crate::launch::runs_template(key, &unit.args)
                    || (self.has_templates() && self.split.defines_function(key)))
            {
                self.location_template(value);
            }
        }
    }

    /// Whether a unit of the line runs a template task, found once (asked only
    /// of a call to a function).
    fn has_templates(&self) -> bool {
        self.templates.get().unwrap_or_else(|| {
            let found = self.split.units.iter().any(|unit| {
                unit.key()
                    .is_some_and(|key| crate::launch::runs_template(&key, &unit.args))
            });
            self.templates.set(Some(found));
            found
        })
    }

    /// The template `LOCATION`, which `value` is, runs where the line has a
    /// template task: a download when it is a URL, code the guard does not
    /// read otherwise (as `rails app:template` is judged where it starts, for
    /// a function that holds it or an action that runs later).
    fn location_template(&mut self, value: &Arg) {
        match value.known() {
            Some(text) if text.trim().is_empty() => {}
            Some(text) if is_fetched(text) => {
                self.add(Rule::RunDownloaded, Said::downloaded_script(), None);
            }
            Some(_) => self.add(Rule::Unknown, "runs code the guard does not read", None),
            None => self.add(Rule::Unknown, LOADS_THROUGH, Some(value)),
        }
    }

    /// One value `value` of the variable `name`, which a line gives a program
    /// (by setting it, or for rake as an argument, `rake NAME=VALUE`), read as
    /// [`Self::ruby_loaders`] reads every value; `windows` is whether the
    /// machine reads the names of variables in any case.
    fn ruby_loader_value(
        &mut self,
        unit: &Unit,
        key: &str,
        name: &str,
        value: &Arg,
        windows: bool,
    ) {
        let separator = if windows { ';' } else { ':' };
        let rake = crate::launch::runs_rake(key, &unit.args);
        let Some(loader) = crate::unit::ruby_loader(name, windows) else {
            return;
        };
        // `TEST` and `SPEC` name what rake's test tasks run, and are read by
        // no other program.
        if matches!(loader, "TEST" | "SPEC") {
            if !rake {
                return;
            }
            match value.known() {
                Some(text) if !has_shell_syntax(text) => {
                    self.runs_outside(unit, value, false, LOADS_OUTSIDE, false);
                }
                _ => self.add(Rule::Unknown, LOADS_THROUGH, Some(value)),
            }
            return;
        }
        let Some(text) = value.known() else {
            self.add(Rule::Unknown, LOADS_THROUGH, Some(value));
            return;
        };
        match loader {
            // Perl's options load modules, and its debugger variable is code:
            // neither is read.
            "PERL5OPT" | "PERL5DB" => {
                if !text.trim().is_empty() {
                    self.add(Rule::Unknown, PERL_LOADS, Some(value));
                }
            }
            "RAKEOPT" => {
                if rake && !text.trim().is_empty() {
                    self.add(Rule::Unknown, LOADS_THROUGH, Some(value));
                }
            }
            // The file RubyGems evaluates is a project (see
            // `launch::project_folders`).
            "RUBYGEMS_GEMDEPS" => {}
            // JRuby's and TruffleRuby's are read as `RUBYOPT` is: a
            // switch of theirs the guard cannot place (`-J…`) is unknown.
            "RUBYOPT" | "JRUBY_OPTS" | "TRUFFLERUBYOPT" => match rubyopt_loads(text) {
                None => self.add(Rule::Unknown, LOADS_THROUGH, Some(value)),
                Some(loads) => self.runs_loads(unit, &loads, separator),
            },
            // The options of rspec and of rake's test task, and of a JVM,
            // are many; only the ones that load code are read, and the
            // others change nothing about what is loaded.
            "SPEC_OPTS" | "RUBOCOP_OPTS" | "TESTOPTS" | "TESTOPT" | "TEST_OPTS" | "TEST_OPT" => {
                // rake's test task hands its value to `sh` in the line that
                // runs the tests, and its loader requires each word that is no
                // option.
                match &*self.option_loads(loader, text) {
                    Some(loads) => self.runs_loads(unit, loads, separator),
                    None => self.add(Rule::Unknown, LOADS_THROUGH, Some(value)),
                }
            }
            "JAVA_TOOL_OPTIONS" | "_JAVA_OPTIONS" | "JDK_JAVA_OPTIONS" | "JAVA_OPTS" => {
                match java_loads(text) {
                    Some(loads) => self.runs_loads(unit, &loads, separator),
                    None => self.add(Rule::Unknown, LOADS_THROUGH, Some(value)),
                }
            }
            _ => {
                let manager = loader == crate::unit::VERSION_MANAGER;
                // The folders of `nvm` and `sdkman` hold the scripts a
                // line sources and the shell functions `nvm` and `sdk`
                // run; no other program reads them.
                if manager
                    && crate::unit::manager_sources(name)
                    && !crate::unit::manager_reads(name, key)
                {
                    return;
                }
                let why = if manager {
                    MANAGER_OUTSIDE
                } else if matches!(loader, "PERL5LIB" | "PERLLIB") {
                    PERL_OUTSIDE
                } else {
                    LOADS_OUTSIDE
                };
                for path in text.split(separator).filter(|path| !path.is_empty()) {
                    // The folder a manager is in without the variable is
                    // no other one.
                    if manager && self.in_manager_home(unit, name, path) {
                        continue;
                    }
                    let path = Arg::Known(path.to_string());
                    self.runs_outside(unit, &path, false, why, true);
                }
            }
        }
    }

    /// What the options `text` of the loader `loader` (`SPEC_OPTS`,
    /// `RUBOCOP_OPTS`, or one of rake's test task) load, as [`spec_loads`]
    /// and the like give it, worked out once for the value: every command
    /// after it sees it, and a pattern in it is expanded to as many as
    /// [`MOST_OPTION_VALUES`] paths. The values kept are the last few: a line
    /// sees at most as many as it notes at once, so one that is dropped is
    /// worked out again only after as many other values were.
    fn option_loads(
        &mut self,
        loader: &'static str,
        text: &str,
    ) -> Rc<Option<Vec<(Load, String)>>> {
        if let Some(found) = self.option_loads.get(&(loader, text.to_string())) {
            return Rc::clone(found);
        }
        let loads = Rc::new(match loader {
            "SPEC_OPTS" => spec_loads(text),
            "RUBOCOP_OPTS" => option_loads("rubocop", text),
            _ => testopts_loads(text),
        });
        if self.option_loads.len() >= MOST_OPTION_VALUES {
            self.option_loads.clear();
        }
        self.option_loads
            .insert((loader, text.to_string()), Rc::clone(&loads));
        loads
    }

    /// The libraries, folders and files an option list loads, each as its
    /// [`Load`] and text: a library by name is one of the installed ones, a
    /// path or a folder outside the workspace is code the guard does not read
    /// (a temporary folder too), and a file or a folder is judged by where it
    /// is, whatever its spelling.
    fn runs_loads(&mut self, unit: &Unit, loads: &[(Load, String)], separator: char) {
        for (kind, load) in loads {
            // A library by name is one of the installed ones.
            if *kind == Load::Library && !ruby_path(load) {
                continue;
            }
            let parts: Vec<&str> = if *kind == Load::List {
                load.split(separator).collect()
            } else {
                vec![load.as_str()]
            };
            for part in parts.into_iter().filter(|part| !part.is_empty()) {
                let part = Arg::Known(part.to_string());
                self.runs_outside(unit, &part, false, LOADS_OUTSIDE, *kind != Load::File);
            }
        }
    }

    /// Whether `path`, the value of the version manager's variable `name`, is
    /// the folder the manager keeps its programs in by default, or in it
    /// (`$HOME/.pyenv`).
    fn in_manager_home(&self, unit: &Unit, name: &str, path: &str) -> bool {
        let Some(home) = crate::unit::manager_home(name) else {
            return false;
        };
        match (
            self.resolver.absolute(path, unit.shell),
            self.resolver.absolute(home, unit.shell),
        ) {
            (Some(path), Some(home)) => path.starts_with(home),
            _ => false,
        }
    }

    /// A shell or interpreter that runs a script the same line writes, so
    /// what it does is not in the line. PowerShell runs a file by `-File`
    /// (`pwsh`, a first word that is not a parameter, too) and
    /// `Invoke-Command -FilePath` (`Start-Job` and `Start-ThreadJob` take it
    /// the same), and a name with no extension may be the
    /// `.ps1` it tries first.
    #[expect(
        clippy::too_many_lines,
        reason = "logic over the line limit, to be split into named steps"
    )]
    fn write_then_run(&mut self, at: usize, unit: &Unit, key: &str) {
        // The folder ruby's `-C`, `-X` and `-x` move to, when only known when
        // it runs.
        if is_ruby(key) {
            let dirs = options(key, own_args(key, &unit.args)).dirs;
            // Each moves from where the one before it landed.
            let mut landed: Option<Arg> = None;
            for (at, dir) in dirs.iter().enumerate() {
                if at >= crate::launch::MOST_MOVES {
                    self.add(Rule::Unknown, LOADS_OUTSIDE, Some(dir));
                    break;
                }
                let dir = match &landed {
                    Some(_) => path::within(landed.as_ref(), dir, unit.shell),
                    None => dir.clone(),
                };
                if dir.known().is_none() {
                    self.add(Rule::Unknown, LOADS_OUTSIDE, Some(&dir));
                } else {
                    self.runs_outside(unit, &dir, true, LOADS_OUTSIDE, true);
                }
                landed = Some(dir);
            }
        }
        // The configuration file `gem` reads first is read as `GEMRC` is.
        if crate::launch::is_gem(key) {
            for file in crate::launch::gem_config_files(&unit.args) {
                self.runs_outside(unit, &file, false, LOADS_OUTSIDE, true);
            }
        }
        // The files, folders and libraries rake's options name.
        if let Some(args) = crate::launch::rake_arguments(key, &unit.args) {
            let read = crate::launch::rake_options(args);
            for path in read.paths {
                self.runs_outside(unit, &path, false, LOADS_OUTSIDE, true);
            }
            // `-g` (`--system`) loads the rakefiles of `~/.rake`.
            if read.system {
                self.add(Rule::Unknown, LOADS_OUTSIDE, None);
            }
            // `NAME=VALUE` is set in rake's own environment: a variable
            // Ruby loads code through is read as the line's own is, and
            // `TEST` and `SPEC` name the files the test tasks run.
            let windows = unit.shell != Shell::Posix || self.resolver.windows_machine();
            for (name, value) in &read.variables {
                self.ruby_loader_value(unit, key, name, value, windows);
            }
            // `-R` takes a list of folders.
            let separator = if unit.shell == Shell::Posix && !self.resolver.windows_machine() {
                ':'
            } else {
                ';'
            };
            for list in read.lists {
                let parts = match list.known() {
                    Some(text) => text
                        .split(separator)
                        .filter(|part| !part.is_empty())
                        .map(|part| Arg::Known(part.to_string()))
                        .collect(),
                    None => vec![list],
                };
                for part in parts {
                    self.runs_outside(unit, &part, false, LOADS_OUTSIDE, true);
                }
            }
        }
        // `rvm in DIR do CMD` reads the `.rvmrc` of DIR, which is a script.
        if key == "rvm" {
            if let Some(dir) = crate::launch::rvm_in(&unit.args) {
                self.runs_outside(unit, &dir, false, LOADS_OUTSIDE, true);
            }
        }
        // A gem given by its file is unpacked and its extensions built, and
        // a Ruby's definition file is a script.
        if crate::launch::is_gem(key) {
            for file in crate::launch::gem_local_files(&unit.args) {
                self.runs_outside(unit, &file, false, LOADS_OUTSIDE, false);
            }
        }
        if let Some(definition) = crate::launch::rbenv_definition(key, &unit.args) {
            self.runs_outside(unit, &definition, false, SCRIPT_OUTSIDE, false);
        }
        // The file `rails new --rc` reads its options from.
        if let Some(file) = crate::launch::rails_rc(key, &unit.args) {
            self.runs_outside(unit, &file, false, LOADS_OUTSIDE, false);
        }
        // The libraries, load paths and files of rspec's and rubocop's
        // options, and the spec files rspec runs, are code the guard does not
        // read where they are not the workspace's own.
        if let Some(read) = crate::launch::tool_loads(key, &unit.args) {
            let separator = if unit.shell == Shell::Posix && !self.resolver.windows_machine() {
                ':'
            } else {
                ';'
            };
            for library in read.libraries {
                // A library by name is one of the installed ones.
                if library.known().is_none_or(ruby_path) {
                    self.runs_outside(unit, &library, false, LOADS_OUTSIDE, true);
                }
            }
            for list in read.paths {
                let parts = match list.known() {
                    Some(text) => text
                        .split(separator)
                        .filter(|part| !part.is_empty())
                        .map(|part| Arg::Known(part.to_string()))
                        .collect(),
                    None => vec![list],
                };
                for part in parts {
                    self.runs_outside(unit, &part, false, LOADS_OUTSIDE, true);
                }
            }
            for place in read.places {
                self.runs_outside(unit, &place, false, LOADS_OUTSIDE, true);
            }
            // A folder that holds the workspace (`..`) is one of its own
            // projects' as far as the tool goes: it reads the configuration
            // and the specs of the folders it walks.
            for file in read.files {
                self.runs_outside(unit, &file, true, SCRIPT_OUTSIDE, true);
            }
        }
        let (files, why): (Vec<Arg>, &str) = match key {
            "powershell" | "pwsh" => (
                powershell_file(&unit.args).into_iter().collect(),
                SCRIPT_OUTSIDE,
            ),
            "invoke-command" | "start-job" | "start-threadjob"
                if unit.shell == Shell::PowerShell =>
            {
                let params = Params::read(&unit.args);
                let file = params
                    .values(&["filepath"])
                    .first()
                    .map(|file| (*file).clone());
                (file.into_iter().collect(), SCRIPT_OUTSIDE)
            }
            // A string that is one word is a path to a file it runs.
            "invoke-expression" if unit.shell == Shell::PowerShell => {
                let word = crate::launch::expression_script(&unit.args).filter(|script| {
                    script
                        .known()
                        .is_some_and(|text| !text.contains(char::is_whitespace))
                });
                (word.into_iter().cloned().collect(), SCRIPT_OUTSIDE)
            }
            // A module by its path loads the code in it.
            "import-module" if unit.shell == Shell::PowerShell => {
                let params = Params::read(&unit.args);
                let modules = params
                    .values(&["name"])
                    .into_iter()
                    .chain(params.positional.iter().copied())
                    .flat_map(|module| unit.list(module).unwrap_or_else(|| vec![module]))
                    .cloned()
                    .collect();
                (modules, "loads a module from outside the workspace")
            }
            _ => (Vec::new(), SCRIPT_OUTSIDE),
        };
        if !files.is_empty() {
            for file in &files {
                let before = self.found.len();
                self.runs_written(unit, file, unit.dir.as_deref());
                if self.found.len() == before {
                    self.extension_then_run(unit, file);
                }
                if self.found.len() == before {
                    self.runs_outside(unit, file, true, why, false);
                }
            }
            return;
        }
        let runner = is_shell(key)
            || is_interpreter(key)
            || key == "uv"
            || (unit.shell == Shell::Posix && matches!(key, "source" | "."));
        if !runner {
            return;
        }
        // `node -r ./s.js main.js`: a module loaded before the script runs as
        // the script does.
        let semicolon = unit.shell != Shell::Posix || self.resolver.windows_machine();
        // After a `-C`, what is relative is from the folder it moved to.
        let moved = crate::launch::ruby_moved(key, unit);
        for module in preloaded(key, &unit.args, unit.shell, semicolon) {
            self.runs_written(unit, &module, unit.dir.as_deref());
            // `ruby -r /tmp/x` and `-I /tmp -r x` load the file there, which
            // is not the workspace's own code: `-r/tmp/x` too.
            if loads_ruby_libraries(key) {
                let module = match moved {
                    Some(_) => path::within(moved.as_ref(), &module, unit.shell),
                    None => module,
                };
                self.runs_outside(unit, &module, false, LOADS_OUTSIDE, true);
            }
        }
        for script in script_operands(key, &unit.args, unit.shell) {
            let from_moved;
            let script: &Arg = match moved {
                Some(_) => {
                    from_moved = path::within(moved.as_ref(), &script, unit.shell);
                    &from_moved
                }
                None => &script,
            };
            // `bash /dev/fd/3 3< x` runs the file the line opens on the
            // descriptor.
            if let Some(number) = script
                .known()
                .and_then(|text| path::descriptor(text, unit.shell))
                .filter(|number| *number != 0)
            {
                let reads = if is_shell(key) || matches!(key, "source" | ".") {
                    Reads::Shell
                } else {
                    Reads::Interpreter
                };
                self.runs_descriptor(at, unit, script, number, reads);
                continue;
            }
            let before = self.found.len();
            self.runs_written(unit, script, unit.dir.as_deref());
            // `source` and `.` run the file in the shell itself, so a file
            // outside the workspace is judged as `bash FILE` judges it.
            if self.found.len() == before {
                self.runs_outside(unit, script, true, SCRIPT_OUTSIDE, false);
            }
        }
    }

    /// `unit`, the one at `at`, runs `script`, the descriptor `number`
    /// (`bash /dev/fd/3`): the file the redirect the shell uses opens on it
    /// (`3< install.sh`; of those that cover the unit, the one on the
    /// narrowest command or group, and of those the last), judged as `bash
    /// install.sh` is, and its input when that is what the redirect opens. A descriptor the command does
    /// not open a file on, one a here-document or a here-string fills, and
    /// one opened on another descriptor, were opened where the line does not
    /// show, so what they hold is only known when it runs; so is a file that
    /// is, and a download when it is a process substitution that downloads.
    fn runs_descriptor(&mut self, at: usize, unit: &Unit, script: &Arg, number: u64, reads: Reads) {
        let split = self.split;
        let index = self.descriptors.get_or_insert_with(|| {
            let mut last: HashMap<u64, HashMap<(usize, usize, usize), usize>> = HashMap::new();
            for (at, opening) in split.openings.iter().enumerate() {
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
        });
        // The one the shell uses: of those that cover the unit, the one on
        // the narrowest command or group (the shell opens a group's first,
        // and the command's own over it), and of those on the same, the
        // last.
        let opened = index.get(&number).and_then(|all| {
            all.iter()
                .rev()
                .map(|at| &split.openings[*at])
                .filter(|opening| opening.units.contains(&at))
                .min_by_key(|opening| opening.width)
        });
        // A file it opens for input; text, a copy or a close of another
        // descriptor, or a file opened for output, is not a script that is
        // on the line. Nor is any, when an `exec` with no command opened or
        // closed the descriptor in the shell itself: that is what the
        // commands after it get, whatever a group opened.
        let redirect = opened
            .and_then(|opening| opening.redirect)
            .map(|at| &split.redirects[at])
            .filter(|redirect| redirect.input && !split.reopened.contains(&number));
        let Some(redirect) = redirect else {
            self.add(Rule::Unknown, UNSEEN_SCRIPT, Some(script));
            return;
        };
        let file = &redirect.target;
        let Some(text) = file.known() else {
            if split.downloads.contains(file.text()) {
                self.add(Rule::RunDownloaded, Said::downloaded_script(), None);
            } else {
                self.add(Rule::Unknown, UNSEEN_SCRIPT, Some(file));
            }
            return;
        };
        if is_stdin(text) {
            self.reads(unit, reads);
        } else if path::descriptor(text, unit.shell).is_some() {
            self.add(Rule::Unknown, UNSEEN_SCRIPT, Some(file));
        } else {
            // The file is opened from where the shell opens the redirect: a
            // group's, before its commands move the line.
            let from: Vec<Option<&Arg>> = match opened {
                Some(opening) if !opening.from.is_empty() => {
                    opening.from.iter().map(Option::as_deref).collect()
                }
                _ => vec![unit.dir.as_deref()],
            };
            let before = self.found.len();
            for dir in from {
                self.runs_written(unit, file, dir);
                if self.found.len() == before {
                    let scope = Scope {
                        dir,
                        hidden: unit.hidden,
                    };
                    self.runs_outside_from(unit, scope, file, true, SCRIPT_OUTSIDE, false);
                }
                if self.found.len() != before {
                    break;
                }
            }
        }
    }

    /// A script a shell or an interpreter runs by its path from outside
    /// every workspace folder and temporary folder (`bash ~/.ssh/x`,
    /// `python3 /opt/x.py`): it is not the workspace's own code, which a
    /// script file in the workspace is, and the guard does not read it. A
    /// path only known when it runs is said so elsewhere. A library a Ruby
    /// is told to load first (`ruby -r /tmp/x`) is code the line does not
    /// show wherever it is, a temporary folder too (`temp_ok` is false).
    fn runs_outside(
        &mut self,
        unit: &Unit,
        script: &Arg,
        temp_ok: bool,
        why: &'static str,
        folder: bool,
    ) {
        self.runs_outside_from(unit, unit.scope(), script, temp_ok, why, folder);
    }

    /// [`Self::runs_outside`], for a path read from the folder `scope` says
    /// and not the one `unit` runs in (a file a redirect opens, which the
    /// shell does before the command it is on moves the line).
    fn runs_outside_from(
        &mut self,
        unit: &Unit,
        scope: Scope<'_>,
        script: &Arg,
        temp_ok: bool,
        why: &'static str,
        folder: bool,
    ) {
        // An init script is judged as the program it is.
        if script.known().is_some_and(settings::is_init_script) {
            return;
        }
        let place = self.place(unit.shell, scope, script, Access::Item);
        // A folder given as an argument is one of the workspace, not one that
        // holds it (`..`).
        let ours = matches!(
            place,
            Place::Inside
                | Place::Workspace { exact: true }
                | Place::Null
                | Place::Sensitive(_, milo_guards_core::Sensitivity::History)
        ) || (!folder && matches!(place, Place::Workspace { .. }))
            || (temp_ok && matches!(place, Place::Temp { .. } | Place::Unknown));
        // A script read from the line's input is what the rules of the
        // input judge (`runs commands read from its input`, a download piped
        // in); a library Ruby is told to load from it is not read by them.
        let input = temp_ok
            && matches!(
                script.known(),
                Some("/dev/stdin" | "/dev/fd/0" | "/proc/self/fd/0")
            );
        if !ours && !input {
            self.add(Rule::Unknown, why, Some(script));
        }
    }

    /// A program started by a path (`./x.sh`, `x/run`, `/tmp/x`) is that
    /// file run as the program, as `sh x.sh` runs it, so it is checked
    /// against the files the line writes the same way. A bare name is looked
    /// up in `PATH`, not in the folder, so it is not a file the line wrote;
    /// cmd looks in the working folder first, so a bare name there is the
    /// file when the line writes one of that name (not judged when it cannot
    /// be placed: `dir` and `echo` are programs of cmd, not files). For a
    /// Windows shell a name with no extension may be the file with one of
    /// the executable extensions (`a` runs `a.bat`), and PowerShell also
    /// tries `a.ps1` first. A script it runs by its path, from outside the
    /// workspace, is unknown as one `powershell -File` is given is, and
    /// the same when it is run by PowerShell's `&` or `.`: a path to a
    /// `.ps1`, `.psm1`, `.bat` or `.cmd`, however it is run, and a path with
    /// no extension run by `&` or `.`; in cmd a path to a `.bat` or `.cmd`.
    /// A program (`.exe`) outside the workspace is not judged, as `/opt/x`
    /// is not in a POSIX shell.
    fn program_then_run(&mut self, unit: &Unit) {
        let Some(program) = unit.program.known() else {
            return;
        };
        let by_path = program.contains(separators(unit.shell));
        if !by_path && unit.shell != Shell::Cmd {
            return;
        }
        let before = self.found.len();
        if by_path {
            self.runs_written(unit, &unit.program, unit.dir.as_deref());
            if self.found.len() != before {
                return;
            }
        } else if self.names_written(unit, program) {
            self.add_run_written(&unit.program);
            return;
        }
        self.extension_then_run(unit, &unit.program);
        // A script run by its path from outside the workspace is judged as
        // `powershell -File` judges it.
        if by_path && self.found.len() == before && runs_as_script(unit, program) {
            self.runs_outside(unit, &unit.program, true, SCRIPT_OUTSIDE, false);
        }
    }

    /// `script`, a name with no extension, run on a Windows shell: it may be
    /// the file the line writes with one of the executable extensions, and
    /// PowerShell tries `.ps1` first.
    fn extension_then_run(&mut self, unit: &Unit, script: &Arg) {
        let Some(name) = script.known() else {
            return;
        };
        let last = name.rsplit(separators(unit.shell)).next().unwrap_or(name);
        if unit.shell == Shell::Posix || last.contains('.') {
            return;
        }
        let first = (unit.shell == Shell::PowerShell).then_some(".ps1");
        if first
            .into_iter()
            .chain(WINDOWS_EXTENSIONS)
            .any(|extension| self.names_written(unit, &format!("{name}{extension}")))
        {
            self.add_run_written(script);
        }
    }

    /// Whether the line writes the file `name` names from where `unit` runs,
    /// or from any other folder the line may be in then (see
    /// [`Unit::elsewhere`] and [`Unit::stayed`]).
    fn names_written(&self, unit: &Unit, name: &str) -> bool {
        std::iter::once(unit.dir.as_deref())
            .chain(unit.elsewhere.iter().map(Option::as_deref))
            .chain(unit.stayed.iter().map(Option::as_deref))
            .any(|dir| {
                self.pattern_written(dir, name, unit.shell)
                    || self
                        .resolver
                        .file_key(dir, &Arg::Known(name.to_string()), unit.shell)
                        .is_some_and(|wanted| self.written.contains(&wanted))
            })
    }

    fn add_run_written(&mut self, script: &Arg) {
        self.add(
            Rule::Unknown,
            "runs a script the same line writes",
            Some(script),
        );
    }

    /// A program that starts a bash runs the file `BASH_ENV` names before
    /// that bash's own script, which the line does not show, and is unknown
    /// with the reason that the same line writes it when it does: a shell,
    /// and any program that may start one (`make` runs its recipes with the
    /// `SHELL` of its makefile, a script with a `#!/bin/bash` line, `git`
    /// its hooks). A POSIX `sh` runs the file `ENV` names the same way
    /// ([`startup::SH_SHELLS`]), when it may be interactive (see
    /// [`interactive`]). What starts nothing is a builtin that only prints,
    /// tests or sets a variable ([`STARTS_NOTHING`]), a program that starts
    /// no shell ([`STARTS_NO_SHELL`], see [`starts_no_shell`]), and in
    /// PowerShell and cmd a cmdlet or a built-in command (but `start` and
    /// `call`, which run a program); `key` is `None` for a program only
    /// known when it runs. A file that is the null device runs nothing.
    fn startup_then_run(&mut self, at: usize, unit: &Unit, key: Option<&str>) {
        if (unit.startup.is_empty() && self.split.startup.is_empty())
            || key.is_some_and(|key| STARTS_NOTHING.contains(&key))
            || (!self.respelled && starts_no_shell(unit))
        {
            return;
        }
        let own = match unit.shell {
            Shell::Posix => false,
            Shell::PowerShell => key
                .is_some_and(|key| crate::powershell::is_cmdlet(crate::powershell::canonical(key))),
            Shell::Cmd => key.is_some_and(|key| {
                !matches!(key, "start" | "call") && crate::cmd::is_built_in(key)
            }),
        };
        if own {
            return;
        }
        // The files the line sets for every shell it starts count wherever
        // the unit sits, as the files it writes do: an assignment is read
        // where it is written, and a trap action, the next pass of a loop or
        // a function body runs after it.
        // One finding of a file the line does not show says it of the unit:
        // a line may set many, and start many shells.
        let mut unshown = false;
        for entry in unit.startup.iter().chain(self.split.startup.iter()) {
            if entry.sh_only
                && !key.is_some_and(|key| startup::SH_SHELLS.contains(&key) && interactive(unit))
            {
                continue;
            }
            // `BASH_ENV=/dev/stdin` is the shell's input run as a script, as
            // `bash /dev/stdin` is.
            if entry.file.known().is_some_and(is_stdin) {
                self.reads(unit, Reads::Shell);
                continue;
            }
            // `BASH_ENV=/dev/fd/3 bash -c true 3< x` runs the file the line
            // opens on the descriptor.
            if let Some(number) = entry
                .file
                .known()
                .and_then(|file| path::descriptor(file, unit.shell))
            {
                self.runs_descriptor(at, unit, &entry.file, number, Reads::Shell);
                continue;
            }
            if entry
                .file
                .known()
                .is_some_and(|file| path::null_device(file, Shell::Posix))
            {
                continue;
            }
            let before = self.found.len();
            self.runs_written(unit, &entry.file, unit.dir.as_deref());
            // A name an expansion made (`$PWD/e.sh`) is the file where the
            // line assigned it, whatever folder the shell runs from.
            if entry.expanded && entry.assigned.as_deref() != unit.dir.as_deref() {
                self.runs_written(unit, &entry.file, entry.assigned.as_deref());
            }
            if self.found.len() == before && !unshown {
                unshown = true;
                self.add(
                    Rule::Unknown,
                    "starts a shell that first runs a file the line does not show",
                    Some(&entry.file),
                );
            }
        }
    }

    /// `unit` runs `script`, from `dir`: say so when the line writes it, or
    /// may. From where `unit` runs, it is also judged from every other folder
    /// the line may be in then (see [`Unit::elsewhere`] and
    /// [`Unit::stayed`]): a `cd` that may not have run, or failed, after the
    /// line wrote the file, may have left it where the file is.
    fn runs_written(&mut self, unit: &Unit, script: &Arg, dir: Option<&Arg>) {
        let (others, stayed): (&[Dir], &[Dir]) = if dir == unit.dir.as_deref() {
            (&unit.elsewhere, &unit.stayed)
        } else {
            (&[], &[])
        };
        for from in
            std::iter::once(dir).chain(others.iter().chain(stayed.iter()).map(Option::as_deref))
        {
            let before = self.found.len();
            self.runs_written_from(unit, script, from);
            if self.found.len() != before {
                return;
            }
        }
    }

    /// `unit` runs `script`, with the line in `dir`: say so when the line
    /// writes it, or may.
    fn runs_written_from(&mut self, unit: &Unit, script: &Arg, dir: Option<&Arg>) {
        // A script path the guard cannot place (after a `cd` to somewhere
        // unknown, or on a drive whose directory is) may be the one the line
        // writes; a line that writes nothing has no script to be.
        if (!self.written.is_empty() || self.unplaced_write)
            && path::within(dir, script, unit.shell).is_unknown()
        {
            self.add(
                Rule::Unknown,
                "runs a script only known when it runs",
                Some(script),
            );
            return;
        }
        if script
            .known()
            .is_some_and(|text| self.pattern_written(dir, text, unit.shell))
        {
            self.add_run_written(script);
            return;
        }
        let Some(wanted) = self.resolver.file_key(dir, script, unit.shell) else {
            return;
        };
        if self.written.contains(&wanted) {
            self.add_run_written(script);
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

/// The parameters of a listing stage: `Get-ChildItem` has switch aliases that
/// a prefix of a value parameter would take the folder for.
fn read_listing(unit: &Unit) -> Params<'_> {
    match unit.key().as_deref() {
        Some("get-childitem") => Params::read_listing(&unit.args),
        Some("get-item") => Params::read_item_listing(&unit.args),
        _ => Params::read(&unit.args),
    }
}

/// Whether a PowerShell listing is `-Force` or `-Hidden` (`-ah`), or has an
/// `-Attributes` value that may name hidden files (any it cannot read does),
/// which hands on the hidden files and folders (`.git`) as well.
fn lists_hidden(unit: &Unit) -> bool {
    if unit.shell != Shell::PowerShell
        || !matches!(unit.key().as_deref(), Some("get-childitem" | "get-item"))
    {
        return false;
    }
    let params = read_listing(unit);
    // The rest of a list (`-Attributes Directory,Hidden`) is a positional.
    let list_holds = |arg: &Arg| arg.known().is_none_or(holds_hidden);
    params.named.iter().any(|(name, value)| {
        (name.len() > 1 && "force".starts_with(name.as_str()))
            || "hidden".starts_with(name.as_str())
            || name == "ah"
            || ("attributes".starts_with(name.as_str())
                && (value.is_none_or(list_holds)
                    || params.positional.iter().any(|arg| list_holds(arg))))
    })
}

/// Whether an `-Attributes` value (`Hidden`, `h`, `!Directory+Hidden`,
/// `Directory,Hidden`) has a term that begins like `Hidden`, in any case.
fn holds_hidden(text: &str) -> bool {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .any(|term| term.starts_with(['h', 'H']))
}

/// `name` inside the folder a listing of `text` hands on: the folder's last
/// part, a wildcard or not, is read as the folder itself.
fn inside(text: &str, name: &str) -> String {
    let last = text.rfind(['/', '\\']).map_or(0, |at| at + 1);
    let folder = if glob::has_wildcard(&text[last..]) {
        &text[..last]
    } else {
        text
    };
    let separator = if folder.is_empty() || folder.ends_with(['/', '\\']) {
        ""
    } else {
        "/"
    };
    format!("{folder}{separator}{name}")
}

/// The hidden files of a folder a listing hands on whole, read as `.*`.
fn hidden_files_of(arg: Arg) -> Arg {
    match &arg {
        Arg::Known(text) => Arg::Known(inside(path::whole_folder(text).unwrap_or(text), ".*")),
        _ => arg,
    }
}

/// A pattern a hidden listing is filtered by, and whether it is a `-Filter`
/// value, which Windows PowerShell hands to the file system's own matching.
struct Pattern {
    arg: Arg,
    filter: bool,
}

/// The hidden files a `-Force` or `-Hidden` listing with a filter hands on:
/// each pattern as written, and `.git` itself when the pattern can match it
/// (`*`, `.g*`, `.git`). A `-Filter` is matched by the file system against
/// the 8.3 short name too, so one that can match `GIT~1` (`g*`, `*~1`,
/// `?????`) hands on `.git` as well; `-Include` is matched against the long
/// name only. When the listing recurses, the folders below are searched too,
/// so `.git` is handed on when a pattern can match one of the names it holds:
/// a top-level entry or a well-known file (`config` finds `.git\config`), a
/// well-known folder (`pack`, `heads`, `tags`, `remotes`, `origin`), or an
/// object by the shape of its name (`??` finds a loose object's folder, `1*` a
/// loose object or a pack). A pattern that is not known hands on every hidden
/// folder. What the pattern keeps that is not hidden is judged as
/// written, so `*.tmp` stays the files of the folder.
fn hidden_matches(places: &[Arg], patterns: &[Pattern], recurses: bool) -> Vec<Arg> {
    let mut found = Vec::new();
    if patterns.is_empty() {
        return found;
    }
    // Every place is matched with every pattern, and each path is resolved:
    // a long list of both is not read, and is handed on as unknown.
    if places.len().saturating_mul(patterns.len()) > MAX_HIDDEN_MATCHES {
        return vec![Arg::Unknown("<hidden listing>".to_string())];
    }
    for place in places {
        let Arg::Known(folder) = place else {
            continue;
        };
        for pattern in patterns {
            match &pattern.arg {
                Arg::Known(text) => {
                    // The resolver reads a wildcard with a `~` (`*~1`) as
                    // possibly a short name, which `-Include` never matches.
                    let written = if pattern.filter {
                        text.clone()
                    } else {
                        long_names_only(text)
                    };
                    found.push(Arg::Known(inside(folder, &written)));
                    // A `-Filter` is the file system's own matching: cmd's
                    // wildcards, the short name and all. `-Include` is
                    // PowerShell's, against the long name.
                    let names_git = if pattern.filter {
                        glob::can_match_git_folder(text)
                    } else {
                        glob::matches(text, ".git", Flavour::Windows, true)
                    };
                    let reaches_below = recurses
                        && if pattern.filter {
                            glob::can_match_git_entry(text, Flavour::Windows)
                        } else {
                            glob::can_match_git_entry_powershell(text)
                        };
                    if names_git || reaches_below {
                        found.push(Arg::Known(inside(folder, ".git")));
                    }
                }
                other => {
                    found.push(other.clone());
                    if recurses {
                        found.push(Arg::Known(inside(folder, ".*")));
                    }
                }
            }
        }
    }
    found
}

/// An `-Include` pattern written so the resolver reads it against long names
/// only: each `~` of a wildcard is put in a class (`*~1` is `*[~]1`), so it is
/// no longer a pattern for an 8.3 short name (`GIT~1`), which `-Include` is
/// never matched against. It picks the same long names. A text with no
/// wildcard, or with a class of its own (a `~` there is a member, and is not
/// to be put in another class), is as written.
fn long_names_only(text: &str) -> String {
    if glob::has_wildcard(text) && !text.contains('[') {
        text.replace('~', "[~]")
    } else {
        text.to_string()
    }
}

/// The most places times patterns a hidden listing is matched for; more is not
/// read, as every pair is a path to resolve.
const MAX_HIDDEN_MATCHES: usize = 256;

/// The paths a listing stage hands on.
fn listed(unit: &Unit) -> Option<Vec<Arg>> {
    if unit.key()?.as_str() == "find" && unit.shell == Shell::Posix {
        return Some(find_targets(&unit.args));
    }
    // What a hidden listing's filter may name, and whether it recurses.
    let mut patterns: Vec<Pattern> = Vec::new();
    let mut recurses = false;
    let (mut places, filtered): (Vec<Arg>, bool) = match unit.key()?.as_str() {
        "ls" if unit.shell != Shell::PowerShell => (
            operands(&unit.args, &[]).into_iter().cloned().collect(),
            false,
        ),
        "dir" if unit.shell == Shell::Cmd => {
            (plain(&unit.args).into_iter().cloned().collect(), false)
        }
        "get-childitem" | "get-item" => {
            let params = read_listing(unit);
            let mut places: Vec<Arg> = params
                .values(&["path", "literalpath"])
                .into_iter()
                .cloned()
                .collect();
            let has_path = !places.is_empty();
            places.extend(params.positional.iter().map(|arg| (*arg).clone()));
            let include = params.values(&["include"]);
            let pattern = |filter: bool| {
                move |arg: &Arg| Pattern {
                    arg: arg.clone(),
                    filter,
                }
            };
            patterns.extend(params.values(&["filter"]).into_iter().map(pattern(true)));
            patterns.extend(include.iter().copied().map(pattern(false)));
            let mut filtered = !patterns.is_empty();
            if lists_hidden(unit) {
                // `-Include a,b` and `-Attributes Directory,Hidden` leave
                // `b` among the positionals: it is not known to be a place,
                // so the folder listed is a place too, and what is left of
                // an `-Include` list is a pattern as well.
                let list = !include.is_empty()
                    || params
                        .named
                        .iter()
                        .any(|(name, _)| "attributes".starts_with(name.as_str()));
                if list && !has_path && !params.positional.is_empty() {
                    places.push(Arg::Known(".".to_string()));
                }
                if !include.is_empty() {
                    patterns.extend(params.positional.iter().copied().map(pattern(false)));
                }
            } else {
                // A listing that hands on no hidden file keeps its reading:
                // a filter or `-Exclude` narrows it to files inside the
                // folder, which `found_by` reads.
                patterns.clear();
                filtered |= !params.values(&["exclude"]).is_empty();
            }
            recurses = params.named.iter().any(|(name, _)| {
                "recurse".starts_with(name.as_str())
                    || "depth".starts_with(name.as_str())
                    || name == "s"
            });
            (places, filtered)
        }
        _ => return None,
    };
    if places.is_empty() {
        places.push(Arg::Known(".".to_string()));
    }
    let extra = hidden_matches(&places, &patterns, recurses);
    let whole = unit.key()?.as_str() != "get-item";
    let mut found = found_by(places, filtered, recurses, whole);
    found.extend(extra);
    Some(found)
}

/// Whether the stage at `index` of `pipeline` is one PowerShell command that
/// hands on only some of the objects it is handed, unchanged:
/// `Where-Object`, `Sort-Object`, a `Select-Object` that only picks (see
/// [`Between::select`]) and `Get-Unique` (see [`Checker::source_stage`]).
fn passes_on(
    split: &Split,
    stages: &HashMap<(usize, usize), Vec<usize>>,
    pipeline: usize,
    index: usize,
) -> bool {
    let Some([only]) = stages.get(&(pipeline, index)).map(Vec::as_slice) else {
        return false;
    };
    let Some(unit) = split.units.get(*only) else {
        return false;
    };
    if unit.shell != Shell::PowerShell {
        return false;
    }
    match unit.key().as_deref() {
        Some("where-object" | "sort-object" | "sort" | "get-unique" | "gu") => true,
        Some("select-object" | "select") => Between::select(&unit.args) == Between::Narrows,
        _ => false,
    }
}

/// What a listing of `places` finds, as paths the resolver reads.
fn found_by(places: Vec<Arg>, filtered: bool, recurses: bool, whole: bool) -> Vec<Arg> {
    places
        .into_iter()
        .flat_map(|place| match place {
            Arg::Known(text) => path::listed(&text, filtered, recurses, whole)
                .into_iter()
                .map(Arg::Known)
                .collect(),
            other => vec![other],
        })
        .collect()
}

/// A destination given by `-t`, which is a folder: spelled with a trailing
/// separator, so that what lands in it is read as landing in a folder.
fn folder(arg: &Arg) -> Arg {
    match arg {
        Arg::Known(text) if !text.ends_with('/') => Arg::Known(format!("{text}/")),
        other => other.clone(),
    }
}

/// The options of `cp`, `install`, `mv` and `ln` that take a value, which is
/// not an operand.
/// The name a copied source lands as when the line shows none of its own:
/// a folder's contents (`.`, `..`), the home folder and the root. It may
/// be any name.
const CONTENTS: &str = ".";

const COPY_VALUED: [&str; 8] = [
    "-S", "--suffix", "-m", "--mode", "-o", "--owner", "-g", "--group",
];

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

/// `mv`/`cp`-style operands: the sources and the destination, with `-t
/// DIR` (`-tDIR`, `--target-directory[=]DIR`) naming the destination when
/// given. The value of an option that may split into words when it runs
/// (`-S $X`, see [`may_split`]) is an operand too, since a word after the
/// first is one.
fn sources_and_destination<'a>(
    args: &'a [Arg],
    takes_value: &[&str],
    shell: Shell,
) -> (Vec<&'a Arg>, Option<Arg>) {
    let mut operands = Vec::new();
    let mut target = None;
    let mut options = true;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known().filter(|_| options) else {
            match unread_target(arg, shell).filter(|_| options) {
                Some(dir) => target = Some(dir),
                None => operands.push(arg),
            }
            continue;
        };
        let mut value = |value: Option<&'a Arg>| {
            operands.extend(value.filter(|value| may_split(value, shell)));
            value
        };
        if text == "--" {
            options = false;
        } else if text == "-t" || text == "--target-directory" {
            target = value(iter.next()).map(folder);
        } else if let Some(dir) = text.strip_prefix("--target-directory=") {
            target = Some(folder(&Arg::Known(dir.to_string())));
        } else if takes_value.contains(&text) {
            value(iter.next());
        } else if text.starts_with("--") {
        } else if let Some(bundle) = text.strip_prefix('-').filter(|bundle| !bundle.is_empty()) {
            // `-t` in a bundle (`cp -rt DIR`) takes the rest of the bundle,
            // or the next argument when it ends the bundle.
            if let Some(at) = bundle.find('t') {
                let rest = &bundle[at + 1..];
                target = if rest.is_empty() {
                    value(iter.next()).map(folder)
                } else {
                    Some(folder(&Arg::Known(rest.to_string())))
                };
            }
        } else {
            operands.push(arg);
        }
    }
    if target.is_some() {
        return (operands, target);
    }
    match operands.split_last() {
        Some((destination, sources)) if !sources.is_empty() => {
            (sources.to_vec(), Some((*destination).clone()))
        }
        _ => (Vec::new(), None),
    }
}

/// The destination folder an argument only known when it runs names, when
/// its readable start is `-t` given its value (`--target-directory=$T`,
/// `--target-directory="$T"`, `-t"$T"`, `-rt$T`): a folder only known when
/// it runs, the value as written.
fn unread_target(arg: &Arg, shell: Shell) -> Option<Arg> {
    let start = unknown_start(arg, shell)?;
    let written = arg.text();
    let value = if start.starts_with("--target-directory=") {
        written.split_once('=')?.1
    } else {
        let bundle = start
            .strip_prefix('-')
            .filter(|bundle| !bundle.starts_with('-'))?;
        let letters = bundle.find('t')?;
        if !bundle[..letters].chars().all(|c| c.is_ascii_alphabetic()) {
            return None;
        }
        written.split_once('t')?.1
    };
    Some(Arg::Unknown(value.to_string()))
}

/// The files a unit writes, for matching a script the line then runs. Only
/// the files it names: whether it also writes files it does not name (a
/// copy past [`MAX_LANDING_BYTES`], an item handed on) is read for every
/// unit of the line by [`Checker::note_writes`], from [`written_with`], and
/// makes a later run of any file risky, wherever the line may be.
pub(crate) fn written_by(unit: &Unit) -> Vec<Arg> {
    written_with(unit, None).0
}

/// [`written_by`], with `handed`, which gives what the stage before hands
/// `unit` on: a `Copy-Item` or `Move-Item` given no path copies those items
/// (without it, items only known when it runs). Also whether it writes a
/// file it does not name: an item handed on that the guard cannot name.
fn written_with(unit: &Unit, handed: Option<&dyn Fn() -> Vec<Arg>>) -> (Vec<Arg>, bool) {
    let Some(key) = unit.key() else {
        return (Vec::new(), false);
    };
    if matches!(key.as_str(), "copy-item" | "move-item") {
        return copy_written(unit, handed);
    }
    let args = unit.args.as_slice();
    let written = match key.as_str() {
        // In PowerShell a bare `curl` or `wget` is `Invoke-WebRequest`; the
        // key is `curl` only for the program itself (`curl.exe`).
        "curl" | "wget" => downloads_to(&key, args),
        "aria2c" | "http" | "https" | "xh" | "bitsadmin" | "start-bitstransfer" => {
            files::saved_to(&key, args)
        }
        "certutil" => certutil_writes(args),
        "invoke-webrequest" | "invoke-restmethod" => Params::read(args)
            .values(&["outfile"])
            .into_iter()
            .cloned()
            .collect(),
        "cp" | "install" | "mv" | "ln" if unit.shell != Shell::PowerShell => {
            let (sources, destination) = sources_and_destination(args, &COPY_VALUED, unit.shell);
            return destination.map_or_else(
                || (Vec::new(), false),
                |destination| into_folder(&destination, &sources),
            );
        }
        "tee" if unit.shell != Shell::PowerShell => {
            operands(args, &[]).into_iter().cloned().collect()
        }
        "set-content" | "add-content" | "out-file" | "tee-object" => content_files(args),
        "new-item" => new_item_files(args),
        "dd" => dd_outputs(args, unit.shell),
        _ => Vec::new(),
    };
    (written, false)
}

/// The files a `Copy-Item` or `Move-Item` writes, as [`written_with`] reads
/// them.
fn copy_written(unit: &Unit, handed: Option<&dyn Fn() -> Vec<Arg>>) -> (Vec<Arg>, bool) {
    let params = Params::read(&unit.args);
    let mut sources = files::named_lists(unit, &params, &["path", "literalpath"]);
    // A list is one position (`Copy-Item a.ps1,b.ps1`).
    let mut positional = files::positionals(unit, &params).into_iter();
    // `Copy-Item a b` is `-Path a -Destination b`: a positional is the
    // source first, then the destination, each only where no parameter
    // names it.
    if sources.is_empty() {
        sources.extend(positional.next().unwrap_or_default());
    }
    // With no path, the items the stage before hands on.
    let piped: Vec<Arg> = if sources.is_empty() && unit.stage.is_some_and(|stage| stage.index > 0) {
        handed.map_or_else(
            || vec![Arg::Unknown("<input>".to_string())],
            |handed| handed(),
        )
    } else {
        Vec::new()
    };
    sources.extend(piped.iter());
    // With no destination the item goes to the folder the line is in.
    let here = Arg::Known(".".to_string());
    let destination = params
        .values(&["destination"])
        .first()
        .copied()
        .or_else(|| positional.next().and_then(|list| list.first().copied()))
        .or_else(|| (!sources.is_empty()).then_some(&here));
    let unnamed = piped.iter().any(|item| item.known().is_none());
    let (written, unlisted) = destination.map_or_else(
        || (Vec::new(), false),
        |destination| into_folder(&or_here(destination), &sources),
    );
    (written, unnamed || unlisted)
}

/// The files `dd` writes: the value of each `of=` operand, and a file only
/// known when it runs for each operand that may be one: an `of=` whose value
/// is only known then (`of=$DISK`, `of="$(…)"`), an operand wholly only known
/// then (`"$OUT"`), and one that may split into words when it runs
/// (`bs=$B`, see [`may_split`]), any of which may be an `of=`. An `of=` whose
/// value is a string with an expansion in it stays one in a POSIX shell, so
/// that a name below a folder only known when it runs is read as a name there
/// (`of=$X/.ssh/authorized_keys`); the other shells' words are read from
/// their source text.
pub(crate) fn dd_outputs(args: &[Arg], shell: Shell) -> Vec<Arg> {
    args.iter()
        .filter_map(|arg| {
            let readable = match arg {
                Arg::Known(text) => {
                    return text
                        .strip_prefix("of=")
                        .map(|file| Arg::Known(file.to_string()));
                }
                Arg::Null => return None,
                Arg::Unknown(text) | Arg::Template { text, .. } => text.as_str(),
                Arg::Input => "",
            };
            let key = readable
                .split_once('=')
                .map(|(key, _)| key)
                .filter(|key| !key.is_empty() && key.bytes().all(|b| b.is_ascii_alphabetic()));
            let written = arg.text();
            match key {
                Some("of") => Some(match arg {
                    Arg::Template { text, source, runs } if shell == Shell::Posix => {
                        Arg::Template {
                            text: text.strip_prefix("of=").unwrap_or(text).to_string(),
                            source: source.strip_prefix("of=").unwrap_or(source).into(),
                            runs: *runs,
                        }
                    }
                    _ => Arg::Unknown(written.strip_prefix("of=").unwrap_or(written).to_string()),
                }),
                Some(_) if !may_split(arg, shell) => None,
                _ => Some(Arg::Unknown(written.to_string())),
            }
        })
        .collect()
}

/// The files `Set-Content`, `Add-Content`, `Out-File` and `Tee-Object`
/// write: the one `-Path`, `-LiteralPath` or `-FilePath` names, or, with none
/// given, the first operand (`Set-Content i.ps1 x`). The parser hands a list
/// of paths (`a.ps1,b.ps1`) over as separate words, which cannot be told from
/// a file and its value (`a.txt x.ps1`): so any other operand is a file too
/// (one only known when it runs as well: `Set-Content a.txt,$x y` names a
/// file that cannot be placed, see [`writes_by_cmdlet`]), and so is any
/// operand when a parameter the guard cannot tell takes a value or not may
/// have taken the first.
fn content_files(args: &[Arg]) -> Vec<Arg> {
    let params = Params::read(args);
    let mut files: Vec<Arg> = params
        .values(&["path", "literalpath", "filepath"])
        .into_iter()
        .cloned()
        .collect();
    let unclear = params.unclear();
    for (at, operand) in params.positional.iter().enumerate() {
        let first = at == 0 && files.is_empty();
        if first || unclear || is_name(operand) {
            files.push((*operand).clone());
        }
    }
    files
}

/// Whether `arg` is a word that can be a file's name: one the guard reads, or
/// one only known when it runs. Not the pipeline's input or `$null`.
fn is_name(arg: &Arg) -> bool {
    matches!(arg, Arg::Known(_) | Arg::Unknown(_) | Arg::Template { .. })
}

/// The cmdlets whose files [`written_by`] reads from their operands, where a
/// word in a list of paths is not told from a value: a file one of them names
/// only when it runs may be any file.
fn writes_by_cmdlet(unit: &Unit) -> bool {
    matches!(
        unit.key().as_deref(),
        Some("set-content" | "add-content" | "out-file" | "tee-object" | "new-item")
    )
}

/// The most files `New-Item` is read to create at once: each path is made with
/// each name, so a line of many of both is read as one file that is not
/// known.
const MAX_NEW_ITEMS: usize = 64;

/// The files `New-Item` creates: its path (named, or the first operand), or,
/// with `-Name`, each name inside that folder (the working folder when no
/// path is given). Any other operand is one more path, or one more name (a
/// list is handed over as separate words). A part only known when it runs is
/// kept as it is: the file cannot be placed, and any run of a script on the
/// line is judged for it (see [`writes_by_cmdlet`]).
fn new_item_files(args: &[Arg]) -> Vec<Arg> {
    let params = Params::read(args);
    let mut folders = params.values(&["path", "literalpath"]);
    let mut names = params.values(&["name"]);
    let mut operands = params.positional.iter().copied();
    if names.is_empty() {
        if folders.is_empty() {
            folders.extend(operands.next());
        }
        folders.extend(operands.filter(|operand| is_name(operand)));
        return folders.into_iter().cloned().collect();
    }
    // With `-Name` the first operand is the folder, or the first of a list
    // of names: it is read as both when no `-Path` says which.
    let here = Arg::Known(".".to_string());
    if folders.is_empty() {
        folders.push(&here);
        folders.extend(operands.clone().next());
    }
    names.extend(operands.filter(|operand| is_name(operand)));
    if folders.len().saturating_mul(names.len()) > MAX_NEW_ITEMS {
        return vec![Arg::Unknown("the files New-Item creates".to_string())];
    }
    let mut files = Vec::new();
    for folder in folders {
        for name in &names {
            match (folder, name) {
                (Arg::Known(folder), Arg::Known(name)) => {
                    let folder = folder.trim_end_matches(['/', '\\']);
                    files.push(Arg::Known(format!("{folder}/{name}")));
                }
                (Arg::Known(_), unknown) => files.push((*unknown).clone()),
                (unknown, _) => files.push(unknown.clone()),
            }
        }
    }
    files
}

/// A `$null` destination of `Copy-Item` or `Move-Item` is no destination, so
/// the item goes to the folder the line is in.
fn or_here(destination: &Arg) -> Arg {
    match destination {
        Arg::Null => Arg::Known(".".to_string()),
        other => other.clone(),
    }
}

/// What a copy to `destination` writes: the destination itself, or, as a
/// folder, each source's name inside it, each name once (a name given twice
/// is the one file). Also whether it writes files it does not name: more
/// names, with the folder in front of each, than [`landings_in_bound`]
/// reads, which may be any file of the folder.
fn into_folder(destination: &Arg, sources: &[&Arg]) -> (Vec<Arg>, bool) {
    let mut written = vec![destination.clone()];
    if let Arg::Known(folder) = destination {
        let folder = folder.trim_end_matches(['/', '\\']);
        let mut seen = HashSet::new();
        let names: Vec<&str> = sources
            .iter()
            .filter_map(|source| {
                source
                    .known()
                    .and_then(|path| path.rsplit(['/', '\\']).next())
                    .filter(|name| !name.is_empty())
            })
            .filter(|name| seen.insert(*name))
            .collect();
        if !landings_in_bound(folder, &names) {
            return (written, true);
        }
        for name in names {
            written.push(Arg::Known(format!("{folder}/{name}")));
        }
    }
    (written, false)
}

/// Whether the paths `names` land at in `folder`, each the folder and a
/// name, add up to no more than [`MAX_LANDING_BYTES`].
fn landings_in_bound(folder: &str, names: &[&str]) -> bool {
    names
        .iter()
        .map(|name| folder.len().saturating_add(name.len()).saturating_add(1))
        .try_fold(0_usize, |total, each| {
            Some(total.saturating_add(each)).filter(|total| *total <= MAX_LANDING_BYTES)
        })
        .is_some()
}

/// The most bytes the paths the files of one copy, move or link land at may
/// add up to, each the folder they go into and a name, before they are not
/// read one by one: each is placed whole, so a line of thousands of names
/// into a folder thousands of bytes long (well inside the longest line)
/// would place gigabytes, and take seconds. A real copy names a few files
/// into a short folder; past the bound a copy is `unreadable`, `names too
/// many paths to read`, and what it writes may be any file of the folder.
/// The copies followed for a secret the line sends are held to it too (see
/// `copied_by` in `send.rs`).
const MAX_LANDING_BYTES: usize = 256 * 1024;

/// The files `curl` or `wget` downloads into: `curl -o FILE` (also at the
/// end of a bundle, `-fsSLo FILE`), `curl -O` and plain `wget` (the URL's
/// last part), `wget -O FILE` (`-qO FILE`) and `-P DIR`.
fn downloads_to(key: &str, args: &[Arg]) -> Vec<Arg> {
    // curl's `--expand-output` is `--output`, its value as it is where it runs.
    let args = &expanded(key, args);
    // curl's short options that take no value: only after these does an
    // `o` or `O` in a bundle start an option, not a value's letters.
    const CURL_FLAGS: &str = "sSLfkviI#N46ORZjlnqgGaBp";
    let (output, remote_flag, flags) = if key == "curl" {
        ('o', 'O', CURL_FLAGS)
    } else {
        ('O', '\0', "qvnNcrkpSxdFmb4")
    };
    let mut files = Vec::new();
    let mut remote = key == "wget";
    let mut prefix: Option<Arg> = None;
    let mut folder: Option<Arg> = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else { continue };
        match text {
            "--output" | "--output-document" => {
                files.extend(iter.next().cloned());
                remote = false;
            }
            "--remote-name" | "--remote-name-all" => remote = true,
            "-P" | "--directory-prefix" => prefix = iter.next().cloned(),
            // curl saves every file it names in this folder (`-o x`, `-O`).
            "--output-dir" if key == "curl" => {
                folder = iter.next().cloned();
            }
            _ => {
                if let Some(file) = text
                    .strip_prefix("--output=")
                    .or_else(|| text.strip_prefix("--output-document="))
                {
                    files.push(Arg::Known(file.to_string()));
                    remote = false;
                } else if let Some(dir) = text.strip_prefix("--directory-prefix=") {
                    prefix = Some(Arg::Known(dir.to_string()));
                } else if let Some(dir) =
                    text.strip_prefix("--output-dir=").filter(|_| key == "curl")
                {
                    folder = Some(Arg::Known(dir.to_string()));
                } else if let Some(bundle) = text
                    .strip_prefix('-')
                    .filter(|bundle| !bundle.starts_with('-'))
                {
                    for (at, letter) in bundle.char_indices() {
                        if letter == remote_flag {
                            remote = true;
                        } else if letter == 'P' && key == "wget" {
                            let rest = &bundle[at + 1..];
                            prefix = if rest.is_empty() {
                                iter.next().cloned()
                            } else {
                                Some(Arg::Known(rest.to_string()))
                            };
                            break;
                        } else if letter == output {
                            let rest = &bundle[at + 1..];
                            if rest.is_empty() {
                                files.extend(iter.next().cloned());
                            } else {
                                files.push(Arg::Known(rest.to_string()));
                            }
                            remote = false;
                            break;
                        } else if !flags.contains(letter) {
                            break;
                        }
                    }
                }
            }
        }
    }
    if remote {
        // What each address is saved as, in the folder `-P` names: its last
        // part, or `index.html` when it has none. An address only known when
        // it runs, or the addresses of a file `-i` reads, are saved as names
        // only known when it runs: the folder is written to.
        let mut unnamed = key == "wget" && has_input_file(args);
        let mut names = Vec::new();
        for url in addresses(key, args) {
            match url {
                Some(url) => names.push(address_name(&url)),
                None => unnamed = true,
            }
        }
        let joined = |name: &str| match &prefix {
            None => Arg::Known(name.to_string()),
            Some(dir) => match dir.known() {
                Some(dir) => Arg::Known(format!("{dir}/{name}")),
                None => Arg::Unknown(format!("{}/{name}", dir.text())),
            },
        };
        files.extend(names.iter().map(|name| joined(name)));
        if unnamed {
            if let Some(dir) = &prefix {
                files.push(match dir.known() {
                    Some(dir) => Arg::Known(format!("{dir}/")),
                    None => Arg::Unknown(format!("{}/", dir.text())),
                });
            }
        }
    }
    files.retain(|file| file.known() != Some("-"));
    if let Some(folder) = folder {
        files = files
            .into_iter()
            .map(|file| match (folder.known(), file.known()) {
                (_, Some(name)) if name.starts_with(['/', '~']) => file,
                (Some(dir), Some(name)) => Arg::Known(format!("{dir}/{name}")),
                _ => Arg::Unknown(format!("{}/{}", folder.text(), file.text())),
            })
            .collect();
    }
    files
}

/// Whether `wget` is given a file of addresses (`-i`, `--input-file`).
fn has_input_file(args: &[Arg]) -> bool {
    !option_values(args, "i", &["input-file"], send::WGET_VALUES).is_empty()
}

/// The addresses `wget` (and curl's `-O`) is given: each word with a scheme,
/// each word that has none but is written as an address (a name with a dot, a
/// slash or a colon in it: wget fetches it over HTTP), and, as `None`, one
/// only known when it runs. A word that is the value of an option that takes
/// one is none.
fn addresses(key: &str, args: &[Arg]) -> Vec<Option<String>> {
    let mut found = Vec::new();
    let mut iter = args.iter();
    let mut options = true;
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else {
            // A word that starts as an option is one; any other is an
            // address, which is only known when it runs.
            let written = arg.text().trim_start_matches(['"', '\'']);
            if !written.starts_with('-') && !matches!(arg, Arg::Input | Arg::Null) {
                found.push(None);
            }
            continue;
        };
        if options && text == "--" {
            options = false;
            continue;
        }
        if options && text.starts_with('-') && text.len() > 1 {
            // The value of an option is not an address: the next word of
            // one that ends a cluster in a letter that takes one.
            if !text.starts_with("--") && key == "wget" {
                let bundle = &text[1..];
                if let Some((at, letter)) = bundle
                    .char_indices()
                    .find(|(_, letter)| send::WGET_VALUES.contains(*letter))
                {
                    if at + letter.len_utf8() == bundle.len() {
                        iter.next();
                    }
                }
            } else if text.starts_with("--") && !text.contains('=') && key == "wget" {
                let name = text.trim_start_matches('-');
                if WGET_VALUED_LONG
                    .iter()
                    .any(|long| long.starts_with(name) && !name.is_empty())
                {
                    iter.next();
                }
            }
            continue;
        }
        if text.contains("://") || (key == "wget" && text.contains(['.', '/', ':'])) {
            found.push(Some(text.to_string()));
        }
    }
    found
}

/// The long options of wget that take their value as the next word, so that
/// the value is not read as an address (any start of one that is no other's).
const WGET_VALUED_LONG: [&str; 33] = [
    "output-document",
    "output-file",
    "append-output",
    "input-file",
    "directory-prefix",
    "user",
    "password",
    "http-user",
    "http-password",
    "ftp-user",
    "ftp-password",
    "proxy-user",
    "proxy-password",
    "header",
    "post-data",
    "post-file",
    "body-data",
    "body-file",
    "method",
    "timeout",
    "dns-timeout",
    "connect-timeout",
    "read-timeout",
    "tries",
    "wait",
    "waitretry",
    "limit-rate",
    "user-agent",
    "referer",
    "execute",
    "config",
    "level",
    "cut-dirs",
];

/// The name a download of the address `url` is saved as: its last part, or
/// `index.html` when it has none.
fn address_name(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let rest = rest.trim_start_matches('/');
    let path = rest.split(['?', '#']).next().unwrap_or(rest);
    match path.split_once('/') {
        Some((_, path)) => path
            .rsplit('/')
            .next()
            .filter(|name| !name.is_empty())
            .unwrap_or("index.html")
            .to_string(),
        None => "index.html".to_string(),
    }
}

/// The last part of a URL's path, the name a download given no file saves
/// to: `None` when the path ends in `/` or names no file.
fn remote_name(url: &str) -> Option<&str> {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    path.rsplit('/')
        .next()
        .filter(|name| !name.is_empty() && !name.contains(':'))
}

/// What a `certutil` line holds: its verb (the first of `-urlcache`,
/// `-decode`, `-encode`, `-decodehex` and `-encodehex`), whether `-split` is
/// given, every option's name in lower case, and its operands. A verb or an
/// option is `-`, `/` or a Unicode dash (U+2010 to U+2015, U+2212, which
/// certutil reads as `-`) and a name, in any case; every other word is an
/// operand, so an option's value only adds a file judged where it lands.
struct Certutil<'a> {
    verb: Option<String>,
    split: bool,
    options: Vec<String>,
    operands: Vec<&'a Arg>,
}

impl<'a> Certutil<'a> {
    fn read(args: &'a [Arg]) -> Self {
        let mut line = Self {
            verb: None,
            split: false,
            options: Vec::new(),
            operands: Vec::new(),
        };
        for arg in args {
            let name = arg.known().and_then(|text| {
                text.strip_prefix(|c: char| {
                    matches!(c, '-' | '/' | '\u{2010}'..='\u{2015}' | '\u{2212}')
                })
                .filter(|name| !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric()))
            });
            let Some(name) = name else {
                line.operands.push(arg);
                continue;
            };
            let name = name.to_ascii_lowercase();
            if name == "split" {
                line.split = true;
            } else if line.verb.is_none()
                && matches!(
                    name.as_str(),
                    "urlcache" | "decode" | "encode" | "decodehex" | "encodehex"
                )
            {
                line.verb = Some(name.clone());
            }
            line.options.push(name);
        }
        line
    }
}

/// The files `certutil` writes: `-urlcache` downloads its URL to each
/// operand after it, or with `-split` and none to the URL's name in the
/// folder the line is in (`-urlcache * delete` works on the cache, no file);
/// `-decode`, `-encode`, `-decodehex` and `-encodehex` write each operand
/// after the first.
pub(crate) fn certutil_writes(args: &[Arg]) -> Vec<Arg> {
    let line = Certutil::read(args);
    let Some((first, rest)) = line.operands.split_first() else {
        return Vec::new();
    };
    match line.verb.as_deref() {
        Some("urlcache") if first.known() == Some("*") => Vec::new(),
        // A URL only known when it runs saves to a name only known then.
        Some("urlcache") if rest.is_empty() && line.split => match first.known() {
            Some(url) => {
                remote_name(url).map_or_else(Vec::new, |name| vec![Arg::Known(name.to_string())])
            }
            None => vec![(*first).clone()],
        },
        Some(_) => rest.iter().map(|&arg| arg.clone()).collect(),
        None => Vec::new(),
    }
}

/// Whether `certutil` changes the certificates the system trusts:
/// `-addstore` or `-delstore`.
pub(crate) fn certutil_trusts(args: &[Arg]) -> bool {
    Certutil::read(args)
        .options
        .iter()
        .any(|name| matches!(name.as_str(), "addstore" | "delstore"))
}

/// The characters that separate the parts of a path in `shell`.
fn separators(shell: Shell) -> &'static [char] {
    if shell == Shell::Posix {
        &['/']
    } else {
        &['/', '\\']
    }
}

/// The files the interpreter `key` loads before its script: node's (and
/// `tsx`'s and `ts-node`'s) `-r`, `--require`, `--import`, `--loader` and
/// `--experimental-loader` before the script, php's `auto_prepend_file`, the
/// libraries ruby's `-r` and perl's `-M` load, and bun's and deno's
/// `--preload`, `-r`, `--require` and `--import` anywhere before a `--`.
fn preloaded(key: &str, args: &[Arg], shell: Shell, semicolon: bool) -> Vec<Arg> {
    if is_node(key) || key == "php" {
        return options(key, args).preloads;
    }
    if loads_ruby_libraries(key) || key == "perl" {
        return libraries(key, &options(key, args), shell, semicolon);
    }
    if key != "bun" && key != "deno" {
        return Vec::new();
    }
    const LOADS: [&str; 4] = ["--preload", "-r", "--require", "--import"];
    let mut found = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else { continue };
        if text == "--" {
            break;
        }
        if LOADS.contains(&text) {
            found.extend(iter.next().cloned());
        } else if let Some((option, value)) = text.split_once('=') {
            if LOADS.contains(&option) {
                found.push(Arg::Known(value.to_string()));
            }
        }
    }
    found
}

/// The files ruby's `-r` and perl's `-M` may load: the library looked up in
/// each `-I` folder, with its extension (`-r s` is `s.rb`, `-MFoo::Bar=x` is
/// `Foo/Bar.pm`), and for ruby a path (`-r ./s`, `-r/tmp/s.rb`) from where
/// the line is.
fn libraries(key: &str, read: &Options, shell: Shell, semicolon: bool) -> Vec<Arg> {
    let mut found = Vec::new();
    let includes = include_folders(key, read, semicolon);
    // Each library is looked up in each folder: past a count of those the
    // lookups are too many to place, and what is loaded is only known when
    // it runs.
    if read.requires.len().saturating_mul(includes.len()) > MOST_LOOKUPS {
        found.push(Arg::Unknown("the libraries and load paths".to_string()));
        if loads_ruby_libraries(key) {
            found.extend(includes);
        }
        return found;
    }
    for library in &read.requires {
        let Some(text) = library.known() else {
            found.push(library.clone());
            continue;
        };
        let name = if key == "perl" {
            let name = text
                .trim_start_matches('-')
                .split(['=', ' '])
                .next()
                .unwrap_or_default();
            format!("{}.pm", name.replace("::", "/"))
        } else if path::extension(text, shell) == Some("rb") {
            text.to_string()
        } else {
            format!("{text}.rb")
        };
        let path = loads_ruby_libraries(key) && ruby_path(&name);
        if path {
            found.push(Arg::Known(name));
            continue;
        }
        for folder in &includes {
            found.push(match folder.known() {
                Some(folder) => Arg::Known(format!("{}/{name}", folder.trim_end_matches('/'))),
                None => folder.clone(),
            });
        }
    }
    // The folders `-I` puts first are where the code a library may name is.
    if loads_ruby_libraries(key) {
        found.extend(includes);
    }
    found
}

/// The most lookups of libraries in folders (`-r` times `-I`) of a line that
/// are placed one by one.
const MOST_LOOKUPS: usize = 256;

/// The folders of the `-I`s of ruby and its kin, each value being a list of
/// them (`-Ilib:test`, `;` on Windows); perl's is one.
fn include_folders(key: &str, read: &Options, semicolon: bool) -> Vec<Arg> {
    let separator = if semicolon { ';' } else { ':' };
    read.includes
        .iter()
        .flat_map(|folder| match folder.known() {
            Some(list) if loads_ruby_libraries(key) => list
                .split(separator)
                .filter(|part| !part.is_empty())
                .map(|part| Arg::Known(part.to_string()))
                .collect::<Vec<_>>(),
            _ => vec![folder.clone()],
        })
        .collect()
}

/// Why a variable Ruby loads code through is code the guard does not read.
const LOADS_THROUGH: &str = "loads code through the environment that the guard does not read";

/// Why a library, a load path or a project file outside the workspace is
/// code the guard does not read.
const LOADS_OUTSIDE: &str = "loads Ruby code from outside the workspace";

/// Why a Perl module found by `PERL5LIB` or `PERLLIB` outside the workspace
/// is code the guard does not read.
const PERL_OUTSIDE: &str = "loads Perl code from outside the workspace";

/// Why `PERL5OPT` and `PERL5DB`, which make Perl load a module or run code
/// first, leave a line unknown.
const PERL_LOADS: &str = "loads Perl code the guard does not read";

/// Why a script a shell or a cmdlet runs by its path, from outside the
/// workspace, is code the guard does not read.
const SCRIPT_OUTSIDE: &str = "runs a script outside the workspace";

/// Why a script a descriptor stands for, that the line does not show a file
/// opened on, is code the guard does not read.
const UNSEEN_SCRIPT: &str = "runs a script only known when it runs";

/// Why a folder a version manager is pointed at outside the workspace is
/// code the guard does not read: the shim it runs hands the program to what
/// is there.
const MANAGER_OUTSIDE: &str = "runs a program a version manager takes from outside the workspace";

/// What a value an option list holds names that is loaded.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Load {
    /// A library, by name or by path (`-r`): a name is one of the installed
    /// ones.
    Library,
    /// A list of folders (`-I`), split at the separator of the machine.
    List,
    /// A file, whatever its spelling: judged by where it is.
    File,
    /// A folder or a pattern of files, whatever its spelling: judged by where
    /// it is, a folder that holds the workspace not the workspace's.
    Folder,
}

/// What `RUBYOPT`, a list of the switches Ruby takes, loads: each library
/// its `-r` and `--require` name, and each list of folders its `-I` does, as
/// its [`Load`] and text. Its switches that change nothing
/// about what is loaded are let be (`-w`, `-v`, `-d`, `-W` and its level,
/// `--yjit`, `--enable`, `--disable`, and the like); `None` for any other
/// switch, which the guard cannot place.
pub(crate) fn rubyopt_loads(text: &str) -> Option<Vec<(Load, String)>> {
    let mut found = Vec::new();
    let mut words = text.split_whitespace();
    while let Some(word) = words.next() {
        if let Some(library) = word.strip_prefix("--require=") {
            found.push((Load::Library, library.to_string()));
        } else if word == "--require" {
            found.push((Load::Library, words.next()?.to_string()));
        } else if word == "--enable" || word == "--disable" {
            words.next();
        } else if word.starts_with("--") {
            let harmless = [
                "--debug",
                "--verbose",
                "--yjit",
                "--rjit",
                "--zjit",
                "--jit",
            ]
            .iter()
            .any(|name| word.starts_with(name))
                || word.starts_with("--enable=")
                || word.starts_with("--disable=")
                || word.starts_with("--enable-")
                || word.starts_with("--disable-");
            if !harmless {
                return None;
            }
        } else {
            let bundle = word.strip_prefix('-').filter(|bundle| !bundle.is_empty())?;
            let mut next = 0;
            for (at, letter) in bundle.char_indices() {
                if at < next {
                    continue;
                }
                let rest = &bundle[at + letter.len_utf8()..];
                match letter {
                    'w' | 'v' | 'd' => {}
                    'W' => {
                        next = at + 1 + crate::launch::ruby_tail('W', rest)?;
                    }
                    'r' | 'I' => {
                        let value = if rest.is_empty() { words.next()? } else { rest };
                        let kind = if letter == 'I' {
                            Load::List
                        } else {
                            Load::Library
                        };
                        found.push((kind, value.to_string()));
                        break;
                    }
                    _ => return None,
                }
            }
        }
    }
    Some(found)
}

/// Whether `text`, a value a program hands to a shell or splits as one,
/// holds what a shell reads: a substitution, a list or a pipeline, a
/// redirect, a quote, an escape or a line break. The guard does not read it
/// as a shell would.
fn has_shell_syntax(text: &str) -> bool {
    text.contains([
        '$', '`', ';', '&', '|', '<', '>', '(', ')', '\\', '"', '\'', '\n', '\r',
    ])
}

/// What an option list of rspec (`SPEC_OPTS`) loads, as [`rubyopt_loads`]
/// gives it: the libraries its `-r` and `--require` name (and the starts of
/// the long names, and a bundle of flags that ends in one), the folders of
/// `-I` and the file of options `-O` and `--options` read, and the spec
/// files it is given. rspec has many options that load nothing, so any other
/// word is let be, as the `-f` of a format is. `None` for a value a shell or
/// `Shellwords` would split differently.
pub(crate) fn spec_loads(text: &str) -> Option<Vec<(Load, String)>> {
    option_loads("rspec", text)
}

/// What an option list of the tool `key` (`rspec`, or `rubocop` for its
/// `RUBOCOP_OPTS`, which it reads as more arguments) loads, as
/// [`spec_loads`] says; `None` too for a word the options of the tool make
/// only known when it runs (a pattern whose braces are not read).
pub(crate) fn option_loads(key: &str, text: &str) -> Option<Vec<(Load, String)>> {
    if has_shell_syntax(text) {
        return None;
    }
    let words: Vec<Arg> = text
        .split_whitespace()
        .map(|word| Arg::Known(word.to_string()))
        .collect();
    let read = crate::launch::tool_loads(key, &words)?;
    let mut found = Vec::new();
    for (args, kind) in [
        (read.libraries, Load::Library),
        (read.paths, Load::List),
        (read.places, Load::Folder),
        (read.files, Load::Folder),
    ] {
        for arg in args {
            found.push((kind, arg.known()?.to_string()));
        }
    }
    Some(found)
}

/// What the `TESTOPTS` of rake's test task loads: what [`spec_loads`] gives,
/// and each word that is no option, which the test loader requires as a file.
pub(crate) fn testopts_loads(text: &str) -> Option<Vec<(Load, String)>> {
    let mut found = spec_loads(text)?;
    found.extend(
        text.split_whitespace()
            .filter(|word| !word.starts_with('-'))
            .map(|word| (Load::File, word.to_string())),
    );
    Some(found)
}

/// What an option list of the JVM (`JAVA_TOOL_OPTIONS`, `JAVA_OPTS`, ...)
/// loads, as [`rubyopt_loads`] gives it: the agents (`-javaagent:`,
/// `-agentpath:`) and the folders and files of the class path, the module
/// path, the boot class path and a file of options. Any other option loads
/// nothing the guard reads, but the ones that load code from a place it
/// cannot read (`None`): a file of options (`@FILE`), an agent or a native
/// library by name (`-agentlib:`, `-Xrun`), the modules patched or upgraded
/// by a path list (`--patch-module`, `--upgrade-module-path`), a boot class
/// path of a form it does not read, and a word a launcher script may hand to
/// a shell (`$`, a backtick, a list or a redirect).
pub(crate) fn java_loads(text: &str) -> Option<Vec<(Load, String)>> {
    // The JVM reads quotes itself, and runs the command of the options that
    // name one when it fails; the launchers (JRuby's among them) read the
    // value as shell words.
    if text.contains([
        '"', '\'', '$', '`', ';', '&', '|', '<', '>', '(', ')', '\n', '\r',
    ]) || text.contains("-XX:OnOutOfMemoryError=")
        || text.contains("-XX:OnError=")
    {
        return None;
    }
    const JOINED: [&str; 8] = [
        "-javaagent:",
        "-agentpath:",
        "-Xbootclasspath/a:",
        "-Xbootclasspath/p:",
        "-Xbootclasspath:",
        "-XX:VMOptionsFile=",
        "-XX:Flags=",
        "--class-path=",
    ];
    const NEXT: [&str; 5] = ["-cp", "-classpath", "--class-path", "-p", "--module-path"];
    // The options whose value the guard does not read as a path.
    const UNREAD: [&str; 6] = [
        "@",
        "-agentlib:",
        "-Xrun",
        "-Xbootclasspath",
        "--patch-module",
        "--upgrade-module-path",
    ];
    let mut found = Vec::new();
    let mut words = text.split_whitespace();
    while let Some(word) = words.next() {
        if let Some(value) = JOINED.iter().find_map(|name| word.strip_prefix(name)) {
            // `-javaagent:PATH=OPTIONS`: the options are not the path.
            let value = if word.starts_with("-javaagent:") || word.starts_with("-agentpath:") {
                value.split('=').next().unwrap_or(value)
            } else {
                value
            };
            found.push((Load::List, value.to_string()));
        } else if UNREAD.iter().any(|name| word.starts_with(name)) {
            return None;
        } else if let Some(value) = word.strip_prefix("--module-path=") {
            found.push((Load::List, value.to_string()));
        } else if NEXT.contains(&word) {
            found.extend(words.next().map(|value| (Load::List, value.to_string())));
        }
    }
    Some(found)
}

/// Whether the template `location` is fetched from the network (a URL of
/// `http:` or `https:`, its scheme in any case).
fn is_fetched(location: &str) -> bool {
    location
        .split_once(':')
        .is_some_and(|(scheme, _)| matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https"))
}

/// Whether `name`, a library of Ruby, is a path (Ruby's `require` expands a
/// `~` and reads an absolute one as it is): rooted, home-relative or
/// `./`-relative, with a drive or as a share, or one a `..` leaves the
/// folder it is looked up in.
fn ruby_path(name: &str) -> bool {
    // A `..` that cancels a folder before it is no path (`net/../json`), one
    // that leaves the folder a library is looked up in is
    // (`x/../../../tmp/evil`).
    let mut depth = 0usize;
    let mut leaves = false;
    for part in name.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." if depth == 0 => leaves = true,
            ".." => depth -= 1,
            _ => depth += 1,
        }
    }
    leaves
        || name.starts_with(['/', '~', '\\'])
        || name.starts_with("./")
        || name.starts_with(".\\")
        || path::drive_of(name).is_some()
}

/// The script a shell or interpreter runs from a file: its first operand
/// after its options and their values; `None` for a module (`python -m`).
fn script_operands<'a>(key: &str, args: &'a [Arg], shell: Shell) -> Vec<Cow<'a, Arg>> {
    if is_shell(key) {
        return shell_scripts(key, args);
    }
    if matches!(key, "source" | ".") {
        return crate::launch::sourced(args);
    }
    script_operand(key, args, shell).into_iter().collect()
}

/// The script an interpreter runs, or a shell's, by the reading that takes no
/// word for a letter it does not know (see [`shell_scripts`]).
fn script_operand<'a>(key: &str, args: &'a [Arg], shell: Shell) -> Option<Cow<'a, Arg>> {
    if matches!(key, "source" | ".") {
        return crate::launch::sourced(args).into_iter().next();
    }
    // `uv run file.py` runs Python on the file.
    if key == "uv" {
        return uv_script(args, shell).map(Cow::Borrowed);
    }
    if is_shell(key) {
        return shell_scripts(key, args).into_iter().next();
    }
    // `bun run file` and `deno run file` run the file after the subcommand,
    // which may stand after options (`bun --hot run file`).
    let values: &[&str] = match key {
        "bun" => &BUN_VALUES,
        "deno" => &DENO_VALUES,
        // An interpreter's script is read with its own table of options.
        _ => {
            let args = own_args(key, args);
            return options(key, args).script.map(|at| Cow::Borrowed(&args[at]));
        }
    };
    let args = after_run(key, args);
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.known() {
            Some("-m") => return None,
            Some("--") => return iter.next().map(Cow::Borrowed),
            Some(text) if values.contains(&text) => {
                iter.next();
            }
            Some(text) if text.len() > 1 && (text.starts_with('-') || text.starts_with('+')) => {}
            _ => return Some(Cow::Borrowed(arg)),
        }
    }
    None
}

/// The script a POSIX shell runs from a file, or the program a `-c` string
/// runs when that is a path (`bash -c /opt/x.sh`): its first operand after
/// its options. A shell given `-c` runs the string, and one given `-s` reads
/// what to run from its input: neither runs a file. The words a cluster of
/// flags takes are the shell's (see [`cluster`]). fish runs each command it
/// is given.
fn shell_scripts<'a>(key: &str, args: &'a [Arg]) -> Vec<Cow<'a, Arg>> {
    if shell_family(key) == Some("fish") {
        let FishCodes {
            codes, commands, ..
        } = fish_codes(args);
        if !codes.is_empty() {
            let mut scripts: Vec<Cow<'a, Arg>> = codes
                .iter()
                .filter_map(|(code, _)| code.known().and_then(command_program))
                .map(|program| Cow::Owned(Arg::Known(program)))
                .collect();
            // With no `-c`, fish runs what it is handed besides.
            if commands == 0 {
                scripts.extend(shell_script(key, args));
            }
            return scripts;
        }
    }
    shell_script(key, args).into_iter().collect()
}

fn shell_script<'a>(key: &str, args: &'a [Arg]) -> Option<Cow<'a, Arg>> {
    let (mut command, mut input) = (false, false);
    // Whether every word so far is a long option (see `dashed_options`).
    let mut leading = true;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let spelled;
        let dashed = match arg.known() {
            Some(text) if leading => single_dash(key, text),
            _ => Dashed::No,
        };
        let text = match (arg.known(), dashed) {
            (_, Dashed::Long(long)) => {
                spelled = long;
                Some(spelled.as_str())
            }
            // The word may be a flag or an option: no script is named.
            (_, Dashed::Either) => return None,
            (text, Dashed::No) => text,
        };
        leading &= text.is_some_and(|text| text.starts_with("--"));
        let operand = match text {
            Some("--") => iter.next(),
            Some(text) if text.starts_with("--") => {
                if long_option(key, text).skip {
                    iter.next();
                }
                continue;
            }
            Some(text) if text.len() > 1 && (text.starts_with('-') || text.starts_with('+')) => {
                let flags = cluster(key, text);
                command |= text[1..].contains('c');
                input |= text[1..].contains('s');
                for _ in 0..flags.taken {
                    iter.next();
                }
                continue;
            }
            _ => Some(arg),
        };
        let operand = operand?;
        return if input {
            None
        } else if command {
            // The string runs as a command line: a program it starts by a
            // path is a script outside the workspace as one it is given is.
            operand
                .known()
                .and_then(command_program)
                .map(|program| Cow::Owned(Arg::Known(program)))
        } else {
            Some(Cow::Borrowed(operand))
        };
    }
    None
}

/// Whether the program `path`, a unit runs by its path, is a script: in
/// PowerShell one of `.ps1`, `.psm1`, `.bat` and `.cmd`, and by `&` or `.` a
/// path with no extension too; in cmd a `.bat` or `.cmd`. A program (`.exe`,
/// `.com`) is not, nor is a file of another kind.
fn runs_as_script(unit: &Unit, path: &str) -> bool {
    let extensions: &[&str] = match unit.shell {
        Shell::Posix => return false,
        Shell::PowerShell => &["ps1", "psm1", "bat", "cmd"],
        Shell::Cmd => &["bat", "cmd"],
    };
    match path::extension(path, unit.shell) {
        Some(extension) => extensions
            .iter()
            .any(|script| extension.eq_ignore_ascii_case(script)),
        None => unit.called,
    }
}

/// The program the command line `text` starts, with its quotes off, when it
/// is a path: the first word after any assignments of variables and the
/// words that start another command (`exec`, `command`, `nohup`).
fn command_program(text: &str) -> Option<String> {
    let mut rest = text;
    loop {
        rest = rest.trim_start();
        let first = rest.chars().next()?;
        let (word, after) = if matches!(first, '"' | '\'') {
            let inner = &rest[1..];
            let end = inner.find(first)?;
            (inner[..end].to_string(), &inner[end + 1..])
        } else {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            (rest[..end].to_string(), &rest[end..])
        };
        let assignment = word.split_once('=').is_some_and(|(name, _)| {
            !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_')
        });
        if assignment
            || matches!(
                word.as_str(),
                "exec" | "command" | "builtin" | "nohup" | "time"
            )
        {
            rest = after;
            continue;
        }
        return word.contains('/').then_some(word);
    }
}
