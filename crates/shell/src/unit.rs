//! A command line split into units, one per program it runs, whichever
//! grammar split it; and the helpers that read a unit's arguments.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use crate::dotglob;
use crate::effect::Kind;
use crate::extended::{self, AUTO_CD, EXTENDED_GLOB};
use crate::inline;
use crate::located::{Placed, Placing, Worded};
use crate::said::Said;
use crate::startup::{self, Startup};
use crate::{Finding, Rule, Shell};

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

/// One of the two options in [`Hidden`].
#[derive(Debug, Clone, Copy)]
pub(crate) enum Flag {
    Bash,
    Zsh,
}

/// The two options that let a wildcard match a leading dot: bash's (`shopt
/// -s dotglob`, `GLOBIGNORE`) and zsh's (`setopt globdots`). Each has its own
/// off switch, which is an error in the other shell and so clears only its
/// own; hidden names match when either is on.
///
/// zsh's `extendedglob` (see [`crate::extended`]) is kept with them: it
/// does not make a wildcard match a leading dot, but reaches as far and is
/// given back the same way.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Hidden {
    bash: bool,
    zsh: bool,
    extended: bool,
}

impl Hidden {
    const ON: Self = Self {
        bash: true,
        zsh: true,
        extended: false,
    };

    fn any(self) -> bool {
        self.bash || self.zsh
    }

    /// Either shell's flag on in `self` or `other`.
    pub(crate) fn or(self, other: Self) -> Self {
        Self {
            bash: self.bash || other.bash,
            zsh: self.zsh || other.zsh,
            extended: self.extended || other.extended,
        }
    }
}

/// The folder a redirect opens its file from. A redirect on a `cd` is opened
/// before the `cd` runs, so from the folder the `cd` starts in, not the one
/// it goes to.
#[derive(Debug, Clone, Default)]
pub(crate) enum OpensFrom {
    /// Where the line is when the redirect is read.
    #[default]
    Line,
    /// The folder a unit starts in, with the others the line may be in then
    /// (see [`Start`]).
    Start(Box<Start>),
    /// The folder a unit starts in, with the others the line may be in then,
    /// and also where the line is when the redirect is read (where the unit
    /// goes): the folder the unit starts in is not certain, because its body
    /// runs more than once or an earlier `cd` may not have moved the line,
    /// so either may be the one.
    Both(Box<Start>),
    /// Any of these folders, and also where the line is when the redirect is
    /// read: a call to a function whose body moves the line starts in the
    /// folder the line is in when it is called, which is not known; the
    /// folders it was defined in are the ones the walk can name.
    Among(Vec<Dir>),
}

/// The folder a unit starts in, as [`OpensFrom`] names it. Kept behind a
/// box, so an [`OpensFrom`], which the walk holds at every level it
/// recurses through, stays small.
#[derive(Debug, Clone)]
pub(crate) struct Start {
    /// As [`Unit::dir`]; `None`: where the line began.
    dir: Dir,
    /// The other folders the line may be in then (as [`Unit::others`]).
    others: Vec<Dir>,
    /// Whether a `cd` that may not have run is among what left it there
    /// (see [`Split::unsure_writes`]).
    unsure: bool,
    /// For [`OpensFrom::Both`], where the unit went.
    went: Went,
}

/// Where a unit that [`OpensFrom::Both`] names went.
#[derive(Debug, Clone)]
enum Went {
    /// Where the line is when the redirect is read.
    Here,
    /// This folder (`None`: where the line began). It is not where the line
    /// is while what the unit's command expands is read from where it
    /// started (see [`Split::enter_start`]).
    To(Dir),
}

impl OpensFrom {
    fn start(dir: Dir, others: Vec<Dir>, unsure: bool) -> Self {
        Self::Start(Box::new(Start {
            dir,
            others,
            unsure,
            went: Went::Here,
        }))
    }

    fn both(dir: Dir, others: Vec<Dir>, went: Went) -> Self {
        Self::Both(Box::new(Start {
            dir,
            others,
            unsure: true,
            went,
        }))
    }
}

/// A redirect of a file onto the units of a statement: `cmd < f`, `cmd > f`.
#[derive(Debug, Clone)]
pub(crate) struct Redirect {
    /// The units it applies to, by index in [`Split::units`].
    pub(crate) units: Range<usize>,
    pub(crate) target: Arg,
    /// Whether it feeds the units' input (`<`), and not their output.
    pub(crate) input: bool,
    /// Whether the target is the text fed, a here-string or a
    /// here-document, and not a file.
    pub(crate) text: bool,
    /// The word of its file, when the line is read for its ranges (see
    /// [`Write::spot`]).
    pub(crate) spot: Option<usize>,
}

/// A redirect written on a descriptor by number (`3< file`, `3<<< text`,
/// `3> file`), for the script a command is given as that descriptor
/// (`bash /dev/fd/3`).
#[derive(Debug, Clone)]
pub(crate) struct Opening {
    /// The units it applies to, by index in [`Split::units`]: those the
    /// shell opens it for (a redirect after a list or a pipeline is the last
    /// command's alone, see [`Written::placed`]).
    pub(crate) units: Range<usize>,
    /// The number of the descriptor.
    pub(crate) number: u64,
    /// The width in bytes of the command, group or loop it is written on: of
    /// two redirects on one descriptor, the shell opens the one on the wider
    /// one first, so the narrower one is what the command gets.
    pub(crate) width: usize,
    /// Its index in [`Split::redirects`] when it names a file; `None` when
    /// it feeds text, copies or closes a descriptor: what it opens is then
    /// not a file the line shows.
    pub(crate) redirect: Option<usize>,
    /// The folders the shell opens its file from (see [`OpensFrom`]): where
    /// a group's starts, not where its commands go; empty when it names no
    /// file.
    pub(crate) from: Vec<Dir>,
}

/// How a redirect is written on a descriptor: its number, the width in
/// bytes of what it is written on (see [`Opening`]) and the folders the
/// shell opens its file from. The number is `None` when the redirect writes
/// none and the operator names none either (`<&` is the input's, `>&` the
/// output's), or when the number is no number (`{fd}`).
#[derive(Debug, Clone, Default)]
pub(crate) struct Written {
    pub(crate) descriptor: Option<u64>,
    pub(crate) width: usize,
    pub(crate) from: Vec<Dir>,
    /// The units the shell opens it on when that is fewer than the units
    /// the redirect is held on: the last command of a list or a pipeline
    /// that ends in it (`a | b 3< f` opens `f` for `b` only, though the
    /// redirect is held on both). `None` when they are the same.
    pub(crate) placed: Option<Range<usize>>,
}

/// Units a command is handed the result of: what runs in its `$(…)` and
/// `<(…)`, in its here-document, in the value of an argument.
#[derive(Debug, Clone)]
pub(crate) struct Nested {
    /// The command's own units, by index in [`Split::units`].
    pub(crate) command: Range<usize>,
    /// The units that run for it.
    pub(crate) inside: Range<usize>,
}

/// The last commands of the values an `alias` gives one name (see
/// [`Split::alias_commands`]).
pub(crate) enum AliasCommands<'a> {
    /// The line defines the name more times than the guard keeps.
    Unread,
    /// The unit of each value's last command.
    Known(&'a [usize]),
}

/// A variable set from what a substitution prints: `k=$(cat f)`.
#[derive(Debug, Clone)]
pub(crate) struct Assigned {
    pub(crate) name: String,
    pub(crate) inside: Range<usize>,
    /// The variables the value names itself: `j=$k`, `j="$k-x"`.
    pub(crate) uses: Vec<String>,
}

/// The variables `text` names, as `$k`, `${k}` and `${k:-x}` do (`$key` is
/// not `k`).
pub(crate) fn referenced(text: &str) -> Vec<String> {
    text.split('$')
        .skip(1)
        .filter_map(|piece| {
            let piece = piece.strip_prefix('{').unwrap_or(piece);
            let end = piece
                .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                .unwrap_or(piece.len());
            piece.get(..end).filter(|name| !name.is_empty())
        })
        .map(str::to_string)
        .collect()
}

/// The variables PowerShell `text` names, in lower case as PowerShell
/// matches them, without a scope: `$k`, `${K}` and `$script:k` all name `k`
/// (`$env:k` names the environment, `env`).
pub(crate) fn referenced_powershell(text: &str) -> Vec<String> {
    const SCOPES: [&str; 5] = ["script", "global", "local", "private", "using"];
    text.split('$')
        .skip(1)
        .filter_map(|piece| {
            let piece = piece.strip_prefix('{').unwrap_or(piece);
            let name = |piece: &str| {
                let end = piece
                    .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                    .unwrap_or(piece.len());
                piece.get(..end).unwrap_or_default().to_ascii_lowercase()
            };
            let first = name(piece);
            let scoped = piece
                .get(first.len()..)
                .and_then(|rest| rest.strip_prefix(':'))
                .filter(|_| SCOPES.contains(&first.as_str()))
                .map(name);
            Some(scoped.unwrap_or(first)).filter(|name| !name.is_empty())
        })
        .collect()
}

/// The variables `text` names in `shell`: see [`referenced`] and
/// [`referenced_powershell`].
pub(crate) fn referenced_in(text: &str, shell: Shell) -> Vec<String> {
    match shell {
        Shell::PowerShell => referenced_powershell(text),
        Shell::Posix | Shell::Cmd => referenced(text),
    }
}

/// A function definition, noted where it begins (see [`Split::defining`]).
#[derive(Debug)]
pub(crate) struct Defining {
    /// The function's name, as a call names it.
    pub(crate) name: String,
    /// Where the line is when the definition begins.
    dir: Dir,
    /// How many `cd`s this shell had run, as the walk counts them (a
    /// subshell gives them back), and how many units the walk had.
    moves: usize,
    first: usize,
    /// Whether where the line is then is not certain (see
    /// [`Split::opens_here`]).
    unsure: bool,
    /// Whether the definition has a redirect of a file named by a folder.
    opens: bool,
    /// Whether the definition surely runs in the line's own shell, and so
    /// takes the place of an earlier definition of the same name.
    replaces: bool,
    /// Where the definition's redirect opens its file from: at each call,
    /// from the folder the call is made in.
    pub(crate) here: OpensFrom,
}

/// A function that a call reaches from a folder the walk cannot always name:
/// its body moves the line, which the walk applies once, where the function
/// is defined; or its definition is redirected, which is opened at each call.
#[derive(Debug)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each flag is a separate fact about the function that the walk latches"
)]
struct Reaching {
    name: String,
    /// Where the line was when the definition began.
    dir: Dir,
    /// How many `cd`s the walk had read when the definition ended.
    moved: usize,
    /// Whether where the line was then is not certain.
    unsure: bool,
    /// Whether the body moves the line, or calls a function that does.
    moves: bool,
    /// Whether the definition has a redirect of a file named by a folder.
    opens: bool,
    /// How many units that may call it the walk has read.
    calls: usize,
    /// Whether it is called in a loop or a function body.
    looped: bool,
    /// Whether a finding has said so already.
    flagged: bool,
}

/// Whether terraform reads the variable `name` as arguments of its command:
/// `TF_CLI_ARGS`, and `TF_CLI_ARGS_<command>` for one command.
pub(crate) fn tf_cli_args(name: &str) -> bool {
    name == "TF_CLI_ARGS" || name.starts_with("TF_CLI_ARGS_")
}

/// Whether npm reads the variable `name` as its `call` setting, the command
/// `npx` and `npm exec` run in place of a program. npm reads the names of
/// its `npm_config_` variables in any case (`NPM_CONFIG_CALL`).
pub(crate) fn npm_call(name: &str) -> bool {
    name.eq_ignore_ascii_case("npm_config_call")
}

/// The variables whose value `psql` runs as a command line: the editor of
/// `\e`, the pager of a long result, and the shell of a bare `\!`.
pub(crate) const PSQL_PROGRAMS: [&str; 7] = [
    "EDITOR",
    "PSQL_EDITOR",
    "VISUAL",
    "PAGER",
    "PSQL_PAGER",
    "PSQL_WATCH_PAGER",
    "SHELL",
];

/// The variable git hands the `-c` settings it was given to a git it starts.
pub(crate) const GIT_CONFIG_PARAMETERS: &str = "GIT_CONFIG_PARAMETERS";

/// The variable that names the folder `git clone` and `git init` copy into
/// the new repository (its hooks with it), unless `--template` does.
pub(crate) const GIT_TEMPLATE_DIR: &str = "GIT_TEMPLATE_DIR";

/// The variable that says how many `GIT_CONFIG_KEY_<n>` and
/// `GIT_CONFIG_VALUE_<n>` pairs git reads.
pub(crate) const GIT_CONFIG_COUNT: &str = "GIT_CONFIG_COUNT";

/// Whether git reads the variable `name` as config given on its command
/// line: `GIT_CONFIG_PARAMETERS`, which is how git hands `-c` to the git it
/// starts, and `GIT_CONFIG_COUNT` with each `GIT_CONFIG_KEY_<n>` and
/// `GIT_CONFIG_VALUE_<n>` below it, `<n>` written as git writes it, in
/// decimal with no leading zero.
pub(crate) fn git_config_variable(name: &str) -> bool {
    let index = |prefix: &str| {
        name.strip_prefix(prefix).is_some_and(|n| {
            !n.is_empty()
                && n.bytes().all(|b| b.is_ascii_digit())
                && (n == "0" || !n.starts_with('0'))
        })
    };
    matches!(name, GIT_CONFIG_PARAMETERS | GIT_CONFIG_COUNT)
        || index("GIT_CONFIG_KEY_")
        || index("GIT_CONFIG_VALUE_")
}

/// What the lists of the variables a program reads held at a point of the
/// walk (see [`Split::variables_mark`]).
pub(crate) struct VariablesMark {
    variables: usize,
    overflow: (bool, bool),
    node_options: usize,
    python_path: usize,
    zip: crate::zipopt::ZipEnv,
}

/// What a script that runs in this shell set (see [`Split::carry_since`]).
#[derive(Debug, Default)]
struct Carried {
    /// Each value with whether the line surely gave it.
    variables: Vec<(String, Arg, bool)>,
    /// Whether the script set more of the values Ruby's tools read than are
    /// noted ([`Noted::ruby_overflow`]).
    overflow: (bool, bool),
    node_options: Vec<Arg>,
    python_path: Vec<Arg>,
    zip: Option<crate::zipopt::ZipEnv>,
}

impl Carried {
    fn is_empty(&self) -> bool {
        self.variables.is_empty()
            && self.node_options.is_empty()
            && self.python_path.is_empty()
            && self.zip.is_none()
            && self.overflow == (false, false)
    }
}

/// The values the line gives the variables a program reads (see
/// [`read_as_arguments`]), as a list each unit keeps as it was where the
/// unit runs. It is persistent: a unit holds the list by a pointer, and
/// noting one more value shares what is there, so a line that sets a
/// variable at every command (`PAGER=a1; git log; PAGER=a2; git log; …`)
/// copies nothing, where a copy at each value made the work grow with the
/// square of the line.
#[derive(Debug, Clone, Default)]
pub(crate) struct Noted(Option<Rc<NotedValue>>);

/// One value of [`Noted`], with the ones noted before it.
#[derive(Debug)]
struct NotedValue {
    name: String,
    value: Arg,
    /// Whether the line surely gave the variable the value: not in a branch,
    /// a subshell, a function body, a loop or after `&&` or `||`, and not as
    /// a command's own (see [`Split::sure`]). An append joins what a variable
    /// holds only when the line surely gave it something to hold.
    sure: bool,
    /// How many values the list holds up to this one.
    len: usize,
    before: Option<Rc<NotedValue>>,
    /// Whether the value is one Ruby's tools read for every program (see
    /// [`matters_to_ruby`]).
    ruby: bool,
    /// The nearest value before this one that is (so a reader of those only
    /// follows them, and is no read of every value).
    ruby_before: Option<Rc<NotedValue>>,
    /// Whether the value makes every program load a library first (see
    /// [`crate::launch::loads_library`]).
    library: bool,
    /// The nearest value before this one that does, so asking for the library
    /// a program loads follows those only, and is no read of every value: a
    /// line of assignments with a command after each asked once for each of
    /// them, and read all that came before.
    library_before: Option<Rc<NotedValue>>,
    /// The nearest value before this one that is, so asking for the config a
    /// program reads follows those only, and is no read of every value: a line
    /// of assignments with a `git` after each asked once for each of them, and
    /// read all that came before.
    settings_before: Option<Rc<NotedValue>>,
    /// The nearest value before this one of a variable that names a command
    /// a program runs (see [`crate::launch::is_command_variable`]), so asking
    /// for those follows them only.
    command_before: Option<Rc<NotedValue>>,
    /// The nearest value before this one of a variable git reads config
    /// from (see [`git_config_variable`]), so asking for those follows them
    /// only.
    git_config_before: Option<Rc<NotedValue>>,
    /// Whether the line set more of those than are noted one by one, up to
    /// this value ([`OVERFLOW_MAIN`], [`OVERFLOW_OTHER`]).
    overflow: u8,
}

/// The line set more values of the variables Ruby's tools read, in the case
/// their names are read in on every machine, than are noted one by one.
const OVERFLOW_MAIN: u8 = 1;

/// The same for the names in another case, which a Windows machine reads.
const OVERFLOW_OTHER: u8 = 2;

impl NotedValue {
    /// Whether the value is one of [`SETTINGS_VARIABLES`].
    fn is_settings(&self) -> bool {
        SETTINGS_VARIABLES.contains(&self.name.as_str())
    }

    /// Whether the value is of a variable that names a command a program
    /// runs.
    fn is_command(&self) -> bool {
        crate::launch::is_command_variable(&self.name)
    }

    /// Whether the value is of a variable git reads config from.
    fn is_git_config(&self) -> bool {
        git_config_variable(&self.name)
    }
}

impl Drop for NotedValue {
    /// Drop the values before this one in a loop, never by recursion: the
    /// list may be as long as a line has assignments.
    fn drop(&mut self) {
        // Every chain is followed with a stack: a value is in each of them,
        // and a chain dropped by recursion is as deep as it is long.
        let mut stack: Vec<Rc<NotedValue>> = Vec::new();
        let take = |value: &mut NotedValue, stack: &mut Vec<Rc<NotedValue>>| {
            stack.extend(
                [
                    value.before.take(),
                    value.ruby_before.take(),
                    value.library_before.take(),
                    value.settings_before.take(),
                    value.command_before.take(),
                    value.git_config_before.take(),
                ]
                .into_iter()
                .flatten(),
            );
        };
        take(self, &mut stack);
        while let Some(value) = stack.pop() {
            if let Ok(mut value) = Rc::try_unwrap(value) {
                take(&mut value, &mut stack);
            }
        }
    }
}

impl PartialEq for Noted {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.newest_first().eq(other.newest_first())
    }
}

impl Noted {
    /// How many values the list holds.
    pub(crate) fn len(&self) -> usize {
        self.0.as_ref().map_or(0, |value| value.len)
    }

    /// Note one more value, after the others; whether the line `sure`ly
    /// gives it.
    fn push(&mut self, name: String, value: Arg, sure: bool) {
        let before = self.0.take();
        let len = before.as_ref().map_or(0, |value| value.len) + 1;
        let ruby_before = match &before {
            Some(last) if last.ruby => Some(Rc::clone(last)),
            Some(last) => last.ruby_before.clone(),
            None => None,
        };
        let library_before = match &before {
            Some(last) if last.library => Some(Rc::clone(last)),
            Some(last) => last.library_before.clone(),
            None => None,
        };
        let settings_before = match &before {
            Some(last) if last.is_settings() => Some(Rc::clone(last)),
            Some(last) => last.settings_before.clone(),
            None => None,
        };
        let command_before = match &before {
            Some(last) if last.is_command() => Some(Rc::clone(last)),
            Some(last) => last.command_before.clone(),
            None => None,
        };
        let git_config_before = match &before {
            Some(last) if last.is_git_config() => Some(Rc::clone(last)),
            Some(last) => last.git_config_before.clone(),
            None => None,
        };
        let overflow = before.as_ref().map_or(0, |value| value.overflow);
        self.0 = Some(Rc::new(NotedValue {
            ruby: matters_to_ruby(&name),
            library: crate::launch::loads_library(&name, &value),
            name,
            value,
            sure,
            len,
            before,
            ruby_before,
            library_before,
            settings_before,
            command_before,
            git_config_before,
            overflow,
        }));
    }

    /// Mark that the line set more of the values Ruby's tools read than are
    /// noted ([`OVERFLOW_MAIN`], [`OVERFLOW_OTHER`]), from here on.
    fn mark_ruby_overflow(&mut self, bits: u8) {
        self.push(String::new(), Arg::Known(String::new()), false);
        if let Some(last) = self.0.as_mut().and_then(Rc::get_mut) {
            last.overflow |= bits;
        }
    }

    /// Whether the line set more of the values Ruby's tools read than are
    /// noted, in the names read on every machine, and in the other cases.
    pub(crate) fn ruby_overflow(&self) -> (bool, bool) {
        let bits = self.0.as_ref().map_or(0, |value| value.overflow);
        (bits & OVERFLOW_MAIN != 0, bits & OVERFLOW_OTHER != 0)
    }

    /// Keep the first `len` values.
    fn truncate(&mut self, len: usize) {
        while self.len() > len {
            self.0 = self.0.as_ref().and_then(|value| value.before.clone());
        }
    }

    /// Each value with its name, the last noted first.
    pub(crate) fn newest_first(&self) -> impl Iterator<Item = (&String, &Arg)> {
        self.newest_sure_first()
            .map(|(name, value, _)| (name, value))
    }

    /// Each value with its name and whether the line surely gave it, the
    /// last noted first.
    pub(crate) fn newest_sure_first(&self) -> impl Iterator<Item = (&String, &Arg, bool)> {
        std::iter::successors(self.0.as_deref(), |value| value.before.as_deref())
            .map(|value| (&value.name, &value.value, value.sure))
    }

    /// Each value as [`Self::newest_sure_first`] gives it, with the classes of
    /// names the line set more of than are noted up to it ([`OVERFLOW_MAIN`],
    /// [`OVERFLOW_OTHER`]): what a mark with no name stands for.
    fn newest_marked_first(&self) -> impl Iterator<Item = (&String, &Arg, u8)> {
        std::iter::successors(self.0.as_deref(), |value| value.before.as_deref())
            .map(|value| (&value.name, &value.value, value.overflow))
    }

    /// The value the line last gave one of the variables that make a program
    /// load a library first, and that loads one (see
    /// [`crate::launch::loads_library`]): found by following those values
    /// only, so the cost of asking is not the length of the list.
    pub(crate) fn loaded_library(&self) -> Option<&Arg> {
        let last = self.0.as_deref()?;
        let found = if last.library {
            last
        } else {
            last.library_before.as_deref()?
        };
        Some(&found.value)
    }

    /// The values of the variables Ruby's tools read for every program (the
    /// loaders, `BUNDLE_GEMFILE`, `LOCATION`), in the order the line gave
    /// them: at most as many as a line may note one by one
    /// ([`MOST_RUBY_VALUES`]), so the cost of asking is that, not the length
    /// of the list.
    pub(crate) fn ruby_values(&self) -> Vec<(&String, &Arg)> {
        let first = self.0.as_deref().and_then(|last| {
            if last.ruby {
                Some(last)
            } else {
                last.ruby_before.as_deref()
            }
        });
        let mut values: Vec<(&String, &Arg)> =
            std::iter::successors(first, |value| value.ruby_before.as_deref())
                .map(|value| (&value.name, &value.value))
                .collect();
        values.reverse();
        values
    }

    /// The values of the variables that name a command a program runs (see
    /// [`crate::launch::is_command_variable`]), with their names, the last
    /// noted first: found by following those values only, so the cost of
    /// asking is the values read, not the length of the list.
    pub(crate) fn commands_newest_first(&self) -> impl Iterator<Item = (&String, &Arg)> {
        let first = self.0.as_deref().and_then(|last| {
            if last.is_command() {
                Some(last)
            } else {
                last.command_before.as_deref()
            }
        });
        std::iter::successors(first, |value| value.command_before.as_deref())
            .map(|value| (&value.name, &value.value))
    }

    /// The values of the variables git reads config from (see
    /// [`git_config_variable`]), as [`Self::newest_sure_first`] gives them:
    /// found by following those values only.
    pub(crate) fn git_config_newest_sure_first(
        &self,
    ) -> impl Iterator<Item = (&String, &Arg, bool)> {
        let first = self.0.as_deref().and_then(|last| {
            if last.is_git_config() {
                Some(last)
            } else {
                last.git_config_before.as_deref()
            }
        });
        std::iter::successors(first, |value| value.git_config_before.as_deref())
            .map(|value| (&value.name, &value.value, value.sure))
    }

    /// The values of [`SETTINGS_VARIABLES`], in the order the line gave them,
    /// and whether there were more than `most`: the `most` last given, so the
    /// cost of asking is that, not the length of the list.
    pub(crate) fn settings_values(&self, most: usize) -> (Vec<(&String, &Arg)>, bool) {
        let first = self.0.as_deref().and_then(|last| {
            if last.is_settings() {
                Some(last)
            } else {
                last.settings_before.as_deref()
            }
        });
        let mut values: Vec<(&String, &Arg)> =
            std::iter::successors(first, |value| value.settings_before.as_deref())
                .take(most.saturating_add(1))
                .map(|value| (&value.name, &value.value))
                .collect();
        let over = values.len() > most;
        values.truncate(most);
        values.reverse();
        (values, over)
    }

    /// Each value with its name, in the order the line gave them.
    pub(crate) fn iter(&self) -> std::vec::IntoIter<(&String, &Arg)> {
        let mut values: Vec<(&String, &Arg)> = self.newest_first().collect();
        values.reverse();
        values.into_iter()
    }
}

/// Whether the variable `name` is one Ruby's tools read for every program,
/// whatever it is: a loader, `BUNDLE_GEMFILE` or `LOCATION`.
pub(crate) fn matters_to_ruby(name: &str) -> bool {
    ruby_loader(name, true).is_some()
        || name.eq_ignore_ascii_case("BUNDLE_GEMFILE")
        || name.eq_ignore_ascii_case("LOCATION")
}

/// Whether a program reads the variable `name` as arguments or a command
/// line of its own: terraform's [`tf_cli_args`], npm's [`npm_call`], the
/// editor, pager and shell `psql` runs ([`PSQL_PROGRAMS`]), the config git
/// reads from its environment ([`git_config_variable`]), the folder it copies
/// into a repository it makes (`GIT_TEMPLATE_DIR`), and the commands
/// other programs run that a variable names (`GIT_SSH_COMMAND`,
/// `LESSOPEN`; see [`crate::launch::is_command_variable`]). The line's
/// values of these are noted where it sets them (see
/// [`Split::argument_variables`]).
pub(crate) fn read_as_arguments(name: &str) -> bool {
    SETTINGS_VARIABLES.contains(&name)
        || name.eq_ignore_ascii_case("BUNDLE_GEMFILE")
        || name.eq_ignore_ascii_case("LOCATION")
        || ruby_loader(name, true).is_some()
        || tf_cli_args(name)
        || npm_call(name)
        || PSQL_PROGRAMS.contains(&name)
        || git_config_variable(name)
        || name == GIT_TEMPLATE_DIR
        || crate::launch::is_command_variable(name)
}

/// Whether the variable `name` holds one path (a file, or a folder) that a
/// program reads, and not a list of options or a command: a value appended
/// to it (`NAME+=x`) that the line did not set before joins what the
/// variable already holds, which the guard cannot see, so what the path is
/// is only known when it runs. The variables Ruby's tools read for a path,
/// `BUNDLE_GEMFILE` and `LOCATION` among them, those that name a file a
/// download tool reads, the files a shell runs first (`BASH_ENV`, `ENV`), and
/// the template folder git copies into a repository it makes.
pub(crate) fn names_one_path(name: &str) -> bool {
    SETTINGS_VARIABLES.contains(&name)
        || matches!(name, "BASH_ENV" | "ENV" | GIT_TEMPLATE_DIR)
        || name.eq_ignore_ascii_case("BUNDLE_GEMFILE")
        || name.eq_ignore_ascii_case("LOCATION")
        || ruby_loader(name, true).is_some_and(|loader| !is_option_loader(loader))
}

/// Whether the variable `name` holds a command line (or the program of one)
/// that a program runs: npm's [`npm_call`], the editor, pager and shell
/// `psql` runs ([`PSQL_PROGRAMS`]), and the commands other programs run that
/// a variable names (`GIT_SSH_COMMAND`, `LESSOPEN`), but not the libraries a
/// loader loads.
pub(crate) fn holds_command_line(name: &str) -> bool {
    npm_call(name)
        || PSQL_PROGRAMS.contains(&name)
        || (crate::launch::is_command_variable(name)
            && !matches!(name, "LD_PRELOAD" | "LD_AUDIT" | "DYLD_INSERT_LIBRARIES"))
}

/// The variables that name a file of options a download tool reads, or the
/// folder it looks for one in: wget's `WGETRC` and `SYSTEM_WGETRC` (and
/// wget2's `WGET2RC` and `SYSTEM_WGET2RC`), cargo's `CARGO_HOME`, the
/// folders of curl's `.curlrc` and `curlrc` (`CURL_HOME`, `XDG_CONFIG_HOME`,
/// and on Windows `USERPROFILE` and `APPDATA`), and the home directory both
/// look in (`HOME`), and the files of config git reads (`GIT_CONFIG_GLOBAL`,
/// `GIT_CONFIG_SYSTEM` and the older `GIT_CONFIG`), which it looks for in
/// those two folders as well; and the places git works at, whose config it
/// reads and whose programs it runs (`GIT_DIR`, `GIT_WORK_TREE`,
/// `GIT_EXEC_PATH`).
pub(crate) const SETTINGS_VARIABLES: [&str; 16] = [
    "GIT_CONFIG_GLOBAL",
    "GIT_CONFIG_SYSTEM",
    "GIT_CONFIG",
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_EXEC_PATH",
    "WGETRC",
    "SYSTEM_WGETRC",
    "WGET2RC",
    "SYSTEM_WGET2RC",
    "CARGO_HOME",
    "CURL_HOME",
    "XDG_CONFIG_HOME",
    "HOME",
    "USERPROFILE",
    "APPDATA",
];

/// The value `value` of `name` as a word the shell may have left as it was
/// gives it: a `~` it starts with is a folder of that name where the program
/// runs (`./~/x`) when `name` is one of [`SETTINGS_VARIABLES`], so that a
/// value spelled from the home directory (`~/x`) is only one the walk saw the
/// shell expand (an unquoted `~`, `$HOME`, `$env:USERPROFILE`,
/// `%USERPROFILE%`).
pub(crate) fn literal_settings_tilde(name: &str, value: &str) -> Arg {
    if value.starts_with('~') && SETTINGS_VARIABLES.contains(&name) {
        Arg::Known(format!("./{value}"))
    } else {
        Arg::Known(value.to_string())
    }
}

/// The most values of [`SETTINGS_VARIABLES`] a program is judged against, the
/// last the line gave: each `git` (and each download tool) is judged against
/// them, so the cost of one is that, not the length of the line. Past it the
/// config the program reads is only known when it runs.
pub(crate) const MOST_SETTINGS_VALUES: usize = 16;

/// A value of one of [`SETTINGS_VARIABLES`] that a command's own assignment
/// in front of git writes from the folder the line is in (`HOME=$PWD git`,
/// `GIT_CONFIG_GLOBAL=${PWD}/gitconfig git`, `~+`, `$(pwd)`), `value` as the
/// walk read it (`.`, `./gitconfig`) and `written` as the assignment
/// `NAME=value` was written. The shell that starts git expands it to the
/// folder the command runs in, an absolute path, wherever git moves to; a
/// relative `.` is not that, so the value is kept as a template whose text is
/// the path and whose source is the `$PWD` it was written from
/// ([`written_from_pwd`] tells one). Any other way a value comes to git
/// (`export`, `env`, `sudo`, an inline shell, cmd's `%CD%`) is a relative
/// value, only known when it runs, as any relative path is.
pub(crate) fn from_pwd(name: &str, value: Arg, written: &str) -> Arg {
    let source = written.split_once('=').map_or(written, |(_, value)| value);
    let unquoted = source.trim_matches('"');
    let text = match &value {
        Arg::Known(text) => text.as_str(),
        // The folder as `$(pwd)` prints it. A function or an alias of the
        // name may print any folder, and one the line defines after this
        // (a function called later, a loop, a trap) is one too: that is told
        // where the value is judged ([`pwd_prints_the_folder`]), after the
        // whole line.
        other if matches!(other.text().trim_matches('"'), "$(pwd)" | "`pwd`") => ".",
        _ => return value,
    };
    if SETTINGS_VARIABLES.contains(&name)
        && ["$PWD", "${PWD}", "~+", "$(pwd)", "`pwd`"]
            .iter()
            .any(|folder| unquoted.starts_with(folder))
        && !text.contains(['$', '`'])
        && (text == "." || text.starts_with("./"))
    {
        return Arg::Template {
            text: text.to_string(),
            source: source.into(),
            runs: false,
        };
    }
    value
}

/// Whether the value written as `source` prints the folder the command runs in
/// even when the line defines `pwd` (`$PWD`, `~+`), or only where nothing
/// does (`$(pwd)`, `` `pwd` ``, which run the function or the alias of that
/// name): the second kind is the folder only if `pwd_is_defined` is false.
pub(crate) fn pwd_prints_the_folder(source: &str, pwd_is_defined: impl Fn() -> bool) -> bool {
    let unquoted = source.trim_matches('"');
    !(unquoted.starts_with("$(pwd)") || unquoted.starts_with("`pwd`")) || !pwd_is_defined()
}

/// Whether a template of the text `text` and the source `source` is a value
/// [`from_pwd`] kept: a path from the folder the command runs in, with no
/// expansion left in it.
pub(crate) fn written_from_pwd(text: &str, source: &str) -> bool {
    let unquoted = source.trim_matches('"');
    (text == "." || text.starts_with("./"))
        && !text.contains(['$', '`'])
        && ["$PWD", "${PWD}", "~+", "$(pwd)", "`pwd`"]
            .iter()
            .any(|folder| unquoted.starts_with(folder))
}

/// Whether `value` is one the readers of a variable's values count whole: it
/// is only known when it runs, and so is any other of its name. A value
/// written from the command's folder is a place the readers judge, so one that
/// follows it is another value, not one more of the same.
fn unread(value: &Arg) -> bool {
    value.known().is_none()
        && !matches!(value, Arg::Template { text, source, runs: false }
            if written_from_pwd(text, source))
}

/// The variables Ruby and its tools, and Perl, load code through: `RUBYOPT`
/// and `RAKEOPT` hold options (`-r` loads a file first), `RUBYLIB`,
/// `GEM_HOME`, `GEM_PATH`, `BUNDLE_PATH`, `BUNDLE_APP_CONFIG` and
/// `BUNDLE_SETTINGS` say where the code it requires is; Perl's `PERL5OPT` is
/// options (`-M` loads a module first), `PERL5DB` the code the debugger runs,
/// `PERL5LIB` and `PERLLIB` the folders it looks for modules in. The name is matched in any case where
/// `any_case` (a Windows shell, or a Windows machine, reads the names of
/// variables so), and as written otherwise.
pub(crate) fn ruby_loader(name: &str, any_case: bool) -> Option<&'static str> {
    RUBY_LOADERS
        .into_iter()
        .find(|loader| {
            if any_case {
                loader.eq_ignore_ascii_case(name)
            } else {
                *loader == name
            }
        })
        .or_else(|| version_manager(name, any_case).then_some(VERSION_MANAGER))
}

/// What [`ruby_loader`] says of a variable a version manager reads.
pub(crate) const VERSION_MANAGER: &str = "VERSION_MANAGER";

/// Whether `name` is a variable a version manager reads to pick the
/// interpreter its shims run, the folders it looks in and the hooks it runs:
/// those of `rbenv`, `pyenv`, `nodenv`, `goenv`, `asdf` and `mise`, each
/// with the prefix its variables share, and `SDKMAN_DIR` and `NVM_DIR`. A
/// program on the `PATH` may be one of their shims, which runs what the
/// variables name, so they are read as the variables Ruby loads code through
/// are: for every program.
fn version_manager(name: &str, any_case: bool) -> bool {
    const PREFIXES: [&str; 6] = ["RBENV_", "PYENV_", "NODENV_", "GOENV_", "ASDF_", "MISE_"];
    const NAMES: [&str; 3] = ["SDKMAN_DIR", "SDKMAN_CANDIDATES_DIR", "NVM_DIR"];
    let starts = |prefix: &str| {
        name.get(..prefix.len()).is_some_and(|head| {
            if any_case {
                head.eq_ignore_ascii_case(prefix)
            } else {
                head == prefix
            }
        })
    };
    PREFIXES.iter().any(|prefix| starts(prefix))
        || NAMES.iter().any(|full| {
            if any_case {
                full.eq_ignore_ascii_case(name)
            } else {
                *full == name
            }
        })
}

/// The folder the version manager whose variable `name` is keeps its
/// programs in by default, as a path under the home folder: a variable that
/// names it names where the manager already is, as the one it is without the
/// variable.
pub(crate) fn manager_home(name: &str) -> Option<&'static str> {
    let name = name.to_ascii_uppercase();
    [
        ("RBENV_", "~/.rbenv"),
        ("PYENV_", "~/.pyenv"),
        ("NODENV_", "~/.nodenv"),
        ("GOENV_", "~/.goenv"),
        ("ASDF_", "~/.asdf"),
        ("MISE_", "~/.local/share/mise"),
        ("SDKMAN_", "~/.sdkman"),
        ("NVM_DIR", "~/.nvm"),
    ]
    .into_iter()
    .find(|(prefix, _)| name.starts_with(prefix))
    .map(|(_, home)| home)
}

/// Whether the variable `name` of a version manager names a folder whose
/// scripts a line sources (`. "$NVM_DIR/nvm.sh"`) or whose shell function runs
/// (`nvm`, `sdk`) and no program reads it: `NVM_DIR` and the folders of
/// `sdkman`. It is judged for the programs that read it ([`manager_reads`]),
/// not for every program.
pub(crate) fn manager_sources(name: &str) -> bool {
    ["NVM_DIR", "SDKMAN_DIR", "SDKMAN_CANDIDATES_DIR"]
        .iter()
        .any(|sourced| sourced.eq_ignore_ascii_case(name))
}

/// Whether the program `key` reads the variable `name` of [`manager_sources`]:
/// the scripts of its folder are the ones `.` and `source` read, and the shell
/// functions `nvm` (`NVM_DIR`) and `sdk` (`SDKMAN_DIR` and the candidates'
/// folder) read the folder to run what it holds.
pub(crate) fn manager_reads(name: &str, key: &str) -> bool {
    match key {
        "source" | "." => true,
        "nvm" => name.eq_ignore_ascii_case("NVM_DIR"),
        "sdk" => name
            .get(..7)
            .is_some_and(|head| head.eq_ignore_ascii_case("SDKMAN_")),
        _ => false,
    }
}

/// The most values of the variables Ruby loads code through (and of
/// `BUNDLE_GEMFILE` and `LOCATION`) a line notes one by one, the most bytes
/// they hold together, the most parts (of a list of paths, or words and list
/// parts of options) one holds and all of them hold, and the most of those
/// that are a project's file
/// (`BUNDLE_GEMFILE`, `RUBYGEMS_GEMDEPS`, `LOCATION`), which a unit judges
/// once each: each is read for every command after it. The names in another
/// case have fewer.
const MOST_RUBY_VALUES: usize = 12;
const MOST_RUBY_BYTES: usize = 512;
const MOST_RUBY_PARTS: usize = 16;
const MOST_RUBY_PARTS_IN_ALL: usize = 32;
const MOST_RUBY_PROJECTS: usize = 8;
const MOST_OTHER_VALUES: usize = 4;
const MOST_OTHER_BYTES: usize = 256;

