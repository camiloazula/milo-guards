//! A command line split into units, and the walk that makes them.
//!
//! There is one unit per program the line runs, whichever grammar split it.

use std::collections::HashMap;
use std::rc::Rc;

use crate::located::{LinePart, Worded};
pub(crate) use crate::path::Scope;
use crate::shell_startup::Startup;
use crate::Shell;

mod arg_marks;
mod cd_target;
mod driver;
mod limits;
mod parsing;
mod split;
mod unit_facts;
mod variables;
mod walk_types;

pub(crate) use arg_marks::ArgMarks;
pub(crate) use unit_facts::{Form, LineStateAtUnit, ReadAs, UnitActs};

// The word type and its readers live in `arg`, the crate's bottom layer.
// They are named here too, so the stages above `unit` can import them with
// the rest of it.
pub(crate) use crate::arg::{
    after_options, could_be, flagged, has_flag, has_switch, is_switch, long_named, may_be_option,
    may_split, operands, operands_clustered, operands_split, option_start, option_values, plain,
    starts_as_option, switch_names, switch_value, unknown_attached, unknown_joined, unknown_start,
    unread_option, written_after, written_option, Arg, Flagged, OptionArgs, OptionSpec,
    OptionValue,
};
pub(crate) use cd_target::{moves_to, Dir};
use cd_target::{others, same_folder, Folders};
#[cfg(feature = "inline")]
pub(crate) use driver::within_limits;
pub(crate) use driver::{
    for_each_node, for_each_node_until, read_again, read_from_variable, read_variable_command,
    script, script_in, split, split_on, text, Host, RunsIn,
};
#[cfg(feature = "inline")]
pub(crate) use limits::MAX_LEVELS_ABOVE_CODE;
pub(crate) use limits::{Recovery, MAX_ALIAS_WORDS, MAX_DEPTH, MAX_LEN, MAX_TREE_DEPTH};
#[cfg(feature = "__testing")]
pub(crate) use limits::{LEXED_PIECE, MAX_LEXED, MAX_LEXED_BASE};
#[cfg(feature = "__testing")]
pub(crate) use parsing::Parsed;
pub(crate) use parsing::{not_read_in_full, parse, parse_unreported};
pub(crate) use split::{
    ActionCopied, Appended, Began, Binding, Exit, FileNaming, Importing, Link, List, LoopStart,
    OpensBefore, ReadingShell, RepeatBody, SavedLocation, Split, StartRead, StringTemplate,
};
pub(crate) use variables::{
    argument_variable, from_pwd, literal_settings_tilde, manager_home, manager_reads,
    manager_sources, names_on, names_one_path, npm_call, pwd_prints_the_folder, read_as_arguments,
    ruby_loader, written_from_pwd, ArgumentVariables, Attributes, GivenValue, VariablesMark,
    GIT_CONFIG_COUNT, GIT_CONFIG_PARAMETERS, GIT_TEMPLATE_DIR, MOST_SETTINGS_VALUES, PSQL_PROGRAMS,
    SETTINGS_VARIABLES, VERSION_MANAGER,
};
use walk_types::referenced_in;
pub(crate) use walk_types::{
    referenced, AliasCommands, Certainty, Defining, DotglobFlags, NestedUnits, OpensFrom, Redirect,
    RedirectFlow, RedirectForm, WordSpan,
};

/// Where a unit sits in a pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stage {
    /// The pipeline's number in the line, from 1.
    pub(crate) pipeline: usize,
    /// The stage in it, from 0.
    pub(crate) index: usize,
}

/// What a unit reads its commands from on its input.
///
/// This is for a shell or an interpreter that reads them from its input rather
/// than from an argument.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InputReader {
    /// It reads no commands from its input.
    Nothing,
    /// A shell reading commands from its input.
    Shell,
    /// A language interpreter reading code from its input.
    Interpreter,
}

