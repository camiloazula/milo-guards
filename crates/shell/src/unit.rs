//! A command line split into units, one per program it runs, whichever
//! grammar split it; and the helpers that read a unit's arguments.

use std::collections::HashMap;
use std::rc::Rc;

use crate::located::{Placed, Worded};
use crate::startup::Startup;
use crate::Shell;

mod args;
mod limits;
mod locations;
mod parse;
mod split;
mod variables;
mod walk;

pub(crate) use args::{
    could_be, flagged, has_flag, has_switch, is_switch, long_named, may_be_option, may_split,
    operands, operands_clustered, operands_split, option_start, option_values, plain,
    starts_as_option, switch_names, switch_value, unknown_attached, unknown_joined, unknown_start,
    unread_option, written_after, written_option, Flagged,
};
#[cfg(feature = "inline")]
pub(crate) use limits::MAX_LEVELS_ABOVE_CODE;
pub(crate) use limits::{
    Recovery, LEXED_PIECE, MAX_ALIAS_WORDS, MAX_DEPTH, MAX_LEN, MAX_LEXED, MAX_LEXED_BASE,
    MAX_TREE_DEPTH,
};
pub(crate) use locations::{moves_to, Dir};
use locations::{others, same_folder, Folders};
#[cfg(feature = "inline")]
pub(crate) use parse::within_limits;
#[cfg(feature = "__testing")]
pub(crate) use parse::Parsed;
pub(crate) use parse::{
    for_each_node, for_each_node_until, not_read_in_full, parse, parse_unreported, read_again,
    read_from_variable, read_variable_command, script, script_in, split, split_on, text,
};
pub(crate) use split::{Binding, Exit, Importing, Link, List, Place, Split};
pub(crate) use variables::{
    argument_variable, from_pwd, literal_settings_tilde, manager_home, manager_reads,
    manager_sources, names_one_path, npm_call, pwd_prints_the_folder, read_as_arguments,
    ruby_loader, written_from_pwd, Attributes, Noted, VariablesMark, GIT_CONFIG_COUNT,
    GIT_CONFIG_PARAMETERS, GIT_TEMPLATE_DIR, MOST_SETTINGS_VALUES, PSQL_PROGRAMS,
    SETTINGS_VARIABLES, VERSION_MANAGER,
};
use walk::referenced_in;
pub(crate) use walk::{
    referenced, AliasCommands, Defining, Flag, Hidden, Nested, OpensFrom, Written,
};

/// One argument as the program receives it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Arg {
    /// Its value is in the text: `target`, `~/x`, `"a b"`.
    Known(String),
    /// Only known when it runs (`$VAR`, `$(…)`, `%X%`): its source text.
    Unknown(String),
    /// A string known except for the expansions in it, which stand as they
    /// are written: `"rm -rf $d"` is the text `rm -rf $d` and `"$x"` is
    /// `$x`. Not a value, but its text can be read as a script, whose own
    /// grammar then finds what it expands.
    Template {
        /// The text, with each expansion as written.
        text: String,
        /// The argument as written, quotes and all. A boxed `str`, not a
        /// `String`, so that with `runs` an `Arg` stays the size of two
        /// strings: the walk of a deeply nested line holds many on the
        /// stack, and a bigger one overflows it before the depth limit.
        source: Box<str>,
        /// Whether an expansion in it runs a command (`$(…)`, a backtick):
        /// it prints what it likes, where a variable stands for a value.
        runs: bool,
    },
    /// What the previous stage of its pipeline hands it: `xargs`, a
    /// cmdlet's pipeline input, `$_`.
    Input,
    /// PowerShell's `$null`, the null value: handed to a file parameter it is
    /// the null device, or no value at all. Its own form, since no quoted
    /// literal (`'$null'`, a file named that) is it; in cmd it is a file name,
    /// and in a POSIX shell the variable `null`.
    Null,
}

impl Arg {
    pub(crate) fn known(&self) -> Option<&str> {
        match self {
            Self::Known(text) => Some(text),
            Self::Unknown(_) | Self::Template { .. } | Self::Input | Self::Null => None,
        }
    }

    /// Whether the value is only known when it runs, however much of its
    /// text is readable.
    pub(crate) fn is_unknown(&self) -> bool {
        matches!(self, Self::Unknown(_) | Self::Template { .. })
    }

    /// The value, or the source text of what is only known when it runs.
    pub(crate) fn text(&self) -> &str {
        match self {
            Self::Known(text) | Self::Unknown(text) => text,
            Self::Template { source, .. } => source,
            Self::Input => "<input>",
            Self::Null => "$null",
        }
    }
}

/// Where a unit sits in a pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stage {
    pub(crate) pipeline: usize,
    pub(crate) index: usize,
}

/// What a unit reads its commands from, when it is a shell or an
/// interpreter that reads them from its input rather than an argument.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reads {
    Nothing,
    /// A shell reading commands from its input.
    Shell,
    /// A language interpreter reading code from its input.
    Interpreter,
}