/// The most values of one variable an append (`NAME+=x`) is joined to: the
/// newest ones; a variable the line gave more is joined to those and the
/// append is also only known when it runs.
const MOST_JOINED: usize = 8;

/// A value of a variable Ruby loads code through, with its name.
type RubyValue = (String, Arg);

/// How many of the values a line gave in a loop or a trap are looked through
/// for those Ruby loads code through; past it, one is only known when it runs.
const MOST_LOOKED_AT: usize = 256;

/// How many distinct values the grants of a line (those of its loops, traps
/// and actions that run later) are looked through for; past it, a grant is
/// given a value only known when it runs.
const MOST_GRANTED: usize = 32;

/// How many values of any variable an append may look through, for each value
/// the line noted before it, to find the ones its variable holds: a line of
/// appends does not look back through every value of the line at each, so the
/// work is linear in the line. An append looks back to the newest value its
/// variable surely holds, so only a line that gave it none (or the same few
/// values over and over, past the credit) goes back further; past the credit,
/// there may be more than it joins.
const SCANNED_PER_VALUE: usize = 64;

/// The parts the readers judge of the value `text` of the variable `name`:
/// the words of the options of `RUBYOPT` and the like, and the parts of each
/// list they hold (`-Ia:b`), and the parts of a list of paths. A list is
/// split at `;` or at `:`, so the larger count is taken: a drive's colon
/// makes more parts than there are, which only errs to count.
fn ruby_parts(name: &str, text: &str) -> usize {
    let lists = text.matches(';').count().max(text.matches(':').count());
    match ruby_loader(name, true) {
        Some(loader) if is_option_loader(loader) => {
            // The places a pattern of rspec's expands to (`-P 'a{b,c}'`) are
            // each judged for every command, as the words are.
            let places = if reads_patterns(loader) {
                crate::launch::pattern_places(text)
            } else {
                0
            };
            text.split_whitespace()
                .count()
                .saturating_add(lists)
                .saturating_add(places)
        }
        Some(_) => lists + 1,
        None => 0,
    }
}

/// Whether the options of the loader `loader` hold patterns of files (rspec's
/// and rubocop's, and rake's test task's, which hands them to rspec's
/// reader), whose brace groups are expanded to paths.
fn reads_patterns(loader: &str) -> bool {
    matches!(
        loader,
        "SPEC_OPTS" | "RUBOCOP_OPTS" | "TESTOPTS" | "TESTOPT" | "TEST_OPTS" | "TEST_OPT"
    )
}

/// Whether `source` writes the folder the line is in: `$PWD`, `${PWD}`, `~+`,
/// `$(pwd)`, cmd's `%CD%` (with the carets cmd takes off among it).
fn writes_folder(source: &str) -> bool {
    let lower = source.to_ascii_lowercase().replace('^', "");
    ["$pwd", "${pwd}", "~+", "$(pwd)", "`pwd`", "%cd%"]
        .iter()
        .any(|folder| lower.contains(folder))
}

/// Whether `name` is one Ruby's tools read, as it is spelled on every machine.
fn is_ruby_name(name: &str) -> bool {
    ruby_loader(name, false).is_some() || name == "BUNDLE_GEMFILE" || name == "LOCATION"
}

/// Whether the loader `loader` of [`ruby_loader`] holds a list of options
/// (a word of them may load code) and not one path or a list of folders.
pub(crate) fn is_option_loader(loader: &str) -> bool {
    OPTION_LOADERS.contains(&loader)
}

/// The loaders of [`RUBY_LOADERS`] that hold options (or, for `PERL5DB`, code):
/// Perl's, Ruby's, `JRuby`'s and
/// `TruffleRuby`'s, rake's, the ones rspec and rake's test task hand a test
/// run (`SPEC_OPTS`, `TESTOPTS`), the ones rubocop reads as more arguments
/// (`RUBOCOP_OPTS`), and the JVM's (`JAVA_TOOL_OPTIONS` of every
/// JVM, `JDK_JAVA_OPTIONS` of `java`, `JAVA_OPTS` of the scripts that start
/// one, `JRuby`'s among them).
const OPTION_LOADERS: [&str; 16] = [
    "PERL5OPT",
    "PERL5DB",
    "RUBYOPT",
    "JRUBY_OPTS",
    "TRUFFLERUBYOPT",
    "RAKEOPT",
    "SPEC_OPTS",
    "RUBOCOP_OPTS",
    "TESTOPTS",
    "TESTOPT",
    "TEST_OPTS",
    "TEST_OPT",
    "JAVA_TOOL_OPTIONS",
    "_JAVA_OPTIONS",
    "JDK_JAVA_OPTIONS",
    "JAVA_OPTS",
];

/// The names of [`ruby_loader`].
const RUBY_LOADERS: [&str; 37] = [
    "PERL5OPT",
    "PERL5DB",
    "PERL5LIB",
    "PERLLIB",
    "RUBYOPT",
    "JRUBY_OPTS",
    "TRUFFLERUBYOPT",
    "RAKEOPT",
    "SPEC_OPTS",
    "RUBOCOP_OPTS",
    "TESTOPTS",
    "TESTOPT",
    "TEST_OPTS",
    "TEST_OPT",
    "JAVA_TOOL_OPTIONS",
    "_JAVA_OPTIONS",
    "JDK_JAVA_OPTIONS",
    "JAVA_OPTS",
    "JAVACMD",
    "IRBRC",
    "PRYRC",
    "BUNDLE_USER_PLUGIN",
    "RAKE_SYSTEM",
    "RUBY_BUILD_DEFINITIONS",
    "TEST",
    "SPEC",
    "RUBYLIB",
    "GEM_HOME",
    "GEM_PATH",
    "BUNDLE_PATH",
    "BUNDLE_APP_CONFIG",
    "BUNDLE_SETTINGS",
    "RUBYPATH",
    "BUNDLE_USER_CONFIG",
    "BUNDLE_USER_HOME",
    "RUBYGEMS_GEMDEPS",
    "GEMRC",
];

/// The name a program reads, when `name` is one of [`read_as_arguments`]'s
/// written in any case, as Windows reads the names of variables
/// (`$env:tf_cli_args_APPLY` is `TF_CLI_ARGS_apply`, `$env:NPM_CONFIG_CALL`
/// is `npm_config_call`, `$env:git_config_count` is `GIT_CONFIG_COUNT`,
/// `$env:git_ssh_command` is `GIT_SSH_COMMAND`, `set pager=…` is `PAGER`).
pub(crate) fn argument_variable(name: &str) -> Option<String> {
    if name.eq_ignore_ascii_case("BUNDLE_GEMFILE") {
        return Some("BUNDLE_GEMFILE".to_string());
    }
    if name.eq_ignore_ascii_case("LOCATION") {
        return Some("LOCATION".to_string());
    }
    if let Some(loader) = ruby_loader(name, true) {
        // A version manager's variables are many: the name is the one read.
        return Some(if loader == VERSION_MANAGER {
            name.to_ascii_uppercase()
        } else {
            loader.to_string()
        });
    }
    if npm_call(name) {
        return Some("npm_config_call".to_string());
    }
    if let Some(program) = PSQL_PROGRAMS
        .iter()
        .copied()
        .find(|program| program.eq_ignore_ascii_case(name))
        .or_else(|| crate::launch::command_variable(name))
    {
        return Some(program.to_string());
    }
    let upper = name.to_ascii_uppercase();
    if upper == "TF_CLI_ARGS"
        || git_config_variable(&upper)
        || upper == GIT_TEMPLATE_DIR
        || SETTINGS_VARIABLES.contains(&upper.as_str())
    {
        return Some(upper);
    }
    let command = upper.strip_prefix("TF_CLI_ARGS_")?;
    Some(format!("TF_CLI_ARGS_{}", command.to_ascii_lowercase()))
}

/// Everything a line was split into.
/// The values `NODE_OPTIONS` is given for the program being added, in the
/// order the line gives them, with where the first that loads a module is
/// (see [`inline::preloads`]) as each was added: asked for every program the
/// line starts, that is a lookup, not a read of every value.
#[derive(Debug, Default)]
pub(crate) struct NodeOptions {
    values: Vec<Arg>,
    /// For each value, the first of the values up to it that loads a module.
    preloads: Vec<Option<usize>>,
}

impl NodeOptions {
    /// Note one more value. One only known when it runs right after
    /// another is not noted again: what reads them asks whether any is,
    /// and noting each would grow the list for every unit that sets one.
    pub(crate) fn push(&mut self, value: Arg) {
        if value.known().is_none()
            && self
                .values
                .last()
                .is_some_and(|last| last.known().is_none())
        {
            return;
        }
        let first = self
            .preloads
            .last()
            .copied()
            .flatten()
            .or_else(|| inline::preloads(&value).then_some(self.values.len()));
        self.values.push(value);
        self.preloads.push(first);
    }

    pub(crate) fn extend(&mut self, values: impl IntoIterator<Item = Arg>) {
        for value in values {
            self.push(value);
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.values.len()
    }

    pub(crate) fn truncate(&mut self, len: usize) {
        self.values.truncate(len);
        self.preloads.truncate(len);
    }

    pub(crate) fn values(&self) -> &[Arg] {
        &self.values
    }

    /// The first value that loads a module before any script node runs.
    pub(crate) fn preload(&self) -> Option<&Arg> {
        self.preloads
            .last()
            .copied()
            .flatten()
            .and_then(|at| self.values.get(at))
    }
}

/// What the attributes of `declare` may make of the values a variable is
/// given.
#[derive(Debug, Clone, Copy, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each attribute is a separate fact `declare` gives a variable"
)]
pub(crate) struct Attributes {
    /// `-l`: the value is lowered.
    pub(crate) lower: bool,
    /// `-u`: the value is raised.
    pub(crate) upper: bool,
    /// `-i`, `-A`, `-c` and `-n`, or an option only known when it runs:
    /// the value is another one, only known when it runs.
    pub(crate) other: bool,
    /// `-n`: the variable is another name for the one it is given, and an
    /// assignment to it names that one.
    pub(crate) reference: bool,
}

impl Attributes {
    /// Both of the attributes.
    fn with(self, other: Self) -> Self {
        Self {
            lower: self.lower || other.lower,
            upper: self.upper || other.upper,
            other: self.other || other.other,
            reference: self.reference || other.reference,
        }
    }
}

#[derive(Debug, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each flag is a separate fact the one walk of the line latches"
)]
pub(crate) struct Split {
    /// The length of the line, which the work the reader of its inline code
    /// may do is made for.
    pub(crate) line_len: usize,
    /// Whether the line runs on Windows: the working directory or the home is
    /// on a drive.
    windows: bool,
    /// Whether the caller names the root of Git Bash (`/`) or Cygwin
    /// (`/cygdrive`) as a mount of the drives (see
    /// [`crate::path::mounts_windows`]): only for the commands that run
    /// Windows programs and add findings, never for how a word is read.
    mounted: bool,
    /// Whether the line has a `start` that only a host that names the mount
    /// reads as cmd's: without the mount it is a program the guard does not
    /// know, so what the line does is only known when it runs.
    mounted_start: bool,
    /// The words the line writes with one `/`, which Git Bash hands a Windows
    /// program as a path (`/d` is `D:/`, `/etc` is a folder of Git) and
    /// Cygwin as written: an option or a path (see [`crate::gitbash`]). Not
    /// the words written `//`, which are options.
    pub(crate) slashed: HashSet<String>,
    /// Whether the line may start a cmd that has command extensions off
    /// (`cmd /e:off`), where the variables cmd defines itself are not
    /// defined.
    pub(crate) extensions_off: bool,
    /// The work the reader of the line's inline code may do, shared by
    /// every reading of it (made at the first).
    #[cfg(feature = "inline")]
    pub(crate) reader: Option<milo_guards_code::Budget>,
    pub(crate) units: Vec<Unit>,
    pub(crate) writes: Vec<Write>,
    /// The redirects' writes made where the line may be in more than one
    /// folder, because a `cd` before them may not have run (see
    /// [`Self::elsewhere`]): when it did not, the file is in a folder the walk
    /// may no longer have once a later `cd` moves the line on, so a later
    /// run of a script of its name, from any folder, may be it. Only that
    /// judgement reads these.
    pub(crate) unsure_writes: Vec<Write>,
    /// The redirects of files onto units, for the rules that follow a
    /// secret from a file to where it is sent.
    pub(crate) redirects: Vec<Redirect>,
    /// The redirects written on a descriptor by number, in the order the
    /// walk read them.
    pub(crate) openings: Vec<Opening>,
    /// The descriptors an `exec` with no command opened or closed (`exec 3<
    /// x`): they stay so for the commands after it, in place of what any
    /// other redirect opened on them, so what a command is given on one is
    /// only known when it runs.
    pub(crate) reopened: HashSet<u64>,
    /// The text fed to units by a here-string or a here-document, as
    /// written: the statements a database client reads from its input.
    texts: Vec<Arg>,
    /// For each unit that is fed text, which of `texts` feed it, in order.
    fed: HashMap<usize, Vec<usize>>,
    /// What runs for a command inside its own arguments.
    pub(crate) nested: Vec<Nested>,
    /// The variables set from a substitution.
    pub(crate) assigned: Vec<Assigned>,
    /// The files redirected from (`< file`), where the line was.
    pub(crate) reads: Vec<Read>,
    /// The `for` loops over words written out, whose variable the body does
    /// not set: a rule reads the body with each word in place.
    pub(crate) bindings: Vec<Binding>,
    /// What splitting itself found: what could not be read, scripts known
    /// only when they run.
    pub(crate) findings: Vec<Finding>,
    /// For a unit that reads a file the code names without the guard knowing
    /// the whole path (`open(n + '/x')`), by its place in `units`: the
    /// finding that stands unless the unit finds a key in the part of the
    /// path that is known, as `read_secret` then says it more exactly.
    pub(crate) loose: HashMap<usize, Finding>,
    pipelines: usize,
    /// The stage of an outer pipeline that a pipeline runs in, when it runs
    /// in a stage of another: `(a | b) | c` runs `a | b` in the first stage.
    pub(crate) parents: HashMap<usize, Stage>,
    /// Where the `cd`s read so far moved to.
    dir: Dir,
    /// Whether `dir` is a place the line moved to that may hold code (see
    /// [`holds_code`]) or is only known when it runs, kept as the `cd`s are
    /// read so the folder's whole name is not read again after each one.
    dir_code: bool,
    /// Where the redirects being read open their files from (see
    /// [`OpensFrom`]).
    opens_from: OpensFrom,
    /// For each range of units [`Self::starts_in`] has read, the index of the
    /// unit in it that moves the line, if one does: a command with many
    /// redirects asks for its range once for each, and the answers must not
    /// read the command's units again, whatever runs in between.
    starts: HashMap<(usize, usize), Option<usize>>,
    /// The same for the folders of the functions a range of units calls that
    /// move the line (see [`Self::function_starts`]).
    called: HashMap<(usize, usize), Vec<Dir>>,
    /// Whether a `cd` read so far may not have moved the line: it sits in a
    /// branch, a loop, a function body, a pipeline stage or the background,
    /// or is the left side of `||`. Where the next `cd` starts is then not
    /// certain.
    maybe_moved: bool,
    /// The other folders the line may be in now, besides [`Self::dir`]:
    /// where it was before each `cd` that may not have run (in a branch,
    /// after `&&` or `||` or on the left of `||`, in a loop or a function
    /// body, in a pipeline stage or behind a wrapper, but not in an `if
    /// true` body), each moved on by every `cd` read since (a list of `&&`
    /// keeps the folders it may have stopped in until it ends, see
    /// [`Chain::stops`]). A later command's paths and redirects are judged
    /// from each of them as well (see [`Unit::others`]), and a run of a file
    /// the line wrote from each (see [`Unit::elsewhere`]): a file written
    /// before such a `cd` and run after it may be the one the line runs. At
    /// most [`MAX_ELSEWHERE`]; past that, one folder only known when it
    /// runs.
    elsewhere: Vec<Dir>,
    /// The folders the line is still in when a plain `cd` failed: one that
    /// is not in a branch, a loop, a function body, a pipeline stage or
    /// behind a wrapper (those are [`Self::elsewhere`]'s). A `cd` to a
    /// folder that is not there prints an error and the shell (POSIX, cmd,
    /// PowerShell) runs the next command where it was, so a later command's
    /// paths and redirects are judged from each of these as well (see
    /// [`Unit::others`]), and a file written before it and run after it may
    /// be the one the line runs (see [`Unit::stayed`]). Each is moved on by
    /// every `cd` read since; a command on the right side of `&&` after the
    /// `cd` runs only when it ran, so the list keeps them until it ends (see
    /// [`Chain::stayed`]). A `cd` that only steps up (`cd ..`) goes back
    /// through a folder the line came through and is taken as run. At most
    /// [`MAX_ELSEWHERE`]; past that, each file written so far is judged by
    /// its name (see [`Self::written_by_name`]), none are kept, and the line
    /// is [`Self::adrift`].
    stayed: Vec<Dir>,
    /// The shell of the last unit the walk added, whose spelling of a folder
    /// [`Self::distinct`] folds; `None` before the first.
    fold_shell: Option<Shell>,
    /// Whether the folders a plain `cd` that failed may have left the line
    /// in were once more than [`MAX_ELSEWHERE`]: from then on a later
    /// command's paths are also judged from a folder only known when it
    /// runs (see [`Unit::others`]), which stands for every folder such a
    /// `cd` may leave the line in, so none is kept (see [`Self::set_stayed`]).
    adrift: bool,
    /// How many of `writes`, and of `units`, have been judged by their name
    /// when the folders in [`Self::stayed`] were too many.
    named_writes: usize,
    named_units: usize,
    /// Whether the line may have turned on bash's `cdable_vars` or zsh's
    /// `cdablevars`: a `cd` to a name that is not a folder then goes to the
    /// folder the variable of that name holds, as one by `CDPATH` goes to
    /// a place only known when it runs (see [`by_cdpath`]).
    cdable: bool,
    /// Whether the line may have turned on zsh's `autocd`: a command of one
    /// word that is no builtin and no function or alias the line defines
    /// (`/etc`, `..`, `src`) then runs as a `cd` to it when it names a
    /// folder, and as itself when it does not, so as a plain `cd` that may
    /// fail (see [`Unit::autocd`]). zsh reads it only from commands it reads
    /// on its input, and bash (`shopt -s autocd`) only in an interactive
    /// shell, which may be how the line is given; turning it off is not
    /// read, so once on it stays on.
    pub(crate) autocd: bool,
    /// Whether the line ever turned `autocd` on, in this shell or in a
    /// script it ran (see [`Self::turn_autocd_on`]).
    ever_autocd: bool,
    /// Whether the line is read a second time because it turns `autocd` on
    /// and has a function body, a loop, an alias or a trap, which may run
    /// after that: what they hold is read with it on (see [`split`]).
    autocd_bodies: bool,
    /// Whether the line sets `$PSDefaultParameterValues`, or may: by an
    /// assignment to it or to one of its entries, an entry added by its
    /// method (`.Add(key, value)`), or a cmdlet that sets a variable by its
    /// name (`Set-Variable PSDefaultParameterValues @{…}`). A cmdlet it runs
    /// may then take a parameter the line does not write for it
    /// (`'Stop-EC2Instance:Terminate'`).
    pub(crate) defaults: bool,
    /// The folders the last unit added to [`Self::stayed`], when it is a
    /// plain `cd`: the right side of `&&` after it runs only when it ran.
    last_stayed: Vec<Dir>,
    /// The folders PowerShell's `Push-Location` saved (see [`Locations`]).
    locations: Locations,
    /// How many times the line has saved or taken a folder of a location
    /// stack, or picked the stack: an action that runs later and does
    /// either leaves every stack unknown.
    location_steps: usize,
    /// The units that move the line from a folder that is not certain (see
    /// [`Self::maybe_moved`]; a loop or a function body runs again from where
    /// its last `cd` went), by their place in `units`.
    unsure_starts: HashSet<usize>,
    /// The units that move the line from a folder that may hold code (see
    /// [`Self::dir_code`]), by their place in `units`: what the shell expands
    /// for one before it runs is read from there (see [`Self::enter_start`]).
    code_starts: HashSet<usize>,
    /// For each [`Self::enter_start`] not yet put back, where the command it
    /// read from moved the line to; `None` for one that does not move it.
    aways: Vec<Option<Moved>>,
    /// In cmd, the drive the line is on, upper case: where it started, then
    /// where a drive switch, `cd /d` or `pushd` took it. `None` when it is
    /// on no drive or is only known when it runs.
    drive: Option<char>,
    /// Whether `drive` is only a guess: the move that put the line there
    /// (`cd /d`, `pushd`, `D:`) may not have run.
    drive_guess: bool,
    /// The drive the home directory is on.
    home_drive: Option<char>,
    /// Whether the line makes a PowerShell drive (`New-PSDrive`, `ndr`,
    /// `mount`) anywhere, before or after a `cd` in its text: a single letter
    /// in a `cd` may be one of another provider, not a disk.
    psdrive: bool,
    /// The drives the line makes with `New-PSDrive`, for the paths on them.
    pub(crate) drives: Vec<crate::path::Made>,
    /// Variables the line sets, unsets or reads into (lower case): a path
    /// built from one of them is no longer the place its name says.
    reassigned: Vec<String>,
    /// Whether a POSIX declaration (`export`, `declare` and the like) has a
    /// word, as written, whose name the guard does not read: the part before
    /// its `=` is not a plain name (`export "PATH=./bin"`, `export
    /// PA''TH=./bin`, `export {PATH,X}=./bin`, `export "$v=./bin"`), so it may
    /// set any variable.
    pub(crate) declares_unread: bool,
    /// Variables a `for` loop or a `read` sets (lower case): each holds one
    /// item of what the loop walks, so a rule that counts what a command
    /// reaches reads `"$c"` as every item, not one.
    looped: Vec<String>,
    /// What a POSIX line sets its variables to, for the places bash reads a
    /// value again as code (arithmetic, `${!x}`, `${x@P}`).
    pub(crate) values: crate::values::Values,
    /// The characters a backtick `u{…}` made in a PowerShell string that are
    /// a space that is not an ASCII one, a dash or a typographic quote: as a
    /// path or an argument each is the text it holds, but a script that holds
    /// one is not. Noted while a string is read, which only borrows the
    /// walker.
    splitting: RefCell<Vec<char>>,
    /// The PowerShell double-quoted strings whose expansions are only known
    /// when they run, by their source, with the text each holds where every
    /// expansion stands as `${}` (see [`Split::template`]). `None` for a
    /// string that holds a `$` or a backtick that is no expansion, which a
    /// reader of the text would take for one. Noted while a string is read,
    /// as `splitting` is.
    templates: RefCell<HashMap<String, Option<(String, bool)>>>,
    /// Whether the shell reading the line has turned on a option that lets a
    /// wildcard match a leading dot, bash's or zsh's. Once on it stays on,
    /// except that a subshell or a script in a process of its own gives it
    /// back as it was, and only a certain off switch turns it off.
    dotglob: Hidden,
    /// Whether the command being added hands the option to a shell it
    /// starts, and not to itself: `GLOBIGNORE=x bash -c '…'`. The shell that
    /// expands the command's own wildcards has run them before it applies.
    scoped_dotglob: bool,
    /// The values `NODE_OPTIONS` is given for the program being added: a
    /// prefix assignment, `env NODE_OPTIONS=…`, an `export` earlier in the
    /// line. Node reads them as its own options, and a script it starts gets
    /// them too.
    pub(crate) node_options: NodeOptions,
    /// The process substitutions of the line whose commands download, as
    /// written (`<(curl -s https://x)`): run as a script, each is a download.
    pub(crate) downloads: HashSet<String>,
    /// The values `PYTHONPATH` is given for the program being added, noted
    /// as `node_options` is. Python puts each folder in it where an import
    /// looks, and runs its `sitecustomize` before any code it is given.
    pub(crate) python_path: Vec<Arg>,
    /// What `ZIPOPT` and `ZIP` hold for the program being added: `zip`
    /// reads them as options before its own. Each value the line may give
    /// either (see [`crate::zipopt::ZipEnv`]).
    pub(crate) zip_env: crate::zipopt::ZipEnv,
    /// What a script that runs in this shell (`eval`) set of the variables
    /// above, for the unit that ran it to hand on: its own wrappers' values
    /// are put back off after it, and these stay for the rest of the line.
    carried: Option<Carried>,
    /// The values the variables of [`read_as_arguments`] are given for the
    /// program being added, by name, noted as `node_options` is: terraform
    /// reads `TF_CLI_ARGS` and `TF_CLI_ARGS_<command>` as arguments of its
    /// command, npm reads `npm_config_call` as the command `npx` and `npm
    /// exec` run, and `psql` runs `PAGER`, `EDITOR` and the like as command
    /// lines. Each unit shares the list (see
    /// [`Split::note_argument_variable`]).
    pub(crate) argument_variables: Noted,
    /// How many assignments and wrappers hand the program being added an
    /// environment of its own (`FOO=1 python3 -c …`, `env`, `sudo`): the
    /// interpreter loads what that environment tells it to, which the code
    /// does not show.
    pub(crate) environment: usize,
    /// Whether an earlier part of the line assigned, read into or unset a
    /// variable on a line of its own (`NODE_OPTIONS=x; node -e …`): if the
    /// variable is already exported, which `PATH` and `HOME` always are, the
    /// assignment changes what the interpreter is given.
    pub(crate) assigned_earlier: bool,
    /// Whether the units being added are the reading of a command with the
    /// words the shell makes of its brace lists, besides the one as the line
    /// writes it.
    pub(crate) spelled_reading: bool,
    /// Whether the units being added are the reading of a command with the
    /// values the line gives the variables it expands in place of them,
    /// besides the one as the line writes it (and a spelled one too): what
    /// changes the line or a variable is not read twice, and says nothing.
    pub(crate) valued_reading: bool,
    /// How many readings with the values of variables the line has added.
    pub(crate) valued: usize,
    /// How many words those readings (and the ones the guard stopped short
    /// of making) read again.
    valued_work: usize,
    /// How many bytes those readings copy.
    valued_bytes: usize,
    /// Whether the line has said it has more readings with the values of
    /// variables than it makes.
    valued_said: bool,
    /// Whether the line has said it splits a value at an `IFS` only known
    /// when it runs.
    ifs_said: bool,
    /// Whether the other folder the line may be in, since the last `cd` it
    /// made, is only the one the command as written leads to: a reading with
    /// a value of a `cd` that has no other reason to leave the line where it
    /// was.
    valued_other: bool,
    /// The units the line may be in another folder for, only because of that
    /// (see [`Self::valued_other`]), by their place in `units`: a finding
    /// from there does not say a `cd` failed or did not run.
    pub(crate) valued_others: HashSet<usize>,
    /// The shell whose commands are being read, when the grammar reads them
    /// as POSIX ones and they are csh's, tcsh's or fish's (`"csh"`,
    /// `"tcsh"`, `"fish"`): its `setenv` and `set -x` export a variable as
    /// `export` does.
    pub(crate) dialect: Option<&'static str>,
    /// Whether the commands being read are known to be another shell's than
    /// fish's (`bash -c`, `zsh -c`, csh, tcsh): fish's builtins and functions
    /// (`set -U`, `alias -s`, `abbr`) are not read in them.
    pub(crate) other_shell: bool,
    /// Whether the commands being read are dash's or ash's, or the second
    /// reading of a script handed to a `sh` (`sh -c`, the text `watch` hands
    /// to `sh -c`), which may be dash: they have no `time` word, and `time`
    /// there is the program.
    pub(crate) plain_sh: bool,
    /// Whether the script about to be read is the second reading of one a
    /// `sh` is given (see [`crate::launch`]): `time` in it is the program.
    pub(crate) plain_reading: bool,
    /// Whether the line has said it holds a brace list it does not spell out.
    unspelled_said: bool,
    /// Whether the line has said it has a word the guard reads as two.
    two_said: bool,
    /// Whether a unit pushed so far sets the environment (see
    /// [`sets_environment`]): asked once for every unit that reads inline
    /// code, so noted as each is pushed, not found by a scan of them all.
    pub(crate) sets_environment: bool,
    /// Whether any part of the line assigned, read into or unset a variable
    /// on a line of its own, set a loop's variable (`for` and `select`,
    /// whatever its name: zsh ties `path` to `PATH`) or put an assignment in
    /// front of a call to a function it defines, wherever it stands:
    /// [`Self::assigned_earlier`] without the definition of a function, for
    /// code that runs later than where it stands (a loop's body, a trap, a
    /// function).
    assigned_anywhere: bool,
    /// The first value of a variable Ruby's tools read that holds the folder
    /// the line is in (see [`Self::note_ruby_pwd`]), and how many programs
    /// the line starts in a folder of their own.
    ruby_pwd: Option<String>,
    elsewhere_starts: usize,
    /// The first words (the program, and the words after a wrapper) of each
    /// command that has an assignment in front of it: one of them may be a
    /// function the line defines further on, which the assignment is set
    /// for.
    prefix_words: Vec<String>,
    /// Whether one of [`Self::prefix_words`] is a function the line defines,
    /// worked out once the line is read.
    prefix_calls_function: std::cell::Cell<Option<bool>>,
    /// What inline code the guard found nothing in comes to when it is not
    /// read whole (see [`crate::inline`]): `unknown`, said once, and only
    /// when the line has no finding of its own, which already asks.
    pub(crate) unread: Vec<Finding>,
    /// The inline Python read whole that imports a module, with the folder
    /// it runs in: Python puts that folder first where an import looks, so
    /// outside the workspace (or where it is not known) a `json.py` there is
    /// what `import json` loads. Judged with the directories, where the
    /// line is judged.
    pub(crate) importing: Vec<Importing>,
    /// Whether the command being added has a word with zsh's `(D)` glob
    /// qualifier, which lets that command's wildcards match a leading dot
    /// without any option on: `rm -rf *git(D)`. It belongs to the command
    /// alone, so it is not part of [`Split::dotglob`].
    qualified: bool,
    /// How deep the line is inside something that may not run, or runs in
    /// a process of its own: the right side of `&&` and `||`, a branch, a
    /// loop, a function body, a background command.
    pub(crate) branches: usize,
    /// How many of [`Self::branches`] are an `if true; then …; fi` (see
    /// `Walker::always_taken`): it still counts as a branch for everything
    /// else, and is left out only for whether a `cd` in it may not have run.
    pub(crate) taken: usize,
    /// How many of [`Self::branches`] are the right side of `&&` or `||` in
    /// a list (see [`Self::link_start`]): a `cd` there is left out of
    /// whether it may not have run, which the list says for itself, once,
    /// when that side ends.
    links: usize,
    /// The list of commands joined by `&&` or `||` being read (see
    /// [`Chain`]).
    chain: Chain,
    /// Whether the next list read is the left side of the one being read
    /// (`a && b && c` is `(a && b) && c`), and so part of its chain.
    joins: bool,
    /// How deep the line is inside a function body or a loop, whose
    /// commands may run after the line has turned the option on.
    pub(crate) bodies: usize,
    /// The files `BASH_ENV` has been set to anywhere in the line, as a
    /// statement or after `export`, for each shell the line starts: wherever
    /// the shell sits, since a trap action, the next pass of a loop or a
    /// function body may run after the assignment.
    pub(crate) startup: Rc<Vec<Startup>>,
    /// Whether the line has set more `BASH_ENV` files than it reads.
    startup_over: bool,
    /// What the line does to `PWD` (see [`Pwd`]).
    pwd: Pwd,
    /// How deep the line is inside a loop or a function body, whose
    /// commands run again with other values.
    pub(crate) repeats: usize,
    /// How deep the line is inside a script handed to a shell whose input
    /// is a file or what a pipe gives (`type x.py | cmd /c python`, `cmd
    /// /c python < x.py`): what the script runs is handed that input.
    pub(crate) inherits_input: usize,
    /// Whether the line ever turned the option on, in this shell or in a
    /// script it ran, even if it turned it off again.
    ever_dotglob: bool,
    /// Whether the line ever turned zsh's `extendedglob` on, in this shell or
    /// in a script it ran, even if it turned it off again.
    ever_extended: bool,
    /// Whether the line is read a second time because it turns
    /// `extendedglob` on and has a function body or a loop, which may run
    /// after that: what they hold is read with it on (see [`split`]).
    extended_bodies: bool,
    /// Each function the line defines, by name, with the units of its body:
    /// a call runs them, handed the call's input.
    pub(crate) function_bodies: Vec<(String, Range<usize>)>,
    /// The functions the line defines, for a `GLOBIGNORE=x f` in front of a
    /// call.
    functions: Vec<String>,
    /// Whether a unit added so far may change what a builtin's name stands
    /// for (see [`Split::renames_builtins`]), noted as each is added.
    renaming: bool,
    /// The units of each function body and alias the line defines, by name:
    /// what a call of the name runs (see [`Split::bodies_of`]).
    called_bodies: HashMap<String, Vec<Range<usize>>>,
    /// The names among [`Split::called_bodies`] an `alias` defines, whose
    /// call is its value followed by the call's words (see
    /// [`Split::is_alias`]).
    aliases: HashSet<String>,
    /// For each name an `alias` defines, the last command of each value,
    /// by its unit, which a use of the name with words of its own runs with
    /// them after its own; `None` once the name is defined more times than
    /// [`MAX_BODIES`] (see [`Split::alias_command`]).
    alias_commands: HashMap<String, Option<Vec<usize>>>,
    /// How many words the uses of aliases have taken from the aliases'
    /// commands so far (see [`MAX_ALIAS_WORDS`]).
    pub(crate) alias_words: usize,
    /// The units of the last command the last POSIX script read ran, its
    /// own and not those of its substitutions: an alias's value's last
    /// command (see [`Split::alias_command`]).
    pub(crate) last_read: Range<usize>,
    /// The functions whose body moves the line, or whose definition is
    /// redirected, which a call reaches from a folder the walk cannot always
    /// name.
    reaching: Vec<Reaching>,
    /// Where each of them is by name, and where each name is first called.
    names: Names,
    /// How many definitions of them have a body that moves the line.
    moving: usize,
    /// Whether a finding has said that the line defines more than
    /// [`MAX_MOVING_FUNCTIONS`] of them.
    moving_flagged: bool,
    /// How deep the line is inside a subshell, a substitution, a pipeline
    /// stage or a script in a process of its own, whose definitions of a
    /// function do not reach the rest of the line.
    pub(crate) apart: usize,
    /// The tree levels of the scripts above the one being read: each script
    /// a script starts is read with its own levels from 0, and the line's
    /// budget ([`MAX_TREE_DEPTH`]) is for all of them together, as the stack
    /// that reads them is one.
    pub(crate) base: usize,
    /// The level, in its own script, of the node being read: what a script
    /// it starts adds to [`Split::base`].
    pub(crate) at: usize,
    /// How deep the line is inside a statement that may not run, or a
    /// declaration that may not set what it is given, though the line reads
    /// it as run: a redirect that may fail (a file the shell may not open),
    /// `local` outside a function, an option the guard does not know. A value
    /// it gives a variable is not surely what the variable holds after it.
    pub(crate) failing: usize,
    /// The variables the line made read-only, whose later assignments fail
    /// (`readonly`, `declare -r`), so what an assignment gives one is not
    /// surely what it holds after.
    locked: HashSet<String>,
    /// The variables the line gave an attribute that changes what an
    /// assignment gives them (`declare -l`, `-u`, `-i`, `-A`, `-n`): what is
    /// assigned to one is one more value it may hold, next to the value as
    /// written (see [`Self::attributed`]).
    attributes: HashMap<String, Attributes>,
    /// Whether a declaration named a variable only known when it runs, which
    /// may be any variable of the two lists above.
    locked_any: bool,
    /// How many values an append may still look through (see
    /// [`SCANNED_PER_VALUE`]): each value noted adds that many.
    scan_credit: usize,
    /// The units and redirect writes added inside a function body or a loop.
    in_body: Vec<usize>,
    write_in_body: Vec<usize>,
    read_in_body: Vec<usize>,
    /// How many `cd`s this shell has run so far: a later one means an action
    /// that runs later may run from somewhere else. A subshell or a script
    /// in a process of its own gives the count back as it was, as it does
    /// the directory.
    moves: usize,
    /// How many `cd`s the walk has read in all, in a subshell or not, which
    /// nothing gives back: how an action that runs later tells it holds one.
    moved: usize,
    /// For each of those `cd`s, in order, where it is among the units: the
    /// `cd`'s own unit, or the first unit read after it, or, in a loop, where
    /// the outermost loop or body around it begins, since what the loop runs
    /// before it runs again after it (see [`Self::uncalled_since`]).
    moved_at: Vec<usize>,
    /// Whether the line has an action that runs later (see [`Self::later`]),
    /// kept once those are settled.
    ever_later: bool,
    /// How many of them go to a folder that is not a whole path the line
    /// writes out (`cd sub`, `cd ..`, `cd -`, `cd "$d"`, a folder a location
    /// stack gives back): one that goes to where it starts from. A loop
    /// whose `cd`s all go to a whole path (`cd /srv/app`) starts each pass
    /// in a folder its first pass may end in (see [`Split::end_body`]).
    relative_moves: usize,
    /// The actions that run later in this shell (a `trap`'s script).
    later: Vec<Later>,
    /// The values of the variables Ruby loads code through that each loop
    /// body gave, with the units of the body (see [`Split::settle_later`]).
    loop_values: Vec<(Range<usize>, Vec<RubyValue>)>,
    /// For each loop and function body the walk is reading, where it began
    /// (see [`Split::end_body`]).
    bodies_began: Vec<BodyStart>,
    /// Each function body read: once the line is read, a body a `cd` came
    /// after runs from a folder only known when it runs, and from where each
    /// call is made (see [`Split::settle_bodies`]).
    function_runs: Vec<FunctionRun>,
    /// The loops and function bodies that may run again from a folder only
    /// known when it runs (see [`Split::settle_bodies`]).
    reruns: Vec<Body>,
    /// Every folder the line may be in when it ends (see
    /// [`Split::note_end`]): where zsh runs a `TRAPEXIT` function.
    end: Vec<Dir>,
    /// Where the line was before each folder a wrapper started its program
    /// in (see [`Self::start_in`]), to put it back once that program is
    /// read.
    folders: Vec<Place>,
    /// How much nested script text has been read, in bytes (and one for
    /// each script), and how much of the line has been read again (see
    /// [`read_again`]): a line that makes the same script be read again and
    /// again must come back unreadable, not take forever.
    nested_read: usize,
    /// How much of the values of the variables a program reads as the
    /// command it runs (`npm_config_call`) has been read as scripts, in
    /// bytes, one for each (see [`read_from_variable`]).
    variable_read: usize,
    /// The bytes of text the grammars have parsed for the line, and the
    /// bytes their lexers were handed for it: see [`MAX_LEXED`].
    parsed: usize,
    lexed: usize,
    /// The pipes the line's scripts hold in all, counted before they are
    /// parsed: see `MAX_LINE_PIPES` in `tangled.rs`.
    piped: usize,
    /// Whether the grammar read the line itself (depth 0) with no error, as
    /// the first parse of it in the line's first read found (`split` keeps
    /// it across a read again): `None` while it has not been parsed. Only
    /// the `__testing` feature reads it (`testing::grammar`).
    #[cfg(feature = "__testing")]
    grammar: Option<Parsed>,
    /// The characters the lexers of the grammars whose recoveries are
    /// counted moved over for the line, and the recoveries from an error
    /// those grammars started: see [`MAX_SCANNED`] and [`MAX_RECOVERIES`].
    scanned: usize,
    recoveries: usize,
    /// The reports of its progress the grammars whose recoveries are
    /// counted made for the line without their log: see [`MAX_QUIET`].
    quiet: usize,
    /// How many times the line has forked into two readings, each judged
    /// (see [`crate::launch::Launch::Either`]).
    forks: usize,
    /// The bytes of words the brace lists and sequences in the line's
    /// commands have been spelled out into so far (see [`crate::brace`]).
    pub(crate) spelled: usize,
    /// How many words they were: a line may spell out about as many as
    /// words of its own length would be.
    pub(crate) spelled_words: usize,
    /// How many words and how many bytes of them the lists read as each
    /// element alone have made in the line.
    pub(crate) alone_words: usize,
    /// How many commands fish has been given in all, by the units of the
    /// line that give it more than one, nested ones too: each is read alone
    /// and with the rest.
    fish_codes: usize,
    /// How deep the line is inside `find … -exec find … -exec …`: each
    /// level is read once for every place the one outside it searches.
    pub(crate) find_depth: usize,
    /// How much work `find -exec` has been read to do, in all, counted in
    /// bytes built (each `{}` replaced by the place it stands for) and
    /// checked against `MAX_EXEC_WORK` in `find.rs`: the levels multiply, so
    /// a line must not make this grow without bound.
    pub(crate) find_work: usize,
    /// How many groups a word that starts a command of its own opened that
    /// the grammar did not see (`coproc { ls; }`, `coproc NAME { { ls; }; }`,
    /// `time { ls; }`, `! { ls; }`, zsh's `repeat 3 { ls; }`): it has no
    /// `coproc` or `repeat`, and reads no group after `time` or `!`, so it
    /// reads each `{` as a word and each `}` that closes one as a command of
    /// its own. The walk takes such a `}` off as it closes one, and runs
    /// nothing for it.
    pub(crate) open_groups: usize,
    /// How many lists a zsh `repeat N do` opened that the grammar did not
    /// see: it reads `do` as a word and the `done` that closes the list as
    /// a command of its own, which the walk takes off as it closes one, and
    /// runs nothing for.
    pub(crate) open_dos: usize,
    /// Each zsh `repeat` whose body the walk is reading (see
    /// [`Split::begin_repeat`]).
    repeating: Vec<Repeating>,
    /// The short `repeat` bodies that end with the chain of `&&`, `||` and
    /// `|` their last command is in, or with a statement the walk reads as
    /// a body: the node id of that chain or statement, and where the body
    /// is among `repeating` (see [`Split::left`]).
    waits: Vec<(usize, usize)>,
    /// Set by a zsh `repeat N` whose count ends its command (`repeat 3;
    /// do …; done`, `repeat 3` and a group on the line after it): the walk
    /// reads the statement after it as its body.
    pub(crate) repeat_alone: bool,
    /// Set when the walk reads a statement that starts with `do` as the
    /// list of a `repeat N` before it (`repeat 3; do …; done`): that `do`
    /// runs the command after it.
    pub(crate) repeat_do: bool,
    /// What only `effect` needs of the line, kept only when it is read for
    /// `effect`, so `classify` costs what it did.
    pub(crate) kept: Kept,
    /// What the walk keeps for the ranges of the line's findings, when
    /// [`crate::locate`] asks for them; `None` otherwise, when it keeps
    /// nothing (see [`crate::located`]).
    pub(crate) placing: Option<Box<Placing>>,
    /// The aliases and functions a PowerShell line sets, which a command of
    /// that name may run (see [`crate::powershell::Aliases`]).
    pub(crate) powershell_aliases: crate::powershell::Aliases,
    /// The default parameter values of the PowerShell session the walk is
    /// in (see [`crate::powershell::Defaults`]): text `Invoke-Expression`
    /// runs in the same session takes them, and adds its own, while a script
    /// a new process runs (`powershell -c`) starts with none.
    pub(crate) powershell_defaults: crate::powershell::Defaults,
    /// How many arguments default parameter values have given the cmdlets
    /// of the line, which is bounded (see [`crate::powershell::Defaults`]).
    pub(crate) defaults_given: usize,
}