/// One program the line runs.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Unit {
    /// The shell whose syntax its arguments are in.
    pub(crate) shell: Shell,
    /// The program it runs, as the word the line names it with.
    ///
    /// Examples are `rm`, `/usr/bin/env` and `$EDITOR`. Its wrappers are off.
    pub(crate) program: Arg,
    /// The words after the program, each as the walk read it.
    pub(crate) args: Vec<Arg>,
    /// What the walk marked on each of `args`.
    ///
    /// A mark is an assignment lookalike, a `Get-Process` listing, or a word on
    /// a comma list.
    pub(crate) arg_marks: ArgMarks,
    /// What shape the unit's program word has.
    pub(crate) form: Form,
    /// The wrappers taken off in front of it, by name: `sudo`, `env`.
    pub(crate) wrappers: Vec<String>,
    /// Where it sits in a pipeline, or `None` when it is in none.
    pub(crate) stage: Option<Stage>,
    /// What it reads commands from on its input.
    ///
    /// This is set when it is a shell or an interpreter given none in its
    /// arguments (`curl … | sh`).
    pub(crate) reads: InputReader,
    /// What a here-document or here-string hands the program as its input.
    ///
    /// It is the text when that is plain text. It is an unknown when the input
    /// is read from a file or the text is dynamic. It is `None` for a program
    /// whose input is not redirected.
    pub(crate) stdin: Option<Arg>,
    /// Where an earlier `cd` in the line moved to, when one did.
    ///
    /// Relative paths resolve from there.
    pub(crate) dir: Dir,
    /// The other folders the line may be in when it runs.
    ///
    /// A `cd` before it may not have run (see [`Locations::elsewhere`]). A
    /// script it runs may be the file of that name in any of them.
    pub(crate) elsewhere: Vec<Dir>,
    /// The folders the line is still in when a plain `cd` before it failed.
    ///
    /// See [`Locations::stayed`].
    ///
    /// A script it runs may be the file of that name in any of them.
    pub(crate) stayed: Vec<Dir>,
    /// The folders a loop or function body it sits in may run it again from.
    ///
    /// See [`Split::end_body`]. It is empty when none may. A pass of the loop
    /// after the first starts where the last left the line. A call starts where
    /// the line is when it is made. A dynamic folder is always among them. The
    /// ones the walk knows are there too:
    /// - where each call is made;
    /// - where the line ends, for a zsh `TRAP…` function;
    /// - where the body of a loop ends.
    ///
    /// Its paths are judged from each of them too (see [`Unit::again`]).
    pub(crate) rerun: Folders,
    /// What the line was like where the unit stands.
    pub(crate) standing: LineStateAtUnit,
    /// The files `BASH_ENV` names for this unit alone.
    ///
    /// Examples are `BASH_ENV=f cmd` and `env BASH_ENV=f cmd`. A bash it starts
    /// runs each before its own script. The files the line sets for every shell
    /// it starts are in [`Split::startup_files`] (see
    /// [`crate::shell_startup`]).
    pub(crate) startup: Rc<Vec<Startup>>,
    /// What running the unit does beyond what its words say.
    pub(crate) acts: UnitActs,
    /// The `Get-Process` listings written inside the arguments of a
    /// `Stop-Process` (`-InputObject (Get-Process)`), which it stops.
    pub(crate) listings: Vec<Listing>,
    /// Whether a value given to a `Stop-Process` in a `ForEach-Object` block
    /// is not the item.
    ///
    /// The value is built on `$_` into something other than the item or one
    /// of its own members (`$_.Parent`, `$_ + 1`). So it is not the processes
    /// the pipeline hands it.
    pub(crate) unread_item: bool,
    /// The values of the variables a program reads as its own arguments, by name.
    ///
    /// These are the values the line gives them where the program runs (see
    /// [`Split::argument_variables`]):
    /// - `TF_CLI_ARGS` and `TF_CLI_ARGS_<command>`, which terraform reads as
    ///   arguments of its command;
    /// - `npm_config_call`, the command `npx` runs;
    /// - the editor, pager and shell `psql` runs (`PAGER`);
    /// - the config git reads from its environment (`GIT_CONFIG_PARAMETERS`);
    /// - the `Gemfile` bundler sets up (`BUNDLE_GEMFILE`).
    ///
    /// Shared with the line's, so a long value is not copied for each
    /// program.
    pub(crate) argument_variables: ArgumentVariables,
    /// How many levels deep the script it came from is nested.
    ///
    /// It is what the depth limit counts:
    /// - `0` for the line itself;
    /// - one more for each `bash -c`, `eval` or `cmd /c`;
    /// - one more for a part of the line the grammar reads again: what
    ///   follows the `&&` in cmd's `set X=1 && del y`, or the stage after
    ///   PowerShell's `--%`.
    pub(crate) depth: usize,
    /// The variables a PowerShell unit's arguments read, by the grammar's nodes.
    ///
    /// This holds for a unit the walk reads from the grammar. The nodes are
    /// its variable nodes (`$k`, `"x$k"`, a splat `@p`; see
    /// [`crate::powershell::variables`]). A unit of another shell has `None`.
    /// So does one the guard makes up for a .NET call, whose variables are
    /// read from its arguments' text (see [`Unit::variables`]).
    pub(crate) names: Option<Vec<String>>,
    /// Where in the caller's line it was read.
    ///
    /// It is set when the line is read for its ranges (see [`crate::located`]).
    /// It takes no part in what the unit is.
    pub(crate) line_part: LinePart,
    /// The words its program and arguments were read from.
    ///
    /// It is set when the line is read for its ranges (see
    /// [`crate::located::Words`]). It takes no part in what the unit is.
    pub(crate) words: Worded,
    /// How the walk came to read the unit.
    pub(crate) read_as: ReadAs,
}