/// One program the line runs.
#[derive(Debug, Clone, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each flag is a separate fact the walker learned about the unit; none combine into a state"
)]
pub(crate) struct Unit {
    /// The shell whose syntax its arguments are in.
    pub(crate) shell: Shell,
    pub(crate) program: Arg,
    pub(crate) args: Vec<Arg>,
    /// Which of `args` read as a `NAME=value` assignment but are not written
    /// as one (`'X'=v`, `"X"=v`, `X\=v`, `{X,Y}=v`): the shell takes such a
    /// word for the program, not for an assignment. Set where the words are
    /// read, in step with `args`; empty when none is known to be, or when
    /// `args` was changed since (see [`Unit::lookalike`]). A `time` written
    /// quoted or escaped (`'time'`, `\time`) is marked too: it is the
    /// program, not the shell's word.
    pub(crate) lookalikes: Vec<bool>,
    /// Whether its program is the program `time` and not the shell's word of
    /// that name, which steps over assignments: written as a path, or quoted
    /// or escaped (`/usr/bin/time`, `'time'`, `\time`), or read by a shell
    /// that has no such word (dash). Its first word is the program to run,
    /// whatever it looks like.
    pub(crate) plain_time: bool,
    /// Whether it is `exec` with no command to run, only options (`exec`,
    /// `exec -a name`, `exec --`, `exec -c -l`): its redirects are the
    /// shell's own for the rest of the line. Set once, when the unit is
    /// added, so asking is no read of its arguments.
    pub(crate) bare_exec: bool,
    /// The wrappers taken off in front of it, by name: `sudo`, `env`.
    pub(crate) wrappers: Vec<String>,
    pub(crate) stage: Option<Stage>,
    pub(crate) reads: Reads,
    /// What a here-document or here-string hands the program as its input:
    /// the text, when it is plain text, and an unknown when the input is
    /// read from a file or the text is only known when it runs. `None` for
    /// a program whose input is not redirected.
    pub(crate) stdin: Option<Arg>,
    /// Where an earlier `cd` in the line moved to, when one did: relative
    /// paths resolve from there.
    pub(crate) dir: Dir,
    /// The other folders the line may be in when it runs, because a `cd`
    /// before it may not have run (see [`Split::elsewhere`]): a script it
    /// runs may be the file of that name in any of them.
    pub(crate) elsewhere: Vec<Dir>,
    /// The folders the line is still in when a plain `cd` before it failed
    /// (see [`Split::stayed`]): a script it runs may be the file of that
    /// name in any of them.
    pub(crate) stayed: Vec<Dir>,
    /// Whether the plain `cd`s before it that may have failed left the line
    /// in more folders than the guard follows (see [`Split::adrift`]): it
    /// may then be in a folder only known when it runs.
    pub(crate) adrift: bool,
    /// The folders a loop or a function body it sits in may run it again
    /// from (see [`Split::end_body`]), empty when none may: a pass of the
    /// loop after the first starts where the last left the line, and a call
    /// where the line is when it is made. A folder only known when it runs
    /// is always among them, with the ones the walk knows: where each call
    /// is made, where the line ends for a zsh `TRAP…` function, and where
    /// the body of a loop ends. Its paths are judged from each of them too
    /// (see [`Unit::again`]).
    pub(crate) rerun: Folders,
    /// Whether an earlier unit in the line turned on a shell option that
    /// lets a wildcard match a leading dot (`shopt -s dotglob`, `setopt
    /// globdots`, a non-empty `GLOBIGNORE`): its patterns can match `.git`.
    pub(crate) hidden: bool,
    /// The files `BASH_ENV` names for this unit alone (`BASH_ENV=f cmd`,
    /// `env BASH_ENV=f cmd`): a bash it starts runs each before its own
    /// script. The files the line sets for every shell it starts are in
    /// [`Split::startup`] (see [`crate::startup`]).
    pub(crate) startup: Rc<Vec<Startup>>,
    /// Whether it sits in a loop or a function body, which runs it again
    /// with other values: a variable it reads can name a different thing
    /// each time, so every one of them together.
    pub(crate) repeated: bool,
    /// Whether the script it runs is a download (`Invoke-Expression` given
    /// `(iwr url)`), which only runs when it does.
    pub(crate) downloaded: bool,
    /// Whether it may move a PowerShell session to a place the guard cannot
    /// follow: a script block or a script run by a name only known when it
    /// runs (`& $b`, `. $b`) may hold a `cd`, and the session has one
    /// location, whatever scope the block runs in.
    pub(crate) relocates: bool,
    /// Whether PowerShell's call operator or dot-sourcing runs it (`& x`,
    /// `. x`): a name that is a path is run whatever it is called, a script
    /// when it has no extension, where a bare path alone is run as the
    /// program it names.
    pub(crate) called: bool,
    /// Whether it is run for each file a `find` that follows the places it
    /// searches finds (`find -L data -exec rm -rf {} +`): a link among them
    /// is gone through, so a program that acts on a link it is given acts
    /// on what the link points to.
    pub(crate) followed: bool,
    /// Whether it is a POSIX command of one word, no builtin, run after the
    /// line may have turned zsh's `autocd` on: zsh runs it as a `cd` to the
    /// word when that names a folder (see [`Split::autocd`]).
    pub(crate) autocd: bool,
    /// Whether it is what a use of an alias the line defines runs: the
    /// alias's last command with the use's words after its own (see
    /// [`Split::alias_command`]). It is not expanded again.
    pub(crate) aliased: bool,
    /// The `Get-Process` listings written inside the arguments of a
    /// `Stop-Process` (`-InputObject (Get-Process)`), which it stops.
    pub(crate) listings: Vec<Listing>,
    /// Whether a value given to a `Stop-Process` in a `ForEach-Object` block
    /// is built on `$_` into something other than the item or one of its
    /// own members (`$_.Parent`, `$_ + 1`): not the processes the pipeline
    /// hands it.
    pub(crate) unread_item: bool,
    /// For a `Stop-Process`, whether each argument holds a `Get-Process`
    /// listing, which the listing rules judge (`-Id (Get-Process node).Id`):
    /// in step with `args`, and empty for any other unit, or one that
    /// lost them, in which no argument counts as read this way.
    pub(crate) listed: Vec<bool>,
    /// For a PowerShell unit the walk reads, whether each argument goes on
    /// the comma list of the one before it (`Set-Content a,b x`: `b`), in
    /// step with `args`; empty for any other unit. A cmdlet is handed the
    /// items of a list as one argument, which the words alone cannot show:
    /// see [`Unit::list`].
    pub(crate) joined: Vec<bool>,
    /// The values the line gives the variables a program reads as its own
    /// arguments where it runs, by name (see [`Split::argument_variables`]):
    /// `TF_CLI_ARGS` and `TF_CLI_ARGS_<command>`, which terraform reads as
    /// arguments of its command, `npm_config_call`, the command `npx`
    /// runs, the editor, pager and shell `psql` runs (`PAGER`), the config
    /// git reads from its environment (`GIT_CONFIG_PARAMETERS`), and the
    /// `Gemfile` bundler sets up (`BUNDLE_GEMFILE`).
    /// Shared with the line's, so a long value is not copied for each
    /// program.
    pub(crate) argument_variables: Noted,
    /// How many levels deep the script it came from is nested: `0` for the
    /// line itself, one more for each `bash -c`, `eval` or `cmd /c`, and one
    /// more for a part of the line the grammar reads again (what follows the
    /// `&&` in cmd's `set X=1 && del y`, the stage after PowerShell's `--%`).
    /// It is what the depth limit counts.
    pub(crate) depth: usize,
    /// For a PowerShell unit the walk reads from the grammar, the variables
    /// its arguments read, by the grammar's variable nodes (`$k`, `"x$k"`, a
    /// splat `@p`; see [`crate::powershell::variables`]). `None` for a unit
    /// of another shell, or one the guard makes up for a .NET call, whose
    /// variables are read from its arguments' text (see [`Unit::variables`]).
    pub(crate) names: Option<Vec<String>>,
    /// Where in the caller's line it was read, when the line is read for
    /// its ranges (see [`crate::located`]); it takes no part in what the
    /// unit is.
    pub(crate) place: Placed,
    /// The words its program and arguments were read from, when the line
    /// is read for its ranges (see [`crate::located::Words`]); it takes no
    /// part in what the unit is.
    pub(crate) words: Worded,
    /// Whether it is a reading of a command with the words the shell makes
    /// of its brace lists, besides the one as the line writes it: what it
    /// finds that the other found too is said once. Set as it is added.
    pub(crate) spelled: bool,
}