/// What the line does to `PWD`, read from the whole line.
#[derive(Debug, Default)]
struct Pwd {
    /// Whether a `cd` or `pushd` of the line, anywhere in it (a loop, a
    /// function, a trap action, a subshell), ever landed on a name that may
    /// hold code: `PWD` was that name for as long as the line stayed there.
    unplain: bool,
    /// Whether the line makes `PWD` the physical path, which resolves the
    /// links on the way: `cd -P`, `set -P`, `set -o physical`.
    physical: bool,
    /// Whether a POSIX `cd` of the line went to a target with a name after a
    /// `..` (`link/../etc`, `../x`): bash and zsh follow it physically when
    /// the folded folder does not exist, so the `..` the line's folder holds
    /// are not folded by spelling.
    climbed: bool,
    /// The first `PS4` or `BASH_ENV` value the line wrote with `$PWD` in it,
    /// to judge against every `cd` of the line once it is all read.
    used: Option<String>,
}

/// PowerShell's location stacks as the line leaves them: `Push-Location`
/// saves where the line is on a stack, and `Pop-Location` goes back to the
/// last folder saved there. Only a step the line is certain to take, in
/// order, is kept: one in a branch, a loop, a function body, the right side
/// of `&&` or `||`, an action that runs later or behind a wrapper may or may
/// not run, or run again, so after it every stack holds what is only known
/// when it runs. A stack the line did not fill held what the session had
/// before the line, which the line does not show.
#[derive(Debug, Clone, Default)]
pub(crate) struct Locations {
    /// Each stack the line saved a folder on, by name in lower case, with
    /// the folders saved, the last on top.
    stacks: Vec<(String, Vec<Saved>)>,
    /// The stack `Push-Location` and `Pop-Location` use when not given one,
    /// which `Set-Location -StackName` picks.
    default: Stack,
    /// Whether a step the line may or may not have taken came before: no
    /// stack can be read then.
    lost: bool,
}

/// The stack the location cmdlets use when not given one.
#[derive(Debug, Clone, Default)]
enum Stack {
    /// The session's own, named `default`.
    #[default]
    Session,
    /// One the line picked, by name in lower case.
    Named(String),
    /// One only known when it runs.
    Unknown,
}

/// Where the line was when `Push-Location` saved it, which a `Pop-Location`
/// goes back to.
#[derive(Debug, Clone)]
struct Saved {
    dir: Dir,
    dir_code: bool,
    elsewhere: Vec<Dir>,
    stayed: Vec<Dir>,
}

/// What a line holds that only [`crate::effect`] reads.
#[derive(Debug, Default)]
pub(crate) struct Kept {
    /// Whether the line is read for `effect`: nothing below is kept if not.
    pub(crate) on: bool,
    /// The variables the line sets or unsets, as written (`PATH`,
    /// `env:TEMP`): one can change which program runs or what it does.
    pub(crate) sets: Vec<String>,
    /// The variables of `for` loops that could be one of those: a loop's
    /// own variable is only a name for each of its words.
    pub(crate) loops: Vec<String>,
    /// Whether the line holds something that runs or changes without being
    /// a unit (a method call in PowerShell), or that cannot be told.
    pub(crate) opaque: bool,
    /// Whether a wrapper the line uses writes (`time -o FILE`).
    pub(crate) changes: bool,
}

/// The most readings of a line's commands with the values it gives their
/// variables (see [`Split::valued_units`]): past it the line is `unknown`.
const MOST_VALUED: usize = 256;

/// The most words those readings read again between them: past it the line is
/// `unknown`.
const MOST_VALUED_WORK: usize = 1 << 15;

/// The most bytes those readings copy between them, the text of each word and
/// each value in it: past it the line is `unknown`. The words are counted as
/// well ([`MOST_VALUED_WORK`]), but a long value used many times is copied in
/// full each time.
const MOST_VALUED_BYTES: usize = 1 << 18;

/// A `for` variable and the words it takes, over the units of the body.
#[derive(Debug, Clone)]
pub(crate) struct Binding {
    pub(crate) variable: String,
    pub(crate) words: Vec<String>,
    /// What an unquoted expansion of the variable is split at.
    pub(crate) ifs: Rc<crate::values::Splits>,
    /// The units added while the loop was read, by index in the split.
    pub(crate) units: Range<usize>,
    /// The redirects from a file added while it was read.
    pub(crate) reads: Range<usize>,
}

/// A read a redirect makes: `< file`.
#[derive(Debug, Clone)]
pub(crate) struct Read {
    pub(crate) shell: Shell,
    pub(crate) target: Arg,
    /// As [`Unit::dir`].
    pub(crate) dir: Dir,
    /// As [`Unit::hidden`].
    pub(crate) hidden: bool,
    /// As [`Write::place`].
    pub(crate) place: Placed,
    /// As [`Write::spot`].
    pub(crate) spot: Option<usize>,
}

/// Inline Python read whole that imports a module (see
/// [`Split::importing`]).
#[derive(Debug, Clone)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each flag says one thing about where the code runs, and none follows from another"
)]
pub(crate) struct Importing {
    /// The folder the line had moved to when the code ran.
    pub(crate) dir: Dir,
    /// Whether the code sits in a function body or a loop, which runs again
    /// after any `cd` of the line.
    pub(crate) repeated: bool,
    /// What it comes to when that folder is not the workspace's.
    pub(crate) finding: Finding,
    /// As [`Unit::place`]: the code.
    pub(crate) place: Placed,
    /// The shell the folder is written for.
    pub(crate) shell: Shell,
    /// Whether the code is only run on a machine that reads the names of
    /// variables in any case (a Windows one), the project being named by a
    /// variable written in another case.
    pub(crate) windows_only: bool,
    /// Whether the code is in a body that runs later (a loop, a function, a
    /// trap), so the environment it is given is the line's last: it is read
    /// whole only when the line sets none.
    pub(crate) late: bool,
    /// Whether the folder the code runs in matters: it does for Python's
    /// imports and a project file, not for code that imports nothing.
    pub(crate) folder: bool,
}

/// Where the walk was when an action that runs later began.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Began {
    units: usize,
    writes: usize,
    reads: usize,
    findings: usize,
    importing: usize,
    moved: usize,
    location_steps: usize,
    /// How many values of [`Split::argument_variables`] there were.
    variables: usize,
}

impl Began {
    /// How many `cd`s the walk had read in all.
    pub(crate) fn moved(&self) -> usize {
        self.moved
    }
}

/// Where the walk was when a loop or a function body began: how much of
/// the line it had read, how many `cd`s this shell had run, and the walk
/// had read, and every folder the line may have been in.
#[derive(Debug)]
struct BodyStart {
    units: usize,
    writes: usize,
    reads: usize,
    moves: usize,
    moved: usize,
    /// Where the body's own redirects end and the ones written on a
    /// function's definition begin, once the walk is there.
    redirects: Option<(usize, usize)>,
    /// Where the walk had the line, then each other folder it may have
    /// been in ([`Split::elsewhere`], [`Split::stayed`]).
    places: Vec<Dir>,
    adrift: bool,
    /// [`Split::relative_moves`] then.
    relative_moves: usize,
    /// How many values of [`Split::argument_variables`] there were.
    variables: usize,
}

/// The `repeat` bodies, `do` lists and waits a script read in the middle
/// of them sets aside (see [`Split::take_repeats`]).
pub(crate) struct Repeats {
    repeating: Vec<Repeating>,
    dos: usize,
    waits: Vec<(usize, usize)>,
}

/// A zsh `repeat` whose body the walk is reading as a loop's (see
/// [`Split::begin_repeat`]): how many groups and `do` lists were open
/// before it, which it closes when they are all that is open again, where
/// its start is among [`Split::bodies_began`], whether it may close (the
/// command that starts it has been read, and a short body has left its
/// chain), and whether it is short: `repeat N` and a command, which repeats
/// the chain of `&&`, `||` and `|` that command starts, not a group or a
/// list after `do`.
#[derive(Debug)]
pub(crate) struct Repeating {
    groups: usize,
    dos: usize,
    body: usize,
    read: bool,
    short: bool,
}

/// What the walk added while it read a loop or a function body that may
/// run again from another folder: its units and its redirects' writes and
/// reads, and the folders the walk knows it may run again from (see
/// [`Unit::rerun`]).
#[derive(Debug)]
struct Body {
    units: Range<usize>,
    writes: Range<usize>,
    reads: Range<usize>,
    from: Vec<Dir>,
    /// Whether it may also run again from a folder only known when it runs.
    again: bool,
}

/// A function body read (see [`Split::end_body`]): how many `cd`s the walk
/// had read when it began, and the function's name as a call names it.
#[derive(Debug)]
struct FunctionRun {
    body: Body,
    moved: usize,
    name: String,
}

/// Where a command moved the line to, set aside while what the shell
/// expands for it before it runs is read from where it started (see
/// [`Split::enter_start`]).
#[derive(Debug)]
struct Moved {
    /// The unit that moves the line, by its place in [`Split::units`].
    mover: usize,
    /// How many `cd`s this shell had run then (see [`Split::moves_so_far`]).
    moves: usize,
    dir: Dir,
    dir_code: bool,
    elsewhere: Vec<Dir>,
    stayed: Vec<Dir>,
    adrift: bool,
    last_stayed: Vec<Dir>,
}

/// Where the line was, to put back after a subshell or a nested script
/// whose `cd` must not reach the rest of the line.
#[derive(Debug, Clone)]
pub(crate) struct Place {
    dir: Dir,
    dir_code: bool,
    drive: Option<char>,
    drive_guess: bool,
    moves: usize,
    later: usize,
    maybe_moved: bool,
    elsewhere: Vec<Dir>,
    stayed: Vec<Dir>,
    locations: Locations,
}

/// Where the line is when the right side of an `||` ends the shell (see
/// [`Split::exits_after`]): the rest of the line runs only when the left side
/// did not fail.
#[derive(Debug)]
pub(crate) struct Exit {
    dir: Dir,
    dir_code: bool,
    drive: Option<char>,
    drive_guess: bool,
    maybe_moved: bool,
    elsewhere: Vec<Dir>,
    stayed: Vec<Dir>,
}

/// A list of commands joined by `&&` or `||` being read, from
/// [`Split::list_start`] to [`Split::list_end`].
#[derive(Debug)]
pub(crate) struct List {
    /// How many `cd`s this shell had run when the list began.
    moves: usize,
    /// Every folder the line may have been in when the list began.
    places: Vec<Dir>,
    /// The chain of the list this one is in, given back when this one ends;
    /// `None` when this list is the left side of the one being read, whose
    /// chain it is part of.
    outer: Option<Chain>,
}

/// The right side of `&&` or `||` in a list, from [`Split::link_start`] to
/// [`Split::link_end`].
#[derive(Debug)]
pub(crate) struct Link {
    /// How many `cd`s this shell had run when it began.
    moves: usize,
    /// Every folder the line may have been in when it began.
    places: Vec<Dir>,
    /// Whether the left side ends with a plain `cd` that may have failed
    /// (see [`Split::stayed`]): when this side does not run, that `cd`
    /// failed, and the line is where it stayed, not where it went.
    after_cd: bool,
}

/// What a list of commands joined by `&&` or `||` (its left sides that are
/// lists themselves included) leaves for the commands after it.
#[derive(Debug, Default)]
struct Chain {
    /// The folders the list may have stopped in: where the line was before
    /// each right side that moved it, which may not have run, and where the
    /// list began. A command later in the list runs only when the ones
    /// before it let it, so only a command after the list may be in one of
    /// them, until an `||` (see [`Self::or`]).
    stops: Vec<Dir>,
    /// The same for a plain `cd` that may have failed (see
    /// [`Split::stayed`]): the folders the line stayed in, kept from the
    /// right side of the `&&` after it, which runs only when it ran.
    stayed: Vec<Dir>,
    /// Whether the list has an `||`: a command after one runs when a side
    /// before it failed, or when the left of the `||` ran without the ones
    /// between, so from then on each folder the list may have stopped in is
    /// one the rest of it may run in too.
    or: bool,
}

/// An action that runs later, in this shell, from wherever the line has
/// moved to by then (a `trap`'s script, a PowerShell event's block): the
/// units and writes it added, and how many `cd`s the line had read when it
/// ended.
#[derive(Debug)]
struct Later {
    units: Range<usize>,
    writes: Range<usize>,
    reads: Range<usize>,
    importing: Range<usize>,
    /// The `cd`s this shell had run, and all the `cd`s read, when it ended.
    moves: usize,
    moved: usize,
    /// Whether a subshell copies it (`ERR`, `DEBUG`, `RETURN`): then it also
    /// runs from where a subshell moved to, so any `cd` counts.
    inherited: bool,
    /// The values the variables Ruby loads code through were given in the
    /// action, and how many values the line had when it ended: the action
    /// runs after the ones the line gives later, and a `DEBUG` trap's runs
    /// before each command.
    own: Vec<RubyValue>,
    after: usize,
}

impl Later {
    /// Whether a `cd` has come since, given how many the shell has run and
    /// how many the walk has read.
    fn moved_since(&self, moves: usize, moved: usize) -> bool {
        if self.inherited {
            self.moved != moved
        } else {
            self.moves != moves
        }
    }
}

impl Split {
    /// Count one more fork of the line into two readings; `false` once
    /// `most` forks have been made, when the line is not read any further.
    pub(crate) fn fork(&mut self, most: usize) -> bool {
        self.forks += 1;
        self.forks <= most
    }

    /// Count `count` more commands given to a fish; `false` once `most` have
    /// been, when the line is not read any further.
    pub(crate) fn count_fish_codes(&mut self, count: usize, most: usize) -> bool {
        self.fish_codes = self.fish_codes.saturating_add(count);
        self.fish_codes <= most
    }

    /// The folder the `cd`s read so far moved the line to.
    pub(crate) fn directory(&self) -> Dir {
        self.dir.clone()
    }

    /// Whether the line makes the shell keep the physical path (`cd -P`,
    /// `set -P`), which follows a link before it applies a `..`.
    pub(crate) fn physical(&self) -> bool {
        self.pwd.physical
    }

    /// Whether the line runs on Windows (see [`Split::windows`]).
    pub(crate) fn on_windows(&self) -> bool {
        self.windows
    }

    /// Whether the caller names a root of Git Bash or Cygwin as a mount of
    /// the drives (see [`Split::mounted`]).
    pub(crate) fn mounted(&self) -> bool {
        self.mounted
    }

    /// Note that the line has a `start` read as cmd's only because of the
    /// mount (see [`Split::mounted_start`]).
    pub(crate) fn note_mounted_start(&mut self) {
        self.mounted_start = true;
    }

    /// Whether the line has a `start` read as cmd's only because of the mount.
    pub(crate) fn has_mounted_start(&self) -> bool {
        self.mounted_start
    }

    /// Whether `$PWD` is plain text here: the line has not moved, or moved to
    /// a name it wrote out that holds no code (`sub`). After a `cd` to one
    /// that may (`d$(rm -rf ~)`, `d\044(…)`, `"$x"`, a wildcard that matches
    /// a name the line made: `d*`) it is that name. So it is when the line
    /// makes `PWD` the physical path (`cd -P`, `set -P`: a link's target is
    /// the name) or sets `CDPATH` and moves (the folder it finds is the name).
    pub(crate) fn pwd_is_plain(&self) -> bool {
        !(self.pwd.physical || self.moves_by_cdpath() || self.dir_code)
    }

    /// Whether the line sets `CDPATH` and moves: the folder `cd` finds on it
    /// is the name `PWD` takes.
    fn moves_by_cdpath(&self) -> bool {
        self.moved > 0 && (self.cdable || self.reassigned("CDPATH"))
    }

    /// Note a `PS4` or `BASH_ENV` value written with `$PWD` in it, which the
    /// shell expands again where it runs, not where it is written.
    pub(crate) fn pwd_used(&mut self, value: &str) {
        if self.pwd.used.is_none() {
            self.pwd.used = Some(value.to_string());
        }
    }

    /// After the whole line is read: a value with `$PWD` in it is expanded
    /// where it runs, so it is judged against every `cd` of the line, those
    /// after it and those in loops, functions and trap actions as well, not
    /// only the ones before it.
    fn settle_pwd(&mut self) {
        if self.pwd.unplain || self.pwd.physical || self.moves_by_cdpath() {
            if let Some(value) = self.pwd.used.take() {
                self.problem(
                    Rule::Unknown,
                    "sets a variable the shell runs later to a value with the working directory in it, and the line moves to a folder whose name may hold code",
                    Some(&value),
                );
            }
        }
    }

    /// Note a `BASH_ENV` file the line sets, for each shell it starts after.
    pub(crate) fn add_startup(&mut self, entry: Startup) {
        if !startup::push(&mut self.startup, entry) {
            self.startup_overflow();
        }
    }

    /// The line sets more `BASH_ENV` files than are read: any shell it
    /// starts may run one of those left out.
    pub(crate) fn startup_overflow(&mut self) {
        if !self.startup_over {
            self.startup_over = true;
            self.problem(
                Rule::Unknown,
                "sets BASH_ENV to more files than the guard reads",
                None,
            );
        }
    }

    /// Note a value of a variable Ruby's tools read for every program, when
    /// the list can still hold it for them to judge one by one: `false`.
    /// A value the list holds already adds nothing. Past what it holds (more
    /// values, more bytes, a value of more parts or words than are judged,
    /// more values of a project's file) the list is marked, and no more is
    /// noted: every reader of them answers `unknown`. The names in another
    /// case than they are read in on every machine (`location`: a shell
    /// variable of that name is not Ruby's, but a Windows machine reads it so)
    /// have limits of their own, so a plain variable cannot make the others
    /// unknown.
    fn note_ruby_value(&mut self, name: &str, value: &Arg) -> bool {
        let main = is_ruby_name(name);
        let (main_over, other_over) = self.argument_variables.ruby_overflow();
        if main_over || (!main && other_over) {
            return true;
        }
        let held = self.argument_variables.ruby_values();
        if held
            .iter()
            .any(|(noted, last)| *noted == name && *last == value)
        {
            return true;
        }
        let class: Vec<(&String, &Arg)> = held
            .iter()
            .copied()
            .filter(|(noted, _)| is_ruby_name(noted) == main)
            .collect();
        let bytes: usize = class.iter().map(|(_, noted)| noted.text().len()).sum();
        let projects = class
            .iter()
            .filter(|(noted, _)| {
                ["BUNDLE_GEMFILE", "RUBYGEMS_GEMDEPS", "LOCATION"]
                    .iter()
                    .any(|project| noted.eq_ignore_ascii_case(project))
            })
            .count();
        let text = value.known().unwrap_or_default();
        let parts = ruby_parts(name, text);
        // The parts all the held values come to, for each is judged for every
        // command.
        let held_parts: usize = class
            .iter()
            .map(|(noted, last)| ruby_parts(noted, last.known().unwrap_or_default()))
            .sum();
        let (values, bytes_most) = if main {
            (MOST_RUBY_VALUES, MOST_RUBY_BYTES)
        } else {
            (MOST_OTHER_VALUES, MOST_OTHER_BYTES)
        };
        let over = class.len() >= values
            || bytes + text.len() > bytes_most
            || parts > MOST_RUBY_PARTS
            || held_parts + parts > MOST_RUBY_PARTS_IN_ALL
            || (main && projects >= MOST_RUBY_PROJECTS);
        if over {
            self.argument_variables.mark_ruby_overflow(if main {
                OVERFLOW_MAIN
            } else {
                OVERFLOW_OTHER
            });
        }
        over
    }

    /// Note the value `value` the line gives the variable `name`, one of
    /// [`read_as_arguments`]'s. The list is shared with every unit that
    /// holds it, and noting one more shares the rest (see [`Noted`]). The
    /// same value given again right after (`export PAGER=cat` repeated) adds
    /// nothing; nor does a value only known when it runs after the last one
    /// of the name was too: the readers count every value, so another adds
    /// nothing (`Set-Item Env:$n x` repeated).
    pub(crate) fn note_argument_variable(&mut self, name: String, value: Arg) {
        let sure = self.sure();
        self.note_argument_variable_as(name, value, sure);
    }

    /// [`Self::note_argument_variable`], with whether the line `sure`ly gives
    /// the value (see [`Self::sure`]): a value a command is handed for itself
    /// is not, for it is not what the variable holds after the command.
    pub(crate) fn note_argument_variable_as(&mut self, name: String, value: Arg, sure: bool) {
        // The variables Ruby loads code through, and the project's file, are
        // read for every unit that follows: past a count of them set on one
        // line, the next ones are a value only known when it runs, which is
        // `unknown` for them and adds nothing after itself.
        if matters_to_ruby(&name) && self.note_ruby_value(&name, &value) {
            return;
        }
        // The same value again adds nothing, unless it is the first time the
        // line surely gives it.
        if self
            .argument_variables
            .newest_sure_first()
            .next()
            .is_some_and(|(noted, last, was)| *noted == name && *last == value && (was || !sure))
        {
            return;
        }
        if unread(&value)
            && self
                .argument_variables
                .newest_sure_first()
                .find(|(noted, _, _)| **noted == name)
                .is_some_and(|(_, last, was)| unread(last) && (was || !sure))
        {
            return;
        }
        self.argument_variables.push(name, value, sure);
        self.scan_credit = self.scan_credit.saturating_add(SCANNED_PER_VALUE);
    }

    /// Note the value `value` the line gives the variable `name`, wherever
    /// the guard keeps it for the programs after: the file a shell runs
    /// first, `NODE_OPTIONS`, `PYTHONPATH`, `ZIPOPT` and `ZIP`, and the
    /// variables of [`read_as_arguments`]. The name is read in any case when
    /// `fold` (a Windows shell reads the names of variables so).
    pub(crate) fn note_variable(&mut self, name: &str, value: Arg, fold: bool, depth: usize) {
        let is = |full: &str| {
            if fold {
                name.eq_ignore_ascii_case(full)
            } else {
                name == full
            }
        };
        if is("BASH_ENV") || is(startup::SH_ENV) {
            startup::environment(self, Some(name), value, depth);
        } else if startup::function_variable(name, fold) {
            startup::function(self, name, &value, depth, fold);
        } else if is("NODE_OPTIONS") {
            self.node_options.push(value);
        } else if is("PYTHONPATH") {
            self.python_path.push(value);
        } else {
            let sure = self.sure_named(name);
            let argument = if fold {
                argument_variable(name)
            } else {
                read_as_arguments(name).then(|| name.to_string())
            };
            let source = value.text().to_string();
            // A `~` the walk cannot say the shell expanded is a folder of
            // that name (see [`literal_settings_tilde`]).
            let value = match (&value, &argument) {
                (Arg::Known(text), Some(name)) => literal_settings_tilde(name, text),
                _ => value,
            };
            for value in self.attributed(name, value, &source) {
                if self.zip_env.set(name, &value, fold, sure) {
                    continue;
                }
                if let Some(name) = &argument {
                    self.note_ruby_pwd(name, value.text());
                    self.note_argument_variable_as(name.clone(), value, sure);
                }
            }
        }
    }

    /// Whether what the line does here is surely done, and for the rest of
    /// the line: not on the right side of `&&` or `||`, in a branch, a
    /// loop, a function body, a subshell or a command of its own. A value it
    /// sets here takes the place of the ones before it; any other is one
    /// more the variable may hold. A declaration that may fail and a
    /// statement whose redirect may fail (see [`Split::failing`]) are not
    /// sure either: the variable then holds what it did.
    pub(crate) fn sure(&self) -> bool {
        self.branches == 0
            && self.apart == 0
            && self.bodies == 0
            && self.repeats == 0
            && self.failing == 0
    }

    /// [`Self::sure`] for a value the line gives the variable `name`: not
    /// sure either when the line made `name` read-only or gave it an
    /// attribute (see [`Self::lock`]), whose assignments may fail or give
    /// another value.
    pub(crate) fn sure_named(&self, name: &str) -> bool {
        self.sure() && !self.is_locked(name)
    }

    /// Whether an assignment to `name` may not set what it is given.
    pub(crate) fn is_locked(&self, name: &str) -> bool {
        self.locked_any || self.locked.contains(name) || self.attributes_of(name).is_some()
    }

    /// Whether the line made `name` a nameref (`declare -n`, `typeset -n`,
    /// `local -n`), or a variable only known when it runs, which may be it.
    pub(crate) fn is_reference(&self, name: &str) -> bool {
        self.attributes_of(name)
            .is_some_and(|attributes| attributes.reference)
    }

    /// The attributes the line gave `name`, and the ones it gave a variable
    /// only known when it runs, which may be it.
    fn attributes_of(&self, name: &str) -> Option<Attributes> {
        match (self.attributes.get(name), self.attributes.get("")) {
            (Some(one), Some(any)) => Some(one.with(*any)),
            (one, any) => one.or(any).copied(),
        }
    }

    /// The values an assignment of `value`, written `source`, may give
    /// `name`: the value as written, which stays one it may hold, and what
    /// the attributes of the variable may make of it (`declare -l` lowers
    /// it, `-u` raises it, the others give a value only known when it runs).
    pub(crate) fn attributed(&self, name: &str, value: Arg, source: &str) -> Vec<Arg> {
        let Some(attributes) = self.attributes_of(name) else {
            return vec![value];
        };
        let mut values = Vec::new();
        if let Arg::Known(text) = &value {
            if attributes.lower {
                values.push(Arg::Known(text.to_lowercase()));
            }
            if attributes.upper {
                values.push(Arg::Known(text.to_uppercase()));
            }
        }
        if attributes.other {
            values.push(Arg::Unknown(source.to_string()));
        }
        values.retain(|made| *made != value);
        values.insert(0, value);
        values.dedup();
        values
    }

    /// The variable `name` is no longer what the line set it to, or no longer
    /// given to programs (`unset`, `export -n`, `env -u`): `zip` reads `ZIP`
    /// instead of an unset `ZIPOPT`, so what either holds is only known when
    /// it runs, and a name only known when it runs (`None`) may be one. `sure`
    /// when the line surely does it, for the program only.
    pub(crate) fn forget(&mut self, name: Option<&str>, sure: bool) {
        for zip in ["ZIPOPT", "ZIP"] {
            if name.is_none_or(|name| name == zip) {
                let value = Arg::Unknown(format!("unset {zip}"));
                self.zip_env.set(zip, &value, false, sure);
            }
        }
    }

    /// The most variables a line makes read-only or gives an attribute one by
    /// one: past it a variable may be any of them.
    const MOST_LOCKED: usize = 256;

    /// From here on an assignment to `name` may not set what it is given:
    /// `readonly NAME` and `declare -r` make it fail, and with `attributes`
    /// the ones of `declare` (`-l`, `-u`, `-i`, `-A`, `-n`) make it another
    /// value too (see [`Self::attributed`]). A `name` only known when it
    /// runs is any variable.
    pub(crate) fn lock(&mut self, name: Option<&str>, attributes: Option<Attributes>) {
        let held = if attributes.is_some() {
            self.attributes.len()
        } else {
            self.locked.len()
        };
        let Some(name) = name.filter(|_| held < Self::MOST_LOCKED) else {
            self.locked_any = true;
            if let Some(attributes) = attributes {
                self.add_attributes(String::new(), attributes);
            }
            return;
        };
        match attributes {
            Some(attributes) => self.add_attributes(name.to_string(), attributes),
            None => {
                self.locked.insert(name.to_string());
            }
        }
    }

    fn add_attributes(&mut self, name: String, attributes: Attributes) {
        let held = self.attributes.entry(name).or_default();
        *held = held.with(attributes);
    }

    /// How many values each of the lists above holds now, to tell the ones a
    /// script sets (see [`Self::carry_since`]).
    pub(crate) fn variables_mark(&self) -> VariablesMark {
        VariablesMark {
            variables: self.argument_variables.len(),
            overflow: self.argument_variables.ruby_overflow(),
            node_options: self.node_options.len(),
            python_path: self.python_path.len(),
            zip: self.zip_env.clone(),
        }
    }

    /// Keep what the script that runs in this shell set since `mark`: its
    /// values stay for the rest of the line, past the wrappers of the
    /// command that ran it (see [`Self::restore_carried`]).
    pub(crate) fn carry_since(&mut self, mark: &VariablesMark) {
        let set = self.argument_variables.len().saturating_sub(mark.variables);
        let mut variables: Vec<(String, Arg, bool)> = self
            .argument_variables
            .newest_sure_first()
            .take(set)
            .map(|(name, value, sure)| (name.clone(), value.clone(), sure))
            .collect();
        variables.reverse();
        let node_options = self
            .node_options
            .values()
            .get(mark.node_options..)
            .unwrap_or_default()
            .to_vec();
        let python_path = self
            .python_path
            .get(mark.python_path..)
            .unwrap_or_default()
            .to_vec();
        let zip = (self.zip_env != mark.zip).then(|| self.zip_env.clone());
        let (main, other) = self.argument_variables.ruby_overflow();
        let (was_main, was_other) = mark.overflow;
        let kept = self.carried.get_or_insert_with(Carried::default);
        kept.variables.extend(variables);
        kept.overflow = (
            kept.overflow.0 || (main && !was_main),
            kept.overflow.1 || (other && !was_other),
        );
        kept.node_options.extend(node_options);
        kept.python_path.extend(python_path);
        if let Some(zip) = zip {
            match &mut kept.zip {
                Some(held) => held.merge(&zip),
                none => *none = Some(zip),
            }
        }
        if kept.is_empty() {
            self.carried = None;
        }
    }

    /// Take off the values noted since `mark`: those a command was handed
    /// for itself.
    pub(crate) fn leave_variables(&mut self, mark: &VariablesMark) {
        self.truncate_argument_variables(mark.variables);
        self.node_options.truncate(mark.node_options);
        self.python_path.truncate(mark.python_path);
        self.zip_env = mark.zip.clone();
    }

    /// Note again what a script that ran in this shell set, once the
    /// wrappers of the command that ran it have taken their own values off.
    pub(crate) fn restore_carried(&mut self) {
        let Some(carried) = self.carried.take() else {
            return;
        };
        for (name, value, sure) in carried.variables {
            self.note_argument_variable_as(name, value, sure);
        }
        let (main, other) = carried.overflow;
        if main || other {
            self.argument_variables.mark_ruby_overflow(
                if main { OVERFLOW_MAIN } else { 0 } | if other { OVERFLOW_OTHER } else { 0 },
            );
        }
        self.node_options.extend(carried.node_options);
        self.python_path.extend(carried.python_path);
        if let Some(zip) = &carried.zip {
            self.zip_env.merge(zip);
        }
    }

    /// Note `NAME+=appended`, written as `source`, for the variable `name`
    /// of [`read_as_arguments`]: the text joins the end of each value the
    /// line gave the variable (so what the two make is read, not the text
    /// alone), and the value the line did not give is not known: an append
    /// to the one path a variable holds is only known when it runs. A `list`
    /// (fish's `set -a`) adds a word: the two are joined by a space.
    ///
    /// When the line does not surely give the variable a value before it (the
    /// ones it gave are in a branch, a subshell, a function body, after `||`,
    /// or are a command's own), the variable may hold none of them when the
    /// append runs: the text alone is one more value, and what a command line
    /// holds before it is a command line the guard cannot read.
    ///
    /// `sure` is whether the line surely gives the values it makes (see
    /// [`Self::note_argument_variable_as`]).
    pub(crate) fn note_append(
        &mut self,
        name: &str,
        appended: Arg,
        source: &str,
        list: bool,
        sure: bool,
    ) {
        if names_one_path(name) {
            self.note_argument_variable_as(
                name.to_string(),
                Arg::Unknown(source.to_string()),
                sure,
            );
            return;
        }
        let mut held: Vec<&Arg> = Vec::new();
        let mut more = false;
        let mut given = false;
        let mut credit = self.scan_credit;
        // Back to the newest value the line surely gave the variable: the
        // ones before it are not what the variable holds. Only its own
        // values count against the most joined; the credit is what is spent
        // looking through the other variables' (see [`SCANNED_PER_VALUE`]).
        for (noted, value, sure) in self.argument_variables.newest_sure_first() {
            // The newest values may be the same few over and over (a joined
            // value past the bytes is the same one each time), so the ninth
            // distinct value may be as far back as the line is long: past
            // the values read, there are more.
            if credit == 0 {
                more = true;
                break;
            }
            credit -= 1;
            if noted == name {
                given |= sure;
                if !held.contains(&value) {
                    if held.len() == MOST_JOINED {
                        more = true;
                        break;
                    }
                    held.push(value);
                }
                if sure {
                    break;
                }
            }
        }
        self.scan_credit = credit;
        let mut values: Vec<Arg> = Vec::new();
        // What the variable holds when none of the values the line gave it
        // is the one it has: the append is to what the environment gave it,
        // which the guard cannot read for a command line.
        if !given && holds_command_line(name) {
            values.push(Arg::Unknown(source.to_string()));
        }
        values.extend(held.into_iter().map(|before| {
            match (before.known(), appended.known()) {
                // A fish list is joined by a space when it is exported.
                (Some(before), Some(after))
                    if before.len() + after.len() + usize::from(list) <= MOST_OTHER_BYTES =>
                {
                    let space = if list { " " } else { "" };
                    Arg::Known(format!("{before}{space}{after}"))
                }
                // A value joined past the bytes a line may hold in one is
                // only known when it runs, as the values the line gave: each
                // append of a line of them joins the ones before it, so the
                // work would grow with the square of the line.
                _ => Arg::Unknown(source.to_string()),
            }
        }));
        if more {
            values.push(Arg::Unknown(source.to_string()));
        }
        if !given {
            values.push(appended);
        }
        // What an append that surely runs makes replaces the values before
        // it, so the first of them is the one the line surely gives and the
        // others are one more the variable may hold: the next append looks
        // back to the first and no further.
        for (at, value) in values.into_iter().enumerate() {
            self.note_argument_variable_as(name.to_string(), value, sure && at == 0);
        }
    }

    /// Keep the first `len` of [`Split::argument_variables`]: those noted
    /// after are the program's that was added.
    pub(crate) fn truncate_argument_variables(&mut self, len: usize) {
        self.argument_variables.truncate(len);
    }