/// A `Get-Process` written inside an argument.
///
/// It holds its own arguments, and what follows it before the value is used.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Listing {
    /// The arguments of the `Get-Process`.
    pub(crate) args: Vec<Arg>,
    /// The stages between it and the `Stop-Process`.
    pub(crate) between: Vec<Between>,
}

/// A stage between a `Get-Process` listing and the `Stop-Process` it feeds.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Between {
    /// Holds a `Where-Object`, with its arguments.
    ///
    /// A block that is a simple comparison is read into `Name -eq value`.
    Where(Vec<Arg>),
    /// Holds a step that picks some of the same processes.
    ///
    /// It is `Sort-Object`, or a `Select-Object` that only picks (see
    /// [`Between::select`]).
    Narrows,
    /// Anything else, which may pass on processes the listing did not.
    Other,
}

impl Between {
    /// Returns a `Select-Object` stage given `args`.
    ///
    /// It keeps some of the same processes. It passes on other objects, such
    /// as a process's parent, when it is given either of these:
    /// - `-ExpandProperty`, by any prefix of three letters or more, written
    ///   `-exp` or `-exp:Parent`;
    /// - a calculated property: a hashtable or a script block.
    pub(crate) fn select(args: &[Arg]) -> Self {
        let hands_on = args.iter().any(|arg| {
            let text = arg.text().trim_start();
            if matches!(arg, Arg::Known(_)) {
                let name = text
                    .strip_prefix('-')
                    .and_then(|name| name.split(':').next());
                name.is_some_and(|name| {
                    name.len() >= 3 && "expandproperty".starts_with(&name.to_ascii_lowercase())
                })
            } else {
                text.starts_with("@{") || text.starts_with('{')
            }
        });
        if hands_on {
            Self::Other
        } else {
            Self::Narrows
        }
    }
}

impl Unit {
    pub(crate) fn new(shell: Shell, program: Arg, args: Vec<Arg>, stage: Option<Stage>) -> Self {
        Self {
            shell,
            standing: LineStateAtUnit::default(),
            read_as: ReadAs::default(),
            form: Form::default(),
            acts: UnitActs::default(),
            program,
            args,
            arg_marks: ArgMarks::default(),
            wrappers: Vec::new(),
            stage,
            reads: InputReader::Nothing,
            stdin: None,
            dir: None,
            elsewhere: Vec::new(),
            stayed: Vec::new(),
            rerun: Rc::default(),
            startup: Rc::default(),
            listings: Vec::new(),
            unread_item: false,
            argument_variables: ArgumentVariables::default(),
            depth: 0,
            names: None,
            line_part: LinePart::default(),
            words: Worded::default(),
        }
    }