/// A `Get-Process` written inside an argument: its own arguments, and what
/// follows it before the value is used.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Listing {
    pub(crate) args: Vec<Arg>,
    pub(crate) between: Vec<Between>,
}

/// A stage between a `Get-Process` listing and the `Stop-Process` it feeds.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Between {
    /// `Where-Object`, with its arguments (a block that is a simple
    /// comparison is read into `Name -eq value`).
    Where(Vec<Arg>),
    /// `Sort-Object`, and a `Select-Object` that only picks (see
    /// [`Between::select`]): some of the same processes.
    Narrows,
    /// Anything else, which may hand on processes the listing did not.
    Other,
}

impl Between {
    /// A `Select-Object` stage given `args`: it keeps some of the same
    /// processes, unless it is given `-ExpandProperty` (any prefix of three
    /// letters or more, written `-exp` or `-exp:Parent`) or a calculated
    /// property (a hashtable or a script block), which hand on other
    /// objects, such as a process's parent.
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

/// Where and how a unit's paths are read: the folder an earlier `cd` moved
/// to, and whether its wildcards match hidden names.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Scope<'a> {
    pub(crate) dir: Option<&'a Arg>,
    pub(crate) hidden: bool,
}

impl Unit {
    pub(crate) fn new(shell: Shell, program: Arg, args: Vec<Arg>, stage: Option<Stage>) -> Self {
        Self {
            shell,
            program,
            args,
            lookalikes: Vec::new(),
            plain_time: false,
            bare_exec: false,
            wrappers: Vec::new(),
            stage,
            reads: Reads::Nothing,
            stdin: None,
            dir: None,
            elsewhere: Vec::new(),
            stayed: Vec::new(),
            adrift: false,
            rerun: Rc::default(),
            hidden: false,
            startup: Rc::default(),
            repeated: false,
            downloaded: false,
            relocates: false,
            called: false,
            followed: false,
            autocd: false,
            aliased: false,
            listings: Vec::new(),
            unread_item: false,
            listed: Vec::new(),
            joined: Vec::new(),
            argument_variables: Noted::default(),
            depth: 0,
            names: None,
            place: Placed::default(),
            words: Worded::default(),
            spelled: false,
        }
    }

    /// Whether the argument at `at` reads as a `NAME=value` assignment but
    /// is not written as one (see [`Unit::lookalikes`]): the program, where
    /// a word that starts a command of its own steps over assignments.
    pub(crate) fn lookalike(&self, at: usize) -> bool {
        self.lookalikes.len() == self.args.len() && self.lookalikes.get(at).copied() == Some(true)
    }

    /// [`Unit::lookalikes`] of what is left of the unit when its first
    /// `start` arguments come off and the one at `start` is the program.
    pub(crate) fn lookalikes_after(&self, start: usize) -> Vec<bool> {
        if self.lookalikes.len() == self.args.len() {
            self.lookalikes
                .get(start + 1..)
                .unwrap_or_default()
                .to_vec()
        } else {
            Vec::new()
        }
    }