    /// Add a unit, run where the line has moved to; a `cd` moves the line.
    pub(crate) fn push(&mut self, mut unit: Unit) {
        if unit.place.0.is_none() && self.placing.is_some() {
            unit.place = self.placed_here();
        }
        self.fold_shell = Some(unit.shell);
        unit.dir.clone_from(&self.dir);
        unit.elsewhere.clone_from(&self.elsewhere);
        unit.stayed.clone_from(&self.stayed);
        unit.adrift = self.adrift;
        unit.argument_variables = self.argument_variables.clone();
        self.last_stayed.clear();
        unit.hidden = self.hidden();
        unit.repeated = self.repeats > 0;
        self.note_call(&unit);
        self.renaming |= unit
            .key()
            .is_some_and(|key| matches!(key.as_str(), "alias" | "enable" | "disable"));
        if let Some(change) = unit
            .key()
            .filter(|_| unit.shell == Shell::Posix)
            .and_then(|key| dotglob::change(&key, &unit.args))
        {
            for (flag, on) in [(Flag::Bash, change.bash), (Flag::Zsh, change.zsh)] {
                // Behind `env` or `nohup` a builtin runs in a process of its
                // own, and behind zsh's `noglob` bash runs nothing.
                let certain = dotglob::in_shell(&unit.wrappers, flag) && unit.stage.is_none();
                match on {
                    Some(true) => self.set_flag(flag, true),
                    Some(false) => self.show(flag, certain),
                    None => {}
                }
            }
        }
        if let Some(on) = unit
            .key()
            .filter(|_| unit.shell == Shell::Posix)
            .and_then(|key| extended::change(EXTENDED_GLOB, &key, &unit.args))
        {
            if on {
                self.extend_glob();
            } else if dotglob::in_shell(&unit.wrappers, Flag::Zsh)
                && unit.stage.is_none()
                && self.branches == 0
            {
                self.dotglob.extended = false;
            }
        }
        if self.bodies > 0 {
            self.in_body.push(self.units.len());
        }
        if unit.shell == Shell::Posix && makes_physical(&unit) {
            self.pwd.physical = true;
        }
        if unit.shell == Shell::PowerShell && unit.key().as_deref() == Some("new-psdrive") {
            self.psdrive = true;
            self.drives.push(crate::powershell::made_drive(&unit.args));
        }
        if unit.shell == Shell::Posix
            && unit
                .key()
                .and_then(|key| extended::change(AUTO_CD, &key, &unit.args))
                == Some(true)
        {
            self.turn_autocd_on();
        }
        // A reading with the words a brace list makes moves nothing: `ls {,}`
        // is `ls` with no words, which is not an autocd of `ls`.
        let autocd = self.autocd_on() && self.runs_as_cd(&unit);
        unit.autocd = autocd && !self.spelled_reading;
        // Where it would be one and the line as written is not, the line is
        // somewhere only known when it runs.
        if autocd && self.spelled_reading {
            self.move_unknown("the folder an autocd moves it to");
        }
        let mut moved = moves_to(&unit);
        // Whether this `cd` may not have run, so the line may still be where
        // it was.
        let mut unsure = false;
        if moved.is_some() {
            // A `cd` in a loop or a function body starts from where the
            // last pass left the line; one after a `cd` that may not have
            // moved it starts from a place that is not certain either.
            if self.repeats > 0 || self.maybe_moved {
                self.unsure_starts.insert(self.units.len());
            }
            // Whether this one moved the line is not certain when it may not
            // have run, or runs in a process of its own: a pipeline stage,
            // or behind a wrapper (`env cd`, `nohup cd`, `coproc { cd; }`,
            // `start cd`) that runs it as a program or in another shell.
            if self.branches > 0
                || self.repeats > 0
                || unit.stage.is_some()
                || !unit.wrappers.is_empty()
            {
                self.maybe_moved = true;
                // An `if true` body surely runs, so its `cd` does not leave
                // the line where it was; nor does a stage of a PowerShell
                // pipeline (each of its commands is one), which runs in the
                // line's own session.
                // The right side of `&&` or `||` is left to the list it is
                // in (see [`Self::link_end`]).
                unsure = self.branches > self.taken + self.links
                    || self.repeats > 0
                    || (unit.stage.is_some() && unit.shell != Shell::PowerShell)
                    || !unit.wrappers.is_empty();
            }
        }
        // The move a reading with a value makes leaves the line where the
        // command as written left it too, which is not a `cd` that failed.
        if moved.is_some() {
            let forced = self.valued_reading && !unsure;
            let alone = self.elsewhere.is_empty() && !self.adrift;
            self.valued_other = forced && (alone || self.valued_other);
            unsure |= forced;
        }
        if unit.shell == Shell::Cmd {
            // A program only known when it runs may be a drive switch.
            if unit.program.is_unknown() {
                self.change_drive(None);
            }
            moved = moved.and_then(|target| self.cmd_target(&unit, target));
        }
        self.cdable |= unit.shell == Shell::Posix && cdable(&unit);
        self.defaults |= unit.shell == Shell::PowerShell && names_defaults(&unit);
        if unit.shell == Shell::Posix && (self.cdable || self.reassigned("CDPATH")) {
            moved = moved.map(|target| by_cdpath(&unit, target));
        }
        // A `Pop-Location` the line is certain to run, of a folder the line
        // saved, goes back to it.
        let back = if unit.shell == Shell::PowerShell {
            self.location_step(&unit, moved.is_some())
        } else {
            None
        };
        if moved.is_some() && self.dir_code {
            self.code_starts.insert(self.units.len());
        }
        if let (Some(_), Some(saved)) = (&moved, back) {
            self.moves += 1;
            self.moved += 1;
            self.note_moved();
            self.relative_moves += 1;
            self.dir = saved.dir;
            self.dir_code = saved.dir_code;
            self.pwd.unplain |= self.dir_code;
            self.set_elsewhere(saved.elsewhere);
            self.set_stayed(saved.stayed);
        } else if let Some(target) = moved {
            self.move_line(&target, unit.shell, unsure);
        }
        unit.spelled = self.spelled_reading;
        if self.valued_other {
            self.valued_others.insert(self.units.len());
        }
        self.sets_environment |= sets_environment(&unit)
            || (self.dialect.is_some() && unit.key().is_some_and(|key| key == "setenv"));
        unit.bare_exec = unit.shell == Shell::Posix
            && unit.key().is_some_and(|key| key == "exec")
            && crate::launch::after_getopt(&unit.args, "a", &[]).is_none();
        self.units.push(unit);
    }

    /// Move the line by a `cd` to `target`, read as a `shell` path; `unsure`
    /// says the `cd` may not have run, so the line may still be where it was.
    fn move_line(&mut self, target: &Arg, shell: Shell, unsure: bool) {
        self.moves += 1;
        self.moved += 1;
        self.note_moved();
        self.relative_moves += usize::from(!whole_path(target, shell));
        if shell == Shell::Posix && target.known().is_some_and(names_after_dots) {
            self.pwd.climbed = true;
        }
        let dir = self.moved_to(self.dir.as_deref(), target, shell);
        // Every other folder the line may be in moves too; a `cd` that
        // may not have run also leaves the line where it was.
        let mut elsewhere: Vec<Dir> = self
            .elsewhere
            .iter()
            .map(|from| Some(Rc::new(self.moved_to(from.as_deref(), target, shell))))
            .collect();
        if unsure {
            elsewhere.push(self.dir.clone());
            elsewhere.extend(self.elsewhere.iter().cloned());
        }
        // The folders a plain `cd` that failed left the line in move
        // on too; a `cd` that may not have run keeps them as they were,
        // and a plain one that may have failed keeps every folder the
        // line may be in now (see [`Self::stayed`]).
        let mut stayed: Vec<Dir> = self
            .stayed
            .iter()
            .map(|from| Some(Rc::new(self.moved_to(from.as_deref(), target, shell))))
            .collect();
        let mut added = Vec::new();
        if unsure {
            stayed.extend(self.stayed.iter().cloned());
        } else if !steps_up(target, shell) {
            added = std::iter::once(self.dir.clone())
                .chain(self.elsewhere.iter().cloned())
                .chain(self.stayed.iter().cloned())
                .filter(|folder| !stayed.contains(folder))
                .collect();
            stayed.extend(added.iter().cloned());
        }
        // The folder holds code when the target does (it replaced the
        // folder, or was put after it), or when the folder did and the
        // target was put after it: a join is longer than its target.
        // Only the target is read, never the whole folder again.
        let target_text = target.known();
        self.dir_code = match &dir {
            Arg::Known(text) => {
                target_text.is_none_or(holds_code)
                    || (self.dir_code && target_text != Some(text.as_str()))
            }
            _ => true,
        };
        self.pwd.unplain |= self.dir_code;
        self.dir = Some(Rc::new(dir));
        self.set_elsewhere(elsewhere);
        self.set_stayed(stayed);
        added.retain(|folder| self.stayed.contains(folder));
        self.last_stayed = added;
    }

    /// Keep PowerShell's location stacks (see [`Locations`]) for `unit`,
    /// which is about to be added: `Push-Location` saves where the line is,
    /// `Set-Location -StackName` picks the stack, and `Pop-Location` takes
    /// the last folder saved, which is returned when the line goes back to
    /// it. A step the line may or may not take, or take again, leaves every
    /// stack unknown, and so does a block or a script the guard does not read
    /// that may move the line (`moves`: `& $b`, `iex $s`), which may save or
    /// take a folder too.
    fn location_step(&mut self, unit: &Unit, moves: bool) -> Option<Saved> {
        if unit.relocates || (moves && unit.key().as_deref() == Some("invoke-expression")) {
            self.location_steps += 1;
            self.locations.lost = true;
            return None;
        }
        let key = unit.key()?;
        // An alias of a location cmdlet's name (`Set-Alias popd Get-Date`),
        // or of a name only known when it runs, may stand in for it.
        if renames_location(unit, &key) {
            self.lose_locations();
            return None;
        }
        if !matches!(
            key.as_str(),
            "push-location" | "pop-location" | "set-location"
        ) {
            return None;
        }
        let params = crate::powershell::Params::cmdlet(&unit.args, &crate::powershell::LOCATION);
        let named = params.has(&["stackname"]);
        // In a later stage of a pipeline it runs once for each item, which
        // may give it its folder and its stack (`$s | Pop-Location`).
        let piped = unit.stage.is_some_and(|stage| stage.index > 0);
        if key == "set-location" && !named && !piped {
            return None;
        }
        self.location_steps += 1;
        let certain = self.branches == self.taken
            && self.repeats == 0
            && self.bodies == 0
            && unit.wrappers.is_empty()
            && !piped
            && crate::powershell::location_binds(&unit.args, &key);
        if !certain {
            self.locations.lost = true;
            if key == "set-location" {
                self.locations.default = Stack::Unknown;
            }
            return None;
        }
        // The stack it names, in lower case; `None` when that is only known
        // when it runs (`-StackName $s`, or no value at all).
        let name = if named {
            match params.values(&["stackname"]).first() {
                Some(Arg::Known(name)) => Some(name.to_ascii_lowercase()),
                _ => None,
            }
        } else {
            match &self.locations.default {
                Stack::Session => Some("default".to_string()),
                Stack::Named(name) => Some(name.clone()),
                Stack::Unknown => None,
            }
        };
        match key.as_str() {
            "set-location" => {
                self.locations.default = name.map_or(Stack::Unknown, Stack::Named);
                None
            }
            "push-location" => {
                let Some(name) = name else {
                    self.locations.lost = true;
                    return None;
                };
                let saved = Saved {
                    dir: self.dir.clone(),
                    dir_code: self.dir_code,
                    elsewhere: self.elsewhere.clone(),
                    stayed: self.stayed.clone(),
                };
                match self.locations.stacks.iter_mut().find(|(n, _)| *n == name) {
                    Some((_, stack)) => stack.push(saved),
                    None => self.locations.stacks.push((name, vec![saved])),
                }
                None
            }
            _ => {
                let Some(name) = name else {
                    self.locations.lost = true;
                    return None;
                };
                if self.locations.lost {
                    return None;
                }
                let stack = self
                    .locations
                    .stacks
                    .iter_mut()
                    .find(|(n, _)| *n == name)
                    .map(|(_, stack)| stack);
                // A stack the line did not fill holds what the session saved
                // before it: from here on no stack can be read.
                let saved = stack.and_then(Vec::pop);
                if saved.is_none() {
                    self.locations.lost = true;
                }
                saved
            }
        }
    }

    /// Note that a step the line may or may not take came before, as a
    /// function or an alias that stands in for a location cmdlet does: no
    /// location stack can be read after it.
    pub(crate) fn lose_locations(&mut self) {
        self.location_steps += 1;
        self.locations.lost = true;
    }

    /// Start a runspace of its own (a thread job's, a `-Parallel` block's),
    /// whose location stacks are empty, and give back the line's, to put
    /// back with [`Self::restore_locations`] once it is read.
    pub(crate) fn take_locations(&mut self) -> Locations {
        std::mem::take(&mut self.locations)
    }

    /// Put back the line's location stacks, from [`Self::take_locations`].
    pub(crate) fn restore_locations(&mut self, locations: Locations) {
        self.locations = locations;
    }

    /// Where a `cd` to `target` takes the line from `from`.
    fn moved_to(&self, from: Option<&Arg>, target: &Arg, shell: Shell) -> Arg {
        match crate::path::within(from, target, shell) {
            // Once the line makes a drive, a drive letter may name it: the
            // place is only known when it runs.
            Arg::Known(text) if self.psdrive && crate::path::drive_of(&text).is_some() => {
                Arg::Unknown(text)
            }
            // A folder spelt longer, or deeper, than any a system opens:
            // every path read from it would cost its length. A `cd` folds
            // the `..` it applies, so such a spelling is folded (going down
            // and back up is no longer than staying), unless a `cd` may
            // have followed a link physically; still too long, the folder is
            // not followed.
            Arg::Known(text) if too_long(&text) => {
                let folded = (shell != Shell::Posix || !(self.pwd.physical || self.pwd.climbed))
                    .then(|| fold_dots(&text, shell))
                    .flatten()
                    .filter(|folded| !too_long(folded));
                match folded {
                    Some(folded) => Arg::Known(folded),
                    None => Arg::Unknown(target.text().to_string()),
                }
            }
            dir => dir,
        }
    }

    /// Say the line may also be in each of `folders` (see
    /// [`Self::elsewhere`]), once each and not where the walk has it; more
    /// than [`MAX_ELSEWHERE`] is one folder only known when it runs.
    fn set_elsewhere(&mut self, folders: Vec<Dir>) {
        let mut kept = self.distinct(folders);
        if kept.len() > MAX_ELSEWHERE {
            kept = vec![Some(Rc::new(Arg::Unknown(
                "where a cd that may not have run left the line".to_string(),
            )))];
        }
        self.elsewhere = kept;
    }

    /// Each of `folders` once, and not where the walk has the line: two
    /// spellings of a folder whose `..` fold to the same one are one folder,
    /// as a `cd` folds them (`a/..` is where `a` is), unless a `cd` may have
    /// followed a link physically (see [`Self::moved_to`]).
    fn distinct(&self, folders: Vec<Dir>) -> Vec<Dir> {
        let folds = self.folds();
        let here = folder_key(self.dir.as_deref(), folds);
        let keys: Vec<_> = folders
            .iter()
            .map(|folder| folder_key(folder.as_deref(), folds))
            .collect();
        let mut keep = vec![false; keys.len()];
        for (at, folded) in keys.iter().enumerate() {
            let seen = keys
                .iter()
                .zip(&keep)
                .take(at)
                .any(|(earlier, kept)| *kept && earlier == folded);
            keep[at] = *folded != here && !seen;
        }
        folders
            .into_iter()
            .zip(keep)
            .filter_map(|(folder, kept)| kept.then_some(folder))
            .collect()
    }

    /// The shell whose spelling of a folder [`folder_key`] folds, `None`
    /// when a `cd` may have followed a link physically (see
    /// [`Self::moved_to`]).
    fn folds(&self) -> Option<Shell> {
        self.fold_shell
            .filter(|shell| *shell != Shell::Posix || !(self.pwd.physical || self.pwd.climbed))
    }

    /// Say a plain `cd` that failed may have left the line in each of
    /// `folders` (see [`Self::stayed`]), once each and not where the walk has
    /// it; past [`MAX_ELSEWHERE`], the files written so far are judged by
    /// their name instead (see [`Self::written_by_name`]), and the line is
    /// [`Self::adrift`]. Once it is, it may be anywhere already: no folder is
    /// kept, and the files written since are judged by their name too.
    fn set_stayed(&mut self, folders: Vec<Dir>) {
        let mut kept = self.distinct(folders);
        if self.adrift || kept.len() > MAX_ELSEWHERE {
            self.written_by_name();
            self.adrift = true;
            kept.clear();
        }
        self.stayed = kept;
    }

    /// Past the most folders a plain `cd` that failed may have left the line
    /// in, the line may be in any of them: each file written so far counts
    /// as written in every folder by its name (see [`Self::unsure_writes`]),
    /// so a later run of a script of that name, from any folder, may be it,
    /// and a run of another name stays what it was.
    fn written_by_name(&mut self) {
        // A write placed from one of the other folders the line may be in
        // is not one of the files written (see [`Write::also`]).
        let redirects = self.writes.get(self.named_writes..).unwrap_or_default();
        let mut named: Vec<Write> = redirects
            .iter()
            .filter(|write| !write.also)
            .cloned()
            .collect();
        for unit in self.units.get(self.named_units..).unwrap_or_default() {
            named.extend(
                crate::detect::written_by(unit)
                    .into_iter()
                    .map(|target| Write {
                        shell: unit.shell,
                        target,
                        dir: unit.dir.clone(),
                        hidden: unit.hidden,
                        place: unit.place.clone(),
                        spot: None,
                        also: false,
                        valued: false,
                    }),
            );
        }
        self.named_writes = self.writes.len();
        self.named_units = self.units.len();
        self.unsure_writes.extend(named);
    }