    /// Whether the argument at `at` reads as an assignment but is not written
    /// so.
    ///
    /// The assignment is `NAME=value` (see [`arg_marks::ArgMark::lookalike`]).
    ///
    /// Such a word is the program, where a word that starts a command of its
    /// own steps over assignments.
    ///
    /// It is `false` for every argument when the marks were set for other
    /// arguments than the unit has now.
    pub(crate) fn lookalike(&self, at: usize) -> bool {
        self.arg_marks.lookalikes_set() == self.args.len() && self.arg_marks.at(at).lookalike
    }

    /// Returns the lookalike marks of what is left when the unit's first arguments come
    /// off.
    ///
    /// The first `start` arguments come off, and the one at `start` is the
    /// program.
    pub(crate) fn lookalikes_after(&self, start: usize) -> Vec<bool> {
        if self.arg_marks.lookalikes_set() == self.args.len() {
            self.arg_marks
                .lookalikes()
                .get(start + 1..)
                .unwrap_or_default()
                .to_vec()
        } else {
            Vec::new()
        }
    }

    /// Whether the argument at `at` holds a `Get-Process` listing (see
    /// [`arg_marks::ArgMark::listed`]).
    pub(crate) fn listed(&self, at: usize) -> bool {
        self.arg_marks.at(at).listed
    }

    /// Whether the unit knows which of its arguments go on a comma list.
    ///
    /// It does when the walk marked them, for the arguments it has now.
    pub(crate) fn knows_lists(&self) -> bool {
        self.arg_marks.joined_set() == self.args.len()
    }

    /// Returns the comma list that `arg`, one of the unit's arguments, starts.
    ///
    /// The list is `arg` and each argument after it that goes on it. It is
    /// `None` when the unit does not know its lists. Then it is not one the
    /// walk read, or its arguments changed since.
    pub(crate) fn list<'a>(&'a self, arg: &'a Arg) -> Option<Vec<&'a Arg>> {
        let at = self.at(arg)?;
        let mut items = vec![arg];
        items.extend(
            self.args[at + 1..]
                .iter()
                .zip(self.arg_marks.from(at + 1))
                .take_while(|(_, mark)| mark.joined)
                .map(|(item, _)| item),
        );
        Some(items)
    }

    /// Whether `arg`, one of the unit's arguments, goes on the list before it.
    ///
    /// The list is the one of the argument before it. It is `None` when the
    /// unit does not know its lists (see [`Unit::list`]).
    pub(crate) fn continues(&self, arg: &Arg) -> Option<bool> {
        self.at(arg).map(|at| self.arg_marks.at(at).joined)
    }

    /// Returns where `arg` is among the unit's arguments.
    ///
    /// It is set when `arg` is one of them and the unit knows its lists.
    fn at(&self, arg: &Arg) -> Option<usize> {
        if !self.knows_lists() {
            return None;
        }
        // Found by where it sits in memory, so a long list costs one step
        // for each argument, not one scan.
        let offset = (std::ptr::from_ref(arg) as usize).checked_sub(self.args.as_ptr() as usize)?;
        let at = offset / size_of::<Arg>();
        self.args
            .get(at)
            .filter(|other| std::ptr::eq(*other, arg))
            .map(|_| at)
    }

    /// Returns the variables the unit's arguments read.
    ///
    /// They are [`Unit::names`] when the grammar gave them. Otherwise they are
    /// the ones its dynamic arguments name.
    pub(crate) fn variables(&self) -> Vec<String> {
        match &self.names {
            Some(names) => names.clone(),
            None => self
                .args
                .iter()
                .filter(|arg| arg.is_unknown())
                .flat_map(|arg| referenced_in(arg.text(), self.shell))
                .collect(),
        }
    }