    /// The comma list `arg`, one of the unit's arguments, starts: `arg`
    /// and each argument after it that goes on it. `None` when the unit
    /// does not know its lists: it is not one the walk read, or its
    /// arguments changed since.
    pub(crate) fn list<'a>(&'a self, arg: &'a Arg) -> Option<Vec<&'a Arg>> {
        let at = self.at(arg)?;
        let mut items = vec![arg];
        items.extend(
            self.args[at + 1..]
                .iter()
                .zip(&self.joined[at + 1..])
                .take_while(|(_, joined)| **joined)
                .map(|(item, _)| item),
        );
        Some(items)
    }

    /// Whether `arg`, one of the unit's arguments, goes on the list of the
    /// one before it; `None` when the unit does not know its lists (see
    /// [`Unit::list`]).
    pub(crate) fn continues(&self, arg: &Arg) -> Option<bool> {
        self.at(arg).map(|at| self.joined[at])
    }

    /// Where `arg` is among the unit's arguments, when it is one of them
    /// and the unit knows its lists.
    fn at(&self, arg: &Arg) -> Option<usize> {
        if self.joined.len() != self.args.len() {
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

    /// The variables the unit's arguments read: [`Unit::names`] when the
    /// grammar gave them, and otherwise the ones its arguments that are only
    /// known when it runs name.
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
            hidden: self.hidden,
        }
    }

    /// Every other folder the line may be in when this unit runs, besides
    /// [`Self::dir`], each once: where a `cd` before it that may not have run
    /// ([`Self::elsewhere`]) or may have failed ([`Self::stayed`]) left the
    /// line, a folder only known when it runs past the most the guard
    /// follows, and the one a loop or a function body may run it again from
    /// ([`Self::again`]). Its paths are judged from each of them too.
    pub(crate) fn others(&self) -> Vec<Dir> {
        let mut folders = self.moved_off();
        let again = self.again_from(&folders);
        folders.extend(again);
        folders
    }

    /// [`Self::others`] but [`Self::again`]: the folders a `cd` before it
    /// that may not have run or may have failed left the line in.
    pub(crate) fn moved_off(&self) -> Vec<Dir> {
        others(
            self.dir.as_deref(),
            &self.elsewhere,
            &self.stayed,
            self.adrift,
        )
    }

    /// The folders a loop or a function body may run it again from (see
    /// [`Self::rerun`]), each once, but the ones the unit is judged from
    /// already.
    pub(crate) fn again(&self) -> Vec<Dir> {
        self.again_from(&self.moved_off())
    }

    /// [`Self::again`], given what [`Self::moved_off`] gives.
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

    /// This unit as it runs with the line in `dir`, one of
    /// [`Self::others`]: judged from there alone, so a run of a file the
    /// line wrote, which is judged from every folder already, is not read
    /// again.
    pub(crate) fn in_folder(&self, dir: Dir) -> Self {
        Self {
            dir,
            elsewhere: Vec::new(),
            stayed: Vec::new(),
            adrift: false,
            rerun: Rc::default(),
            ..self.clone()
        }
    }

    /// The program's name for the rules, when it is known: the last part of
    /// its path; for Windows, in lower case and without `.exe`; for
    /// PowerShell, its cmdlet's name when it is an alias.
    pub(crate) fn key(&self) -> Option<String> {
        self.program.known().map(|program| key(program, self.shell))
    }
}

/// The functions that [`Split::reaching`] keeps, by name, and the first unit
/// that may call each name, so that which functions a unit may call, and
/// whether a name was called before, are lookups and not a read of every
/// function or every earlier unit.
///
/// A unit may call a function when its program is the function's name, or
/// its path ends in it (the key is in lower case, so a function whose name
/// differs only in case counts too).
#[derive(Debug, Default)]
struct Names {
    /// The functions of each name as written. A later definition that surely
    /// runs in the line's own shell replaces the earlier ones, as it does in
    /// the shell, so that a name defined many times is one entry and not as
    /// many as there are definitions; one that may not run (or runs in a
    /// shell of its own) is kept beside them, since the earlier one may be
    /// the function a call reaches.
    exact: HashMap<String, Vec<usize>>,
    /// The functions by their name in lower case.
    lower: HashMap<String, Vec<usize>>,
    /// The first unit whose program is the name as written, and the first
    /// whose key is the name.
    first_exact: HashMap<String, usize>,
    first_key: HashMap<String, usize>,
}

impl Names {
    /// Note that the function `name` is `at` in [`Split::reaching`]. When
    /// `replaces`, the definition surely runs in the line's own shell, so it
    /// takes the place of the earlier functions of the same name; otherwise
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

    /// Note that the unit `unit` is the one at `at`, and give the functions
    /// it may call, each once and in the order they were added.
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

    /// The functions a unit that is already noted may call.
    fn calling(&self, unit: &Unit) -> Vec<usize> {
        if unit.shell != Shell::Posix {
            return Vec::new();
        }
        self.find(unit.program.known(), unit.key().as_deref())
    }

    /// The functions named `program`, or whose lower case name is `key`.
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

    /// The first unit that may call the function `name`.
    fn first_call(&self, name: &str) -> Option<usize> {
        let by_name = self.first_exact.get(name).copied();
        let by_key = self.first_key.get(&name.to_ascii_lowercase()).copied();
        match (by_name, by_key) {
            (Some(one), Some(other)) => Some(one.min(other)),
            (one, other) => one.or(other),
        }
    }
}