    /// Where the cmd unit `unit`, which moves to `target`, takes the line,
    /// and `None` when it leaves the line where it was. `cd` and `chdir`
    /// without `/d` set the working directory of the drive they name and do
    /// not change the drive the line is on, so a path on another drive does
    /// not move the line; `/d`, `pushd` and a drive switch (`D:`) change the
    /// drive. A move to another drive may not have run (a branch, a failed
    /// `cd /d`), so the drive the line is then on is only a guess; when it is
    /// not known, or only guessed, and the path names another drive, the
    /// path may or may not have moved the line, so the place is not known
    /// either.
    fn cmd_target(&mut self, unit: &Unit, target: Arg) -> Option<Arg> {
        if let Some(letter) = cmd_drive_switch(unit) {
            self.change_drive(Some(letter.to_ascii_uppercase()));
            return Some(target);
        }
        let key = unit.key().unwrap_or_default();
        match key.as_str() {
            "popd" => {
                self.change_drive(None);
                return Some(target);
            }
            "cd" | "chdir" | "pushd" => {}
            // `cd..`, `cd\`: no drive in the name.
            _ => return Some(target),
        }
        let Some(text) = target.known() else {
            // A path only known when it runs may carry `/d`.
            self.change_drive(None);
            return Some(target);
        };
        // `/dD:\x` written together is read by cmd as `/d` and a path.
        let glued = unit.args.iter().filter_map(Arg::known).any(|arg| {
            arg.get(..2)
                .is_some_and(|start| start.eq_ignore_ascii_case("/d"))
                && arg.len() > 2
                && !is_switch(arg)
        });
        if glued {
            self.change_drive(None);
            return Some(Arg::Unknown(text.to_string()));
        }
        let switch = unit
            .args
            .first()
            .and_then(Arg::known)
            .is_some_and(|arg| arg.eq_ignore_ascii_case("/d"));
        // The drive a path names: its own letter, or home's for `~`.
        let named = if let Some(letter) = crate::path::drive_of(text) {
            Some(Some(letter))
        } else if text
            .strip_prefix('~')
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(['\\', '/']))
        {
            Some(self.home_drive)
        } else {
            None
        };
        if switch || key == "pushd" {
            // A network path is mapped to a drive letter the line does not
            // name.
            if text.starts_with(r"\\") || text.starts_with("//") {
                self.change_drive(None);
            } else if let Some(there) = named {
                self.change_drive(there);
            }
            return Some(target);
        }
        match named {
            // Only the drive's own working directory is shown: nothing moves.
            Some(Some(_)) if text.len() == 2 => None,
            None => Some(target),
            Some(there) if there.is_some() && there == self.drive => Some(target),
            Some(_) if self.drive.is_some() && !self.drive_guess => None,
            Some(_) => Some(Arg::Unknown(text.to_string())),
        }
    }

    /// The line is now on `to` (`None`: not known). It is surely there only
    /// when it surely was, and the move did not change the drive.
    fn change_drive(&mut self, to: Option<char>) {
        self.drive_guess = !(to.is_some() && to == self.drive && !self.drive_guess);
        self.drive = to;
    }

    /// Note that `inside`, a run of units, ran for the command whose own units
    /// are `command`.
    pub(crate) fn nest(&mut self, command: Range<usize>, inside: Range<usize>) {
        if !inside.is_empty() && !command.is_empty() {
            self.nested.push(Nested { command, inside });
        }
    }

    /// Note that the file `target` is redirected onto `units`.
    pub(crate) fn redirect(&mut self, units: Range<usize>, target: Arg, input: bool) {
        self.redirect_at(units, target, input, None);
    }

    /// [`Self::redirect`], of a file the walk kept as `spot`.
    pub(crate) fn redirect_at(
        &mut self,
        units: Range<usize>,
        target: Arg,
        input: bool,
        spot: Option<usize>,
    ) {
        self.redirect_on(units, target, input, spot, Written::default());
    }

    /// [`Self::redirect_at`], of a redirect written as `written` says (on the
    /// descriptor `3` in `3< file`).
    pub(crate) fn redirect_on(
        &mut self,
        units: Range<usize>,
        target: Arg,
        input: bool,
        spot: Option<usize>,
        written: Written,
    ) {
        self.hold_redirect(units.clone());
        if let Some(number) = written.descriptor {
            self.note_opening(Opening {
                units: written.placed.unwrap_or_else(|| units.clone()),
                number,
                width: written.width,
                redirect: Some(self.redirects.len()),
                from: written.from,
            });
        }
        self.redirects.push(Redirect {
            units,
            target,
            input,
            text: false,
            spot,
        });
    }

    /// Note that the text `target` (a here-string, a here-document) is fed
    /// to `units`.
    pub(crate) fn feed(&mut self, units: Range<usize>, target: Arg) {
        self.hold_redirect(units.clone());
        self.redirects.push(Redirect {
            units,
            target,
            input: true,
            text: true,
            spot: None,
        });
    }

    /// Note that a here-string or a here-document is fed to `units` on the
    /// descriptor `written` says, if it names one; so is a copy or a close
    /// (`3<&4`, `3<&-`), which leaves the descriptor on what the line does
    /// not show.
    pub(crate) fn opens_text(&mut self, units: Range<usize>, written: Written) {
        if let Some(number) = written.descriptor {
            self.note_opening(Opening {
                units: written.placed.unwrap_or(units),
                number,
                width: written.width,
                redirect: None,
                from: Vec::new(),
            });
        }
    }

    /// Add `opening`, and note the descriptor when it is the redirect of an
    /// `exec` with no command (`exec 3< x`): that opens it in the shell
    /// itself, for every command after it, whatever a group's redirect
    /// opened (see [`Self::reopened`]).
    fn note_opening(&mut self, opening: Opening) {
        let bare_exec = opening.units.len() == 1
            && self
                .units
                .get(opening.units.start)
                .is_some_and(|unit| unit.bare_exec);
        if bare_exec {
            self.reopened.insert(opening.number);
        }
        self.openings.push(opening);
    }

    /// The folders a redirect read now opens its file from, as
    /// [`Opening::from`] holds them.
    pub(crate) fn opening_dirs(&self) -> Vec<Dir> {
        self.redirect_dirs()
            .into_iter()
            .map(|(dir, _)| dir)
            .collect()
    }

    /// Note that the text `text`, a here-string or a here-document, is fed to
    /// `units`, as written.
    pub(crate) fn text_fed(&mut self, units: Range<usize>, text: Arg) {
        let index = self.texts.len();
        for unit in units {
            self.fed.entry(unit).or_default().push(index);
        }
        self.texts.push(text);
    }

    /// The text fed to the unit at `at` by a here-string or a here-document.
    pub(crate) fn fed_to(&self, at: usize) -> impl Iterator<Item = &Arg> {
        self.fed
            .get(&at)
            .into_iter()
            .flatten()
            .filter_map(|&index| self.texts.get(index))
    }

    /// Note that the variable `name` is set from what runs in `inside` and
    /// from the variables `value` names.
    pub(crate) fn assign(&mut self, name: &str, inside: Range<usize>, value: &str) {
        self.assign_uses(name, inside, referenced(value));
    }

    /// Note that the variable `name` is set from what runs in `inside` and
    /// from the variables `uses`, as [`Self::assign`] does, the names already
    /// read from the value (as PowerShell reads them, say).
    pub(crate) fn assign_uses(&mut self, name: &str, inside: Range<usize>, uses: Vec<String>) {
        if !inside.is_empty() || !uses.is_empty() {
            self.assigned.push(Assigned {
                name: name.to_string(),
                inside,
                uses,
            });
        }
    }

    /// The folders the functions called in `units` that move the line were
    /// defined in: a call opens its redirects before the body runs, from
    /// where the line is then, which the walk takes to be one of these. The
    /// walk applies the body's `cd` once, where the function is defined, so
    /// that is the folder the call starts in only when nothing has moved the
    /// line since (`moved_at` is how many `cd`s had been read when the
    /// redirected statement began), the function has not been called before,
    /// and the line was surely there when it was defined. When it is not
    /// certain, the call starts in a folder only known when it runs.
    fn function_starts(&mut self, units: Range<usize>, moved_at: usize) -> Vec<Dir> {
        if self.moving == 0 {
            return Vec::new();
        }
        // As for [`Self::starts_in`], a range is read once however many
        // redirects ask for it.
        let key = (units.start, units.end);
        if let Some(starts) = self.called.get(&key) {
            return starts.clone();
        }
        let mut starts = Vec::new();
        let mut unsure = Vec::new();
        let mut over = false;
        'units: for unit in self.units.get(units.clone()).into_iter().flatten() {
            for index in self.names.calling(unit) {
                let Some(function) = self.reaching.get(index).filter(|function| function.moves)
                else {
                    continue;
                };
                if !starts.contains(&function.dir) {
                    if starts.len() >= MAX_CALL_STARTS {
                        over = true;
                        break 'units;
                    }
                    starts.push(function.dir.clone());
                }
                let before = self
                    .names
                    .first_call(&function.name)
                    .is_some_and(|first| first < units.start);
                if function.unsure || before || function.moved != moved_at || self.repeats > 0 {
                    // The line may have been where it began when the
                    // definition was read.
                    if function.unsure && !starts.contains(&None) {
                        starts.push(None);
                    }
                    unsure.push(function.name.clone());
                }
            }
        }
        if over {
            self.problem(
                Rule::Unknown,
                "redirects calls to more functions that move the line, each from another folder, than it reads",
                None,
            );
        }
        self.problems_once(
            unsure,
            "redirects a call to a function that moves the line from a folder only known when it runs",
        );
        self.called.insert(key, starts.clone());
        starts
    }

    /// Where the redirects on a group, a loop or a branch whose body is
    /// `units` open their files from, before any of it runs: `start` (see
    /// [`Self::opens_here`]) when the body moves the line, `stays` when it
    /// does not (where the line is when the redirect is read, or, for the
    /// last command of a list, [`Self::opens_now`] before it), and the
    /// folder a function it calls was defined in when that moves the line.
    /// `moved_before` is how many `cd`s had been read when the statement
    /// began, and `moves_before` how many this shell had run: the body moves
    /// the line only if it ran one that a subshell did not give back.
    /// `by_folder` is as for [`Self::starts_in`]. When the body holds a `cd`
    /// that may not have run, the redirect still opens from where it started;
    /// a later run of a file it wrote is also judged from where the line
    /// began (see [`Self::elsewhere`]).
    pub(crate) fn opens_before(
        &mut self,
        start: OpensFrom,
        stays: OpensFrom,
        units: Range<usize>,
        moved_before: usize,
        moves_before: usize,
        by_folder: bool,
    ) -> OpensFrom {
        let moved = self.moves != moves_before;
        let mut dirs = if by_folder {
            self.function_starts(units, moved_before)
        } else {
            Vec::new()
        };
        if dirs.is_empty() {
            return if moved { start } else { stays };
        }
        if moved {
            match start {
                OpensFrom::Start(start) | OpensFrom::Both(start) => {
                    let Start { dir, others, .. } = *start;
                    dirs.push(dir);
                    dirs.extend(others);
                }
                OpensFrom::Among(more) => dirs.extend(more),
                OpensFrom::Line => {}
            }
        }
        OpensFrom::Among(dirs)
    }

    /// Where the redirects on `units` open their files from: the folder the
    /// first of them that moves the line (`cd`, `pushd`, `Set-Location`)
    /// starts in, as the shell opens them before it runs; where the line is
    /// when none of them moves it. `by_folder` says the redirect names a file
    /// by the folder it is opened from; one that does not (`2>&1`,
    /// `> /dev/null`) is not placed from the folder of a call to a function
    /// that moves the line.
    pub(crate) fn starts_in(&mut self, units: Range<usize>, by_folder: bool) -> OpensFrom {
        let key = (units.start, units.end);
        let mover = self.mover(units);
        let Some((index, unit)) =
            mover.and_then(|index| self.units.get(index).map(|unit| (index, unit)))
        else {
            let starts = if by_folder {
                self.function_starts(key.0..key.1, self.moved)
            } else {
                Vec::new()
            };
            if !starts.is_empty() {
                return OpensFrom::Among(starts);
            }
            // Where the first of them started, with the other folders the
            // line may have been in then: the last command of a list after
            // `&&` runs only when a plain `cd` before it did not fail, which
            // the line, once the list has ended, no longer says.
            return self.units.get(key.0).filter(|_| key.0 < key.1).map_or(
                OpensFrom::Line,
                |unit| {
                    OpensFrom::start(unit.dir.clone(), unit.others(), !unit.elsewhere.is_empty())
                },
            );
        };
        if self.unsure_starts.contains(&index) {
            // While what the command expands is read from where it started
            // (see [`Self::enter_start`]), where it went is set aside.
            let went = self
                .aways
                .iter()
                .rev()
                .flatten()
                .find(|moved| moved.mover == index)
                .map_or(Went::Here, |moved| Went::To(moved.dir.clone()));
            OpensFrom::both(unit.dir.clone(), unit.others(), went)
        } else {
            OpensFrom::start(unit.dir.clone(), unit.others(), false)
        }
    }

    /// The first of `units` that moves the line (`cd`, `pushd`,
    /// `Set-Location`), by its place in [`Self::units`]. The units are only
    /// added to, so a range holds the same units each time it is asked for:
    /// each range is read once, however often it is asked for.
    fn mover(&mut self, units: Range<usize>) -> Option<usize> {
        let key = (units.start, units.end);
        if let Some(mover) = self.starts.get(&key) {
            return *mover;
        }
        let start = units.start;
        let mover = self
            .units
            .get(units)
            .into_iter()
            .flatten()
            .position(|unit| moves_to(unit).is_some())
            .map(|index| start + index);
        self.starts.insert(key, mover);
        mover
    }

    /// Read what comes next from where the line was before the first of
    /// `units` that moves it, until [`Self::leave_start`]: the shell
    /// expands a command's words, redirects, here-documents and here-strings
    /// before the command runs, so what a substitution in them runs (`cd sub
    /// <<< "$(cat ../x)"`) starts where the `cd` does, not where it goes.
    /// When the `cd` starts from a folder that is not certain (a loop or a
    /// function body runs again from where its last pass went, see
    /// [`Self::unsure_starts`]), the line may also be where it went. When
    /// none of `units` moves the line, or `plain` says what is read holds
    /// nothing that runs (`cd sub`), nothing changes. Kept in the split, not
    /// in the walk's frame, which recurses once for each level of the parse
    /// tree.
    pub(crate) fn enter_start(&mut self, units: &Range<usize>, plain: bool) {
        if plain {
            self.aways.push(None);
            return;
        }
        let moved = self.mover(units.clone()).and_then(|mover| {
            let unit = self.units.get(mover)?;
            let (dir, mut elsewhere, stayed, adrift) = (
                unit.dir.clone(),
                unit.elsewhere.clone(),
                unit.stayed.clone(),
                unit.adrift,
            );
            if self.unsure_starts.contains(&mover) {
                elsewhere.extend(self.places());
            }
            // `$PWD` is plain text only when it is so in both folders.
            let code = self.dir_code || self.code_starts.contains(&mover);
            let moved = Moved {
                mover,
                moves: self.moves,
                dir: std::mem::replace(&mut self.dir, dir),
                dir_code: std::mem::replace(&mut self.dir_code, code),
                elsewhere: std::mem::take(&mut self.elsewhere),
                stayed: std::mem::replace(&mut self.stayed, stayed),
                adrift: std::mem::replace(&mut self.adrift, adrift),
                last_stayed: std::mem::take(&mut self.last_stayed),
            };
            self.set_elsewhere(elsewhere);
            Some(moved)
        });
        self.aways.push(moved);
    }

    /// Whether what was read since the last [`Self::enter_start`] moved the
    /// line itself, when that one read from where a command started: a
    /// PowerShell `$()` argument runs in the session (`cd $(cd ..; 'x')`). A
    /// `cd` in a subshell or a POSIX substitution has not moved it.
    pub(crate) fn moved_since_start(&self) -> bool {
        self.aways
            .last()
            .and_then(Option::as_ref)
            .is_some_and(|moved| moved.moves != self.moves)
    }

    /// Put the line back where the command the last [`Self::enter_start`]
    /// read from moved it to. When what was read in between moved the line
    /// itself (see [`Self::moved_since_start`]), the command moves it on from
    /// there, and may not have moved it at all.
    pub(crate) fn leave_start(&mut self) {
        if let Some(mover) = self.step_out() {
            self.move_on(mover);
        }
    }

    /// Read what comes next from the folders `from` names, as a redirect
    /// read now opens its file from them (see [`Self::redirect_dirs`]),
    /// until [`Self::leave_from`]: the shell expands a here-string or a
    /// here-document on a group, a loop or a branch before the body runs,
    /// so what a substitution in it runs (`if true; then cd sub || exit; fi
    /// <<< "$(rm -rf ../x)"`) starts where the statement begins, not where
    /// the body left the line. `$PWD` there is plain text only when it is so
    /// wherever the line has been.
    pub(crate) fn enter_from(&mut self, from: &OpensFrom) {
        let (dir, elsewhere) = match from {
            OpensFrom::Line => {
                self.aways.push(None);
                return;
            }
            OpensFrom::Start(start) => (start.dir.clone(), start.others.clone()),
            OpensFrom::Both(start) => {
                let mut others = start.others.clone();
                others.push(match &start.went {
                    Went::Here => self.dir.clone(),
                    Went::To(dir) => dir.clone(),
                });
                (start.dir.clone(), others)
            }
            OpensFrom::Among(dirs) => {
                let mut others: Vec<Dir> = dirs.iter().skip(1).cloned().collect();
                others.push(self.dir.clone());
                (
                    dirs.first().cloned().unwrap_or_else(|| self.dir.clone()),
                    others,
                )
            }
        };
        let code = self.dir_code || self.pwd.unplain;
        let moved = Moved {
            mover: usize::MAX,
            moves: self.moves,
            dir: std::mem::replace(&mut self.dir, dir),
            dir_code: std::mem::replace(&mut self.dir_code, code),
            elsewhere: std::mem::take(&mut self.elsewhere),
            stayed: std::mem::take(&mut self.stayed),
            adrift: std::mem::replace(&mut self.adrift, false),
            last_stayed: std::mem::take(&mut self.last_stayed),
        };
        self.set_elsewhere(elsewhere);
        self.aways.push(Some(moved));
    }

    /// Put the line back where it was before the last [`Self::enter_from`].
    /// What was read in between is a POSIX substitution, which runs in a
    /// subshell of its own and moves no later command.
    pub(crate) fn leave_from(&mut self) {
        if let Some(moved) = self.aways.pop().flatten() {
            self.dir = moved.dir;
            self.dir_code = moved.dir_code;
            self.elsewhere = moved.elsewhere;
            self.stayed = moved.stayed;
            self.adrift = moved.adrift;
            self.last_stayed = moved.last_stayed;
        }
    }

    /// End the last [`Self::enter_start`] as [`Self::leave_start`] does,
    /// but when what was read in between moved the line itself, leave the
    /// line where that left it and give back the command that moves it on,
    /// for [`Self::move_on`] once the rest of what the command expands is
    /// read: a PowerShell command's later arguments run where an earlier
    /// `$()` left the session, before the command does.
    pub(crate) fn step_out(&mut self) -> Option<usize> {
        let moved_inside = self.moved_since_start();
        let moved = self.aways.pop().flatten()?;
        if moved_inside {
            return Some(moved.mover);
        }
        self.dir = moved.dir;
        self.dir_code = moved.dir_code;
        self.elsewhere = moved.elsewhere;
        self.stayed = moved.stayed;
        self.adrift = moved.adrift;
        self.last_stayed = moved.last_stayed;
        None
    }

    /// Where `mover`, a unit that moves the line, moves it to from where
    /// the line is now, as a path of its shell.
    fn moved_on_to(&self, mover: usize) -> Option<(Arg, Shell)> {
        let unit = self.units.get(mover)?;
        let target = moves_to(unit)?;
        // Where a `Pop-Location` goes back to was taken from its stack
        // where it was first read.
        let popped = unit.key().as_deref() == Some("pop-location");
        Some((
            if popped {
                Arg::Unknown(unit.program.text().to_string())
            } else {
                target
            },
            unit.shell,
        ))
    }

    /// Move the line on from where it is by `mover`, which
    /// [`Self::step_out`] gave back; it may fail and leave the line there.
    pub(crate) fn move_on(&mut self, mover: usize) {
        if let Some((target, shell)) = self.moved_on_to(mover) {
            self.move_line(&target, shell, true);
        }
    }

    /// Where a redirect read before [`Self::move_on`] opens its file from:
    /// where the line is, and where `mover` will move it on to from there.
    pub(crate) fn opens_moved_on(&self, mover: usize) -> OpensFrom {
        let Some((target, shell)) = self.moved_on_to(mover) else {
            return OpensFrom::Line;
        };
        let went = self.moved_to(self.dir.as_deref(), &target, shell);
        let mut others: Vec<Dir> = self
            .elsewhere
            .iter()
            .chain(&self.stayed)
            .map(|from| Some(Rc::new(self.moved_to(from.as_deref(), &target, shell))))
            .collect();
        others.extend(self.others());
        OpensFrom::both(Some(Rc::new(went)), others, Went::Here)
    }

    /// The other folders the line may be in now, besides where the walk has
    /// it, as [`Unit::others`] says them for a unit added now.
    fn others(&self) -> Vec<Dir> {
        others(
            self.dir.as_deref(),
            &self.elsewhere,
            &self.stayed,
            self.adrift,
        )
    }

    /// Every folder the line may be in now: where the walk has it, then the
    /// others (see [`Self::elsewhere`]).
    fn places(&self) -> Vec<Dir> {
        std::iter::once(self.dir.clone())
            .chain(self.elsewhere.iter().cloned())
            .collect()
    }

    /// Begin a list of commands joined by `&&` or `||`; [`Self::list_end`]
    /// ends it. When [`Self::list_head`] said it is the left side of the
    /// list being read, it is part of that one's chain.
    pub(crate) fn list_start(&mut self) -> List {
        let outer = if std::mem::take(&mut self.joins) {
            None
        } else {
            Some(std::mem::take(&mut self.chain))
        };
        List {
            moves: self.moves,
            places: self.places(),
            outer,
        }
    }

    /// Say whether the next list read, the left side of the one being read,
    /// is a list itself (`a && b && c` is `(a && b) && c`): it is then part
    /// of the same chain, whose commands it runs first.
    pub(crate) fn list_head(&mut self, head: bool) {
        self.joins = head;
    }

    /// End `list`: the line may now be in any folder the list may have
    /// stopped in (see [`Chain::stops`]), unless the list is the left side
    /// of another, which says so when it ends.
    pub(crate) fn list_end(&mut self, list: List) {
        if let Some(outer) = list.outer {
            self.add_stops();
            self.chain = outer;
        }
    }

    /// An `||` in `list`: its right side runs only when the left failed, so
    /// a `cd` on the left may not have moved the line, and the line may be
    /// where the list began or in any folder it may have stopped in. A plain
    /// `cd` just before it that failed is when it runs (see
    /// [`Self::stayed`]).
    pub(crate) fn list_or(&mut self, list: &List) {
        self.last_stayed.clear();
        self.chain.or = true;
        if self.moves != list.moves {
            self.maybe_moved = true;
            self.chain.stops.extend(list.places.iter().cloned());
        }
        self.add_stops();
    }

    /// The right side of the `||` about to be read ends the shell (`cd s ||
    /// exit`): the rest of the line runs only when the left side did not
    /// fail, so a plain `cd` that ends it ran (none of the folders it may
    /// have stayed in, see [`Self::stayed`]), and so did every right side of
    /// `&&` in it (none of the folders it may have stopped in, see
    /// [`Chain`]). Note where the line is then, before [`Self::list_or`] says
    /// the left side may have failed, which only the right side reads;
    /// [`Self::exited`] puts it back when that side ends.
    pub(crate) fn exits_after(&self) -> Exit {
        let mut stayed = self.stayed.clone();
        stayed.retain(|folder| !self.last_stayed.contains(folder));
        Exit {
            dir: self.dir.clone(),
            dir_code: self.dir_code,
            drive: self.drive,
            drive_guess: self.drive_guess,
            maybe_moved: self.maybe_moved,
            elsewhere: self.elsewhere.clone(),
            stayed,
        }
    }

    /// The right side of `||` that ended the shell has been read: put the
    /// line back where [`Self::exits_after`] noted it, for what comes after.
    /// The `cd`s read since still count as read (see [`Self::moves`]), which
    /// only makes a later action less certain of where it runs.
    pub(crate) fn exited(&mut self, exit: Exit) {
        self.dir = exit.dir;
        self.dir_code = exit.dir_code;
        self.drive = exit.drive;
        self.drive_guess = exit.drive_guess;
        self.maybe_moved = exit.maybe_moved;
        self.elsewhere = exit.elsewhere;
        self.stayed = exit.stayed;
        self.last_stayed.clear();
        self.chain.stops.clear();
        self.chain.stayed.clear();
    }

    /// A statement the walk reads begins, or one that negates what it runs
    /// (`! cd s`, `-not (Set-Location s)`) ends: the right side of an `&&`
    /// after it runs when that statement succeeded, which says nothing of a
    /// plain `cd` before it (`cd s; [ -d b ] && rm -rf ../x`), so it is
    /// judged from the folders that `cd` may have stayed in too (see
    /// [`Self::link_start`]).
    pub(crate) fn statement(&mut self) {
        self.last_stayed.clear();
    }

    /// Begin a right side of `&&` or `||` in a list; [`Self::link_end`] ends
    /// it. It may not run, so it is a branch. After `&&` it runs only when
    /// the left side did, so the folders a plain `cd` that ends the left side
    /// stayed in when it failed are left for after the list (see
    /// [`Chain::stayed`]).
    pub(crate) fn link_start(&mut self) -> Link {
        let held = std::mem::take(&mut self.last_stayed);
        let after_cd = !held.is_empty();
        if after_cd {
            self.stayed.retain(|folder| !held.contains(folder));
            self.chain.stayed.extend(held);
        }
        self.branches += 1;
        self.links += 1;
        Link {
            moves: self.moves,
            places: self.places(),
            after_cd,
        }
    }

    /// End `link`, a right side of `list`: when it moved the line, it may
    /// not have run, so the list may have stopped where the line was before
    /// it, or where the list began, if the left side did not move it. After
    /// a plain `cd` that may have failed it does not run only when that `cd`
    /// failed, which leaves the line where it stayed ([`Chain::stayed`]), so
    /// not where the `cd` went: `cd a && cd ..` ends where it began. A
    /// command later in the list runs only when this side did, so these are
    /// left for after the list (see [`Chain::stops`]): a chain of `n` `cd`s
    /// leaves the line in at most `n + 1` folders.
    pub(crate) fn link_end(&mut self, list: &List, link: Link) {
        self.branches -= 1;
        self.links -= 1;
        if self.moves != link.moves {
            self.maybe_moved = true;
            if !link.after_cd {
                self.chain.stops.extend(link.places);
            }
            self.chain.stops.extend(list.places.iter().cloned());
            if self.chain.or {
                self.add_stops();
            }
        }
    }

    /// Say the line may be in any folder the list being read may have
    /// stopped in (see [`Chain::stops`]).
    fn add_stops(&mut self) {
        let stops = std::mem::take(&mut self.chain.stops);
        if !stops.is_empty() {
            let mut folders = std::mem::take(&mut self.elsewhere);
            folders.extend(stops);
            self.set_elsewhere(folders);
        }
        let stayed = std::mem::take(&mut self.chain.stayed);
        if !stayed.is_empty() {
            let mut folders = std::mem::take(&mut self.stayed);
            folders.extend(stayed);
            self.set_stayed(folders);
        }
    }

    /// How many `cd`s this shell has run so far, for
    /// [`Self::opens_before`]: a subshell
    /// gives the count back, as it does the directory, so a `cd` in one has
    /// not moved the line.
    pub(crate) fn moves_so_far(&self) -> usize {
        self.moves
    }

    /// How many `cd`s the walk has read, in a subshell or not, for
    /// [`Self::opens_before`].
    pub(crate) fn moved_so_far(&self) -> usize {
        self.moved
    }

    /// Whether any of `units` moves the line (`cd`, `pushd`, `Set-Location`).
    pub(crate) fn moves_in(&self, units: Range<usize>) -> bool {
        self.units
            .get(units)
            .into_iter()
            .flatten()
            .any(|unit| moves_to(unit).is_some())
    }

    /// Make the redirects read from now on open their files from `from`, and
    /// give back what it was, to put back.
    pub(crate) fn open_from(&mut self, from: OpensFrom) -> OpensFrom {
        std::mem::replace(&mut self.opens_from, from)
    }

    /// The folders a redirect read now opens its file from: one, or two when
    /// it is not certain where the unit it is on starts, each with whether
    /// it is one of the other folders the line may be in then (see
    /// [`Unit::others`]), after those.
    fn redirect_dirs(&self) -> Vec<(Dir, bool)> {
        let (dirs, also) = match &self.opens_from {
            OpensFrom::Line => (vec![self.dir.clone()], self.others()),
            OpensFrom::Start(start) => (vec![start.dir.clone()], start.others.clone()),
            OpensFrom::Both(start) => (
                vec![
                    start.dir.clone(),
                    match &start.went {
                        Went::Here => self.dir.clone(),
                        Went::To(dir) => dir.clone(),
                    },
                ],
                start.others.clone(),
            ),
            OpensFrom::Among(dirs) => (
                dirs.iter()
                    .cloned()
                    .chain(std::iter::once(self.dir.clone()))
                    .collect(),
                Vec::new(),
            ),
        };
        let mut placed: Vec<(Dir, bool)> = dirs.into_iter().map(|dir| (dir, false)).collect();
        for dir in also {
            if !placed.iter().any(|(known, _)| *known == dir) {
                placed.push((dir, true));
            }
        }
        placed
    }

    /// Where the line is now, with the other folders it may be in (see
    /// [`Unit::others`]): where a redirect on the last command of a list
    /// opens when that command does not move the line. The list itself may
    /// have stopped elsewhere, or a plain `cd` before `&&` failed, but then
    /// its last command does not run.
    pub(crate) fn opens_now(&self) -> OpensFrom {
        OpensFrom::start(self.dir.clone(), self.others(), !self.elsewhere.is_empty())
    }

    /// Where a redirect on a group, a loop or a branch that begins now opens
    /// its file from: the folder the line is in now. When the body then runs
    /// again from where its last pass left the line, or an earlier `cd` may
    /// not have moved the line, either may be the one, and the redirect is
    /// also placed from where the line is when it is read.
    pub(crate) fn opens_here(&self) -> OpensFrom {
        if self.maybe_moved {
            // The `cd` that may not have run could have left the line where
            // it began.
            OpensFrom::Among(vec![self.dir.clone(), None])
        } else if self.repeats > 0 {
            OpensFrom::both(self.dir.clone(), self.others(), Went::Here)
        } else {
            OpensFrom::start(self.dir.clone(), self.others(), false)
        }
    }

    /// Note that the definition of the function `name` begins; `opens` says
    /// its redirect names a file by a folder (see [`Self::defined`]).
    pub(crate) fn defining(&self, name: &str, opens: bool) -> Defining {
        Defining {
            name: name.to_string(),
            // Only a definition the line surely runs, in its own shell,
            // takes the place of an earlier one of the same name: not the
            // right side of `&&` or `||`, a branch, a loop, a function body,
            // the background, a subshell, a substitution, a pipeline stage
            // or a script in a process of its own.
            replaces: self.branches == 0 && self.repeats == 0 && self.apart == 0,
            dir: self.dir.clone(),
            moves: self.moves,
            first: self.units.len(),
            unsure: self.maybe_moved || self.repeats > 0,
            opens,
            here: self.opens_here(),
        }
    }

    /// Note that `units` are the body of the function or alias `name`: a
    /// call may run any body of its name the line defines. Past
    /// [`MAX_BODIES`] for one name, the two first are kept as one range from
    /// the start of the first to the end of the second, which holds both
    /// and whatever the line runs between them.
    pub(crate) fn body(&mut self, name: &str, units: Range<usize>) {
        if units.is_empty() {
            return;
        }
        let bodies = self.called_bodies.entry(name.to_string()).or_default();
        if bodies.len() >= MAX_BODIES {
            let first = bodies.remove(0);
            if let Some(second) = bodies.first_mut() {
                *second = first.start.min(second.start)..first.end.max(second.end);
            }
        }
        bodies.push(units);
    }

    /// Note that `units` are the value of `alias name=…`: a call of `name`
    /// runs it, with the call's words after its last command.
    pub(crate) fn alias_body(&mut self, name: &str, units: Range<usize>) {
        self.body(name, units);
        self.aliases.insert(name.to_string());
    }

    /// Note that `command` are the units of the last command of a value of
    /// `alias name=…`, a definition that takes the place of every one
    /// before it when `replaces`. Its own unit is the last of the outermost
    /// among them (`sudo rm` is `rm`, `bash -c '…'` is `bash`).
    pub(crate) fn alias_command(&mut self, name: &str, command: Range<usize>, replaces: bool) {
        let at = self.units.get(command.clone()).and_then(|units| {
            let depth = units.iter().map(|unit| unit.depth).min()?;
            units
                .iter()
                .rposition(|unit| unit.depth == depth)
                .map(|at| command.start + at)
        });
        let commands = self
            .alias_commands
            .entry(name.to_string())
            .or_insert_with(|| Some(Vec::new()));
        if replaces {
            *commands = Some(Vec::new());
        }
        match (commands.as_mut(), at) {
            (Some(known), Some(_)) if known.len() >= MAX_BODIES => *commands = None,
            (Some(known), Some(at)) => known.push(at),
            _ => {}
        }
    }

    /// The units of the last commands of the values an `alias` gives
    /// `name`, or `None` when no `alias` on the line defines it.
    pub(crate) fn alias_commands(&self, name: &str) -> Option<AliasCommands<'_>> {
        self.alias_commands
            .get(name)
            .map(|commands| match commands {
                Some(known) => AliasCommands::Known(known),
                None => AliasCommands::Unread,
            })
    }

    /// Whether an `alias` on the line defines `name`.
    pub(crate) fn is_alias(&self, name: &str) -> bool {
        self.aliases.contains(name)
    }

    /// The units of the bodies a unit that runs the program `name` may run:
    /// the functions and aliases of that name the line defines.
    pub(crate) fn bodies_of(&self, name: &str) -> &[Range<usize>] {
        self.called_bodies.get(name).map_or(&[], Vec::as_slice)
    }

    /// Note that the definition which began at `defining` has been read. A
    /// call to a function whose body moves the line, or that calls one that
    /// does, or whose definition is redirected, starts in a folder the walk
    /// has to work out from where the function was defined.
    pub(crate) fn defined(&mut self, defining: Defining) {
        self.function_bodies
            .push((defining.name.clone(), defining.first..self.units.len()));
        let Defining {
            name,
            dir,
            moves: moves_before,
            first,
            unsure,
            opens,
            replaces,
            ..
        } = defining;
        self.body(&name, first..self.units.len());
        // The walk moves its own line for every `cd` it reads, so a body
        // moves it as far as the walk is concerned unless a subshell or a
        // substitution gave the `cd` back. A `cd` in a pipeline stage, the
        // background or behind a wrapper may or may not reach the line; the
        // walk reads it as moving, and the call is placed from the folder
        // of the definition and from where the walk's line is.
        let moves = self.moves != moves_before
            || self.units.get(first..).into_iter().flatten().any(|unit| {
                self.names.calling(unit).into_iter().any(|index| {
                    self.reaching
                        .get(index)
                        .is_some_and(|function| function.moves)
                })
            });
        if (moves || opens) && self.reaching.len() >= MAX_MOVING_FUNCTIONS {
            // However the names are kept, a line that defines this many
            // (a name defined again counts again) is not worked out call by
            // call: it is not kept, and the line says so, once.
            if !self.moving_flagged {
                self.moving_flagged = true;
                self.problem(
                    Rule::Unknown,
                    "defines more functions that move the line or redirect their definition than it reads, so a call to one is placed from a folder only known when it runs",
                    None,
                );
            }
        } else if moves || opens {
            self.names.add(&name, self.reaching.len(), replaces);
            self.moving += usize::from(moves);
            self.reaching.push(Reaching {
                name,
                dir,
                moved: self.moved,
                unsure,
                moves,
                opens,
                calls: 0,
                looped: false,
                flagged: false,
            });
        }
    }

    /// Note a unit that may be a call to a function whose definition is
    /// redirected: the redirect is opened at each call, from the folder the
    /// call is made in, which is where the definition was read only when
    /// nothing has moved the line since, no earlier call moved it, and the
    /// line was surely there when it was defined.
    fn note_call(&mut self, unit: &Unit) {
        let (moved, repeats) = (self.moved, self.repeats);
        let mut unsure = Vec::new();
        let at = self.units.len();
        for index in self.names.note(unit, at) {
            let Some(function) = self.reaching.get_mut(index) else {
                continue;
            };
            if function.opens && !function.flagged {
                function.looped |= repeats > 0;
                let again = function.moves && (function.calls > 0 || repeats > 0);
                if function.unsure || function.moved != moved || again {
                    function.flagged = true;
                    unsure.push(function.name.clone());
                }
            }
            function.calls += 1;
        }
        self.problems_once(
            unsure,
            "calls a function whose redirect opens a file from a folder only known when it runs",
        );
    }

    /// Say `reason` of each of `names`, once for each name however many
    /// calls or definitions found it.
    fn problems_once(&mut self, names: Vec<String>, reason: &str) {
        let mut seen = HashSet::new();
        for name in names {
            if !seen.contains(&name) {
                self.problem(Rule::Unknown, reason, Some(&name));
                seen.insert(name);
            }
        }
    }

    /// After the whole line is read: a function whose redirected definition
    /// is called in a loop or a function body is called again after any `cd`
    /// that comes later in it.
    fn settle_functions(&mut self) {
        let moved = self.moved;
        let mut unsure = Vec::new();
        for function in &mut self.reaching {
            if function.opens && function.looped && !function.flagged && function.moved != moved {
                function.flagged = true;
                unsure.push(function.name.clone());
            }
        }
        self.problems_once(
            unsure,
            "calls a function whose redirect opens a file from a folder only known when it runs",
        );
    }

    /// Add a redirect's write, made where the line has moved to, or from
    /// where the unit it is on started (see [`Self::open_from`]).
    pub(crate) fn write(&mut self, shell: Shell, target: Arg) {
        self.write_at(shell, target, None);
    }

    /// [`Self::write`], of a redirect whose file the walk kept as `spot`
    /// (see [`crate::located`]).
    pub(crate) fn write_at(&mut self, shell: Shell, target: Arg, spot: Option<usize>) {
        let hidden = self.hidden();
        let place = self.placed_here();
        for (dir, also) in self.redirect_dirs() {
            if self.bodies > 0 {
                self.write_in_body.push(self.writes.len());
            }
            let valued = also && self.valued_other && self.elsewhere.contains(&dir);
            self.writes.push(Write {
                shell,
                target: target.clone(),
                dir,
                hidden,
                place: place.clone(),
                spot,
                also,
                valued,
            });
        }
        // Whether the line may be in more than one folder where the redirect
        // opens: a group's, loop's or branch's opens before its body runs,
        // and one from the folder a unit started in only when that was
        // certain.
        let unsure = match &self.opens_from {
            OpensFrom::Line => !self.elsewhere.is_empty(),
            OpensFrom::Start(start) => start.unsure,
            OpensFrom::Both(..) | OpensFrom::Among(_) => true,
        };
        if unsure {
            self.unsure_writes.push(Write {
                shell,
                target,
                dir: self.dir.clone(),
                hidden,
                place,
                spot,
                also: false,
                valued: false,
            });
        }
    }

    /// Record a `for` loop over `words` whose body, the units and the
    /// redirects from `start` on, does not set `variable`.
    pub(crate) fn bind(&mut self, variable: &str, words: Vec<String>, start: (usize, usize)) {
        self.bindings.push(Binding {
            variable: variable.to_string(),
            words,
            ifs: self.values.splits(),
            units: start.0..self.units.len(),
            reads: start.1..self.reads.len(),
        });
    }

    /// Add a redirect's read, made where the line has moved to, or from
    /// where the unit it is on started (see [`Self::open_from`]).
    pub(crate) fn read(&mut self, shell: Shell, target: Arg) {
        self.read_at(shell, target, None);
    }

    /// [`Self::read`], of a redirect whose file the walk kept as `spot`.
    pub(crate) fn read_at(&mut self, shell: Shell, target: Arg, spot: Option<usize>) {
        let hidden = self.hidden();
        let place = self.placed_here();
        for (dir, _) in self.redirect_dirs() {
            if self.bodies > 0 {
                self.read_in_body.push(self.reads.len());
            }
            self.reads.push(Read {
                shell,
                target: target.clone(),
                dir,
                hidden,
                place: place.clone(),
                spot,
            });
        }
    }

    /// Whether a wildcard in what comes next may match a leading dot.
    pub(crate) fn hidden(&self) -> bool {
        self.dotglob.any() || self.qualified
    }

    /// Say the command being added has a word with a `(D)` glob qualifier,
    /// and say what it was, for the caller to put back after the command.
    ///
    /// A command that is read while another is being added (the words of
    /// `eval`, `watch` or `trap` turned into a script) keeps the outer one's
    /// qualifier: the shell expands the pattern, with the qualifier, before
    /// it hands what it matched on, so a script that is made of those names
    /// reads them as hidden ones too.
    pub(crate) fn qualify(&mut self, on: bool) -> bool {
        let before = self.qualified;
        self.qualified = on || before;
        before
    }

    /// Put back what [`Self::qualify`] said, once the command is added.
    pub(crate) fn restore_qualified(&mut self, before: bool) {
        self.qualified = before;
    }

    /// Whether the command being added hands the option to a shell it
    /// starts.
    pub(crate) fn scoped_hidden(&self) -> bool {
        self.scoped_dotglob
    }

    /// The options as the shell has them, to put back after a subshell or a
    /// script in a process of its own, whose change must not reach the rest
    /// of the line.
    pub(crate) fn hidden_snapshot(&self) -> Hidden {
        self.dotglob
    }

    pub(crate) fn restore_hidden(&mut self, hidden: Hidden) {
        self.dotglob = hidden;
    }

    fn set_flag(&mut self, flag: Flag, on: bool) {
        match flag {
            Flag::Bash => self.dotglob.bash = on,
            Flag::Zsh => self.dotglob.zsh = on,
        }
        self.ever_dotglob |= on;
    }

    /// Turn bash's option on for the rest of the shell: `GLOBIGNORE`,
    /// `BASHOPTS`.
    pub(crate) fn hide(&mut self) {
        self.set_flag(Flag::Bash, true);
    }

    /// Turn the option on for a script started with it, which is not this
    /// shell's own. The shell is not known, and a function body the line
    /// exports may run in it, so both flags go on.
    pub(crate) fn hide_for_script(&mut self) {
        self.dotglob = self.dotglob.or(Hidden::ON);
        self.ever_dotglob = true;
    }

    /// Turn zsh's `extendedglob` on for the rest of the shell, or for a
    /// script started with it (`zsh -o extendedglob -c '…'`).
    pub(crate) fn extend_glob(&mut self) {
        self.dotglob.extended = true;
        self.ever_extended = true;
    }

    /// Whether the words of what comes next are read as zsh reads them
    /// with `extendedglob` on: it is on, or the line turns it on somewhere
    /// and this is a function body or a loop, which may run after.
    pub(crate) fn extended_glob(&self) -> bool {
        self.dotglob.extended || (self.extended_bodies && self.bodies > 0)
    }

    /// Note that the line defines the function `name`.
    pub(crate) fn define_function(&mut self, name: &str) {
        self.functions.push(name.to_string());
    }

    /// Turn `autocd` on for the rest of the shell (see [`Self::autocd`]).
    pub(crate) fn turn_autocd_on(&mut self) {
        self.autocd = true;
        self.ever_autocd = true;
    }

    /// Whether a command of one word that names a folder runs as a `cd` to
    /// it here: `autocd` is on, or the line turns it on somewhere and this
    /// is a function body, a loop, an alias or a trap, which may run after.
    fn autocd_on(&self) -> bool {
        self.autocd || (self.autocd_bodies && self.bodies > 0)
    }

    /// Whether zsh, with `autocd` on, may run `unit` as a `cd` to its
    /// program: a POSIX command of one word, written out, with nothing in
    /// front of it but zsh's precommand modifiers that still look the word
    /// up as a command (`noglob`, `nocorrect`, `-`, `time`; `!` is not a
    /// wrapper), that is not a builtin or a reserved word, and not a
    /// function or an alias the line defines, which run as themselves.
    fn runs_as_cd(&self, unit: &Unit) -> bool {
        unit.shell == Shell::Posix
            && unit.args.is_empty()
            && unit
                .wrappers
                .iter()
                .all(|wrapper| matches!(wrapper.as_str(), "noglob" | "nocorrect" | "-" | "time"))
            && unit.program.known().is_some_and(|program| {
                !program.is_empty()
                    && !ZSH_BUILTINS.contains(&program)
                    && !self.defines_function(program)
                    && !self.is_alias(program)
            })
    }

    /// Whether the line defines the function `name`.
    pub(crate) fn defines_function(&self, name: &str) -> bool {
        self.functions.iter().any(|known| known == name)
    }

    /// Whether a command read so far may change what a builtin's name
    /// stands for: an alias (`alias true=false`), or `enable` and `disable`
    /// (`enable -n true` turns the builtin off, so a program of that name
    /// from `PATH` runs).
    ///
    /// It is noted as each unit is added, not read from the units: asked at
    /// every `||` whose right side is `exit`, a read of every unit so far
    /// made `cd a || exit; ` repeated to the length limit take half a second.
    /// A unit's program only turns unknown after it is added, never known,
    /// so what was noted still holds or says more than the units do.
    pub(crate) fn renames_builtins(&self) -> bool {
        self.renaming
    }

    /// Say a function the line defines runs with the option on, as a
    /// `GLOBIGNORE=x f` in front of its call does.
    pub(crate) fn hide_functions(&mut self) {
        self.ever_dotglob = true;
    }

    /// Turn one option off, when the line is `certain` to run that in this
    /// shell: a pipeline stage runs in a subshell and a branch may not run,
    /// so neither can be counted on to. The other shell's option stays.
    pub(crate) fn show(&mut self, flag: Flag, certain: bool) {
        if certain && self.branches == 0 {
            match flag {
                Flag::Bash => self.dotglob.bash = false,
                Flag::Zsh => self.dotglob.zsh = false,
            }
        }
    }

    /// Say the command being added hands the option on when `on`, and say
    /// what it was, for [`Split::unscope_hidden`] to put back.
    pub(crate) fn scope_hidden(&mut self, on: bool) -> bool {
        let outer = self.scoped_dotglob;
        self.scoped_dotglob |= on;
        outer
    }

    pub(crate) fn unscope_hidden(&mut self, outer: bool) {
        self.scoped_dotglob = outer;
    }

    /// After the walk: a function body or a loop may run after the line has
    /// turned the option on, so when it ever did, what they hold is judged
    /// with it on.
    fn hide_bodies(&mut self) {
        if !self.ever_dotglob {
            return;
        }
        for &at in &self.in_body {
            if let Some(unit) = self.units.get_mut(at) {
                unit.hidden = true;
            }
        }
        for &at in &self.write_in_body {
            if let Some(write) = self.writes.get_mut(at) {
                write.hidden = true;
            }
        }
        for &at in &self.read_in_body {
            if let Some(read) = self.reads.get_mut(at) {
                read.hidden = true;
            }
        }
    }

    /// Note where an action that runs later begins, which the walk is about
    /// to read in place.
    pub(crate) fn begin_later(&self) -> Began {
        Began {
            units: self.units.len(),
            writes: self.writes.len(),
            reads: self.reads.len(),
            findings: self.findings.len(),
            importing: self.importing.len(),
            moved: self.moved,
            location_steps: self.location_steps,
            variables: self.argument_variables.len(),
        }
    }

    /// Note where a loop or a function body begins, which the walk is about
    /// to read in place (see [`Self::end_body`]). Kept off the frame of the
    /// walk, which the deepest nesting recurses through.
    #[inline(never)]
    pub(crate) fn begin_body(&mut self) {
        let places = std::iter::once(&self.dir)
            .chain(&self.elsewhere)
            .chain(&self.stayed)
            .cloned()
            .collect();
        self.bodies_began.push(BodyStart {
            units: self.units.len(),
            writes: self.writes.len(),
            reads: self.reads.len(),
            moves: self.moves,
            moved: self.moved,
            redirects: None,
            places,
            adrift: self.adrift,
            relative_moves: self.relative_moves,
            variables: self.argument_variables.len(),
        });
    }

    /// Note that a zsh `repeat` starts here, whose body runs again and
    /// again: the command after its count, the group that command opens
    /// (`repeat 3 { … }`, `repeat 3 time { … }`) or the list after `do`
    /// (`repeat 3 do …; done`, when `opens_do`). The grammar has no
    /// `repeat`, so it reads the `{` or `do` and the first command of the
    /// body as words of the one command, and the rest of the body as the
    /// commands after it, up to a `}` or `done` of their own. The body is
    /// read as a loop's (see [`Self::end_body`]) from here to where the walk
    /// takes that `}` or `done` off. A `short` body, a command that opens
    /// neither (`repeat 3 rm -rf build && cd /`, `repeat 3 time { … } &&
    /// …`), is zsh's `repeat N` and a sublist: it ends with the chain of
    /// `&&`, `||` and `|` where the groups it opens close (see
    /// [`Self::end_repeats`]). Called before the groups the command opens
    /// are counted; gives where the body is among those open.
    pub(crate) fn begin_repeat(&mut self, opens_do: bool, short: bool) -> usize {
        self.branches += 1;
        self.bodies += 1;
        self.repeats += 1;
        self.repeating.push(Repeating {
            groups: self.open_groups,
            dos: self.open_dos,
            body: self.bodies_began.len(),
            read: false,
            short,
        });
        self.begin_body();
        self.open_dos += usize::from(opens_do);
        self.repeating.len() - 1
    }

    /// Note that the `repeat` body at `at` (see [`Self::begin_repeat`])
    /// ends with the statement whose node id is `node`, when the walk
    /// leaves it (see [`Self::left`]), or that it may close as soon as its
    /// groups and lists do, when `node` is `None`.
    pub(crate) fn repeat_until(&mut self, at: usize, node: Option<usize>) {
        match node {
            Some(node) => self.waits.push((node, at)),
            None => {
                if let Some(repeating) = self.repeating.get_mut(at) {
                    repeating.read = true;
                }
            }
        }
    }

    /// How many `repeat` bodies are open, for [`Self::end_repeats`].
    pub(crate) fn repeats_open(&self) -> usize {
        self.repeating.len()
    }

    /// Note that the command whose walk began with `open` `repeat` bodies
    /// open has been read, in the chain of `&&`, `||` and `|` whose node id
    /// is `chain`, if it is in one: a `repeat` it started whose body is
    /// that command alone (`repeat 3 eval '…'`) ends here, and a short one
    /// in a chain (`repeat 3 rm -rf build && cd /`) where the walk leaves
    /// the chain.
    pub(crate) fn end_repeats(&mut self, open: usize, chain: Option<usize>) {
        for repeating in self.repeating.iter_mut().skip(open) {
            repeating.read = true;
        }
        self.close_repeats(chain);
    }

    /// Note that the walk left the statement whose node id is `node`, in
    /// the chain `chain`, if it is in one: each `repeat` body that waited
    /// for it may close.
    pub(crate) fn left(&mut self, node: usize, chain: Option<usize>) {
        let mut any = false;
        while self.waits.last().is_some_and(|(id, _)| *id == node) {
            if let Some((_, at)) = self.waits.pop() {
                if let Some(repeating) = self.repeating.get_mut(at) {
                    repeating.read = true;
                }
                any = true;
            }
        }
        if any {
            self.close_repeats(chain);
        }
    }

    /// Note that the walk took off a `done` that closes a list a `repeat`
    /// opened; the body closes once its command is read.
    pub(crate) fn close_do(&mut self) {
        self.open_dos = self.open_dos.saturating_sub(1);
    }

    /// End each `repeat` body that closes now, the innermost first: its
    /// command is read, and the groups and lists open are those that were
    /// open before it. A short body in the chain `chain` waits for the walk
    /// to leave the chain instead.
    fn close_repeats(&mut self, chain: Option<usize>) {
        while let Some(repeating) = self.repeating.last_mut() {
            if !(repeating.read
                && repeating.groups == self.open_groups
                && repeating.dos == self.open_dos)
            {
                break;
            }
            if let (true, Some(chain)) = (repeating.short, chain) {
                repeating.read = false;
                let at = self.repeating.len() - 1;
                self.waits.push((chain, at));
                break;
            }
            if let Some(repeating) = self.repeating.pop() {
                self.end_repeat(&repeating, true);
            }
        }
    }

    /// End the body of `repeating`, as a loop's when it `closes` where it
    /// began: with no loop or function body the grammar read begun since
    /// and still open, nor one that ended since that began before it
    /// (`while …; do repeat 3 do …; done; …; done`, where the grammar's
    /// `done` closes the `while`). A body that does not cannot be read.
    fn end_repeat(&mut self, repeating: &Repeating, closes: bool) {
        if closes && self.bodies_began.len() == repeating.body + 1 {
            self.end_body(None);
        } else {
            if repeating.body < self.bodies_began.len() {
                self.bodies_began.remove(repeating.body);
            }
            self.problem(
                Rule::Unreadable,
                "repeats a body that cannot be read",
                Some("repeat"),
            );
        }
        self.repeats -= 1;
        self.bodies -= 1;
        self.branches -= 1;
    }

    /// Set aside the `repeat` bodies and `do` lists open, for a script read
    /// in the middle of them: a body closes in the script it opens in.
    pub(crate) fn take_repeats(&mut self) -> Repeats {
        Repeats {
            repeating: std::mem::take(&mut self.repeating),
            dos: std::mem::take(&mut self.open_dos),
            waits: std::mem::take(&mut self.waits),
        }
    }

    /// Put back what [`Self::take_repeats`] set aside, once the script is
    /// read: a body or a `do` list it left open is a script the shell does
    /// not run as written.
    pub(crate) fn restore_repeats(
        &mut self,
        Repeats {
            repeating,
            dos,
            waits,
        }: Repeats,
    ) {
        // The node ids a body waited for are the script's own.
        self.waits = waits;
        if std::mem::replace(&mut self.open_dos, dos) > 0 {
            self.problem(
                Rule::Unreadable,
                "opens a loop that never closes",
                Some("do"),
            );
        }
        let left = std::mem::replace(&mut self.repeating, repeating);
        for repeating in left.iter().rev() {
            self.end_repeat(repeating, false);
        }
    }

    /// Note that the redirects written on the definition of the function
    /// whose body was read last come next: each is opened where a call is
    /// made, which [`Self::defined`] works out, so they are not the body's.
    pub(crate) fn definition_redirects(&mut self) {
        let (writes, reads) = (self.writes.len(), self.reads.len());
        if let Some(start) = self.bodies_began.last_mut() {
            start.redirects.get_or_insert((writes, reads));
        }
    }

    /// Note that the loop or the function body begun last has been read in
    /// place; `function` is the function's name as a call names it, `None`
    /// for a loop. Each pass of a loop after the first starts where the last
    /// left the line, so when a `cd` this shell runs in the loop may leave
    /// the line in a folder it may not have been in when the loop began
    /// (one that comes back where it began, `cd sub; …; cd ..`, does not),
    /// each path of the loop is judged from there, and from a folder only
    /// known when it runs, as well. A function body runs where it is
    /// called, after its definition, so the same holds for its paths when a
    /// `cd` is read anywhere from the start of the body on: in the body
    /// itself, which a second call starts from, or later in the line, a
    /// subshell's too, which may call it; they are judged from where each
    /// call is made too. It is the rule of an action that runs later, but
    /// each path is judged from where the walk has it too (see
    /// [`Self::settle_bodies`]).
    #[inline(never)]
    pub(crate) fn end_body(&mut self, function: Option<&str>) {
        let Some(start) = self.bodies_began.pop() else {
            return;
        };
        let (writes, reads) = start
            .redirects
            .unwrap_or((self.writes.len(), self.reads.len()));
        let mut body = Body {
            units: start.units..self.units.len(),
            writes: start.writes..writes,
            reads: start.reads..reads,
            from: Vec::new(),
            again: true,
        };
        if let Some(name) = function {
            self.function_runs.push(FunctionRun {
                body,
                moved: start.moved,
                name: name.to_string(),
            });
            return;
        }
        // A later pass runs the commands before a variable is set with the
        // value the pass before gave it.
        let values = self.ruby_values_since(start.variables);
        if !values.is_empty() {
            self.loop_values
                .push((start.units..self.units.len(), values));
        }
        if self.moves != start.moves {
            let (new, from, lost) = self.ends_elsewhere(&start);
            if new {
                // A pass that starts in a folder the first may end in ends
                // in one of them again, when every `cd` goes to a whole path
                // and none of them is lost: otherwise each pass may go on
                // further (`cd sub` goes to `sub/sub`).
                body.again = lost
                    || from.len() >= MAX_ELSEWHERE
                    || self.relative_moves != start.relative_moves;
                body.from = from;
                self.reruns.push(body);
            }
        }
    }

    /// Whether a loop that began at `start` may leave the line, once its
    /// body has run, in a folder it may not have been in when it began, and
    /// each such folder the walk knows: where the next pass starts; and
    /// whether one of them is only known when it runs.
    fn ends_elsewhere(&self, start: &BodyStart) -> (bool, Vec<Dir>, bool) {
        let folds = self.folds();
        let began: Vec<_> = start
            .places
            .iter()
            .map(|place| folder_key(place.as_deref(), folds))
            .collect();
        let lost = self.adrift && !start.adrift;
        let (mut new, mut unknown) = (lost, lost);
        let mut from = Vec::new();
        for place in std::iter::once(&self.dir)
            .chain(&self.elsewhere)
            .chain(&self.stayed)
        {
            if !began.contains(&folder_key(place.as_deref(), folds)) {
                new = true;
                unknown |= place
                    .as_deref()
                    .is_some_and(|place| place.known().is_none());
                add_folder(&mut from, place);
            }
        }
        (new, from, unknown)
    }

    /// After the whole line is read, and the bodies' hidden names settled:
    /// each unit of a loop or a function body that may run again from a
    /// folder only known when it runs (see [`Self::end_body`]) is judged
    /// from there too (see [`Unit::rerun`]), and each of its redirects is
    /// made from there as well, once for each file. The bodies nest, so
    /// their ranges are joined first and each unit and redirect is read once.
    fn settle_bodies(&mut self) {
        self.place_calls();
        let reruns = std::mem::take(&mut self.reruns);
        if reruns.is_empty() {
            return;
        }
        let again = Some(Rc::new(Arg::Unknown(AGAIN.to_string())));
        let folders = |body: &Body| {
            let mut folders = Vec::new();
            if body.again {
                folders.push(again.clone());
            }
            for folder in &body.from {
                add_folder(&mut folders, folder);
            }
            folders
        };
        let ranges = |range: fn(&Body) -> Range<usize>| {
            spread(reruns.iter().map(|body| (range(body), folders(body))))
        };
        for (range, folders) in ranges(|body| body.units.clone()) {
            for unit in self.units.get_mut(range).unwrap_or_default() {
                unit.rerun = Rc::clone(&folders);
            }
        }
        let mut seen = HashSet::new();
        let mut writes = Vec::new();
        for (range, folders) in ranges(|body| body.writes.clone()) {
            for write in self.writes.get(range).unwrap_or_default() {
                for folder in folders.iter() {
                    if !same_folder(write.dir.as_deref(), folder.as_deref())
                        && seen.insert((
                            write.shell,
                            write.target.clone(),
                            write.hidden,
                            folder.clone(),
                        ))
                    {
                        writes.push(Write {
                            dir: folder.clone(),
                            also: false,
                            valued: false,
                            ..write.clone()
                        });
                    }
                }
            }
        }
        self.writes.extend(writes);
        seen.clear();
        let mut reads = Vec::new();
        for (range, folders) in ranges(|body| body.reads.clone()) {
            for read in self.reads.get(range).unwrap_or_default() {
                for folder in folders.iter() {
                    if !same_folder(read.dir.as_deref(), folder.as_deref())
                        && seen.insert((
                            read.shell,
                            read.target.clone(),
                            read.hidden,
                            folder.clone(),
                        ))
                    {
                        reads.push(Read {
                            dir: folder.clone(),
                            ..read.clone()
                        });
                    }
                }
            }
        }
        self.reads.extend(reads);
    }

    /// The function bodies a `cd` came after (see [`Self::end_body`]) may
    /// run again, from where each call of their name is made, and a zsh
    /// `TRAP…` function, which zsh calls itself when the signal comes,
    /// from where the line ends too: each joins [`Self::reruns`] with those
    /// folders. The folders are kept by name, at most [`MAX_ELSEWHERE`] of
    /// them, so a line of many calls is read once.
    fn place_calls(&mut self) {
        // (A trap function's folders are where the line ends: see
        // [`Self::note_end`].)
        let moved = self.moved;
        let calls_end = self
            .function_runs
            .iter()
            .any(|run| run.moved != moved)
            .then(|| self.calls_end())
            .flatten();
        let runs: Vec<FunctionRun> = std::mem::take(&mut self.function_runs)
            .into_iter()
            .filter(|run| run.moved != moved && !self.uncalled_since(run, calls_end))
            .collect();
        if runs.is_empty() {
            return;
        }
        let mut called: HashMap<&str, Vec<Dir>> = runs
            .iter()
            .map(|run| (run.name.as_str(), Vec::new()))
            .collect();
        for unit in &self.units {
            let Some(program) = unit.program.known() else {
                continue;
            };
            let name = if unit.shell == Shell::Posix {
                Cow::Borrowed(program)
            } else {
                Cow::Owned(program.to_ascii_lowercase())
            };
            let Some(folders) = called.get_mut(name.as_ref()) else {
                continue;
            };
            if folders.len() < MAX_ELSEWHERE {
                add_folder(folders, &unit.dir);
                for folder in unit.moved_off() {
                    add_folder(folders, &folder);
                }
            }
        }
        let end = std::mem::take(&mut self.end);
        let mut bodies = Vec::with_capacity(runs.len());
        for run in &runs {
            let mut from = called.get(run.name.as_str()).cloned().unwrap_or_default();
            if run
                .name
                .strip_prefix("TRAP")
                .is_some_and(|signal| !signal.is_empty())
            {
                for folder in &end {
                    add_folder(&mut from, folder);
                }
            }
            bodies.push(from);
        }
        for (run, from) in runs.into_iter().zip(bodies) {
            self.reruns.push(Body { from, ..run.body });
        }
    }

    /// Note where the `cd` read now is among the units (see
    /// [`Self::moved_at`]).
    fn note_moved(&mut self) {
        let at = if self.repeats > 0 {
            self.bodies_began.first().map_or(0, |body| body.units)
        } else {
            self.units.len()
        };
        self.moved_at.push(at);
    }

    /// Whether the body of `run` cannot run after any `cd` read since it
    /// began: the first of them comes after the body, and after every unit
    /// that may call a function (`calls_end`, see [`Self::calls_end`]), and
    /// the shell calls no function of that name by itself (zsh's `TRAP…`
    /// and hook functions, which `chpwd` is on every `cd`; bash's
    /// `command_not_found_handle`). Then each call is made before the `cd`,
    /// from where the walk has it: `f() { rm -rf build; }; f; (cd sub &&
    /// make)`.
    fn uncalled_since(&self, run: &FunctionRun, calls_end: Option<usize>) -> bool {
        const HOOKS: [&str; 9] = [
            "chpwd",
            "precmd",
            "preexec",
            "periodic",
            "zshexit",
            "zshaddhistory",
            "zsh_directory_name",
            "command_not_found_handle",
            "command_not_found_handler",
        ];
        let Some(calls_end) = calls_end else {
            return false;
        };
        let Some(&cd) = self.moved_at.get(run.moved) else {
            return false;
        };
        cd >= run.body.units.end
            && calls_end <= cd
            && !run.name.starts_with("TRAP")
            && !HOOKS.contains(&run.name.as_str())
    }

    /// One past the last unit that may call a function the line defines:
    /// one named as a function the line defines (any, since one may call
    /// another), one known only when it runs, a builtin that runs code it is
    /// given (`eval`, `command`), or one given a word that names such a
    /// function or is only known when it runs, since a builtin may call a
    /// function by a name it is given (`mapfile -C f`, `compgen -F f`,
    /// `complete -F f`, `bind -x '"\C-x": f'`). `None` when the line may
    /// call a function in a way no unit shows: a line that is not all POSIX,
    /// an action that runs later (a `trap`'s, which may run after any `cd`),
    /// an alias, a variable that names hooks or holds a prompt the shell
    /// runs (`chpwd_functions`, `PROMPT_COMMAND`, `PS1`, zsh's `PROMPT`), a
    /// function exported to the programs the line starts (`export -f`,
    /// `set -a`), a file it sources (which may set a trap or a hook), zsh's
    /// `functions` with an option (`functions -c f g` copies one to a name
    /// the line does not define, `functions -M f` lets arithmetic call it),
    /// or zsh's `repeat`, which runs what comes before a `cd` in it again
    /// after it, and whose body the grammar does not read as one: the walk
    /// reads it as a loop from the words around it (see
    /// [`Self::begin_repeat`]).
    fn calls_end(&self) -> Option<usize> {
        const RUNS: [&str; 11] = [
            "eval",
            "trap",
            "alias",
            "command",
            "builtin",
            "exec",
            "fc",
            "sched",
            "autoload",
            "add-zsh-hook",
            "zle",
        ];
        const UNSEEN: [&str; 3] = ["source", ".", "repeat"];
        let unseen = |name: &str| UNSEEN.contains(&key(name, Shell::Posix).as_str());
        const DECLARES: [&str; 5] = ["export", "declare", "typeset", "local", "readonly"];
        let hooks = self.reassigned.iter().any(|name| {
            name.ends_with("_functions")
                || name == "prompt_command"
                || name == "functions"
                || name.starts_with("ps")
                || matches!(name.as_str(), "prompt" | "rprompt" | "sprompt")
                || name.starts_with("rps")
        });
        if self.ever_later || hooks || self.renames_builtins() {
            return None;
        }
        let flag = |arg: &Arg, letter: char| {
            arg.known()
                .is_none_or(|text| text.starts_with(['-', '+']) && text.contains(letter))
        };
        let defined: HashSet<&str> = self.functions.iter().map(String::as_str).collect();
        let mut end = 0;
        for (at, unit) in self.units.iter().enumerate() {
            if unit.shell != Shell::Posix {
                return None;
            }
            let Some(program) = unit.program.known() else {
                end = at + 1;
                continue;
            };
            let key = unit.key().unwrap_or_default();
            let exports = (DECLARES.contains(&key.as_str())
                && unit.args.iter().any(|arg| flag(arg, 'f')))
                || (key == "set"
                    && unit
                        .args
                        .iter()
                        .any(|arg| flag(arg, 'a') || arg.known() == Some("allexport")));
            let options = key == "functions"
                && unit
                    .args
                    .iter()
                    .any(|arg| arg.known().is_none_or(|text| text.starts_with(['-', '+'])));
            if exports || options || unseen(program) || unit.wrappers.iter().any(|w| unseen(w)) {
                return None;
            }
            let names_one = unit.args.iter().any(|arg| {
                arg.known().is_none_or(|text| {
                    text.split(|c: char| c.is_whitespace() || "\"';:|&(){}<>=`$,".contains(c))
                        .any(|word| defined.contains(word))
                })
            });
            if self.defines_function(program) || RUNS.contains(&key.as_str()) || names_one {
                end = at + 1;
            }
        }
        Some(end)
    }

    /// Note where the line ends, once the line itself is read and before
    /// the walk puts it back where it began: every folder it may be in then
    /// (see [`Self::end`]).
    fn note_end(&mut self) {
        self.end = std::iter::once(&self.dir)
            .chain(&self.elsewhere)
            .chain(&self.stayed)
            .cloned()
            .collect();
    }

    /// Note that the action which began at `began` has been read. It runs
    /// after the rest of the line, or between its commands, in this shell: if
    /// the line moves with a `cd` after it, where its relative paths land is
    /// not known, which [`Split::settle_later`] says once the line is read.
    /// A `cd` in the action itself may run before any of the line, so the
    /// rest of the line is read from somewhere unknown.
    pub(crate) fn end_later(&mut self, began: Began, inherited: bool) {
        self.ever_later = true;
        if self.moved != began.moved {
            self.dir = Some(Rc::new(Arg::Unknown(
                "where the action moves to".to_string(),
            )));
            self.dir_code = true;
        }
        // A location stack the action saves on or takes from is changed
        // whenever it runs.
        if self.location_steps != began.location_steps {
            self.locations.lost = true;
        }
        self.later.push(Later {
            units: began.units..self.units.len(),
            writes: began.writes..self.writes.len(),
            reads: began.reads..self.reads.len(),
            importing: began.importing..self.importing.len(),
            moves: self.moves,
            moved: self.moved,
            inherited,
            own: self.ruby_values_since(began.variables),
            after: self.argument_variables.len(),
        });
    }

    /// After the whole line is read: an action that runs later is read from
    /// where the line ends up, so when a `cd` came after it, its relative
    /// paths are known only when it runs.
    fn settle_later(&mut self) {
        // The values of the variables Ruby loads code through that the line
        // gives after an action are in its environment when it runs, those a
        // `DEBUG`, `ERR` or `RETURN` trap gives are in the environment of
        // each command after it, and those of a loop body are in each
        // command of it: each as a range of units with its values.
        let mut grants: Vec<(Range<usize>, Vec<RubyValue>)> = Vec::new();
        for later in std::mem::take(&mut self.later) {
            let after = self.ruby_values_since(later.after);
            if !after.is_empty() {
                grants.push((later.units.clone(), after));
            }
            if later.inherited && !later.own.is_empty() {
                grants.push((later.units.end..self.units.len(), later.own.clone()));
            }
            if later.moved_since(self.moves, self.moved) {
                self.move_later(&later);
            }
        }
        grants.extend(std::mem::take(&mut self.loop_values));
        self.give_granted(&grants);
    }

    /// Give each unit the values of the grants (a range of units, and the
    /// values each of them holds) that reach it, as ones the line may give
    /// it. A unit is given no more than [`MOST_RUBY_VALUES`] of them, and a
    /// value only known when it runs past that: the work is that of the
    /// units and the grants, whatever the number of grants a unit is in.
    fn give_granted(&mut self, grants: &[(Range<usize>, Vec<RubyValue>)]) {
        // The distinct values of every grant, as far as they are kept; a
        // grant of more is given the value only known when it runs.
        let unknown: RubyValue = (
            "RUBYOPT".to_string(),
            Arg::Unknown("variables set past what is read".to_string()),
        );
        let mut distinct: Vec<RubyValue> = vec![unknown];
        let mut held: Vec<Vec<usize>> = Vec::with_capacity(grants.len());
        for (_, values) in grants {
            let mut indexes = Vec::new();
            for value in values {
                let at = match distinct.iter().position(|seen| seen == value) {
                    Some(at) => at,
                    None if distinct.len() < MOST_GRANTED => {
                        distinct.push(value.clone());
                        distinct.len() - 1
                    }
                    None => 0,
                };
                if !indexes.contains(&at) {
                    indexes.push(at);
                }
            }
            held.push(indexes);
        }
        let end = self.units.len();
        let mut events: Vec<(usize, bool, usize)> = Vec::with_capacity(grants.len() * 2);
        for (at, (range, _)) in grants.iter().enumerate() {
            let (from, to) = (range.start.min(end), range.end.min(end));
            if from < to {
                events.push((from, true, at));
                events.push((to, false, at));
            }
        }
        events.sort_unstable_by_key(|&(position, adds, _)| (position, adds));
        // How many of the grants in force hold each distinct value.
        let mut counts = vec![0usize; distinct.len()];
        let mut at = 0;
        while at < events.len() {
            let position = events[at].0;
            while let Some(&(_, adds, grant)) = events.get(at).filter(|event| event.0 == position) {
                for &index in &held[grant] {
                    if adds {
                        counts[index] += 1;
                    } else {
                        counts[index] -= 1;
                    }
                }
                at += 1;
            }
            let next = events.get(at).map_or(end, |event| event.0);
            let mut current: Vec<RubyValue> = counts
                .iter()
                .zip(&distinct)
                .filter(|(count, _)| **count > 0)
                .map(|(_, value)| value.clone())
                .collect();
            if current.len() > MOST_RUBY_VALUES {
                current.truncate(MOST_RUBY_VALUES);
                current.push(distinct[0].clone());
            }
            self.give_values(position..next, &current);
        }
    }

    /// The values of the variables Ruby loads code through that the line
    /// gave after its first `from` values, in order, with a value only
    /// known when it runs in place of those past what is looked through.
    fn ruby_values_since(&self, from: usize) -> Vec<RubyValue> {
        let count = self.argument_variables.len().saturating_sub(from);
        let mut found: Vec<RubyValue> = self
            .argument_variables
            .newest_marked_first()
            .take(count.min(MOST_LOOKED_AT))
            // An entry with no name is the mark of a value the line set past
            // what is noted ([`Noted::mark_ruby_overflow`]): the value is not
            // held, so it is a value only known when it runs, named as the
            // class of names that overflowed (the lower case is one a
            // POSIX machine does not read).
            .filter(|(name, _, _)| name.is_empty() || matters_to_ruby(name))
            .map(|(name, value, overflow)| {
                if name.is_empty() {
                    let name = if overflow & OVERFLOW_MAIN == 0 {
                        "rubyopt"
                    } else {
                        "RUBYOPT"
                    };
                    (
                        name.to_string(),
                        Arg::Unknown("variables set past what is read".to_string()),
                    )
                } else {
                    (name.clone(), value.clone())
                }
            })
            .collect();
        found.reverse();
        if count > MOST_LOOKED_AT || found.len() > MOST_RUBY_VALUES {
            found.truncate(MOST_RUBY_VALUES);
            found.push((
                "RUBYOPT".to_string(),
                Arg::Unknown("variables set past what is read".to_string()),
            ));
        }
        found
    }

    /// Give each unit in `units` the values `values` among those it holds,
    /// as ones the line may give it (`sure` is false): the units of a body
    /// that runs again, or later, than the line gives them.
    fn give_values(&mut self, units: Range<usize>, values: &[RubyValue]) {
        if values.is_empty() {
            return;
        }
        for unit in self.units.get_mut(units).unwrap_or_default() {
            for (name, value) in values {
                unit.argument_variables
                    .push(name.clone(), value.clone(), false);
            }
        }
    }

    /// An action read from text with its expansions replaced by a
    /// placeholder shows `source`, as written, wherever the placeholder
    /// would be the name of what a finding is about.
    pub(crate) fn show_source(&mut self, began: Began, source: &str) {
        let shown = |arg: &mut Arg| {
            if arg.text().contains(crate::posix::OPAQUE) {
                *arg = Arg::Unknown(source.to_string());
            }
        };
        for unit in self.units.get_mut(began.units..).unwrap_or_default() {
            shown(&mut unit.program);
            unit.args.iter_mut().for_each(shown);
        }
        for write in self.writes.get_mut(began.writes..).unwrap_or_default() {
            shown(&mut write.target);
        }
        for read in self.reads.get_mut(began.reads..).unwrap_or_default() {
            shown(&mut read.target);
        }
        for finding in self.findings.get_mut(began.findings..).unwrap_or_default() {
            if finding
                .target
                .as_deref()
                .is_some_and(|target| target.contains(crate::posix::OPAQUE))
            {
                finding.target = Some(source.to_string());
            }
        }
    }

    /// Read everything added since `began` from somewhere only known when it
    /// runs.
    pub(crate) fn unplace(&mut self, began: Began) {
        self.move_later(&Later {
            units: began.units..self.units.len(),
            writes: began.writes..self.writes.len(),
            reads: began.reads..self.reads.len(),
            importing: began.importing..self.importing.len(),
            moves: self.moves,
            moved: self.moved,
            inherited: false,
            own: Vec::new(),
            after: self.argument_variables.len(),
        });
    }

    /// Start what is read next in `target`, as a process started there
    /// does (a PowerShell job's `-WorkingDirectory`): it is no `cd` of this
    /// shell, so the caller puts the line back where it was afterwards.
    pub(crate) fn enter(&mut self, target: &Arg, shell: Shell) {
        let dir = self.moved_to(self.dir.as_deref(), target, shell);
        let elsewhere = self
            .elsewhere
            .iter()
            .map(|from| Some(Rc::new(self.moved_to(from.as_deref(), target, shell))))
            .collect();
        let stayed = self
            .stayed
            .iter()
            .map(|from| Some(Rc::new(self.moved_to(from.as_deref(), target, shell))))
            .collect();
        let target_text = target.known();
        self.dir_code = match &dir {
            Arg::Known(text) => {
                target_text.is_none_or(holds_code)
                    || (self.dir_code && target_text != Some(text.as_str()))
            }
            _ => true,
        };
        self.dir = Some(Rc::new(dir));
        self.set_elsewhere(elsewhere);
        self.set_stayed(stayed);
    }

    /// Read an action that runs later from somewhere unknown.
    fn move_later(&mut self, later: &Later) {
        let moved = Rc::new(Arg::Unknown("where the line moves to".to_string()));
        for unit in self.units.get_mut(later.units.clone()).unwrap_or_default() {
            unit.dir = Some(moved.clone());
        }
        for write in self
            .writes
            .get_mut(later.writes.clone())
            .unwrap_or_default()
        {
            write.dir = Some(moved.clone());
        }
        for read in self.reads.get_mut(later.reads.clone()).unwrap_or_default() {
            read.dir = Some(moved.clone());
        }
        for code in self
            .importing
            .get_mut(later.importing.clone())
            .unwrap_or_default()
        {
            code.dir = Some(moved.clone());
        }
    }

    /// Start what a wrapper runs in `target`, the folder its own option
    /// names (`env -C DIR`, `pnpm --dir DIR`, `Start-Process
    /// -WorkingDirectory DIR`, `start /d DIR`), read as a `shell` path: every
    /// folder the line may be in moves there, as for a `cd` that ran. The
    /// wrapper fails rather than run its program anywhere else. The move is
    /// that program's alone: [`Self::leave_folders`] puts the line back.
    pub(crate) fn start_in(&mut self, target: &Arg, shell: Shell) {
        self.starts_elsewhere();
        self.folders.push(self.dir_snapshot());
        if shell == Shell::Cmd {
            // `start /d` names the whole folder: its drive too, and a network
            // path is on a drive the line does not name.
            match target.known() {
                Some(text) if text.starts_with(r"\\") || text.starts_with("//") => {
                    self.change_drive(None);
                }
                Some(text) => {
                    if let Some(letter) = crate::path::drive_of(text) {
                        self.change_drive(Some(letter));
                    }
                }
                None => self.change_drive(None),
            }
        }
        let dir = self.moved_to(self.dir.as_deref(), target, shell);
        let elsewhere: Vec<Dir> = self
            .elsewhere
            .iter()
            .map(|from| Some(Rc::new(self.moved_to(from.as_deref(), target, shell))))
            .collect();
        let stayed: Vec<Dir> = self
            .stayed
            .iter()
            .map(|from| Some(Rc::new(self.moved_to(from.as_deref(), target, shell))))
            .collect();
        // As for a `cd`: the folder holds code when the target does, or when
        // the folder did and the target was put after it.
        let target_text = target.known();
        self.dir_code = match &dir {
            Arg::Known(text) => {
                target_text.is_none_or(holds_code)
                    || (self.dir_code && target_text != Some(text.as_str()))
            }
            _ => true,
        };
        self.pwd.unplain |= self.dir_code;
        self.dir = Some(Rc::new(dir));
        self.set_elsewhere(elsewhere);
        self.set_stayed(stayed);
    }

    /// How many folders wrappers have started their programs in and the
    /// line is still in, to give to [`Self::leave_folders`].
    pub(crate) fn folders_mark(&self) -> usize {
        self.folders.len()
    }

    /// Put the line back where it was before the folders wrappers started
    /// their programs in since `mark` (see [`Self::start_in`]).
    pub(crate) fn leave_folders(&mut self, mark: usize) {
        if mark < self.folders.len() {
            let mut left = self.folders.split_off(mark);
            let place = left.swap_remove(0);
            self.restore_dir(place);
        }
    }

    /// Run what comes next from a folder only known when it runs, `why`, as
    /// a `cd` there would: the script a program runs in a folder of its own
    /// choosing (`git submodule foreach`). Put back with
    /// [`Self::restore_dir`] from a [`Self::dir_snapshot`] taken before.
    pub(crate) fn move_unknown(&mut self, why: &str) {
        self.moves += 1;
        self.moved += 1;
        self.note_moved();
        self.dir = Some(Rc::new(Arg::Unknown(why.to_string())));
        self.dir_code = true;
        self.pwd.unplain = true;
        self.elsewhere.clear();
        self.stayed.clear();
        self.last_stayed.clear();
    }

    /// Where the line has moved to, to put back after a subshell or a nested
    /// script whose `cd` must not reach the rest of the line.
    pub(crate) fn dir_snapshot(&self) -> Place {
        Place {
            dir: self.dir.clone(),
            dir_code: self.dir_code,
            drive: self.drive,
            drive_guess: self.drive_guess,
            moves: self.moves,
            later: self.later.len(),
            maybe_moved: self.maybe_moved,
            elsewhere: self.elsewhere.clone(),
            stayed: self.stayed.clone(),
            locations: self.locations.clone(),
        }
    }

    /// Put the line back where it was. An action that runs later, set inside
    /// what ended, is settled by the `cd`s inside it, and the rest of the
    /// line counts against it as it would against one set before.
    pub(crate) fn restore_dir(&mut self, place: Place) {
        let inside = self.later.split_off(place.later);
        for mut later in inside {
            if later.moved_since(self.moves, self.moved) {
                self.move_later(&later);
            } else {
                later.moves = place.moves;
                self.later.push(later);
            }
        }
        self.dir = place.dir;
        self.dir_code = place.dir_code;
        self.drive = place.drive;
        self.drive_guess = place.drive_guess;
        self.moves = place.moves;
        self.maybe_moved = place.maybe_moved;
        self.elsewhere = place.elsewhere;
        self.stayed = place.stayed;
        self.locations = place.locations;
        self.last_stayed.clear();
    }

    /// Record that the line sets or unsets the variable `name`, for `effect`.
    pub(crate) fn set(&mut self, name: &str) {
        if self.kept.on {
            self.kept.sets.push(name.to_string());
        }
    }

    /// Record the variable of a `for` loop, for `effect`.
    pub(crate) fn kept_loop(&mut self, name: &str) {
        if self.kept.on {
            self.kept.loops.push(name.to_string());
        }
    }

    /// Record that the line runs or changes something that is not a unit,
    /// for `effect`.
    pub(crate) fn opaque(&mut self) {
        self.kept.opaque |= self.kept.on;
    }

    /// Record what a wrapper's own options do, for `effect`.
    pub(crate) fn wrapped(&mut self, effect: Kind) {
        match effect {
            Kind::Reads => {}
            Kind::Changes => self.kept.changes |= self.kept.on,
            Kind::Unknown => self.opaque(),
        }
    }

    /// Record that the line sets the variable `name`.
    pub(crate) fn reassign(&mut self, name: &str) {
        let name = name.to_ascii_lowercase();
        if !self.reassigned.contains(&name) {
            self.reassigned.push(name);
        }
    }

    /// Record that a loop or a `read` sets the variable `name`.
    pub(crate) fn loop_variable(&mut self, name: &str) {
        let name = name.to_ascii_lowercase();
        if !self.looped.contains(&name) {
            self.looped.push(name);
        }
    }

    /// Whether a loop or a `read` in the line sets the variable `name`.
    pub(crate) fn looped(&self, name: &str) -> bool {
        self.looped
            .iter()
            .any(|known| known.eq_ignore_ascii_case(name))
    }

    /// Whether the line sets the variable `name` anywhere.
    pub(crate) fn reassigned(&self, name: &str) -> bool {
        self.reassigned
            .iter()
            .any(|known| known.eq_ignore_ascii_case(name))
    }

    /// Whether the line sets, anywhere, a variable (in lower case) that
    /// `pick` says yes to.
    pub(crate) fn reassigned_any(&self, pick: impl Fn(&str) -> bool) -> bool {
        self.reassigned.iter().any(|name| pick(name))
    }

    /// Note the characters a backtick `u{…}` made in a PowerShell string that
    /// PowerShell reads as more than a character when the text runs as code.
    pub(crate) fn note_splitting(&self, made: &[char]) {
        let mut splitting = self.splitting.borrow_mut();
        for c in made {
            if !splitting.contains(c) {
                splitting.push(*c);
            }
        }
    }

    /// Note the text the PowerShell double-quoted string `source` holds, its
    /// expansions standing as `${}`, and whether one of them runs a command
    /// (`$(…)`), or `None` when it cannot be read so.
    pub(crate) fn note_template(&self, source: &str, text: Option<(String, bool)>) {
        self.templates
            .borrow_mut()
            .entry(source.to_string())
            .or_insert(text);
    }

    /// The PowerShell double-quoted string `source`, whose expansions are only
    /// known when it runs, as a template: the text it holds with each
    /// expansion standing as `${}`, which a reader of a database statement
    /// reads as it reads a POSIX shell's (an expansion is a value, and where
    /// a statement starts, a statement only known when it runs). `None` when
    /// `source` is no such string.
    pub(crate) fn template(&self, source: &str) -> Option<Arg> {
        let (text, runs) = self.templates.borrow().get(source).cloned().flatten()?;
        Some(Arg::Template {
            text,
            source: source.into(),
            runs,
        })
    }

    /// Whether `script` holds a character noted by [`Split::note_splitting`]:
    /// run as code, its words are not the ones the guard's reading of the
    /// text finds. The script need not be a whole noted string: one reached
    /// through `cmd /c` or `bash -c` is only part of the string that holds it.
    fn splits_script(&self, script: &str) -> bool {
        let splitting = self.splitting.borrow();
        !splitting.is_empty() && script.chars().any(|c| splitting.contains(&c))
    }

    /// A new pipeline's number; `parent` is the stage of another pipeline it
    /// runs in.
    pub(crate) fn pipeline(&mut self, parent: Option<Stage>) -> usize {
        self.pipelines += 1;
        if let Some(parent) = parent {
            self.parents.insert(self.pipelines, parent);
        }
        self.pipelines
    }

    /// Whether the environment of a program started now may differ from the
    /// one the line shows: an assignment or a wrapper hands it one, or an
    /// earlier unit exported a variable, turned them all on (`set -a`) or
    /// read a file that may set them.
    #[cfg_attr(
        not(feature = "inline"),
        allow(dead_code, reason = "only the reader of inline code asks")
    )]
    pub(crate) fn environment_set(&self) -> bool {
        self.environment > 0 || self.assigned_earlier || self.sets_environment
    }

    /// Whether `$'…'` in the commands being read is an ANSI-C word, whose
    /// escapes make its text (see [`crate::brace::ansi_word`]): in bash and
    /// zsh, and not in dash or ash, nor in csh, tcsh or fish, which read a
    /// `$'` otherwise.
    pub(crate) fn ansi_c_words(&self) -> bool {
        self.dialect.is_none() && !self.plain_sh
    }

    /// Note that a part of the line assigns, reads into or unsets a variable
    /// (`assigned`), for what comes after it and for code that runs later.
    pub(crate) fn note_assigned(&mut self, assigned: bool) {
        self.assigned_earlier |= assigned;
        self.assigned_anywhere |= assigned;
    }

    /// [`Self::environment_set`] for code in a body that runs later (a
    /// loop, a function, a trap): what the line sets anywhere in it, once
    /// the walk is over.
    pub(crate) fn environment_set_later(&self) -> bool {
        self.environment > 0
            || self.assigned_anywhere
            || self.sets_environment
            || self.prefix_calls_function.get().unwrap_or_else(|| {
                let defined: HashSet<&str> = self.functions.iter().map(String::as_str).collect();
                let calls = self.prefix_words.iter().any(|word| {
                    defined.contains(word.as_str()) || (word == "eval" && !defined.is_empty())
                });
                self.prefix_calls_function.set(Some(calls));
                calls
            })
    }

    /// Note a command with an assignment in front of it, of `words`: the
    /// program and the words after it. It sets a variable for a function the
    /// line has defined, or defines further on, when one of the first words
    /// names it (a wrapper, `noglob`, `time`, runs the word after it).
    pub(crate) fn note_prefixed(&mut self, words: &[&str]) {
        // Words that run the word after them, which the shell takes off
        // before the command (`noglob`, `nocorrect`, `-`, `time`), are not
        // counted among the first.
        const MODIFIERS: [&str; 12] = [
            "noglob",
            "nocorrect",
            "-",
            "command",
            "builtin",
            "exec",
            "nohup",
            "nice",
            "time",
            "!",
            "{",
            "--",
        ];
        for word in words
            .iter()
            .filter(|word| !MODIFIERS.contains(word))
            .take(4)
        {
            // `eval` runs a function by the name it is given, one word on.
            if self.defines_function(word) || (*word == "eval" && !self.functions.is_empty()) {
                self.note_assigned(true);
            }
            self.prefix_words.push((*word).to_string());
        }
    }

    /// Note that code is given to an interpreter that the guard does not read
    /// whole: the line is `unknown` unless it has a finding of its own.
    pub(crate) fn unread_code(&mut self, code: &str) {
        if self.unread.is_empty() {
            self.place_unread();
            self.unread.push(Self::unread_finding(code));
        }
    }

    /// What inline code the guard does not read whole comes to.
    pub(crate) fn unread_finding(code: &str) -> Finding {
        Finding {
            rule: Rule::Unknown,
            reason: "runs code the guard does not read fully".to_string(),
            target: Some(inline::shorten(code)),
            instead: None,
        }
    }

    /// Note inline Python read whole that imports a module, run from the
    /// folder the line has moved to (see [`Split::importing`]).
    #[cfg_attr(
        not(feature = "inline"),
        allow(dead_code, reason = "only the reader of inline code notes an import")
    )]
    pub(crate) fn imports(&mut self, code: &str) {
        let place = self.placed_here();
        self.importing.push(Importing {
            dir: self.dir.clone(),
            repeated: self.repeats > 0,
            finding: Self::unread_finding(code),
            place,
            shell: Shell::Posix,
            windows_only: false,
            late: self.bodies > 0,
            folder: true,
        });
    }

    /// Note inline code read whole that imports nothing, in a body that runs
    /// later (a loop, a function, a trap): whether it is read whole is
    /// decided once the line is read, by what the line sets (see
    /// [`Importing::late`]).
    #[cfg_attr(
        not(feature = "inline"),
        allow(dead_code, reason = "only the reader of inline code notes it")
    )]
    pub(crate) fn reads_later(&mut self, code: &str) {
        if self.bodies == 0 {
            return;
        }
        let place = self.placed_here();
        self.importing.push(Importing {
            dir: self.dir.clone(),
            repeated: self.repeats > 0,
            finding: Self::unread_finding(code),
            place,
            shell: Shell::Posix,
            windows_only: false,
            late: true,
            folder: false,
        });
    }

    /// Note a project a runner sets up from its file in `folder` (from where
    /// the line is), whose code it runs: `unknown` when that folder is not
    /// the workspace's, judged with the directories as an import is (see
    /// [`Split::importing`]).
    pub(crate) fn project_file(
        &mut self,
        folder: &Arg,
        program: &str,
        shell: Shell,
        windows_only: bool,
    ) {
        let dir = self.moved_to(self.dir.as_deref(), folder, shell);
        let place = self.placed_here();
        self.importing.push(Importing {
            dir: Some(Rc::new(dir)),
            repeated: false,
            finding: Finding {
                rule: Rule::Unknown,
                reason: "runs code from a project file outside the workspace".to_string(),
                target: Some(format!("{program} {}", folder.text())),
                instead: None,
            },
            place,
            shell,
            windows_only,
            late: false,
            folder: true,
        });
    }

    /// Note the value of the variable `name`, written as `source`, when it is
    /// one Ruby's tools read and holds the folder the line is in (`$PWD`,
    /// `${PWD}`, `~+`, `$(pwd)`, cmd's `%CD%`, `%^CD%`): a value the commands
    /// after it read is the folder it was written in, not where they run, so
    /// when the line moves its folder anywhere, which is only known once the
    /// line is read, it is only known when it runs (see
    /// [`Self::settle_ruby_pwd`]).
    pub(crate) fn note_ruby_pwd(&mut self, name: &str, source: &str) {
        if self.ruby_pwd.is_none() && matters_to_ruby(name) && writes_folder(source) {
            self.ruby_pwd = Some(source.to_string());
        }
    }

    /// [`Self::note_ruby_pwd`] for a word of a command (`env RUBYLIB=$PWD`,
    /// `export RUBYOPT=-r$PWD/x`), `value` as the shell reads it and `source`
    /// as it was written: its name is the one it is read as (`R\UBYOPT`,
    /// `"RUBYLIB"`), and a name only known when it runs (`RUBY$X`) may be any.
    pub(crate) fn note_ruby_pwd_word(&mut self, value: &Arg, source: &str) {
        if !writes_folder(source) || !source.contains('=') {
            return;
        }
        match value.known() {
            Some(text) => {
                if let Some((name, _)) = text.split_once('=') {
                    self.note_ruby_pwd(name.trim_end_matches('+'), source);
                }
            }
            None => {
                if self.ruby_pwd.is_none() {
                    self.ruby_pwd = Some(source.to_string());
                }
            }
        }
    }

    /// Note that a program starts in a folder of its own (`env -C`, `ruby -C`,
    /// `find -execdir`), which moves the folder its commands run in.
    pub(crate) fn starts_elsewhere(&mut self) {
        self.elsewhere_starts += 1;
    }

    /// After the whole line is read: a value of a variable Ruby's tools read
    /// that holds the folder the line is in is only known when it runs if the
    /// line moves its folder anywhere, before it or after it, in a loop, a
    /// function, a wrapper or a script it runs.
    fn settle_ruby_pwd(&mut self) {
        if self.moved > 0 || self.elsewhere_starts > 0 {
            if let Some(value) = self.ruby_pwd.take() {
                self.problem(
                    Rule::Unknown,
                    "sets a variable Ruby reads to a value with the working directory in it, and the line moves its folder",
                    Some(&value),
                );
            }
        }
    }

    /// Whether the line moves to another folder anywhere: `cd`, `pushd`,
    /// `popd`.
    pub(crate) fn ever_moves(&self) -> bool {
        self.moved > 0
    }

    /// Note a word the guard reads as two: one the grammar cut apart at an
    /// escaped blank. Said once for the line.
    pub(crate) fn read_as_two(&mut self, target: Option<&str>) {
        if !std::mem::replace(&mut self.two_said, true) {
            self.problem(Rule::Unknown, "has a word the guard reads as two", target);
        }
    }

    /// The command `unit` read with the values the line gives the variables
    /// it expands in place of them, one reading for each combination of
    /// values: a variable the line sets to a text is that text where the
    /// command expands it. Every value the line gives it is read, wherever in
    /// the line it is set; the command as written is read as well, as a
    /// variable only known when it runs. More readings than a line may make,
    /// and a word read with fewer values than the line gives, are `unknown`.
    pub(crate) fn valued_units(&mut self, unit: &Unit) -> Vec<Unit> {
        // A program a variable names (`x=rm; $x -rf ~`) is read with its
        // values too: its words are put in front of the arguments, and the
        // first word of each copy is the program it runs.
        let program = unit.shell == Shell::Posix && unit.program.is_unknown();
        let whole;
        let unit = if program {
            whole = Unit {
                args: std::iter::once(unit.program.clone())
                    .chain(unit.args.iter().cloned())
                    .collect(),
                lookalikes: Vec::new(),
                words: Worded::default(),
                ..unit.clone()
            };
            &whole
        } else {
            unit
        };
        let copies = self.valued_copies(unit);
        if !program {
            return copies;
        }
        copies
            .into_iter()
            .filter_map(|mut copy| {
                if copy.args.is_empty() {
                    return None;
                }
                copy.program = copy.args.remove(0);
                copy.lookalikes = Vec::new();
                copy.words = Worded::default();
                Some(copy)
            })
            .collect()
    }

    /// The copies of `unit` [`Self::valued_units`] reads, with the values
    /// put in place of the variables its arguments expand.
    fn valued_copies(&mut self, unit: &Unit) -> Vec<Unit> {
        let held = crate::values::held(&self.values, &unit.args);
        if held.lost {
            self.too_many_values(Some(unit.program.text()));
        }
        if held.split_unknown && !std::mem::replace(&mut self.ifs_said, true) {
            self.problem(
                Rule::Unknown,
                "splits a value at characters only known when it runs",
                Some(unit.program.text()),
            );
        }
        let mut copies = Vec::new();
        for group in &held.groups {
            // What reading the command again costs is in the words it comes
            // to once the values are split, so what a line may spend on it is
            // counted in those before any copy is made.
            let readings = group.iter().fold(1_usize, |count, binding| {
                count.saturating_mul(binding.words.len())
            });
            // Each is read split at the default `IFS` and at the ones the
            // line sets.
            let readings = readings.saturating_mul(
                group
                    .first()
                    .map_or(1, |binding| binding.ifs.texts.len() + 1),
            );
            // The bytes are counted before the words: a long value that a command
            // uses many times is copied, and read for its words, in full for
            // each use.
            let bytes = unit.args.iter().fold(0_usize, |count, arg| {
                count.saturating_add(crate::effect::operands::most_bytes(arg, group, readings))
            });
            self.valued_bytes = self.valued_bytes.saturating_add(bytes);
            if self.valued_bytes > MOST_VALUED_BYTES {
                self.too_many_values(Some(unit.program.text()));
                return Vec::new();
            }
            let posix = unit.shell == Shell::Posix;
            let words = unit.args.iter().fold(1_usize, |count, arg| {
                count.saturating_add(crate::effect::operands::most_words(arg, group, posix))
            });
            self.valued_work = self
                .valued_work
                .saturating_add(readings.saturating_mul(words));
            if self.valued_work > MOST_VALUED_WORK {
                self.too_many_values(Some(unit.program.text()));
                return Vec::new();
            }
            let enclosing: Vec<&Binding> = group.iter().collect();
            copies
                .extend(crate::effect::operands::substituted(unit, &enclosing).unwrap_or_default());
        }
        self.valued += copies.len();
        if self.valued > MOST_VALUED {
            self.too_many_values(Some(unit.program.text()));
            return Vec::new();
        }
        copies
    }

    /// Note that the line gives its commands more readings with the values of
    /// their variables than the guard makes, once for the line.
    pub(crate) fn too_many_values(&mut self, target: Option<&str>) {
        if !std::mem::replace(&mut self.valued_said, true) {
            self.problem(
                Rule::Unknown,
                "reads more values of variables than the guard reads",
                target,
            );
        }
    }

    /// Note a word the guard does not spell out: a brace list it cannot read,
    /// or one in a command it reads as written only. Said once for the line.
    pub(crate) fn unspelled(&mut self, target: Option<&str>) {
        if !std::mem::replace(&mut self.unspelled_said, true) {
            self.problem(
                Rule::Unknown,
                "holds a brace list the guard does not spell out",
                target,
            );
        }
    }

    /// Note a finding of `rule` about `target`, as [`Said`] says it.
    pub(crate) fn problem(&mut self, rule: Rule, said: impl Into<Said>, target: Option<&str>) {
        self.place_finding(target);
        self.findings
            .push(said.into().finding(rule, target.map(str::to_string)));
    }

    /// Add `finding` to what splitting found, placed where the walk is.
    #[cfg_attr(
        not(feature = "inline"),
        allow(
            dead_code,
            reason = "only the reader of inline code adds a finding whole"
        )
    )]
    pub(crate) fn add_finding(&mut self, finding: Finding) {
        self.place_finding(None);
        self.findings.push(finding);
    }
}