    pub(crate) fn scope(&self) -> Scope<'_> {
        Scope {
            dir: self.dir.as_deref(),
            dotglob: self.standing.dotglob,
        }
    }

    /// Returns every other folder the line may be in when this unit runs, each once.
    ///
    /// These are besides [`Self::dir`]:
    /// - where a `cd` before it left the line, when that `cd` may not have
    ///   run ([`Self::elsewhere`]) or may have failed ([`Self::stayed`]);
    /// - a dynamic folder, past the most the guard follows;
    /// - the one a loop or a function body may run it again from
    ///   ([`Self::again`]).
    ///
    /// Its paths are judged from each of them too.
    pub(crate) fn others(&self) -> Vec<Dir> {
        let mut folders = self.moved_off();
        let again = self.again_from(&folders);
        folders.extend(again);
        folders
    }

    /// Returns the folders of [`Self::others`] but those of [`Self::again`].
    ///
    /// They are the folders a `cd` before it left the line in, when that `cd`
    /// may not have run or may have failed.
    pub(crate) fn moved_off(&self) -> Vec<Dir> {
        others(
            self.dir.as_deref(),
            &self.elsewhere,
            &self.stayed,
            self.standing.adrift,
        )
    }

    /// Returns the folders a loop or a function body may run it again from.
    ///
    /// Each folder is named once.
    ///
    /// See [`Self::rerun`]. The ones the unit is judged from already are left
    /// out.
    pub(crate) fn again(&self) -> Vec<Dir> {
        self.again_from(&self.moved_off())
    }

    /// Gives [`Self::again`], given what [`Self::moved_off`] gives.
    fn again_from(&self, moved_off: &[Dir]) -> Vec<Dir> {
        let mut folders: Vec<Dir> = Vec::new();
        for folder in self.rerun.iter() {
            let judged = same_folder(folder.as_deref(), self.dir.as_deref())
                || moved_off
                    .iter()
                    .chain(&folders)
                    .any(|known| same_folder(known.as_deref(), folder.as_deref()));
            if !judged {
                folders.push(folder.clone());
            }
        }
        folders
    }

    /// Returns this unit as it runs with the line in `dir`, one of [`Self::others`].
    ///
    /// It is judged from there alone. So a run of a file the line wrote,
    /// which is judged from every folder already, is not read again.
    pub(crate) fn in_folder(&self, dir: Dir) -> Self {
        Self {
            dir,
            elsewhere: Vec::new(),
            stayed: Vec::new(),
            standing: LineStateAtUnit {
                adrift: false,
                ..self.standing.clone()
            },
            rerun: Rc::default(),
            ..self.clone()
        }
    }

    /// Returns the program's name for the rules, when it is known.
    ///
    /// It is the last part of its path. For Windows it is in lower case and
    /// without `.exe`. For PowerShell it is its cmdlet's name when it is an
    /// alias.
    pub(crate) fn key(&self) -> Option<String> {
        self.program.known().map(|program| key(program, self.shell))
    }
}

/// The functions [`Definitions::reaching`] keeps, by name, and each name's first caller.
///
/// The first caller is the first unit that may call the name. With these,
/// two questions are lookups, not a read of every function or every
/// earlier unit: which functions a unit may call, and whether a name was
/// called before.
///
/// A unit may call a function when its program is the function's name, or
/// its path ends in it. The key is in lower case, so a function whose name
/// differs only in case counts too.
#[derive(Debug, Default)]
struct FunctionNames {
    /// The functions of each name as written.
    ///
    /// A later definition that surely runs in the line's own shell replaces
    /// the earlier ones, as it does in the shell. So a name defined many
    /// times is one entry, not one for each definition. A definition that
    /// may not run, or runs in a shell of its own, is kept beside them. The
    /// earlier one may be the function a call reaches.
    exact: HashMap<String, Vec<usize>>,
    /// The functions by their name in lower case.
    lower: HashMap<String, Vec<usize>>,
    /// The first unit whose program is the name as written.
    ///
    /// It also holds the first unit whose key is the name.
    first_exact: HashMap<String, usize>,
    first_key: HashMap<String, usize>,
}