/// The name rules know a program by.
///
/// On Windows a name is read by its last part after a drive's colon too: cmd
/// and PowerShell run `C:shutdown` from that drive's current folder, and an
/// elevated cmd starts in `C:\\Windows\\System32`. Windows drops the dots and
/// spaces that end a file's name, so `shutdown.exe.` is `shutdown`. A name
/// that is no more than a drive (PowerShell's `C:`) or dots (`.`) stays as
/// it is.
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

/// Whether the Windows path `path` starts at the root of a drive (`C:\x`,
/// `\x`, `\\server\share`), not at the folder the line is in.
fn rooted(path: &str) -> bool {
    match path.as_bytes() {
        [b'/' | b'\\', ..] => true,
        [letter, b':', b'/' | b'\\', ..] => letter.is_ascii_alphabetic(),
        _ => false,
    }
}

/// The option and the value of a word that is an option with its value
/// attached (`--post-file=f`, `-x=f`): a `-` or `--` and a plain name, then
/// `=` and the value.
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

/// Whether `text`, a word as the shell expands it, is a wildcard pattern:
/// it holds a `*` or a `?`, or a `[` with a `]` after it (a `[` alone is a
/// name, as the program `[` is).
pub(crate) fn pattern(text: &str) -> bool {
    text.contains(['*', '?'])
        || text
            .split_once('[')
            .is_some_and(|(_, rest)| rest.contains(']'))
}

/// A write a redirect makes: `> file`, `>> file`.
#[derive(Debug, Clone)]
pub(crate) struct Write {
    pub(crate) shell: Shell,
    pub(crate) target: Arg,
    /// As [`Unit::dir`].
    pub(crate) dir: Dir,
    /// As [`Unit::hidden`].
    pub(crate) hidden: bool,
    /// As [`Unit::place`]: the command it is on.
    pub(crate) place: Placed,
    /// The word of its file, when the line is read for its ranges: by its
    /// place in [`crate::located::Placing::spots`].
    pub(crate) spot: Option<usize>,
    /// Whether `dir` is one of the other folders the line may be in (see
    /// [`Unit::others`]), not where the walk has it: the write is judged
    /// from there, but a later run of a file the line wrote has its own
    /// reading of those folders, so it is not counted among the files
    /// written.
    pub(crate) also: bool,
    /// Whether `dir`, one of those other folders, is only one because the
    /// command as written leads somewhere a reading with a value of a `cd`
    /// leads to as well (see [`Split::valued_others`]): no `cd` that failed
    /// left the line there.
    pub(crate) valued: bool,
}