/// Whether a name may hold code or stand for other names once the shell has
/// it as the working directory: `$(…)`, a backtick, a backslash (`\044(…)`),
/// or a wildcard, which matches a name the line made but did not write out
/// (`*`, `?`, `[`, and an extglob's `+(`, `@(`, `!(`).
fn holds_code(name: &str) -> bool {
    name.contains(['$', '`', '\\', '*', '?', '['])
        || ["+(", "@(", "!("].iter().any(|glob| name.contains(glob))
}

/// Whether `unit` makes the shell keep the physical path as its working
/// directory: `cd -P` and `pushd -P`, `set -P`, `set -o physical`, `shopt -so
/// physical`, and a bash that starts with the same option. Read loosely: an
/// option turned off again still counts.
fn makes_physical(unit: &Unit) -> bool {
    let Some(key) = unit.key() else {
        return false;
    };
    if !matches!(
        key.as_str(),
        "cd" | "chdir" | "pushd" | "set" | "shopt" | "bash" | "sh"
    ) {
        return false;
    }
    has_flag(&unit.args, Some('P'), None)
        || (!matches!(key.as_str(), "cd" | "chdir" | "pushd")
            && unit.args.iter().any(|arg| arg.known() == Some("physical")))
}

/// The drive a cmd unit switches to: `D:` is read as the program `D` given
/// `:`.
fn cmd_drive_switch(unit: &Unit) -> Option<char> {
    let program = unit.program.known()?;
    let mut chars = program.chars();
    let letter = chars.next().filter(char::is_ascii_alphabetic)?;
    (chars.next().is_none() && unit.args.first().and_then(Arg::known) == Some(":"))
        .then_some(letter)
}