impl FunctionNames {
    /// Notes that the function `name` is `at` in [`Definitions::reaching`].
    ///
    /// When `replaces`, the definition surely runs in the line's own shell, so
    /// it takes the place of the earlier functions of the same name; otherwise
    /// it is kept beside them.
    fn add(&mut self, name: &str, at: usize, replaces: bool) {
        let earlier = self.exact.entry(name.to_string()).or_default();
        let replaced = if replaces {
            std::mem::take(earlier)
        } else {
            Vec::new()
        };
        earlier.push(at);
        let lower = self.lower.entry(name.to_ascii_lowercase()).or_default();
        lower.retain(|index| !replaced.contains(index));
        lower.push(at);
    }

    /// Notes that the unit `unit` is the one at `at`.
    ///
    /// It gives the functions the unit may call, each once and in the order
    /// they were added.
    fn note(&mut self, unit: &Unit, at: usize) -> Vec<usize> {
        if unit.shell != Shell::Posix {
            return Vec::new();
        }
        let key = unit.key();
        let found = self.find(unit.program.known(), key.as_deref());
        if let Some(program) = unit.program.known() {
            if !self.first_exact.contains_key(program) {
                self.first_exact.insert(program.to_string(), at);
            }
        }
        if let Some(key) = key {
            self.first_key.entry(key).or_insert(at);
        }
        found
    }

    /// Returns the functions a unit that is already noted may call.
    fn calling(&self, unit: &Unit) -> Vec<usize> {
        if unit.shell != Shell::Posix {
            return Vec::new();
        }
        self.find(unit.program.known(), unit.key().as_deref())
    }

    /// Returns the functions named `program`, or whose lower case name is `key`.
    fn find(&self, program: Option<&str>, key: Option<&str>) -> Vec<usize> {
        let mut found: Vec<usize> = program
            .and_then(|program| self.exact.get(program))
            .into_iter()
            .chain(key.and_then(|key| self.lower.get(key)))
            .flatten()
            .copied()
            .collect();
        found.sort_unstable();
        found.dedup();
        found
    }

    /// Returns the first unit that may call the function `name`.
    fn first_call(&self, name: &str) -> Option<usize> {
        let by_name = self.first_exact.get(name).copied();
        let by_key = self.first_key.get(&name.to_ascii_lowercase()).copied();
        match (by_name, by_key) {
            (Some(one), Some(other)) => Some(one.min(other)),
            (one, other) => one.or(other),
        }
    }
}

/// Returns the name rules know a program by.
///
/// On Windows a name is read by its last part after a drive's colon too. cmd
/// and PowerShell run `C:shutdown` from that drive's current folder. An
/// elevated cmd starts in `C:\\Windows\\System32`. Windows drops the dots and
/// spaces that end a file's name, so `shutdown.exe.` is `shutdown`. A name
/// that is no more than a drive (PowerShell's `C:`) or dots (`.`) stays as it
/// is.
pub(crate) fn key(program: &str, shell: Shell) -> String {
    let mut base = program.rsplit(['/', '\\']).next().unwrap_or(program);
    if shell != Shell::Posix {
        if let [letter, b':', _, ..] = base.as_bytes() {
            if letter.is_ascii_alphabetic() {
                base = &base[2..];
            }
        }
        let trimmed = base.trim_end_matches(['.', ' ']);
        if !trimmed.is_empty() {
            base = trimmed;
        }
    }
    let lower = base.to_ascii_lowercase();
    // PowerShell runs a program's `.ps1` shim by its name (`npx.ps1`), as
    // the program: one it finds on the path, or names by a full path
    // (`C:\nodejs\npx.ps1`). A script named by a relative path
    // (`.\scripts\format.ps1`) is the project's own, and stays the script.
    let shim = !program.contains(['/', '\\']) || rooted(program);
    let extensions: &[&str] = if shell == Shell::PowerShell && shim {
        &[".exe", ".com", ".bat", ".cmd", ".ps1"]
    } else {
        &[".exe", ".com", ".bat", ".cmd"]
    };
    let stem = extensions
        .iter()
        .find_map(|extension| lower.strip_suffix(extension));
    let key = match (shell, stem) {
        // Lower case on every shell: macOS's file system is case-insensitive
        // by default, so `/bin/RM` runs `rm`; a program literally named `RM`
        // on Linux is a negligible false positive.
        (Shell::Posix, None) => lower,
        (Shell::PowerShell, None) => crate::powershell::canonical(&lower).to_string(),
        (Shell::Cmd, None) => lower,
        (_, Some(stem)) => stem.to_string(),
    };
    // RubyGems' `gem` of a version (`gem3.3`, `gem-3.3`) and `JRuby`'s `jgem`
    // are `gem`: it is the program the rules know. So is `wget2` the `wget`:
    // it takes wget's options and more, and reads its own settings file.
    if crate::launch::is_gem(&key) {
        "gem".to_string()
    } else if key == "wget2" {
        "wget".to_string()
    } else {
        key
    }
}