impl Write {
    pub(crate) fn scope(&self) -> Scope<'_> {
        Scope {
            dir: self.dir.as_deref(),
            hidden: self.hidden,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::limits::{MAX_DIR_LEN, MAX_QUIET};
    use super::variables::{
        is_option_loader, ruby_parts, MOST_GRANTED, MOST_LOOKED_AT, MOST_RUBY_VALUES,
    };
    use super::{
        names_one_path, parse, read_variable_command, ruby_loader, split, split_on, Arg, Dir,
        Recovery, Split, MAX_LEN,
    };
    use crate::Shell;
    use std::rc::Rc;

    #[test]
    fn a_line_runs_on_windows_by_its_drives_and_names_a_mount_by_the_host() {
        let line = |drive, home, mounted| {
            split_on("ls", Shell::Posix, (drive, home, mounted), false, false)
        };
        for (drive, home, windows, mounted) in [
            (None, None, false, false),
            (Some('C'), None, true, false),
            (None, Some('D'), true, false),
            (None, None, false, true),
        ] {
            let split = line(drive, home, mounted);
            assert_eq!(split.on_windows(), windows);
            assert_eq!(split.mounted(), mounted);
        }
        // A host that names no mount.
        let alone = split("ls", Shell::Posix, (Some('C'), None), false, false);
        assert!(alone.on_windows());
        assert!(!alone.mounted());
        assert!(!split("ls", Shell::Posix, (None, None), false, false).on_windows());
    }

    #[test]
    fn a_command_a_variable_names_is_read_to_the_budget_and_said_once() {
        let mut split = Split::default();
        assert!(read_variable_command(&mut split, MAX_LEN));
        assert!(split.findings.is_empty());
        // Past the budget: no more reading, and the line says so once.
        assert!(!read_variable_command(&mut split, 1));
        assert!(!read_variable_command(&mut split, 1));
        assert!(!read_variable_command(&mut split, 0));
        assert_eq!(split.findings.len(), 1);
    }

    #[test]
    fn a_value_given_again_right_after_is_noted_once() {
        let mut split = Split::default();
        for _ in 0..3 {
            split.note_argument_variable("PAGER".to_string(), Arg::Known("a".to_string()));
        }
        assert_eq!(split.argument_variables.len(), 1);
        split.note_argument_variable("PAGER".to_string(), Arg::Known("b".to_string()));
        split.note_argument_variable("PAGER".to_string(), Arg::Known("a".to_string()));
        assert_eq!(split.argument_variables.len(), 3);
        split.truncate_argument_variables(1);
        let kept: Vec<_> = split
            .argument_variables
            .iter()
            .map(|(name, value)| (name.clone(), value.text().to_string()))
            .collect();
        assert_eq!(kept, [("PAGER".to_string(), "a".to_string())]);
    }

    /// What `--output=…` is given, as `unknown_joined` reads the word `source`.
    fn joined(source: &str) -> Option<String> {
        super::unknown_joined(&Arg::Unknown(source.to_string()), |name| name == "--output")
            .map(|value| value.text().to_string())
    }

    #[test]
    fn the_value_of_an_option_is_what_follows_its_name_as_the_program_reads_it() {
        assert_eq!(joined("\"--output=$X\"").as_deref(), Some("$X"));
        // The quotes that close and open again, and the backtick PowerShell
        // escapes a letter with, are no part of the name or of the value.
        assert_eq!(joined("\"--out\"put=%X%").as_deref(), Some("%X%"));
        assert_eq!(joined("\"--out`put=$X\"").as_deref(), Some("$X"));
        assert_eq!(joined("\"--`output=$X\"").as_deref(), Some("$X"));
        assert_eq!(joined("\"--output=a`b$X\"").as_deref(), Some("a`b$X"));
        // A backtick before a letter that is another character in double
        // quotes (`` `t `` is a tab) is not the letter, and in single quotes
        // none escapes.
        assert_eq!(joined("\"--ou`tput=$X\""), None);
        assert_eq!(joined("\"--o`utput=$X\""), None);
        assert_eq!(joined("'--out`put='$X"), None);
        // A quote of the other kind inside quotes is a character.
        assert_eq!(joined("\"--out'put=$X\""), None);
    }

    #[test]
    fn a_loader_holds_options_or_one_path() {
        for name in [
            "RUBYOPT",
            "JRUBY_OPTS",
            "RAKEOPT",
            "SPEC_OPTS",
            "RUBOCOP_OPTS",
            "TESTOPTS",
            "JAVA_TOOL_OPTIONS",
            "JAVA_OPTS",
        ] {
            let loader = ruby_loader(name, false).expect(name);
            assert!(is_option_loader(loader), "{name}");
            assert!(!names_one_path(name), "{name}");
        }
        for name in [
            "IRBRC",
            "PRYRC",
            "JAVACMD",
            "BUNDLE_USER_PLUGIN",
            "RAKE_SYSTEM",
            "RUBYLIB",
            "GEM_HOME",
            "BUNDLE_GEMFILE",
            "RBENV_HOOK_PATH",
        ] {
            let loader = ruby_loader(name, false);
            assert!(
                loader.is_none_or(|loader| !is_option_loader(loader)),
                "{name}"
            );
            assert!(names_one_path(name), "{name}");
        }
        // The names of variables are read in any case where Windows reads them.
        assert!(names_one_path("irbrc"));
        assert!(names_one_path("bundle_gemfile"));
        assert!(names_one_path("location"));
        assert!(names_one_path("BASH_ENV"));
        assert!(names_one_path("ENV"));
        assert!(!names_one_path("irbrc_not"));
        assert!(!names_one_path("PATH_NOT_READ"));
    }

    #[test]
    fn the_parts_of_a_loader_are_counted_by_what_it_holds() {
        // Options count each word and each part of the lists in them.
        assert_eq!(ruby_parts("RUBYOPT", "-r a -r b"), 4);
        assert_eq!(ruby_parts("RUBYOPT", "-Ia:b"), 2);
        assert_eq!(ruby_parts("SPEC_OPTS", "-r a"), 2);
        assert_eq!(ruby_parts("JAVA_OPTS", "-Xmx2g -Da=b;c"), 3);
        // The paths a pattern of rspec's expands to count as well, each is
        // judged for every command: a group's alternatives add, groups multiply,
        // an empty alternative is one, and patterns (at a comma, in a group or
        // out of one, or a space) add.
        assert_eq!(ruby_parts("SPEC_OPTS", "-P spec/*.rb"), 2);
        assert_eq!(ruby_parts("SPEC_OPTS", "-P spec/{a,b}"), 2 + 2);
        assert_eq!(ruby_parts("SPEC_OPTS", "-P {a,{b,c}}x"), 2 + 3);
        assert_eq!(ruby_parts("SPEC_OPTS", "-P {,}"), 2 + 2);
        assert_eq!(ruby_parts("SPEC_OPTS", "-P {a,b}{c,d,e}"), 2 + 6);
        assert_eq!(ruby_parts("SPEC_OPTS", "-P a{b,c},d{e,f},g"), 2 + 5);
        assert_eq!(ruby_parts("SPEC_OPTS", "-P a,b,c"), 2 + 3);
        assert_eq!(ruby_parts("SPEC_OPTS", "-P spec/a,spec/b"), 2 + 2);
        assert_eq!(ruby_parts("SPEC_OPTS", "-P a{b,c} -P d{e,f,g}"), 4 + 5);
        assert_eq!(ruby_parts("TESTOPTS", "-P {a,b} {c,d}"), 3 + 4);
        assert_eq!(ruby_parts("RUBOCOP_OPTS", "-P {a,b}{c,d}"), 2 + 4);
        assert_eq!(ruby_parts("SPEC_OPTS", "-P {a,b}{c,d"), 2 + 4);
        assert_eq!(ruby_parts("SPEC_OPTS", "-P a},{b"), 2 + 2);
        assert_eq!(
            ruby_parts("SPEC_OPTS", &format!("-P x{}", "{a,b}".repeat(6))),
            2 + 64
        );
        // Not a pattern of rspec's: the braces of Ruby's options count nothing.
        assert_eq!(ruby_parts("RUBYOPT", "-I{a,b}"), 1);
        assert_eq!(ruby_parts("JAVA_OPTS", "-D{a,b}"), 1);
        // A path or a list of folders counts each folder.
        assert_eq!(ruby_parts("IRBRC", "x y"), 1);
        assert_eq!(ruby_parts("RUBYLIB", "a:b:c"), 3);
        assert_eq!(ruby_parts("PRYRC", "a;b"), 2);
        // What a program does not read counts nothing.
        assert_eq!(ruby_parts("PAGER", "a b c"), 0);
    }

    #[test]
    fn the_values_of_a_loop_are_looked_through_up_to_the_most() {
        let noted = |names: &[(&str, usize)]| {
            let mut split = Split::default();
            for (name, count) in names {
                for at in 0..*count {
                    let value = Arg::Known(format!("/opt/{at}"));
                    split.note_argument_variable((*name).to_string(), value);
                }
            }
            split
        };
        let unknown = |found: &[(String, Arg)]| {
            found
                .last()
                .is_some_and(|(_, value)| value.known().is_none())
        };
        // Only the variables Ruby loads code through are given, from the one
        // the body began after.
        let mut split = Split::default();
        for name in ["RUBYOPT", "PAGER", "IRBRC", "PRYRC"] {
            split.note_argument_variable(name.to_string(), Arg::Known("x".to_string()));
        }
        assert_eq!(split.ruby_values_since(0).len(), 3);
        assert_eq!(split.ruby_values_since(2).len(), 2);
        assert_eq!(split.ruby_values_since(4).len(), 0);
        // As many as are read are all known; past them, one says the rest is
        // only known when it runs.
        let found = noted(&[("IRBRC", MOST_RUBY_VALUES)]).ruby_values_since(0);
        assert_eq!(found.len(), MOST_RUBY_VALUES);
        assert!(!unknown(&found));
        let found = noted(&[("IRBRC", MOST_RUBY_VALUES), ("irbrc", 2)]).ruby_values_since(0);
        assert_eq!(found.len(), MOST_RUBY_VALUES + 1);
        assert!(unknown(&found));
        // The same where a body gave more values than are looked at.
        let found = noted(&[("IRBRC", 1), ("PAGER", MOST_LOOKED_AT - 1)]).ruby_values_since(0);
        assert_eq!(found.len(), 1);
        assert!(!unknown(&found));
        let found = noted(&[("IRBRC", 1), ("PAGER", MOST_LOOKED_AT)]).ruby_values_since(0);
        assert_eq!(found.len(), 1);
        assert!(unknown(&found));
    }

    #[test]
    fn the_values_of_the_grants_reach_the_units_they_cover_and_no_others() {
        let units = |count: usize| {
            let line = vec!["ls"; count].join("; ");
            split_on(&line, Shell::Posix, (None, None, false), false, false)
        };
        let held = |split: &Split, at: usize| -> Vec<String> {
            split.units[at]
                .argument_variables
                .ruby_values()
                .into_iter()
                .map(|(name, value)| format!("{name}={}", value.text()))
                .collect()
        };
        let value = |name: &str, text: &str| (name.to_string(), Arg::Known(text.to_string()));
        // A grant reaches the units of its range, not the ones after it, and
        // where two overlap a value both hold is held once.
        let mut split = units(6);
        split.give_granted(&[
            (1..3, vec![value("IRBRC", "/opt/a")]),
            (
                2..4,
                vec![value("IRBRC", "/opt/a"), value("PRYRC", "/opt/b")],
            ),
        ]);
        let all = ["IRBRC=/opt/a".to_string(), "PRYRC=/opt/b".to_string()];
        assert!(held(&split, 0).is_empty());
        assert_eq!(held(&split, 1), all[..1]);
        assert_eq!(held(&split, 2), all);
        assert_eq!(held(&split, 3), all);
        assert!(held(&split, 4).is_empty());
        assert!(held(&split, 5).is_empty());
        // A grant that ends where the line does reaches the last unit; one
        // that starts and ends in the same place reaches none.
        let mut split = units(3);
        split.give_granted(&[
            (2..9, vec![value("IRBRC", "/opt/a")]),
            (1..1, vec![value("PRYRC", "/opt/b")]),
        ]);
        assert!(held(&split, 0).is_empty());
        assert!(held(&split, 1).is_empty());
        assert_eq!(held(&split, 2), all[..1]);
        // Only so many distinct values are kept; past them a unit is given
        // the one only known when it runs.
        let mut split = units(MOST_GRANTED + 8);
        let grants: Vec<_> = (0..MOST_GRANTED + 8)
            .map(|at| (at..at + 1, vec![value("IRBRC", &format!("/opt/{at}"))]))
            .collect();
        split.give_granted(&grants);
        assert_eq!(held(&split, 0), ["IRBRC=/opt/0".to_string()]);
        assert_eq!(
            held(&split, MOST_GRANTED - 2),
            [format!("IRBRC=/opt/{}", MOST_GRANTED - 2)]
        );
        for at in MOST_GRANTED - 1..MOST_GRANTED + 8 {
            let found = split.units[at].argument_variables.ruby_values();
            assert_eq!(found.len(), 1, "{at}");
            assert!(found[0].1.known().is_none(), "{at}");
        }
        // As many values as a unit looks through are all it is given.
        let mut split = units(1);
        let most: Vec<_> = (0..MOST_RUBY_VALUES)
            .map(|at| value("IRBRC", &format!("/opt/{at}")))
            .collect();
        split.give_granted(&[(0..1, most)]);
        let found = split.units[0].argument_variables.ruby_values();
        assert_eq!(found.len(), MOST_RUBY_VALUES);
        assert!(found.iter().all(|(_, value)| value.known().is_some()));
        // More values at once than a unit looks through end in that one too.
        let mut split = units(2);
        let many: Vec<_> = (0..MOST_RUBY_VALUES + 3)
            .map(|at| value("IRBRC", &format!("/opt/{at}")))
            .collect();
        split.give_granted(&[(0..1, many)]);
        let found = split.units[0].argument_variables.ruby_values();
        assert_eq!(found.len(), MOST_RUBY_VALUES + 1);
        assert!(found
            .last()
            .is_some_and(|(_, value)| value.known().is_none()));
        assert!(held(&split, 1).is_empty());
    }

    #[test]
    fn a_long_list_of_values_drops_without_recursing() {
        let mut split = Split::default();
        for at in 0..200_000 {
            split.note_argument_variable("PAGER".to_string(), Arg::Known(at.to_string()));
        }
        assert_eq!(split.argument_variables.len(), 200_000);
        drop(split);
    }

    /// The allocations of the folders past [`MAX_DIR_LEN`] that `split` keeps:
    /// where each unit, write, read and piece of code runs, and the other
    /// folders it may run from.
    fn long_folder_allocations(split: &Split) -> usize {
        let mut folders: Vec<&Dir> = Vec::new();
        for unit in &split.units {
            folders.push(&unit.dir);
            folders.extend(&unit.elsewhere);
            folders.extend(&unit.stayed);
            folders.extend(unit.rerun.iter());
        }
        folders.extend(split.writes.iter().map(|write| &write.dir));
        folders.extend(split.reads.iter().map(|read| &read.dir));
        folders.extend(split.importing.iter().map(|code| &code.dir));
        let mut at: Vec<*const Arg> = folders
            .into_iter()
            .flatten()
            .filter(|folder| folder.text().len() > MAX_DIR_LEN)
            .map(Rc::as_ptr)
            .collect();
        at.sort_unstable();
        at.dedup();
        at.len()
    }

    #[test]
    fn a_folder_a_cd_kept_is_shared_by_every_command_after_it() {
        // A folder past what the guard follows keeps its whole text, and a
        // copy of it in each unit was memory that grew with the square of
        // the line (#369). Every shape holds the folder once for the line,
        // however many commands come after the `cd`: the count of
        // allocations does not grow with them.
        let folder = format!("/{}", "a".repeat(2 * MAX_DIR_LEN));
        let assigned = format!("d={folder}; cd \"$d\"; ");
        let moved = format!("cd {folder}; ");
        let tried = format!("cd {folder} || true; ");
        let joined = format!("cd \"$HOME{folder}\"; ");
        let looped = format!("cd {folder}; for i in 1 2; do ");
        for (head, each, tail) in [
            (&moved, "ls; ", ""),
            (&assigned, "ls; ", ""),
            (&joined, "ls; ", ""),
            (&moved, "touch x; cat y; ", ""),
            (&moved, "./run.sh; ", ""),
            // The `cd` that may not have run leaves the line in the folder
            // and where it began.
            (&tried, "ls; ", ""),
            (&looped, "ls; ", "done"),
        ] {
            for count in [8, 64] {
                let line = format!("{head}{}{tail}", each.repeat(count));
                let split = split(&line, Shell::Posix, (None, None), false, false);
                assert!(
                    split.units.len() > count,
                    "{head:.20}: {} units",
                    split.units.len()
                );
                let held = long_folder_allocations(&split);
                assert_eq!(
                    held, 1,
                    "{head:.20} then {count} of {each:?}: {held} copies of the folder"
                );
            }
        }
    }

    fn parsed(text: &str, language: &tree_sitter::Language) -> Split {
        let mut split = Split::default();
        let _ = parse(&mut split, text, language, Recovery::Counted);
        split
    }

    #[test]
    fn a_text_read_whole_without_an_error_is_read_without_the_log() {
        let posix = tree_sitter_bash::LANGUAGE.into();
        let powershell = tree_sitter_powershell::LANGUAGE.into();
        for (text, language) in [
            ("git status && ls -la src | grep foo > out.txt", &posix),
            (&"echo a b c | sort; ".repeat(40), &posix),
            (
                "Get-ChildItem -Recurse src | Where-Object { $_.Length -gt 1kb }",
                &powershell,
            ),
        ] {
            let split = parsed(text, language);
            assert_eq!((split.scanned, split.recoveries), (0, 0), "{text}");
            assert!(split.quiet <= MAX_QUIET, "{text}");
            assert!(split.findings.is_empty(), "{text}");
        }
    }

    #[test]
    fn a_text_with_an_error_or_past_the_quiet_steps_is_read_again_with_the_log() {
        let posix = tree_sitter_bash::LANGUAGE.into();
        let powershell = tree_sitter_powershell::LANGUAGE.into();
        // An error: every recovery is counted, as the log of the whole
        // parse says.
        let split = parsed(&"1 2 ".repeat(10), &powershell);
        assert!(split.recoveries > 0);
        assert!(split.scanned > 0);
        // Longer than the quiet steps allow: read again with the log.
        let split = parsed(&"echo a b c | sort; ".repeat(2_000), &posix);
        assert_eq!(split.quiet, MAX_QUIET + 1);
        assert!(split.scanned > 0);
        assert!(split.findings.is_empty());
        // Once the line's quiet steps are spent, a text is read with the log
        // from its start.
        let mut split = Split::default();
        let long = "echo a b c | sort; ".repeat(2_000);
        let _ = parse(&mut split, &long, &posix, Recovery::Counted);
        let scanned = split.scanned;
        let _ = parse(&mut split, "ls", &posix, Recovery::Counted);
        assert!(split.scanned > scanned);
    }
}