/// The folders in `elsewhere` and `stayed` that are not `dir`, each once,
/// and a folder only known when it runs when the line is `adrift` (see
/// [`Unit::others`]).
fn others(dir: Option<&Arg>, elsewhere: &[Dir], stayed: &[Dir], adrift: bool) -> Vec<Dir> {
    let lost = adrift.then(|| {
        Some(Rc::new(Arg::Unknown(
            "where a cd that may have failed left the line".to_string(),
        )))
    });
    let mut folders: Vec<Dir> = Vec::new();
    for folder in elsewhere.iter().chain(stayed).cloned().chain(lost) {
        if !same_folder(folder.as_deref(), dir)
            && !folders
                .iter()
                .any(|known| same_folder(known.as_deref(), folder.as_deref()))
        {
            folders.push(folder);
        }
    }
    folders
}

/// Add `folder` to `folders` unless it is there already, or is only known
/// when it runs (a loop's or a body's folder only known when it runs stands
/// for every one), and while they are fewer than [`MAX_ELSEWHERE`].
fn add_folder(folders: &mut Vec<Dir>, folder: &Dir) {
    let unknown = folder
        .as_deref()
        .is_some_and(|folder| folder.known().is_none());
    let known = folders
        .iter()
        .filter(|known| known.as_deref().is_none_or(|known| known.known().is_some()))
        .count();
    if !unknown
        && known < MAX_ELSEWHERE
        && !folders
            .iter()
            .any(|known| same_folder(known.as_deref(), folder.as_deref()))
    {
        folders.push(folder.clone());
    }
}

/// The ranges of indices `bodies` cover, each once and in order, with the
/// folders of every body that holds it: bodies nest, so each one's folders
/// are joined with those of the one around it once, and an index is read
/// once however deep it is (at most [`MAX_ELSEWHERE`] known folders, and the
/// one only known when it runs, each).
fn spread(bodies: impl Iterator<Item = (Range<usize>, Vec<Dir>)>) -> Vec<(Range<usize>, Folders)> {
    let mut bodies: Vec<_> = bodies.filter(|(range, _)| !range.is_empty()).collect();
    bodies.sort_by_key(|(range, _)| (range.start, std::cmp::Reverse(range.end)));
    let mut spread = Vec::new();
    let mut open: Vec<(usize, Folders)> = Vec::new();
    let mut at = 0;
    let mut close = |open: &mut Vec<(usize, Folders)>, upto: usize, at: &mut usize| {
        while let Some((end, folders)) = open.last() {
            let stop = (*end).min(upto);
            if *at < stop {
                spread.push((*at..stop, Rc::clone(folders)));
                *at = stop;
            }
            if *end > upto {
                break;
            }
            open.pop();
        }
    };
    for (range, own) in bodies {
        close(&mut open, range.start, &mut at);
        at = at.max(range.start);
        let mut folders = open
            .last()
            .map_or_else(Vec::new, |(_, outer)| outer.as_ref().clone());
        for folder in own {
            if folder
                .as_deref()
                .is_some_and(|folder| folder.known().is_none())
            {
                if !folders
                    .iter()
                    .any(|known| same_folder(known.as_deref(), folder.as_deref()))
                {
                    folders.push(folder);
                }
            } else {
                add_folder(&mut folders, &folder);
            }
        }
        open.push((range.end, Rc::new(folders)));
    }
    close(&mut open, usize::MAX, &mut at);
    spread
}

/// A folder the line is in: `None` where the line began, else the folder a
/// `cd` moved to. Shared, not copied: every unit after a `cd` holds the
/// folder it is in, and a folder only known when it runs keeps its whole
/// text (a path of 30 KB, which no `cd` follows), so a copy per unit made the
/// memory of a line grow with the square of its length.
pub(crate) type Dir = Option<Rc<Arg>>;

/// The folders a unit may run again from (see [`Unit::rerun`]), shared by
/// every unit of a body.
pub(crate) type Folders = Rc<Vec<Dir>>;

/// Where a pass of a loop or a call of a function before a unit may have
/// left the line (see [`Unit::again`]).
const AGAIN: &str = "where a pass or a call before it left the line";

/// Whether `a` and `b` are the same folder to judge a path from: the same
/// one, or two only known when they run, from which every relative path is
/// only known when it runs too, whatever their text says.
fn same_folder(a: Option<&Arg>, b: Option<&Arg>) -> bool {
    a == b || matches!((a, b), (Some(a), Some(b)) if a.known().is_none() && b.known().is_none())
}

/// The folder `folder` names, with the `..` a `cd` folds folded under the
/// rules of `folds`, the shell whose spelling it is (`None`: not folded), so
/// two spellings of one folder compare equal, as do any two only known when
/// they run; `None` is where the line began.
fn folder_key(folder: Option<&Arg>, folds: Option<Shell>) -> Option<Cow<'_, Arg>> {
    match (folder, folds) {
        // Every folder only known when it runs is one (see [`same_folder`]).
        (Some(folder), _) if folder.known().is_none() => {
            Some(Cow::Owned(Arg::Unknown(String::new())))
        }
        (Some(Arg::Known(text)), Some(shell)) if text.contains("..") => {
            match fold_dots(text, shell) {
                Some(folded) if matches!(folded.as_str(), "" | ".") => None,
                Some(folded) => Some(Cow::Owned(Arg::Known(folded))),
                None => folder.map(Cow::Borrowed),
            }
        }
        _ => folder.map(Cow::Borrowed),
    }
}

/// Whether `unit` may turn on bash's `cdable_vars` or zsh's `cdablevars`
/// (`shopt -s cdable_vars`, `setopt CDABLE_VARS`, `set -o cdablevars`,
/// `unsetopt nocdablevars`): any word that names it, however zsh spells it,
/// whichever way it is switched, or an option only known when it runs.
fn cdable(unit: &Unit) -> bool {
    let Some(key) = unit.key() else {
        return false;
    };
    if !matches!(key.as_str(), "shopt" | "setopt" | "unsetopt" | "set") {
        return false;
    }
    unit.args.iter().any(|arg| match arg.known() {
        Some(text) => {
            let name: String = text
                .chars()
                .filter(|c| *c != '_')
                .collect::<String>()
                .to_ascii_lowercase();
            let name = name.trim_start_matches(['-', '+']);
            matches!(name, "cdablevars" | "nocdablevars")
        }
        None => key != "set",
    })
}

/// Whether `unit` is a PowerShell cmdlet that sets a variable, or an item
/// of the `Variable:` drive, by its name, and names
/// `$PSDefaultParameterValues` (`Set-Variable PSDefaultParameterValues
/// @{…}`, `Set-Item Variable:PSDefaultParameterValues $d`): see
/// [`Split::defaults`].
fn names_defaults(unit: &Unit) -> bool {
    let Some(key) = unit.key() else {
        return false;
    };
    if !matches!(
        key.as_str(),
        "set-variable"
            | "sv"
            | "set"
            | "new-variable"
            | "nv"
            | "set-item"
            | "si"
            | "new-item"
            | "ni"
    ) {
        return false;
    }
    unit.args.iter().any(|arg| {
        arg.text()
            .to_ascii_lowercase()
            .contains("psdefaultparametervalues")
    })
}

/// Where a POSIX `cd` or `pushd` to `target` goes when the line sets
/// `CDPATH`: a relative name that does not start with `.` or `..` is looked
/// up in each folder `CDPATH` names before the working folder, so it goes to
/// a place only known when it runs. So it does with `cdable_vars` on (see
/// [`Split::cdable`]), which takes a name that is not a folder for a
/// variable that holds one.
fn by_cdpath(unit: &Unit, target: Arg) -> Arg {
    let searched = (unit.autocd || matches!(unit.key().as_deref(), Some("cd" | "chdir" | "pushd")))
        && target.known().is_some_and(|text| {
            let first = text.split('/').next().unwrap_or_default();
            !text.is_empty() && !matches!(first, "" | "." | "..") && !text.starts_with('~')
        });
    match target {
        Arg::Known(text) if searched => Arg::Unknown(text),
        other => other,
    }
}

/// Whether a `cd` to `target` only steps up (`..`, `../..`) or stays (`.`):
/// it goes back through folders the shell came through, so it is taken as
/// run (see [`Split::stayed`]).
fn steps_up(target: &Arg, shell: Shell) -> bool {
    let separators: &[char] = if shell == Shell::Posix {
        &['/']
    } else {
        &['/', '\\']
    };
    target.known().is_some_and(|text| {
        !text.is_empty()
            && text
                .split(separators)
                .all(|step| matches!(step, "" | "." | ".."))
            && !text.starts_with(separators)
    })
}

/// Whether a `cd` to `target` goes to a whole path the line writes out,
/// wherever it starts from: `/srv/app` or `~/app` in a POSIX shell, `C:\app`
/// in PowerShell and cmd.
fn whole_path(target: &Arg, shell: Shell) -> bool {
    target.known().is_some_and(|text| match shell {
        Shell::Posix => text.starts_with('/') || text == "~" || text.starts_with("~/"),
        Shell::PowerShell | Shell::Cmd => {
            let bytes = text.as_bytes();
            bytes.len() >= 3
                && bytes[0].is_ascii_alphabetic()
                && bytes[1] == b':'
                && matches!(bytes[2], b'\\' | b'/')
        }
    })
}

/// Whether a name follows a `..` in the POSIX path `text`.
fn names_after_dots(text: &str) -> bool {
    text.split('/')
        .skip_while(|part| *part != "..")
        .any(|part| !matches!(part, "" | "." | ".."))
}

/// Whether the folder `text`, the `cd`s joined, is spelt longer than
/// [`MAX_DIR_LEN`] or deeper than [`MAX_DIR_PARTS`].
fn too_long(text: &str) -> bool {
    text.len() > MAX_DIR_LEN || text.matches(['/', '\\']).count() > MAX_DIR_PARTS
}

/// `text`, a folder the `cd`s joined, with each `..` after a name folded
/// into it (`a/b/../..` is `.`), as a `cd` folds it, and each empty part
/// past the first dropped. The part after a root (`/`, `C:`, `~`) is not
/// folded, so the folder stays one below it. `None` for a text the walk does
/// not fold: one that starts with two separators (`\\server\share`, `//x`)
/// or names a provider path (`a::b`).
fn fold_dots(text: &str, shell: Shell) -> Option<String> {
    let separator = |c: char| c == '/' || (shell != Shell::Posix && c == '\\');
    let mut chars = text.chars();
    if text.contains("::")
        || (chars.next().is_some_and(separator) && chars.next().is_some_and(separator))
    {
        return None;
    }
    // Each part, with the separator written before it.
    let mut parts: Vec<(Option<char>, &str)> = Vec::new();
    let (mut start, mut before) = (0, None);
    for (at, c) in text.char_indices().filter(|(_, c)| separator(*c)) {
        parts.push((before, &text[start..at]));
        (start, before) = (at + c.len_utf8(), Some(c));
    }
    parts.push((before, &text[start..]));
    let root = parts
        .first()
        .is_some_and(|(_, part)| part.is_empty() || part.contains([':', '~']));
    let folds = |part: &str| {
        !matches!(part, "" | "." | "..") && !part.contains(['~', ':', '$', '*', '?', '[', '{', '`'])
    };
    let mut kept: Vec<(Option<char>, &str)> = Vec::with_capacity(parts.len());
    for (at, (before, part)) in parts.into_iter().enumerate() {
        if at > 0 && part.is_empty() {
            continue;
        }
        let after_root = root && kept.len() == 1;
        if part == ".." && !after_root && kept.last().is_some_and(|(_, last)| folds(last)) {
            kept.pop();
        } else {
            kept.push((before, part));
        }
    }
    let mut folded = String::with_capacity(text.len());
    for (at, (before, part)) in kept.into_iter().enumerate() {
        if at > 0 {
            folded.push(before.unwrap_or('/'));
        }
        folded.push_str(part);
    }
    if folded.is_empty() {
        folded.push('.');
    }
    Some(folded)
}

/// Where a `cd` (`pushd`, `Set-Location`) moves to, when `unit` is one.
pub(crate) fn moves_to(unit: &Unit) -> Option<Arg> {
    // What a package runner starts is a program (`npx cd src`), not the
    // shell's builtin: it cannot move the shell.
    if unit
        .wrappers
        .iter()
        .any(|wrapper| crate::launch::RUNNERS.contains(&wrapper.as_str()))
    {
        return None;
    }
    // A block or a script run by a name only known when it runs may hold a
    // `cd` of the session.
    if unit.relocates {
        return Some(Arg::Unknown(unit.program.text().to_string()));
    }
    let program = unit.program.known()?;
    // zsh's `autocd` runs a command of one word as a `cd` to it.
    if unit.autocd {
        return Some(Arg::Known(program.to_string()));
    }
    let lower = program.to_ascii_lowercase();
    // `D:` moves to another drive, whose current folder the line does not
    // show: cmd reads it as the program `D` given `:`, PowerShell as a
    // function named `D:`.
    let drive = match unit.shell {
        Shell::Cmd => cmd_drive_switch(unit).is_some(),
        Shell::PowerShell => {
            lower.len() == 2
                && lower.ends_with(':')
                && lower.starts_with(|c: char| c.is_ascii_alphabetic())
        }
        Shell::Posix => false,
    };
    if drive {
        return Some(Arg::Unknown(format!("{}:", &lower[..1])));
    }
    // `cd..` and `cd\`: cmd and PowerShell read them as one program name.
    // A cmd name that names a program file (`cd.\a\b.bat`) is that file,
    // which runs and leaves the line where it was.
    if unit.shell == Shell::PowerShell
        || (unit.shell == Shell::Cmd && !crate::cmd::names_program(program))
    {
        for verb in ["chdir", "cd"] {
            if lower
                .strip_prefix(verb)
                .is_some_and(|rest| rest.starts_with(['.', '\\', '/']))
            {
                return Some(Arg::Known(program[verb.len()..].to_string()));
            }
        }
    }
    let key = unit.key()?;
    match (unit.shell, key.as_str()) {
        (Shell::Posix, "cd" | "chdir") => match operands(&unit.args, &[]).first() {
            Some(Arg::Known(dash)) if dash == "-" => Some(Arg::Unknown(dash.clone())),
            // A directory stack entry is a folder only known when it runs.
            Some(Arg::Known(entry)) if crate::path::stack_home(entry).is_some() => {
                Some(Arg::Unknown(entry.clone()))
            }
            Some(target) => Some((*target).clone()),
            None => Some(Arg::Known("~".to_string())),
        },
        (Shell::Posix, "pushd") => pushd_target(&unit.args, &key),
        (Shell::Posix | Shell::Cmd, "popd") | (Shell::PowerShell, "pop-location") => {
            Some(Arg::Unknown(key))
        }
        (Shell::Cmd, "cd" | "chdir" | "pushd") => {
            plain(&unit.args).first().map(|target| (*target).clone())
        }
        (Shell::PowerShell, "set-location" | "push-location") => location_target(unit, key),
        // A string the line writes out is read as a script run in the
        // session (see `launch`), whose `cd` moves the line; any other may
        // hold one the guard does not see.
        (Shell::PowerShell, "invoke-expression") => {
            let params = crate::powershell::Params::read(&unit.args);
            match params
                .values(&["command"])
                .first()
                .or(params.positional.first())
            {
                Some(Arg::Known(_)) if !unit.downloaded => None,
                Some(script) => Some(Arg::Unknown(script.text().to_string())),
                None => Some(Arg::Unknown(key)),
            }
        }
        _ => None,
    }
}

/// Where a PowerShell `Set-Location` or `Push-Location` moves to, `None`
/// when it does not move: read by their own parameters, so the value of
/// `-StackName` is not the folder. `--` ends the parameters, so it is not
/// the path: `cd -- -` is the history step and `cd -- X` goes to X. With no
/// path, a stage after the first takes it from the pipeline; the first
/// `Set-Location` goes home, a `Set-Location -StackName` only picks the stack
/// `Pop-Location` takes from, and a `Push-Location` saves where the line is
/// and stays there.
fn location_target(unit: &Unit, key: String) -> Option<Arg> {
    let params = crate::powershell::Params::cmdlet(&unit.args, &crate::powershell::LOCATION);
    let mut positional = params.positional.iter().copied();
    let end = params
        .positional
        .iter()
        .position(|arg| arg.known() == Some("--"));
    let first = match end {
        Some(0) => positional.nth(1),
        _ => positional.next(),
    };
    let target = params
        .values(&["path", "literalpath"])
        .first()
        .copied()
        .or(first)
        .map(|target| match target {
            // PowerShell 6.2+ reads `-` and `+` as a step back or forward in
            // location history, not a folder.
            Arg::Known(step) if step == "-" || step == "+" => Arg::Unknown(step.clone()),
            other => other.clone(),
        });
    if target.is_some() {
        return target;
    }
    if unit.stage.is_some_and(|stage| stage.index > 0) {
        Some(Arg::Unknown(key))
    } else if key == "push-location" || params.has(&["stackname"]) {
        None
    } else {
        Some(Arg::Known("~".to_string()))
    }
}

/// Whether `unit`, a PowerShell command whose name is `key`, sets an alias
/// that may stand in for a location cmdlet: one named as one (`Set-Alias
/// popd Get-Date`), one that stands for one under another name, or one whose
/// name is only known when it runs (`Set-Alias $n …`, `Import-Alias`).
fn renames_location(unit: &Unit, key: &str) -> bool {
    match key {
        "set-alias" | "new-alias" | "sal" | "nal" => unit.args.iter().any(|arg| match arg {
            Arg::Known(word) => crate::powershell::names_location(word),
            _ => true,
        }),
        "import-alias" | "ipal" => true,
        _ => false,
    }
}

/// Where a POSIX `pushd` moves to, `None` when it does not move.
///
/// Its options come before the folder, as `cd`'s do: `-n` (the stack is
/// changed and the shell stays where it is), and `-L` and `-P` (how a link
/// in the folder is followed, which a shell may take and another refuse:
/// read as taken). Neither is the folder. What names no folder is not
/// guessed at: `pushd` alone swaps the top of the stack, `pushd +1` and
/// `pushd -1` rotate it, `-` goes back, and an option the guard does not
/// know (`-q`, `--help`) or a word only known when the line runs may be
/// any of them, so the folder is only known when it runs. `--` ends the
/// options.
fn pushd_target(args: &[Arg], key: &str) -> Option<Arg> {
    let mut stays = false;
    let mut rest = args.iter();
    // What the line moves to when `word` is the last the guard reads: not
    // at all after `-n`, else to `word`.
    let then = |stays: bool, word: Arg| (!stays).then_some(word);
    while let Some(arg) = rest.next() {
        let Some(text) = arg.known() else {
            return then(stays, Arg::Unknown(arg.text().to_string()));
        };
        if text == "--" {
            let folder = rest.next().cloned();
            return then(
                stays,
                folder.unwrap_or_else(|| Arg::Unknown(key.to_string())),
            );
        }
        let flags = text.strip_prefix('-').filter(|flags| !flags.is_empty());
        if flags.is_some_and(|flags| flags.chars().all(|c| matches!(c, 'n' | 'L' | 'P'))) {
            stays |= flags.is_some_and(|flags| flags.contains('n'));
        } else if text.starts_with(['-', '+']) {
            // A stack index, `-` (the folder before), or an option unknown.
            return then(stays, Arg::Unknown(text.to_string()));
        } else if crate::path::stack_home(text).is_some() {
            return then(stays, Arg::Unknown(text.to_string()));
        } else {
            return then(stays, arg.clone());
        }
    }
    then(stays, Arg::Unknown(key.to_string()))
}

/// How deep shells may start shells (`bash -c "sh -c '…'"`) before the line
/// is too nested to read.
pub(crate) const MAX_DEPTH: usize = 8;

/// How deep a parse tree is walked before the line is too nested to read:
/// walking deeper would risk overflowing the stack.
pub(crate) const MAX_TREE_DEPTH: usize = 400;

/// How many of the line's levels (see [`MAX_TREE_DEPTH`]) may be above inline
/// code for it to be read: the code reader walks its own tree, up to as many
/// levels again, with the line's frames under it.
#[cfg(feature = "inline")]
pub(crate) const MAX_LEVELS_ABOVE_CODE: usize = MAX_TREE_DEPTH / 4;

/// The longest line read: past it, the line is not read at all.
pub(crate) const MAX_LEN: usize = 64 * 1024;

/// The most nested script text read for one line, in bytes, with the parts
/// of the line read again (see [`read_again`]): past it, the line is
/// unreadable. A nested script is read once for each time the line starts
/// it, so this bounds the work whatever the nesting does. It is a
/// few times the longest line, which a plain line never nears.
const MAX_NESTED_READ: usize = 4 * MAX_LEN;

/// How much the grammars' lexers may read for a line before the parse is
/// stopped and the text is unreadable: [`MAX_LEXED_BASE`] bytes, and
/// [`MAX_LEXED`] times the text parsed for the line (its scripts and inline
/// code too), in the bytes the grammar is handed: [`LEXED_PIECE`] at a time,
/// so what its lexer reads, again or for the first time, is counted to
/// within a piece. That needs no clock, so the answer is the same on every
/// machine.
///
/// A line a person or an agent writes is read once or twice over, and a few
/// shapes a few hundred times over a short text (cmd's chain of 400
/// commands, its brackets 400 deep, a here-document after a long group):
/// under a megabyte. The noise that stalls a grammar goes back over the rest
/// of the line at every token, and reads gigabytes at the length limit (a
/// lexer reads a megabyte in a few milliseconds).
pub(crate) const MAX_LEXED: usize = 32;

/// See [`MAX_LEXED`].
pub(crate) const MAX_LEXED_BASE: usize = 4 * 1024 * 1024;

/// The most bytes the grammar is handed at once (more only to end where a
/// character does): see [`MAX_LEXED`].
pub(crate) const LEXED_PIECE: usize = 256;

/// How many times the POSIX and PowerShell grammars may start to recover
/// from an error in a line before the parse is stopped and the line is
/// unreadable, as the grammar's log says (`resume version`, see
/// [`Recovery::Counted`]). Each start tries every token the grammar knows as
/// a missing one, with every reduction that token allows: up to some tens of
/// microseconds in PowerShell, whose grammar has hundreds of tokens and a
/// dozen levels of expression, so noise that recovers at every token (`${a}`
/// or `1 2 ` repeated) took half a second at the length limit while it read
/// no more text, and took no more steps, than a plain line. A line with any
/// error is unreadable already; past this many only the findings beside the
/// errors are lost. A line people write recovers a few times, if at all.
const MAX_RECOVERIES: usize = 256;

/// How many of the reports of its progress the POSIX and PowerShell grammars
/// make (one each 100 steps of the parser) a line's parses may take without
/// the log that counts recoveries (see [`parse`]). The log has an entry for
/// each character and each step, and made the lines that read the same 30 to
/// 70 per cent slower; a line people write takes a few hundred steps, and
/// one of some kilobytes fits. Without the log nothing counts recoveries, so
/// these steps are what noise can cost before the log is kept: each step
/// recovers from an error at most a few times, and the noisiest measured,
/// PowerShell's `1 2 ` and `-a ` repeated, took about 0.4 ms for each 100,
/// so these take at most some tens of milliseconds, and the run stops at the
/// first report that says the parse is in error.
const MAX_QUIET: usize = 32;

/// How many characters the lexers of the grammars whose recoveries are
/// counted may move over for a line before the parse is stopped and the line
/// is unreadable: [`MAX_SCANNED_BASE`], and [`MAX_SCANNED`] times the text
/// parsed for the line, as the grammar's log says (one entry for each
/// character the lexer moves over, again or for the first time). The log
/// that counts recoveries makes each character dearer to read, so these
/// grammars are held to less than what [`MAX_LEXED`] allows: their real
/// shapes move over a few times the text at most (a double-quoted `${` 400
/// deep, 160 KiB), where noise that goes back over the rest of the line at
/// every token moves over gigabytes.
const MAX_SCANNED: usize = 4;

/// See [`MAX_SCANNED`].
const MAX_SCANNED_BASE: usize = 512 * 1024;

/// Whether the grammar a text is parsed with has its recoveries from errors
/// counted (see [`MAX_RECOVERIES`]).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Recovery {
    /// cmd's grammar: it has few tokens and recovers in microseconds, and
    /// what makes it slow is its lexer going back over the line, which
    /// [`MAX_LEXED`] stops. The log that counts would make every character
    /// it reads several times dearer, and its real shapes read hundreds of
    /// times their text (a chain of 400 commands), so it is not kept.
    Cheap,
    /// The POSIX and PowerShell grammars: the parse keeps the grammar's log,
    /// counts the recoveries it starts and the characters its lexer moves
    /// over, and stops past [`MAX_RECOVERIES`] or [`MAX_SCANNED`].
    Counted,
}

/// The most folders a redirect is placed from for the calls it covers to
/// functions that move the line: each is a place the redirect is judged
/// from, and a line that calls more than this many (each from another
/// folder) under one redirect is unknown, not read from them all.
const MAX_CALL_STARTS: usize = 32;

/// The most other folders the line is kept as maybe being in (see
/// [`Split::elsewhere`]): each is a folder a run of a file the line wrote is
/// judged from, and past this many the line may be anywhere, so such a run is
/// unknown.
const MAX_ELSEWHERE: usize = 8;

/// The longest spelling of the folder the line is in that is followed (the
/// `cd`s joined, `a/b/../c`), in bytes and in separators. Every path the rules
/// read after a `cd` is read from that folder, so its length is paid once for
/// each, and a line that went one folder down at every `cd` would pay for all
/// its `cd`s again at every path. A spelling past either is folded as a `cd`
/// folds it, each `..` after a name taken off with the name (`a/../a/..` is
/// `.`), so going down and back up costs nothing; past either still, or when
/// a `cd` may have followed a link physically (`cd -P`, `cd link/../etc`), the
/// folder is only known when it runs. 1,024 bytes is the longest path macOS
/// opens (`PATH_MAX`), and no real folder is 128 deep.
const MAX_DIR_LEN: usize = 1024;

/// See [`MAX_DIR_LEN`].
const MAX_DIR_PARTS: usize = 128;

/// The most functions that move the line or whose definition is redirected
/// that a line may define (a name defined again counts again, kept or
/// replaced) before the line is unknown instead of placed call by call from
/// where each function was defined: a line that defines more is not one a
/// person wrote to be read call by call, and it bounds what a call has to
/// look through.
const MAX_MOVING_FUNCTIONS: usize = 256;

/// zsh's builtins and reserved words: with `autocd` on, a command of one
/// of these names runs as itself, never as a `cd` (see [`Split::autocd`]).
const ZSH_BUILTINS: &[&str] = &[
    "-",
    ".",
    ":",
    "[",
    "[[",
    "]]",
    "{",
    "}",
    "!",
    "alias",
    "autoload",
    "bg",
    "bindkey",
    "break",
    "builtin",
    "bye",
    "case",
    "cd",
    "chdir",
    "command",
    "continue",
    "coproc",
    "declare",
    "dirs",
    "disable",
    "disown",
    "do",
    "done",
    "echo",
    "echotc",
    "echoti",
    "elif",
    "else",
    "emulate",
    "enable",
    "end",
    "esac",
    "eval",
    "exec",
    "exit",
    "export",
    "false",
    "fc",
    "fg",
    "fi",
    "float",
    "for",
    "foreach",
    "function",
    "functions",
    "getln",
    "getopts",
    "hash",
    "history",
    "if",
    "integer",
    "jobs",
    "kill",
    "let",
    "limit",
    "local",
    "logout",
    "noglob",
    "nocorrect",
    "popd",
    "print",
    "printf",
    "pushd",
    "pushln",
    "pwd",
    "r",
    "read",
    "readonly",
    "rehash",
    "repeat",
    "return",
    "sched",
    "select",
    "set",
    "setopt",
    "shift",
    "source",
    "suspend",
    "test",
    "then",
    "time",
    "times",
    "trap",
    "true",
    "type",
    "typeset",
    "ulimit",
    "umask",
    "unalias",
    "unfunction",
    "unhash",
    "unlimit",
    "unset",
    "unsetopt",
    "until",
    "wait",
    "whence",
    "where",
    "which",
    "while",
];

/// The most words the uses of aliases on one line take from the aliases'
/// commands, each use the words of the command it runs: as many as the
/// longest line holds. Past them, a use is not expanded and the line is
/// unreadable, so a long alias used many times is not read again for each
/// use.
pub(crate) const MAX_ALIAS_WORDS: usize = MAX_LEN / 2;

/// The most bodies kept apart for one function or alias name (see
/// [`Split::body`]): a name defined again runs the last definition, or one of
/// those before it when a later one may not have run. Each body a call may
/// run is followed for the secrets it reads and sends, so the work a line
/// can make stays bounded however often it defines one name; the ones before
/// are kept together, as one range that holds them all.
const MAX_BODIES: usize = 4;

/// Where a line runs: the drive its working directory is on, the drive its
/// home is on, and whether the caller names a root of Git Bash or Cygwin as a
/// mount of the drives.
pub(crate) type Host = (Option<char>, Option<char>, bool);

/// [`split_on`] a host that names no mount.
pub(crate) fn split(
    command: &str,
    shell: Shell,
    (drive, home_drive): (Option<char>, Option<char>),
    effect: bool,
    places: bool,
) -> Split {
    split_on(command, shell, (drive, home_drive, false), effect, places)
}

/// Split `command`, started on the drive `drive` with home on `home_drive`;
/// `effect` says it is also read for [`crate::effect`], and `places` that it
/// keeps where each part of it is, for [`crate::locate`].
pub(crate) fn split_on(
    command: &str,
    shell: Shell,
    host: Host,
    effect: bool,
    places: bool,
) -> Split {
    let mut split = Split::default();
    if places {
        split.placing = Some(Box::new(Placing::new(command.len())));
    }
    start(&mut split, false, host);
    split.line_len = command.len();
    split.extensions_off = crate::cmd::extensions_off(command);
    split.kept.on = effect;
    script(&mut split, command, shell, 0);
    // How the grammar read the line in this first read: a read again starts
    // a fresh `Split`, and this is what `testing::grammar` gives.
    #[cfg(feature = "__testing")]
    let first = split.grammar;
    if split.psdrive {
        // A drive the line makes may be entered before the text that makes
        // it (a function body, a loop), so read the line again knowing it.
        start(&mut split, true, host);
        split.line_len = command.len();
        script(&mut split, command, shell, 0);
    }
    // A function body or a loop may run after the line turns `extendedglob`
    // or `autocd` on, wherever it is written: read the line again, reading
    // their words with it on.
    if (split.ever_extended || split.ever_autocd)
        && !(split.in_body.is_empty()
            && split.write_in_body.is_empty()
            && split.read_in_body.is_empty())
    {
        start_again_extended(&mut split);
        split.line_len = command.len();
        script(&mut split, command, shell, 0);
    }
    #[cfg(feature = "__testing")]
    {
        split.grammar = first;
    }
    split.hide_bodies();
    split.settle_later();
    split.settle_bodies();
    split.settle_functions();
    split.settle_pwd();
    split.settle_ruby_pwd();
    split
}

impl Split {
    /// The bytes the grammars' lexers were handed for the line, and the
    /// bytes of text the grammars parsed for it, in its last read: what
    /// [`MAX_LEXED`] holds a line to. Only the shell guard's tests read it
    /// (the `__testing` feature): the guard keeps these counts whatever the
    /// feature, and this changes nothing it does.
    #[cfg(feature = "__testing")]
    pub(crate) fn lexed(&self) -> (usize, usize) {
        (self.lexed, self.parsed)
    }

    /// Keep whether `tree`, the grammar's first reading of a script `depth`
    /// levels deep, has an error, when it is the line itself (depth 0) and
    /// the first reading of it. Only the `__testing` feature keeps it, for
    /// `testing::grammar`; without it this does nothing.
    /// It says whether this call kept it (always `false` without the
    /// feature).
    pub(crate) fn note_grammar(&mut self, depth: usize, tree: &tree_sitter::Tree) -> bool {
        #[cfg(feature = "__testing")]
        if depth == 0 {
            let first = self.grammar.is_none();
            self.grammar.get_or_insert(if tree.root_node().has_error() {
                Parsed::Error
            } else {
                Parsed::Whole
            });
            return first;
        }
        #[cfg(not(feature = "__testing"))]
        let _ = (depth, tree);
        false
    }

    /// Keep that the first reading of the line, which [`Self::note_grammar`]
    /// kept with an error, was read again with its variable paths quoted
    /// and that reading was whole, every word it quoted a command's
    /// argument: the guard reads the line in full. Only the `__testing`
    /// feature keeps it, for `testing::grammar`; without it this does
    /// nothing.
    pub(crate) fn note_quoted(&mut self) {
        #[cfg(feature = "__testing")]
        {
            self.grammar = Some(Parsed::Quoted);
        }
    }

    /// What [`Self::note_grammar`] kept: `None` when the line itself was
    /// never handed to its grammar.
    #[cfg(feature = "__testing")]
    pub(crate) fn grammar(&self) -> Option<Parsed> {
        self.grammar
    }
}

/// Whether `unit` may change the environment of the programs after it: it
/// exports a variable, turns them all on (`set -a`), reads a file that may
/// set them, or changes what a program's name stands for (an alias, a path
/// `hash` remembers, a builtin `enable` loads or turns off).
fn sets_environment(unit: &Unit) -> bool {
    unit.key().is_some_and(|key| {
        matches!(
            key.as_str(),
            "export"
                | "declare"
                | "typeset"
                | "readonly"
                | "local"
                | "set"
                | "source"
                | "."
                | "read"
                | "let"
                | "mapfile"
                | "readarray"
                | "getopts"
                | "alias"
                | "unalias"
                | "hash"
                | "enable"
        ) || (key == "printf"
            && unit
                .args
                .iter()
                .filter_map(Arg::known)
                .any(|arg| arg.strip_prefix("-v").is_some()))
    })
}

/// Start `split` afresh for a read of the line from the drive `drive` with
/// home on `home_drive`; `psdrive` says the read knows the drives the line
/// makes. A function of its own, as [`start_again_extended`] is, so that the
/// `Split` it builds is not held on the stack while [`split`] reads the line:
/// the walk of a deeply nested line needs all of it.
#[inline(never)]
fn start(split: &mut Split, psdrive: bool, (drive, home_drive, mounted): Host) {
    let placing = split
        .placing
        .as_deref()
        .map(|placing| Box::new(placing.again()));
    *split = Split {
        drive,
        home_drive,
        windows: drive.is_some() || home_drive.is_some(),
        mounted,
        psdrive,
        placing,
        ..Split::default()
    };
}

/// Clear `split` for a second read of the line that reads the words of its
/// function bodies and loops with `extendedglob` on, and their commands of
/// one word with `autocd` on, whichever the line turns on, keeping what it was
/// started with. A function of its own, so that the `Split` it builds is
/// not held on the stack while [`split`] reads the line: the walk of a
/// deeply nested line needs all of it.
#[inline(never)]
fn start_again_extended(split: &mut Split) {
    let fresh = Split {
        psdrive: split.psdrive,
        extended_bodies: split.ever_extended,
        autocd_bodies: split.ever_autocd,
        drive: split.drive,
        home_drive: split.home_drive,
        windows: split.windows,
        mounted: split.mounted,
        ..Split::default()
    };
    let effect = split.kept.on;
    let placing = split
        .placing
        .as_deref()
        .map(|placing| Box::new(placing.again()));
    *split = fresh;
    split.kept.on = effect;
    split.placing = placing;
}

/// Whether `text`, a script or inline code `depth` levels deep, may be read:
/// not nested too deeply, not too long, and not the one that takes the
/// line past the budget of nested text. A finding says why when not.
pub(crate) fn within_limits(split: &mut Split, text: &str, depth: usize) -> bool {
    if depth > MAX_DEPTH {
        split.problem(
            Rule::Unreadable,
            "starts shells inside shells too deeply to read",
            None,
        );
        return false;
    }
    if text.len() > MAX_LEN {
        split.problem(Rule::Unreadable, "is too long to read", None);
        return false;
    }
    depth == 0 || read_again(split, text, "starts too many scripts to read")
}

/// Why the caller's line, run by `shell`, reads another way than its text:
/// a NUL, which no program can be handed in an argument and a shell fed by
/// its input drops, in any shell; or, in a POSIX shell, a control
/// character a terminal acts on before the shell sees the line when the
/// line is typed into one, wherever it stands (a terminal does not know
/// quotes): every C0 control character but a tab and a line break (a
/// carriage return only before a line feed, where it ends the line), and
/// DEL. `\x15` makes the terminal drop what came before it on the line,
/// `\x08` and DEL erase, `\x17` erases a
/// word, `\x03` and `\x1a` stop the command, `\x04` ends the input, `\x16`
/// quotes the next character, a lone `\r` is a line break, and `\x1b`
/// starts the sequences an editing shell reads as keys. `None` for a line
/// with none of them.
fn controlled(text: &str, shell: Shell) -> Option<&'static str> {
    if text.contains('\0') {
        return Some("holds a NUL character");
    }
    if shell != Shell::Posix {
        return None;
    }
    let bytes = text.as_bytes();
    // `\` and a carriage return and a line feed: the grammar reads a line
    // continuation, a shell the escaped carriage return and a line feed that
    // ends the command.
    if text.contains("\\\r\n") {
        return Some("holds a control character a terminal acts on");
    }
    let control = bytes.iter().enumerate().any(|(at, &b)| match b {
        b'\t' | b'\n' => false,
        b'\r' => bytes.get(at + 1) != Some(&b'\n'),
        b => b < 0x20 || b == 0x7f,
    });
    control.then_some("holds a control character a terminal acts on")
}

/// Whether `text`, a part of the line read again as a script of its own
/// (cmd's `ver && if …`, see [`crate::cmd`]), may be read: it is counted
/// against the budget of nested text, so a part that holds another such
/// part, and so on, cannot make the line be read again and again. A
/// finding gives `why` when it may not.
pub(crate) fn read_again(split: &mut Split, text: &str, why: &str) -> bool {
    split.nested_read += text.len() + 1;
    if split.nested_read > MAX_NESTED_READ {
        split.problem(Rule::Unreadable, why, None);
        return false;
    }
    true
}

/// Whether `text`, the value of a variable a program reads as the command
/// it runs (`npm_config_call='…' npx`), may be read as that command once
/// more. A line sets the value once and may run it many times (`npx; npx;
/// …`), each a reading of the whole value: the readings are bounded by the
/// longest line, as they would be had the line written the command out each
/// time (`npx -c '…'; npx -c '…'`). Past it, the line is unreadable.
pub(crate) fn read_from_variable(split: &mut Split, text: &str) -> bool {
    read_variable_command(split, text.len() + 1)
}

/// [`read_from_variable`] for a reading that costs `cost` bytes of the
/// budget. Once it is spent no command a variable sets is read again, and
/// the line has said so once.
pub(crate) fn read_variable_command(split: &mut Split, cost: usize) -> bool {
    if split.variable_read > MAX_LEN {
        return false;
    }
    split.variable_read += cost;
    if split.variable_read > MAX_LEN {
        split.problem(
            Rule::Unreadable,
            "runs the command a variable sets too many times to read",
            None,
        );
        return false;
    }
    true
}

/// Split `text`, run by `shell`, `depth` shells deep, into `split`.
pub(crate) fn script(split: &mut Split, text: &str, shell: Shell, depth: usize) {
    script_in(split, text, shell, depth, false);
}