/// Whether the Windows path `path` starts at the root of a drive.
///
/// Examples are `C:\x`, `\x` and `\\server\share`. Such a path does not start
/// at the folder the line is in.
fn rooted(path: &str) -> bool {
    match path.as_bytes() {
        [b'/' | b'\\', ..] => true,
        [letter, b':', b'/' | b'\\', ..] => letter.is_ascii_alphabetic(),
        _ => false,
    }
}

/// Returns the option and value of a word that is an option with a value.
///
/// The value is attached, as in `--post-file=f` and `-x=f`.
///
/// The word is a `-` or `--` and a plain name, then `=` and the value.
pub(crate) fn attached(word: &str) -> Option<(&str, &str)> {
    let (option, value) = word.split_once('=')?;
    let name = option.strip_prefix('-')?;
    let name = name.strip_prefix('-').unwrap_or(name);
    let plain = name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
    plain.then_some((option, value))
}

/// Whether `text`, a word as the shell expands it, is a wildcard pattern.
///
/// It is one when it holds a `*` or a `?`, or a `[` with a `]` after it. A
/// `[` alone is a name, as the program `[` is.
pub(crate) fn pattern(text: &str) -> bool {
    text.contains(['*', '?'])
        || text
            .split_once('[')
            .is_some_and(|(_, rest)| rest.contains(']'))
}

/// A write a redirect makes: `> file`, `>> file`.
#[derive(Debug, Clone)]
pub(crate) struct Write {
    /// The shell whose syntax the redirect is in.
    pub(crate) shell: Shell,
    /// The file it writes to, as written.
    pub(crate) target: Arg,
    /// Gives the folder the command runs in, as [`Unit::dir`] does.
    pub(crate) dir: Dir,
    /// Whether dotglob is on for it, as [`Unit::standing`] gives for a unit.
    pub(crate) dotglob: bool,
    /// Gives the command it is on, as [`Unit::line_part`] does.
    pub(crate) line_part: LinePart,
    /// The word of its file, when the line is read for its ranges.
    ///
    /// It is given by its index in [`crate::located::FindingRanges::spots`].
    pub(crate) spot: Option<usize>,
    /// Whether `dir` is one of the other folders the line may be in.
    ///
    /// See [`Unit::others`]; it is not where the walk has the line. The
    /// write is judged from there. But a later run of a file the line wrote
    /// has its own reading of those folders. So this write is not counted
    /// among the files written.
    pub(crate) in_other_folder: bool,
    /// Whether `dir` is one of those other folders only through a value.
    ///
    /// The command as written leads somewhere that a reading with a value of
    /// a `cd` leads to as well (see [`Readings::units_elsewhere_as_written`]). No `cd` that
    /// failed left the line there.
    pub(crate) other_folder_by_value: bool,
}

impl Write {
    pub(crate) fn scope(&self) -> Scope<'_> {
        Scope {
            dir: self.dir.as_deref(),
            dotglob: self.dotglob,
        }
    }
}

#[cfg(test)]
mod tests;