/// As [`script`]; `here` says the script runs in this shell, as `eval`'s
/// does, so what it does to the working directory stays.
pub(crate) fn script_in(split: &mut Split, text: &str, shell: Shell, depth: usize, here: bool) {
    if !within_limits(split, text, depth) {
        return;
    }
    if depth == 0 {
        if let Some(why) = controlled(text, shell) {
            split.problem(Rule::Unreadable, why, None);
        }
    }
    if let Some(why) = crate::tangled::too_tangled(text, shell, &mut split.piped) {
        split.problem(Rule::Unreadable, why, None);
        return;
    }
    if shell == Shell::PowerShell && split.splits_script(text) {
        split.problem(
            Rule::Unknown,
            "runs a script only known when it runs",
            Some(text),
        );
        return;
    }
    // A nested script (`bash -c 'cd x'`) runs in its own process: its `cd`
    // does not move the line that started it, and a function it defines is
    // not the line's. `eval`'s runs in this shell.
    let outer = split.dir_snapshot();
    // Its location stacks are its own, and empty: a `Pop-Location` there
    // does not take what the line saved.
    if !here {
        split.take_locations();
    }
    // (The line itself, at depth 0, is the shell whose functions these are.)
    let apart = !here && depth > 0;
    split.apart += usize::from(apart);
    // A group a `coproc`, `time`, `!` or `repeat` opens closes in the same
    // script.
    let groups = std::mem::take(&mut split.open_groups);
    // So does the body of a `repeat`, and a list its `do` opens.
    let repeats = split.take_repeats();
    // A new process has none of the session's default parameter values;
    // `Invoke-Expression` runs its text with them.
    let defaults = (!here).then(|| std::mem::take(&mut split.powershell_defaults));
    let (base, at) = (split.base, split.at);
    split.base = base + at;
    split.at = 0;
    match shell {
        Shell::Posix => crate::posix::split(split, text, depth),
        Shell::PowerShell => crate::powershell::split(split, text, depth),
        Shell::Cmd => crate::cmd::split(split, text, depth),
    }
    split.base = base;
    split.at = at;
    // One it never closes (`coproc {`) is a line the shell does not run
    // as written.
    if std::mem::replace(&mut split.open_groups, groups) > 0 {
        split.problem(
            Rule::Unreadable,
            "opens a group that never closes",
            Some("{"),
        );
    }
    split.restore_repeats(repeats);
    split.apart -= usize::from(apart);
    if let Some(defaults) = defaults {
        split.powershell_defaults = defaults;
    }
    if depth == 0 {
        split.note_end();
    }
    if !here {
        split.restore_dir(outer);
    }
}

/// `text` with each NUL written as another character of the same length (see
/// [`parse`]): a space where it is at a word's edge, a `,` inside one.
fn without_nul(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let edge =
        |c: Option<&char>| c.is_none_or(|c| c.is_whitespace() || ";|&(){}<>`\0".contains(*c));
    chars
        .iter()
        .enumerate()
        .map(|(at, &c)| {
            if c != '\0' {
                c
            } else if edge(at.checked_sub(1).and_then(|before| chars.get(before)))
                || edge(chars.get(at + 1))
            {
                ' '
            } else {
                ','
            }
        })
        .collect()
}

/// Parse `text` with `language`; `None` (and a finding) when the parser
/// gives nothing back or reads past its budget (see [`MAX_LEXED`], and for a
/// grammar whose recoveries are counted, [`MAX_RECOVERIES`] and
/// [`MAX_SCANNED`]), and a finding beside the tree when part of it is an
/// error.
///
/// A grammar whose recoveries are counted is first run without its log, for
/// as many of the line's steps as [`MAX_QUIET`] leaves: a text it reads
/// whole in them with no error is read as fast as the grammar reads, and
/// started no recovery (a recovery leaves an error or a missing node in the
/// tree). Any other is read again from its start with the log kept, so what
/// is counted is what the log of the whole parse says, and the quiet run
/// only adds the steps it was allowed.
pub(crate) fn parse(
    split: &mut Split,
    text: &str,
    language: &tree_sitter::Language,
    recovery: Recovery,
) -> Option<tree_sitter::Tree> {
    parse_reporting(split, text, language, recovery, true)
}

/// [`parse`] that leaves the finding for an error in the tree to its caller
/// (see [`not_read_in_full`]), which says whether the tree is read in full
/// another way; every other finding is made as `parse` makes it.
pub(crate) fn parse_unreported(
    split: &mut Split,
    text: &str,
    language: &tree_sitter::Language,
    recovery: Recovery,
) -> Option<tree_sitter::Tree> {
    parse_reporting(split, text, language, recovery, false)
}

/// How the grammar read a line itself, as `testing::grammar` gives it.
#[cfg(feature = "__testing")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Parsed {
    /// The first reading had no error.
    Whole,
    /// The first reading had an error, and the reading again with the
    /// line's variable paths in double quotes had none, every word quoted
    /// a command's argument.
    Quoted,
    /// The first reading had an error, and the line stays unreadable.
    Error,
}

/// The finding for a tree with an error in it: the line is not read in full.
pub(crate) fn not_read_in_full(split: &mut Split) {
    split.problem(Rule::Unreadable, "cannot be read in full", None);
}

fn parse_reporting(
    split: &mut Split,
    text: &str,
    language: &tree_sitter::Language,
    recovery: Recovery,
    report: bool,
) -> Option<tree_sitter::Tree> {
    // A grammar's scanner reads a NUL as the end of its input, and stops
    // there inside quotes: a line with one is unreadable already
    // (`controlled`), and the grammar is handed another character in its
    // place, so what follows it is still read. A shell fed the line drops a
    // NUL, so one that starts or ends a word, or stands by a space, is a
    // space; one inside a word is a `,`, which keeps the word whole. The walk
    // reads the text as written.
    let stood;
    let text = if text.contains('\0') {
        stood = without_nul(text);
        stood.as_str()
    } else {
        text
    };
    // A grammar's scanner asks the host's C library whether a character past
    // ASCII is a space or a letter, and the libraries disagree: the grammar
    // is handed none of them (see [`crate::classes`]), written as ASCII or
    // as a letter of the same length, and a text that holds one where a
    // scanner asks is `unknown`, as one that holds an ASCII control some
    // library classes as a space (U+001C to U+001F). The walk reads the text
    // as written.
    let hosted;
    let posix = *language == tree_sitter_bash::LANGUAGE.into();
    let text = if text.is_ascii() && !(posix && crate::classes::holds_control_blank(text)) {
        text
    } else if posix {
        hosted = match crate::classes::posix_varies(text) {
            crate::classes::Varies::No => crate::classes::posix_stand_in(text),
            crate::classes::Varies::Unknown => {
                split.problem(Rule::Unknown, crate::classes::VARIES, None);
                crate::classes::posix_stand_in(text)
            }
            // A text the grammar would read as another is never safe, but
            // what the line does beside the here-document is still found, so
            // it is read all the same, with a blank read as a space where it
            // may end the delimiter and the lines after the document are
            // code.
            crate::classes::Varies::Unreadable => {
                split.problem(Rule::Unreadable, "cannot be read in full", None);
                crate::classes::posix_stand_in_spaced(text)
            }
        };
        hosted.as_ref()
    } else if *language == tree_sitter_powershell::LANGUAGE.into() {
        hosted = crate::classes::powershell_stand_in(text);
        hosted.as_ref()
    } else {
        text
    };
    let bytes = text.as_bytes();
    // The budgets are the line's, shared by every script and piece of code
    // in it, so a line that starts many cannot spend them many times over.
    split.parsed = split.parsed.saturating_add(bytes.len());
    let allowed = MAX_LEXED
        .saturating_mul(split.parsed)
        .saturating_add(MAX_LEXED_BASE);
    let scan_allowed = MAX_SCANNED
        .saturating_mul(split.parsed)
        .saturating_add(MAX_SCANNED_BASE);
    // A budget an earlier parse of the line spent is checked only as the
    // grammar reads, and a grammar starts its first recovery from an error
    // in full before it reads again: each later script with an error would
    // pay for one, with no limit but the length of the line. So a parse
    // starts only while every budget is left.
    if split.lexed > allowed || split.scanned > scan_allowed || split.recoveries > MAX_RECOVERIES {
        split.problem(Rule::Unreadable, "takes too long to read", None);
        return None;
    }
    let mut parser = tree_sitter::Parser::new();
    if parser.set_language(language).is_err() {
        split.problem(Rule::Unreadable, "cannot be read", None);
        return None;
    }
    let quiet = MAX_QUIET.saturating_sub(split.quiet);
    if recovery == Recovery::Counted && quiet > 0 {
        let budget = allowed.saturating_sub(split.lexed);
        let run = parse_once(&mut parser, text, budget, Log::Quiet(quiet));
        split.quiet = split.quiet.saturating_add(run.steps);
        split.lexed = split.lexed.saturating_add(run.lexed);
        match run.tree {
            Some(tree) if !tree.root_node().has_error() => return Some(tree),
            _ if run.over => {
                split.problem(Rule::Unreadable, "takes too long to read", None);
                return None;
            }
            _ => {}
        }
        // Read again from the start, not from where the quiet run stopped.
        parser.reset();
    }
    let logged = match recovery {
        Recovery::Counted => Log::Counted {
            scan: scan_allowed.saturating_sub(split.scanned),
            recoveries: MAX_RECOVERIES.saturating_sub(split.recoveries),
        },
        Recovery::Cheap => Log::Off,
    };
    let budget = allowed.saturating_sub(split.lexed);
    let run = parse_once(&mut parser, text, budget, logged);
    split.lexed = split.lexed.saturating_add(run.lexed);
    split.scanned = split.scanned.saturating_add(run.scanned);
    split.recoveries = split.recoveries.saturating_add(run.recoveries);
    if run.over {
        split.problem(Rule::Unreadable, "takes too long to read", None);
        return None;
    }
    if let Some(tree) = run.tree {
        if report && tree.root_node().has_error() {
            not_read_in_full(split);
        }
        Some(tree)
    } else {
        split.problem(Rule::Unreadable, "cannot be read", None);
        None
    }
}

/// How one run of a grammar over a text is watched (see [`parse`]).
#[derive(Clone, Copy)]
enum Log {
    /// No log, and no steps counted: cmd's grammar.
    Off,
    /// No log, for at most this many of the grammar's reports of its
    /// progress (see [`MAX_QUIET`]); the run stops at an error.
    Quiet(usize),
    /// The log kept, and the run stopped past this many characters its
    /// lexer moves over or recoveries it starts.
    Counted { scan: usize, recoveries: usize },
}

/// What one run of a grammar over a text read and found.
struct Run {
    tree: Option<tree_sitter::Tree>,
    /// Whether it read past a budget, the bytes it was handed or what the
    /// log counted (not the steps of a quiet run, which only end it).
    over: bool,
    lexed: usize,
    scanned: usize,
    recoveries: usize,
    /// The reports of its progress a quiet run took.
    steps: usize,
}

/// Run `parser` over `text` once, handed at most `budget` bytes and watched
/// as `log` says.
fn parse_once(parser: &mut tree_sitter::Parser, text: &str, budget: usize, log: Log) -> Run {
    use std::cell::Cell;
    let bytes = text.as_bytes();
    let (scan_budget, recovery_budget) = match log {
        Log::Counted { scan, recoveries } => (scan, recoveries),
        Log::Off | Log::Quiet(_) => (usize::MAX, usize::MAX),
    };
    // What the grammar's log has said so far: the characters its lexer moved
    // over, and the recoveries from an error it started.
    let logged = Rc::new([Cell::new(0_usize), Cell::new(0_usize)]);
    if let Log::Counted { .. } = log {
        let logged = Rc::clone(&logged);
        parser.set_logger(Some(Box::new(move |kind, message: &str| {
            let at = match kind {
                tree_sitter::LogType::Lex => 0,
                tree_sitter::LogType::Parse if message.starts_with("resume version") => 1,
                tree_sitter::LogType::Parse => return,
            };
            logged[at].set(logged[at].get().saturating_add(1));
        })));
    }
    // The bytes handed to the grammar so far.
    let lexed = Cell::new(0_usize);
    let over = || {
        lexed.get() > budget || logged[0].get() > scan_budget || logged[1].get() > recovery_budget
    };
    let mut read = |at: usize, _: tree_sitter::Point| -> &[u8] {
        // Past a budget the text ends here, so a lexer that reads on to the
        // end of the line at every token stops at once, not at the next
        // look the parser takes at its progress.
        if over() {
            lexed.set(lexed.get().saturating_add(1));
            return &[];
        }
        // A piece at a time, ending where a character does: the lexer asks
        // again past each piece, and whenever it goes back before one.
        let end = (at.saturating_add(LEXED_PIECE)..=bytes.len())
            .find(|end| text.is_char_boundary(*end))
            .unwrap_or(bytes.len());
        let piece = bytes.get(at..end).unwrap_or_default();
        lexed.set(lexed.get().saturating_add(piece.len().max(1)));
        piece
    };
    // The reports a quiet run took, and whether it may take another.
    let steps = Cell::new(0_usize);
    let mut progress = |state: &tree_sitter::ParseState| {
        let quiet_over = match log {
            Log::Quiet(allowed) => {
                steps.set(steps.get().saturating_add(1));
                state.has_error() || steps.get() > allowed
            }
            Log::Off | Log::Counted { .. } => false,
        };
        if quiet_over || over() {
            std::ops::ControlFlow::Break(())
        } else {
            std::ops::ControlFlow::Continue(())
        }
    };
    let options = tree_sitter::ParseOptions::new().progress_callback(&mut progress);
    let tree = parser.parse_with_options(&mut read, None, Some(options));
    if let Log::Counted { .. } = log {
        parser.set_logger(None);
    }
    Run {
        tree,
        over: over(),
        lexed: lexed.get(),
        scanned: logged[0].get(),
        recoveries: logged[1].get(),
        steps: steps.get(),
    }
}

/// Visit every node under `root`, without recursion, so a deep tree cannot
/// overflow the stack.
pub(crate) fn for_each_node<'tree>(
    root: tree_sitter::Node<'tree>,
    mut visit: impl FnMut(tree_sitter::Node<'tree>),
) {
    let mut cursor = root.walk();
    loop {
        visit(cursor.node());
        if cursor.goto_first_child() {
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                return;
            }
        }
    }
}

/// Visit the nodes under `root`, without recursion, going into the children
/// of a node only when `visit` says so.
pub(crate) fn for_each_node_until<'tree>(
    root: tree_sitter::Node<'tree>,
    mut visit: impl FnMut(tree_sitter::Node<'tree>) -> bool,
) {
    let mut cursor = root.walk();
    loop {
        if visit(cursor.node()) && cursor.goto_first_child() {
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                return;
            }
        }
    }
}

/// The source text of `node`.
pub(crate) fn text<'s>(node: &tree_sitter::Node<'_>, source: &'s str) -> &'s str {
    source.get(node.byte_range()).unwrap_or_default()
}

/// Whether a POSIX-style option is given: `short` in any bundle (`-rf`), or
/// `--long` (also as `--long=value`). Options end at `--`.
pub(crate) fn has_flag(args: &[Arg], short: Option<char>, long: Option<&str>) -> bool {
    for arg in args {
        let Some(text) = arg.known() else { continue };
        if text == "--" {
            return false;
        }
        if let Some(name) = text.strip_prefix("--") {
            if long.is_some_and(|long| {
                name == long
                    || name
                        .strip_prefix(long)
                        .is_some_and(|rest| rest.starts_with('='))
            }) {
                return true;
            }
        } else if let Some(bundle) = text.strip_prefix('-') {
            if bundle.starts_with(|c: char| c.is_ascii_alphabetic())
                && short.is_some_and(|short| bundle.contains(short))
            {
                return true;
            }
        }
    }
    false
}

/// The values a POSIX-style option is given, in order: `--long value` and
/// `--long=value` for each of `long`, and each of `short` alone (`-K f`),
/// with its value attached (`-Kf`) or at the end of a cluster of flags
/// (`-sK f`, `-sSKf`). `valued` holds the letters of the program that take
/// a value, so a cluster is read to its first one: a letter after it is
/// that option's value. Options end at `--`. A value attached to a word only
/// known when it runs (`--long=$X`, `-K$X`) is that word's text after the
/// option, only known when it runs too.
pub(crate) fn option_values(args: &[Arg], short: &str, long: &[&str], valued: &str) -> Vec<Arg> {
    let mut values = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else {
            // `--name=$VALUE` and `-o$VALUE`: the value is only known when
            // it runs, as the next word's is.
            values.extend(unknown_joined(arg, |name| {
                name.strip_prefix("--")
                    .is_some_and(|name| long.contains(&name))
            }));
            values.extend(unknown_attached(arg, |c| short.contains(c), valued));
            continue;
        };
        if text == "--" {
            break;
        }
        if let Some(name) = text.strip_prefix("--") {
            let (name, attached) = name
                .split_once('=')
                .map_or((name, None), |(name, value)| (name, Some(value)));
            if long.contains(&name) {
                match attached {
                    Some(value) => values.push(Arg::Known(value.to_string())),
                    None => values.extend(iter.next().cloned()),
                }
            }
            continue;
        }
        let Some(bundle) = text.strip_prefix('-').filter(|bundle| !bundle.is_empty()) else {
            continue;
        };
        for (at, letter) in bundle.char_indices() {
            let rest = &bundle[at + letter.len_utf8()..];
            if short.contains(letter) {
                if rest.is_empty() {
                    values.extend(iter.next().cloned());
                } else {
                    values.push(Arg::Known(rest.to_string()));
                }
                break;
            }
            if valued.contains(letter) {
                // Another option's value: the rest of the word, or the next,
                // unless that is an option itself: a word that may be one is
                // looked at, not passed over.
                if rest.is_empty()
                    && iter
                        .as_slice()
                        .first()
                        .and_then(Arg::known)
                        .is_none_or(|next| next.len() < 2 || !next.starts_with('-'))
                {
                    iter.next();
                }
                break;
            }
        }
    }
    values
}

/// The text of a word only known when it runs that a program reads its
/// options from: a template's text, which has no quotes, and a word's source
/// as written (PowerShell's and cmd's `"--pre=$X"`), less the quote that
/// opened it, as the program gets it: the quotes that close and open again
/// (`"--out"put=%X%`) and the backtick PowerShell escapes a letter with
/// (``--out`put=$env:X``) are no part of it.
fn unknown_text(arg: &Arg) -> Option<Cow<'_, str>> {
    match arg {
        Arg::Unknown(text) => {
            let mut open = text.chars().next().filter(|c| matches!(c, '"' | '\''));
            let text = text.strip_prefix(['"', '\'']).unwrap_or(text);
            if !text.contains(['"', '\'', '`']) {
                return Some(Cow::Borrowed(text));
            }
            let mut read = String::with_capacity(text.len());
            let mut chars = text.chars().peekable();
            while let Some(c) = chars.next() {
                if open == Some(c) {
                    open = None;
                } else if open.is_none() && matches!(c, '"' | '\'') {
                    open = Some(c);
                } else if c == '`' && open != Some('\'') && escapes_letter(chars.peek().copied()) {
                    read.extend(chars.next());
                } else {
                    read.push(c);
                }
            }
            Some(Cow::Owned(read))
        }
        Arg::Template { text, .. } => Some(Cow::Borrowed(text)),
        _ => None,
    }
}

/// Whether the backtick before `next` in PowerShell is only that letter:
/// any letter but the ones a backtick makes another character of in a string
/// in double quotes (`` `n ``, `` `t ``, `` `e ``), which a program that
/// reads the word gets as that character.
fn escapes_letter(next: Option<char>) -> bool {
    next.is_some_and(|c| c.is_ascii_alphabetic() && !"abefnrtuv".contains(c))
}

/// Whether a word only known when it runs starts as an option, a dash and a
/// letter or a digit (`-F$X`, `"-o$X"`, `-4F$X`, as OpenSSH has `-4` and `-6`):
/// the program reads it as one, with the value attached to it.
pub(crate) fn starts_as_option(arg: &Arg) -> bool {
    unknown_text(arg)
        .and_then(|text| {
            text.strip_prefix('-')
                .map(|bundle| bundle.starts_with(|c: char| c.is_ascii_alphanumeric()))
        })
        .unwrap_or(false)
}

/// What a word only known when it runs holds after its first `before` bytes
/// of text, as written: the quotes the word is written with and the
/// backslashes that escape in it do not count as text, a quote that closes
/// right there is left out, and so is the quote that opened the whole word
/// (`"--pre=$X"` and `'-x'$X` have the value `$X`; `-x"$X"` has `"$X"`).
pub(crate) fn written_after(arg: &Arg, before: usize) -> Arg {
    let source = arg.text();
    let mut open: Option<char> = None;
    let mut escaped = false;
    let mut seen = 0;
    let mut start = source.len();
    for (at, c) in source.char_indices() {
        if seen >= before && open != Some(c) {
            start = at;
            break;
        }
        if escaped {
            escaped = false;
            seen += c.len_utf8();
        } else if (c == '\\' && open != Some('\''))
            || (c == '`' && open != Some('\'') && escapes_letter(source[at + 1..].chars().next()))
        {
            escaped = true;
        } else if open == Some(c) {
            open = None;
        } else if open.is_none() && matches!(c, '"' | '\'') {
            open = Some(c);
        } else {
            seen += c.len_utf8();
        }
    }
    let value = source.get(start..).unwrap_or_default();
    Arg::Unknown(
        match open {
            Some(quote) => value.strip_suffix(quote).unwrap_or(value),
            None => value,
        }
        .to_string(),
    )
}

/// The value of a long option `long` says is the one, attached with `=` to
/// an argument that is only known when it runs (`--pre="$X"`): what is
/// after the `=`, as written, only known when it runs too.
pub(crate) fn unknown_joined(arg: &Arg, long: impl Fn(&str) -> bool) -> Option<Arg> {
    let text = unknown_text(arg)?;
    let (name, _) = text.strip_prefix("--")?.split_once('=')?;
    long(&format!("--{name}")).then(|| written_after(arg, 2 + name.len() + 1))
}

/// The value of the option `letter`, attached to it in a bundle of short
/// options only known when it runs in the end (`-x$CMD`, `-ix"$CMD"`):
/// what follows the letter, as written, only known when it runs too. A
/// letter of `short` before it takes the rest of the word as its value.
pub(crate) fn unknown_attached(
    arg: &Arg,
    letter: impl Fn(char) -> bool,
    short: &str,
) -> Option<Arg> {
    let text = unknown_text(arg)?;
    let bundle = text
        .strip_prefix('-')
        .filter(|bundle| !bundle.starts_with('-'))?;
    // What stands for an expansion hides every letter after it.
    for (index, found) in bundle
        .char_indices()
        .take_while(|(_, c)| !"$`%".contains(*c))
    {
        if letter(found) {
            return Some(written_after(arg, 1 + index + found.len_utf8()));
        }
        if short.contains(found) {
            return None;
        }
    }
    None
}

/// The operands of a POSIX-style program as [`operands`] reads them, but
/// with its options as `getopt` does: `short` holds the letters that take a
/// value, which is the rest of the word or the next one when the letter ends
/// it (`-db 100 f`, `-sf p f`), `valued` the names of the long options that
/// do, as their own word or after `=`; a long option is read by any prefix of
/// its name that no other of `all` starts with, as GNU programs read it.
pub(crate) fn operands_clustered<'a>(
    args: &'a [Arg],
    short: &str,
    valued: &[&str],
    all: &[&str],
) -> Vec<&'a Arg> {
    let mut operands = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.known() {
            Some("--") => {
                operands.extend(iter);
                break;
            }
            Some(text) if text.starts_with("--") => {
                if !text.contains('=')
                    && long_named(&text[2..], all).is_some_and(|name| valued.contains(&name))
                {
                    iter.next();
                }
            }
            Some(text) if text.len() > 1 && text.starts_with('-') => {
                let bundle = &text[1..];
                if let Some((at, letter)) = bundle
                    .char_indices()
                    .find(|(_, letter)| short.contains(*letter))
                {
                    if at + letter.len_utf8() == bundle.len() {
                        iter.next();
                    }
                }
            }
            _ => operands.push(arg),
        }
    }
    operands
}

/// The long option of `all` that `name`, written without its `--` and with
/// no `=`, names: exactly, or by the one option it is a prefix of.
pub(crate) fn long_named<'a>(name: &str, all: &[&'a str]) -> Option<&'a str> {
    if let Some(exact) = all.iter().find(|full| **full == name) {
        return Some(exact);
    }
    let mut starts = all
        .iter()
        .filter(|full| !name.is_empty() && full.starts_with(name));
    let first = starts.next()?;
    starts.next().is_none().then_some(*first)
}

/// Whether `arg`, a value only known when it runs, may be several words when
/// it does, any of which may be an option or another operand: in a POSIX
/// shell an expansion outside quotes (`$f`, `x$f`, `$(…)`, a backtick), which
/// the shell splits, and a quoted one that is a list (`"$@"`, `"${a[@]}"`,
/// `"${!p@}"`); in PowerShell a variable (not `$env:`), a splat (`@a`) or a
/// subexpression, which hand a program each item of an array as its own
/// argument; in cmd a `%X%` or `!X!`, quoted or not, which is put in as
/// text before the program splits its own command line, so a value that
/// holds a `"` ends the quotes around it; and what a pipeline hands a
/// program (`xargs`). A quoted expansion in a POSIX shell or PowerShell is
/// one word (`"$f"`, `"$(…)"`), and so is a known value.
pub(crate) fn may_split(arg: &Arg, shell: Shell) -> bool {
    let text = match arg {
        Arg::Known(_) | Arg::Null => return false,
        Arg::Input => return true,
        Arg::Unknown(text) => text.as_str(),
        Arg::Template { source, .. } => source,
    };
    match shell {
        Shell::Posix => {
            text.contains("$@")
                || text.contains("${@")
                || text.contains("[@]")
                || (text.contains("${!") && text.contains("@}"))
                || unquoted_expansion(text)
        }
        Shell::PowerShell => {
            text.starts_with('(')
                || text.starts_with("@(")
                || (text.starts_with('$')
                    && !text
                        .get(..5)
                        .is_some_and(|head| head.eq_ignore_ascii_case("$env:")))
                || (text.starts_with('@') && text.len() > 1)
        }
        Shell::Cmd => text.contains(['%', '!']),
    }
}

/// Whether a POSIX word holds a `$` or a backtick outside quotes: an
/// expansion the shell splits into words. `$'…'` and `$"…"` are quotes.
fn unquoted_expansion(text: &str) -> bool {
    let mut quote = None;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(open), c) if c == open => quote = None,
            // A backslash keeps the next character, outside quotes and
            // inside double ones.
            (Some('"') | None, '\\') => {
                chars.next();
            }
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '$') if !matches!(chars.peek(), Some('\'' | '"') | None) => return true,
            (None, '`') => return true,
            _ => {}
        }
    }
    false
}

/// The text an argument only known when it runs is sure to start with,
/// when that makes it an option, one word though it is: its text up to the
/// first expansion, quotes taken off, when that starts with `-` (or `/`, a
/// switch, in cmd): `"-$F"`, `-"$F"`, `"--remove-$X"`. In a POSIX shell
/// also the start of the value a default or an alternate writes out, which
/// is what the word is when the variable is unset or empty (`"${X:---force}"`,
/// `"${X:+--force}"`), and the text of an ANSI-C or locale quote, which the
/// reader keeps as only known when it runs (`$'--force'`, `$"-f"`); an
/// escape that starts an ANSI-C quote may be any character, a `-` among
/// them, and gives the empty start: any option. `None` when the word starts
/// with what an expansion holds (`"$F"`): a rule takes that as a value.
pub(crate) fn option_start(arg: &Arg, shell: Shell) -> Option<String> {
    let start = unknown_start(arg, shell)?;
    let dashes: &[char] = if shell == Shell::Cmd {
        &['-', '/']
    } else {
        &['-']
    };
    (start.is_empty() || start.starts_with(dashes)).then_some(start)
}

/// The text an argument only known when it runs is sure to start with,
/// whatever that is (see [`option_start`]): `+` for `"+$B"`. `None` for a
/// known value, and when nothing is written before the first expansion.
pub(crate) fn unknown_start(arg: &Arg, shell: Shell) -> Option<String> {
    let text = match arg {
        Arg::Unknown(text) => text.as_str(),
        Arg::Template { source, .. } => source,
        Arg::Known(_) | Arg::Null | Arg::Input => return None,
    };
    match shell {
        Shell::Posix => posix_start(text),
        Shell::PowerShell => Some(literal_start(text, '`', &['$', '@', '('])),
        Shell::Cmd => Some(literal_start(text, '^', &['%', '!'])),
    }
}

/// The text of a word only known when it runs that is an option, as it is
/// written: what starts with a dash, or what is all in one pair of double
/// quotes and starts with one inside them (`"--env=$X"`), quotes left in
/// the rest. `None` for any other. Whether the word may be several is for
/// [`may_split`] to say.
pub(crate) fn written_option(arg: &Arg) -> Option<&str> {
    if arg.known().is_some() {
        return None;
    }
    let text = arg.text();
    let text = text
        .strip_prefix('"')
        .and_then(|inner| inner.strip_suffix('"'))
        .filter(|inner| !inner.contains('"'))
        .unwrap_or(text);
    (text.len() > 1 && text.starts_with('-')).then_some(text)
}

/// The start of a POSIX word up to its first expansion, quotes taken off
/// (see [`option_start`]). `None` when nothing is written before it and no
/// default writes it out.
fn posix_start(text: &str) -> Option<String> {
    let mut start = String::new();
    let mut quote: Option<char> = None;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some('\''), '\'') | (Some('"'), '"') => quote = None,
            (Some('\''), c) => start.push(c),
            (None, '\'' | '"') => quote = Some(c),
            (None, '\\') => start.extend(chars.next()),
            // Inside double quotes a backslash keeps only `$`, a backtick,
            // `"` and itself.
            (_, '\\') => match chars.next() {
                Some(next @ ('$' | '`' | '"' | '\\')) => start.push(next),
                Some(next) => {
                    start.push('\\');
                    start.push(next);
                }
                None => start.push('\\'),
            },
            (_, '$') => match chars.peek() {
                // ANSI-C quoting: its text, up to an escape.
                Some('\'') if quote.is_none() => {
                    chars.next();
                    loop {
                        match chars.next() {
                            Some('\'') | None => break,
                            Some('\\') => return Some(start),
                            Some(c) => start.push(c),
                        }
                    }
                }
                // Locale quoting reads as double quotes.
                Some('"') if quote.is_none() => {
                    chars.next();
                    quote = Some('"');
                }
                Some('{') if start.is_empty() => {
                    chars.next();
                    let mut depth = 1;
                    let inner: String = chars
                        .by_ref()
                        .take_while(|&c| {
                            match c {
                                '{' => depth += 1,
                                '}' => depth -= 1,
                                _ => {}
                            }
                            depth > 0
                        })
                        .collect();
                    return default_start(&inner);
                }
                _ => break,
            },
            (_, '`') => break,
            (_, c) => start.push(c),
        }
    }
    (!start.is_empty()).then_some(start)
}

/// The start of the value a `${NAME:-word}`, `${NAME-word}`, `${NAME:=word}`
/// or `${NAME:+word}` writes out, `inner` being what is between its braces.
fn default_start(inner: &str) -> Option<String> {
    let name = inner
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(inner.len());
    if name == 0 {
        return None;
    }
    let rest = &inner[name..];
    let rest = rest.strip_prefix(':').unwrap_or(rest);
    let word = rest.strip_prefix(['-', '=', '+'])?;
    posix_start(word)
}

/// The start of a PowerShell or cmd word up to its first expansion, quotes
/// taken off, `escape` keeping the character after it (see
/// [`option_start`]).
fn literal_start(text: &str, escape: char, expansions: &[char]) -> String {
    let mut start = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' | '\'' => {}
            c if c == escape => start.extend(chars.next()),
            c if expansions.contains(&c) => break,
            c => start.push(c),
        }
    }
    start
}

/// Whether an argument before `--` that is only known when it runs may be an
/// option `could` takes, given the start of its text (see [`option_start`]):
/// one that may split into words when it runs (see [`may_split`]) may be
/// any option.
pub(crate) fn may_be_option(args: &[Arg], shell: Shell, could: impl Fn(&str) -> bool) -> bool {
    args.iter()
        .take_while(|arg| arg.known() != Some("--"))
        .any(|arg| {
            may_split(arg, shell) || option_start(arg, shell).is_some_and(|start| could(&start))
        })
}

/// Whether an argument before `--` that is only known when it runs may be
/// any option (see [`may_be_option`]): a rule that looks for an option that
/// destroys takes it as given.
pub(crate) fn unread_option(args: &[Arg], shell: Shell) -> bool {
    may_be_option(args, shell, |_| true)
}

/// Whether the POSIX-style option `-short` or `--long` may start with
/// `start` (see [`option_start`]): `-` and a bundle of letters may go on
/// with `short`, and `--` with the letters of `long` or a prefix of them,
/// which a program that takes an abbreviation reads as it. The empty start
/// and `-` alone, which a second `-` may follow, may be any option.
pub(crate) fn could_be(start: &str, short: Option<char>, long: Option<&str>) -> bool {
    if start.is_empty() || start == "-" {
        return short.is_some() || long.is_some();
    }
    if let Some(name) = start.strip_prefix("--") {
        return long.is_some_and(|long| {
            long.starts_with(name)
                || name
                    .strip_prefix(long)
                    .is_some_and(|rest| rest.starts_with('='))
        });
    }
    start
        .strip_prefix('-')
        .is_some_and(|bundle| short.is_some() && bundle.chars().all(|c| c.is_ascii_alphanumeric()))
}

/// How an option is given: written out, maybe (by an argument only known
/// when it runs, see [`may_be_option`]), or not at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flagged {
    Absent,
    Unread,
    Written,
}

impl Flagged {
    /// `Written` when `written`, else `Unread` when `unread`.
    pub(crate) fn of(written: bool, unread: bool) -> Self {
        if written {
            Self::Written
        } else if unread {
            Self::Unread
        } else {
            Self::Absent
        }
    }
}

/// How the POSIX-style option `-short` or `--long` is given: written out
/// ([`has_flag`]), or maybe, by an argument before `--` only known when it
/// runs that may be it (see [`may_be_option`] and [`could_be`]).
pub(crate) fn flagged(
    args: &[Arg],
    shell: Shell,
    short: Option<char>,
    long: Option<&str>,
) -> Flagged {
    Flagged::of(
        has_flag(args, short, long),
        may_be_option(args, shell, |start| could_be(start, short, long)),
    )
}

/// The arguments that are not POSIX-style options: everything after `--`,
/// and what does not start with `-` before it. `takes_value` names the
/// options whose next argument is their value, not an operand.
pub(crate) fn operands<'a>(args: &'a [Arg], takes_value: &[&str]) -> Vec<&'a Arg> {
    operands_where(args, takes_value, |_| false)
}

/// As [`operands`], with the value of an option in `takes_value` among them
/// when it may split into words when it runs (`shred -n $N f`, see
/// [`may_split`]): a word after the first is an operand.
pub(crate) fn operands_split<'a>(
    args: &'a [Arg],
    takes_value: &[&str],
    shell: Shell,
) -> Vec<&'a Arg> {
    operands_where(args, takes_value, |value| may_split(value, shell))
}

/// The operands as [`operands`] reads them, and each value of an option in
/// `takes_value` that `counts` takes as one.
fn operands_where<'a>(
    args: &'a [Arg],
    takes_value: &[&str],
    counts: impl Fn(&Arg) -> bool,
) -> Vec<&'a Arg> {
    let mut operands = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.known() {
            Some("--") => {
                operands.extend(iter);
                break;
            }
            Some(text) if text.len() > 1 && text.starts_with('-') => {
                if takes_value.contains(&text) {
                    operands.extend(iter.next().filter(|value| counts(value)));
                }
            }
            _ => operands.push(arg),
        }
    }
    operands
}

/// Whether a `/X`-style switch is given, without case, also inside a run
/// like `/s/q`.
pub(crate) fn has_switch(args: &[Arg], name: &str) -> bool {
    args.iter().filter_map(Arg::known).any(|text| {
        text.starts_with('/')
            && text.split('/').skip(1).any(|switch| {
                switch
                    .split(':')
                    .next()
                    .is_some_and(|switch| switch.eq_ignore_ascii_case(name))
            })
    })
}

/// Whether `text` is a `/X`-style switch, not a path: a slash and a switch
/// name (`/q`, `/-y`, `/?`, `/mir`), or a run of short ones (`/s/q`), each
/// with an optional `:value` (`/a:-d`, `/R:3`, `/a:h/s/q`). A name is
/// letters, digits, `-`, `+` and `?`; in a run each is at most [`RUN_NAME`]
/// characters, so `/evil/share/x` is a path with folders.
///
/// Anything else is a path, which can only be judged more strictly than a
/// switch: a text that starts with two separators (`//server/share`,
/// `//?/C:/x`, `/\server`), one core reads as a share or a device
/// (`/dev/sda`), and one with a `\` or a `.` in it. So is a switch whose
/// value starts with a drive or runs on into a path (`/x:C:/Windows`,
/// `/x://evil/s`): its value is a path, and the argument is judged as one.
pub(crate) fn is_switch(text: &str) -> bool {
    switch_names(text).is_some()
}

/// The names of the switches `text` is, in order (`/a:h/s/q` is `a`, `s` and
/// `q`), when it is one by [`is_switch`]; `None` for a path.
pub(crate) fn switch_names(text: &str) -> Option<Vec<&str>> {
    use milo_guards_core::{spelling, Flavour};
    let body = text.strip_prefix('/')?;
    if body.is_empty()
        || body.starts_with(['/', '\\'])
        || text.contains(['\\', '.'])
        || spelling::network(text, Flavour::Windows)
        || spelling::device(text, Flavour::Windows).is_some()
    {
        return None;
    }
    let drive = |value: &str| {
        let mut chars = value.chars();
        chars.next().is_some_and(|c| c.is_ascii_alphabetic()) && chars.next() == Some(':')
    };
    let parts: Vec<&str> = body.split('/').collect();
    let run = parts.len() > 1;
    parts
        .into_iter()
        .map(|part| {
            let (name, value) = match part.split_once(':') {
                Some((name, value)) => (name, Some(value)),
                None => (part, None),
            };
            let named = !name.is_empty()
                && (!run || name.chars().count() <= RUN_NAME)
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '+' | '?'));
            (named && !value.is_some_and(drive)).then_some(name)
        })
        .collect()
}

/// The longest name of a switch written in a run of several (`/s/q`,
/// `/mir/np`): a longer part makes the text a path with folders.
const RUN_NAME: usize = 3;

/// The value of a `/NAME:value` switch whose name is one of `names`, without
/// case (`/LOG:C:\x.txt`, `/exclude:list.txt`): a value that is a path, which
/// [`is_switch`] leaves to be judged as one.
pub(crate) fn switch_value<'a>(text: &'a str, names: &[&str]) -> Option<&'a str> {
    let (name, value) = text.strip_prefix('/')?.split_once(':')?;
    names
        .iter()
        .any(|known| name.eq_ignore_ascii_case(known))
        .then_some(value)
}

/// The arguments that are not `/X`-style switches.
pub(crate) fn plain(args: &[Arg]) -> Vec<&Arg> {
    args.iter()
        .filter(|arg| !arg.known().is_some_and(is_switch))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{
        is_option_loader, names_one_path, parse, read_variable_command, ruby_loader, ruby_parts,
        split, split_on, Arg, Dir, Recovery, Split, MAX_DIR_LEN, MAX_LEN, MAX_QUIET, MOST_GRANTED,
        MOST_LOOKED_AT, MOST_RUBY_VALUES,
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
