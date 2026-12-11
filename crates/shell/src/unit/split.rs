//! The walk of a line: `Split` holds everything it learns of the line, unit by
//! unit, and the state it keeps of folders, bodies and repeats.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use super::locations::{by_cdpath, cdable, makes_physical, moves_to, names_defaults, Dir};
use super::parse::{sets_environment, Parsed};
use super::variables::{Attributes, Carried, NodeOptions, Noted, RubyValue};
use super::walk::{Assigned, Flag, Hidden, Nested, Opening, OpensFrom, Reaching, Redirect};
use super::{Arg, Names, Stage, Unit, Write};
use crate::extended::{AUTO_CD, EXTENDED_GLOB};
use crate::located::{Placed, Placing};
use crate::startup::Startup;
use crate::{dotglob, extended, startup, Finding, Rule, Shell};

mod assignments;
mod bodies;
mod code;
mod flags;
mod flow;
mod folders;
mod functions;
mod notes;
mod opens;
mod problems;
mod redirects;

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
    pub(super) windows: bool,
    /// Whether the caller names the root of Git Bash (`/`) or Cygwin
    /// (`/cygdrive`) as a mount of the drives (see
    /// [`crate::path::mounts_windows`]): only for the commands that run
    /// Windows programs and add findings, never for how a word is read.
    pub(super) mounted: bool,
    /// Whether the line has a `start` that only a host that names the mount
    /// reads as cmd's: without the mount it is a program the guard does not
    /// know, so what the line does is only known when it runs.
    pub(super) mounted_start: bool,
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
    pub(super) texts: Vec<Arg>,
    /// For each unit that is fed text, which of `texts` feed it, in order.
    pub(super) fed: HashMap<usize, Vec<usize>>,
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
    pub(super) pipelines: usize,
    /// The stage of an outer pipeline that a pipeline runs in, when it runs
    /// in a stage of another: `(a | b) | c` runs `a | b` in the first stage.
    pub(crate) parents: HashMap<usize, Stage>,
    /// Where the `cd`s read so far moved to.
    pub(super) dir: Dir,
    /// Whether `dir` is a place the line moved to that may hold code (see
    /// [`holds_code`]) or is only known when it runs, kept as the `cd`s are
    /// read so the folder's whole name is not read again after each one.
    pub(super) dir_code: bool,
    /// Where the redirects being read open their files from (see
    /// [`OpensFrom`]).
    pub(super) opens_from: OpensFrom,
    /// For each range of units [`Self::starts_in`] has read, the index of the
    /// unit in it that moves the line, if one does: a command with many
    /// redirects asks for its range once for each, and the answers must not
    /// read the command's units again, whatever runs in between.
    pub(super) starts: HashMap<(usize, usize), Option<usize>>,
    /// The same for the folders of the functions a range of units calls that
    /// move the line (see [`Self::function_starts`]).
    pub(super) called: HashMap<(usize, usize), Vec<Dir>>,
    /// Whether a `cd` read so far may not have moved the line: it sits in a
    /// branch, a loop, a function body, a pipeline stage or the background,
    /// or is the left side of `||`. Where the next `cd` starts is then not
    /// certain.
    pub(super) maybe_moved: bool,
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
    pub(super) elsewhere: Vec<Dir>,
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
    pub(super) stayed: Vec<Dir>,
    /// The shell of the last unit the walk added, whose spelling of a folder
    /// [`Self::distinct`] folds; `None` before the first.
    pub(super) fold_shell: Option<Shell>,
    /// Whether the folders a plain `cd` that failed may have left the line
    /// in were once more than [`MAX_ELSEWHERE`]: from then on a later
    /// command's paths are also judged from a folder only known when it
    /// runs (see [`Unit::others`]), which stands for every folder such a
    /// `cd` may leave the line in, so none is kept (see [`Self::set_stayed`]).
    pub(super) adrift: bool,
    /// How many of `writes`, and of `units`, have been judged by their name
    /// when the folders in [`Self::stayed`] were too many.
    pub(super) named_writes: usize,
    pub(super) named_units: usize,
    /// Whether the line may have turned on bash's `cdable_vars` or zsh's
    /// `cdablevars`: a `cd` to a name that is not a folder then goes to the
    /// folder the variable of that name holds, as one by `CDPATH` goes to
    /// a place only known when it runs (see [`by_cdpath`]).
    pub(super) cdable: bool,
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
    pub(super) ever_autocd: bool,
    /// Whether the line is read a second time because it turns `autocd` on
    /// and has a function body, a loop, an alias or a trap, which may run
    /// after that: what they hold is read with it on (see [`split`]).
    pub(super) autocd_bodies: bool,
    /// Whether the line sets `$PSDefaultParameterValues`, or may: by an
    /// assignment to it or to one of its entries, an entry added by its
    /// method (`.Add(key, value)`), or a cmdlet that sets a variable by its
    /// name (`Set-Variable PSDefaultParameterValues @{…}`). A cmdlet it runs
    /// may then take a parameter the line does not write for it
    /// (`'Stop-EC2Instance:Terminate'`).
    pub(crate) defaults: bool,
    /// The folders the last unit added to [`Self::stayed`], when it is a
    /// plain `cd`: the right side of `&&` after it runs only when it ran.
    pub(super) last_stayed: Vec<Dir>,
    /// The folders PowerShell's `Push-Location` saved (see [`Locations`]).
    pub(super) locations: Locations,
    /// How many times the line has saved or taken a folder of a location
    /// stack, or picked the stack: an action that runs later and does
    /// either leaves every stack unknown.
    pub(super) location_steps: usize,
    /// The units that move the line from a folder that is not certain (see
    /// [`Self::maybe_moved`]; a loop or a function body runs again from where
    /// its last `cd` went), by their place in `units`.
    pub(super) unsure_starts: HashSet<usize>,
    /// The units that move the line from a folder that may hold code (see
    /// [`Self::dir_code`]), by their place in `units`: what the shell expands
    /// for one before it runs is read from there (see [`Self::enter_start`]).
    pub(super) code_starts: HashSet<usize>,
    /// For each [`Self::enter_start`] not yet put back, where the command it
    /// read from moved the line to; `None` for one that does not move it.
    pub(super) aways: Vec<Option<Moved>>,
    /// In cmd, the drive the line is on, upper case: where it started, then
    /// where a drive switch, `cd /d` or `pushd` took it. `None` when it is
    /// on no drive or is only known when it runs.
    pub(super) drive: Option<char>,
    /// Whether `drive` is only a guess: the move that put the line there
    /// (`cd /d`, `pushd`, `D:`) may not have run.
    pub(super) drive_guess: bool,
    /// The drive the home directory is on.
    pub(super) home_drive: Option<char>,
    /// Whether the line makes a PowerShell drive (`New-PSDrive`, `ndr`,
    /// `mount`) anywhere, before or after a `cd` in its text: a single letter
    /// in a `cd` may be one of another provider, not a disk.
    pub(super) psdrive: bool,
    /// The drives the line makes with `New-PSDrive`, for the paths on them.
    pub(crate) drives: Vec<crate::path::Made>,
    /// Variables the line sets, unsets or reads into (lower case): a path
    /// built from one of them is no longer the place its name says.
    pub(super) reassigned: Vec<String>,
    /// Whether a POSIX declaration (`export`, `declare` and the like) has a
    /// word, as written, whose name the guard does not read: the part before
    /// its `=` is not a plain name (`export "PATH=./bin"`, `export
    /// PA''TH=./bin`, `export {PATH,X}=./bin`, `export "$v=./bin"`), so it may
    /// set any variable.
    pub(crate) declares_unread: bool,
    /// Variables a `for` loop or a `read` sets (lower case): each holds one
    /// item of what the loop walks, so a rule that counts what a command
    /// reaches reads `"$c"` as every item, not one.
    pub(super) looped: Vec<String>,
    /// What a POSIX line sets its variables to, for the places bash reads a
    /// value again as code (arithmetic, `${!x}`, `${x@P}`).
    pub(crate) values: crate::values::Values,
    /// The characters a backtick `u{…}` made in a PowerShell string that are
    /// a space that is not an ASCII one, a dash or a typographic quote: as a
    /// path or an argument each is the text it holds, but a script that holds
    /// one is not. Noted while a string is read, which only borrows the
    /// walker.
    pub(super) splitting: RefCell<Vec<char>>,
    /// The PowerShell double-quoted strings whose expansions are only known
    /// when they run, by their source, with the text each holds where every
    /// expansion stands as `${}` (see [`Split::template`]). `None` for a
    /// string that holds a `$` or a backtick that is no expansion, which a
    /// reader of the text would take for one. Noted while a string is read,
    /// as `splitting` is.
    pub(super) templates: RefCell<HashMap<String, Option<(String, bool)>>>,
    /// Whether the shell reading the line has turned on a option that lets a
    /// wildcard match a leading dot, bash's or zsh's. Once on it stays on,
    /// except that a subshell or a script in a process of its own gives it
    /// back as it was, and only a certain off switch turns it off.
    pub(super) dotglob: Hidden,
    /// Whether the command being added hands the option to a shell it
    /// starts, and not to itself: `GLOBIGNORE=x bash -c '…'`. The shell that
    /// expands the command's own wildcards has run them before it applies.
    pub(super) scoped_dotglob: bool,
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
    pub(super) carried: Option<Carried>,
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
    pub(super) valued_work: usize,
    /// How many bytes those readings copy.
    pub(super) valued_bytes: usize,
    /// Whether the line has said it has more readings with the values of
    /// variables than it makes.
    pub(super) valued_said: bool,
    /// Whether the line has said it splits a value at an `IFS` only known
    /// when it runs.
    pub(super) ifs_said: bool,
    /// Whether the other folder the line may be in, since the last `cd` it
    /// made, is only the one the command as written leads to: a reading with
    /// a value of a `cd` that has no other reason to leave the line where it
    /// was.
    pub(super) valued_other: bool,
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
    pub(super) unspelled_said: bool,
    /// Whether the line has said it has a word the guard reads as two.
    pub(super) two_said: bool,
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
    pub(super) assigned_anywhere: bool,
    /// The first value of a variable Ruby's tools read that holds the folder
    /// the line is in (see [`Self::note_ruby_pwd`]), and how many programs
    /// the line starts in a folder of their own.
    pub(super) ruby_pwd: Option<String>,
    pub(super) elsewhere_starts: usize,
    /// The first words (the program, and the words after a wrapper) of each
    /// command that has an assignment in front of it: one of them may be a
    /// function the line defines further on, which the assignment is set
    /// for.
    pub(super) prefix_words: Vec<String>,
    /// Whether one of [`Self::prefix_words`] is a function the line defines,
    /// worked out once the line is read.
    pub(super) prefix_calls_function: std::cell::Cell<Option<bool>>,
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
    pub(super) qualified: bool,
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
    pub(super) links: usize,
    /// The list of commands joined by `&&` or `||` being read (see
    /// [`Chain`]).
    pub(super) chain: Chain,
    /// Whether the next list read is the left side of the one being read
    /// (`a && b && c` is `(a && b) && c`), and so part of its chain.
    pub(super) joins: bool,
    /// How deep the line is inside a function body or a loop, whose
    /// commands may run after the line has turned the option on.
    pub(crate) bodies: usize,
    /// The files `BASH_ENV` has been set to anywhere in the line, as a
    /// statement or after `export`, for each shell the line starts: wherever
    /// the shell sits, since a trap action, the next pass of a loop or a
    /// function body may run after the assignment.
    pub(crate) startup: Rc<Vec<Startup>>,
    /// Whether the line has set more `BASH_ENV` files than it reads.
    pub(super) startup_over: bool,
    /// What the line does to `PWD` (see [`Pwd`]).
    pub(super) pwd: Pwd,
    /// How deep the line is inside a loop or a function body, whose
    /// commands run again with other values.
    pub(crate) repeats: usize,
    /// How deep the line is inside a script handed to a shell whose input
    /// is a file or what a pipe gives (`type x.py | cmd /c python`, `cmd
    /// /c python < x.py`): what the script runs is handed that input.
    pub(crate) inherits_input: usize,
    /// Whether the line ever turned the option on, in this shell or in a
    /// script it ran, even if it turned it off again.
    pub(super) ever_dotglob: bool,
    /// Whether the line ever turned zsh's `extendedglob` on, in this shell or
    /// in a script it ran, even if it turned it off again.
    pub(super) ever_extended: bool,
    /// Whether the line is read a second time because it turns
    /// `extendedglob` on and has a function body or a loop, which may run
    /// after that: what they hold is read with it on (see [`split`]).
    pub(super) extended_bodies: bool,
    /// Each function the line defines, by name, with the units of its body:
    /// a call runs them, handed the call's input.
    pub(crate) function_bodies: Vec<(String, Range<usize>)>,
    /// The functions the line defines, for a `GLOBIGNORE=x f` in front of a
    /// call.
    pub(super) functions: Vec<String>,
    /// Whether a unit added so far may change what a builtin's name stands
    /// for (see [`Split::renames_builtins`]), noted as each is added.
    pub(super) renaming: bool,
    /// The units of each function body and alias the line defines, by name:
    /// what a call of the name runs (see [`Split::bodies_of`]).
    pub(super) called_bodies: HashMap<String, Vec<Range<usize>>>,
    /// The names among [`Split::called_bodies`] an `alias` defines, whose
    /// call is its value followed by the call's words (see
    /// [`Split::is_alias`]).
    pub(super) aliases: HashSet<String>,
    /// For each name an `alias` defines, the last command of each value,
    /// by its unit, which a use of the name with words of its own runs with
    /// them after its own; `None` once the name is defined more times than
    /// [`MAX_BODIES`] (see [`Split::alias_command`]).
    pub(super) alias_commands: HashMap<String, Option<Vec<usize>>>,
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
    pub(super) reaching: Vec<Reaching>,
    /// Where each of them is by name, and where each name is first called.
    pub(super) names: Names,
    /// How many definitions of them have a body that moves the line.
    pub(super) moving: usize,
    /// Whether a finding has said that the line defines more than
    /// [`MAX_MOVING_FUNCTIONS`] of them.
    pub(super) moving_flagged: bool,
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
    pub(super) locked: HashSet<String>,
    /// The variables the line gave an attribute that changes what an
    /// assignment gives them (`declare -l`, `-u`, `-i`, `-A`, `-n`): what is
    /// assigned to one is one more value it may hold, next to the value as
    /// written (see [`Self::attributed`]).
    pub(super) attributes: HashMap<String, Attributes>,
    /// Whether a declaration named a variable only known when it runs, which
    /// may be any variable of the two lists above.
    pub(super) locked_any: bool,
    /// How many values an append may still look through (see
    /// [`SCANNED_PER_VALUE`]): each value noted adds that many.
    pub(super) scan_credit: usize,
    /// The units and redirect writes added inside a function body or a loop.
    pub(super) in_body: Vec<usize>,
    pub(super) write_in_body: Vec<usize>,
    pub(super) read_in_body: Vec<usize>,
    /// How many `cd`s this shell has run so far: a later one means an action
    /// that runs later may run from somewhere else. A subshell or a script
    /// in a process of its own gives the count back as it was, as it does
    /// the directory.
    pub(super) moves: usize,
    /// How many `cd`s the walk has read in all, in a subshell or not, which
    /// nothing gives back: how an action that runs later tells it holds one.
    pub(super) moved: usize,
    /// For each of those `cd`s, in order, where it is among the units: the
    /// `cd`'s own unit, or the first unit read after it, or, in a loop, where
    /// the outermost loop or body around it begins, since what the loop runs
    /// before it runs again after it (see [`Self::uncalled_since`]).
    pub(super) moved_at: Vec<usize>,
    /// Whether the line has an action that runs later (see [`Self::later`]),
    /// kept once those are settled.
    pub(super) ever_later: bool,
    /// How many of them go to a folder that is not a whole path the line
    /// writes out (`cd sub`, `cd ..`, `cd -`, `cd "$d"`, a folder a location
    /// stack gives back): one that goes to where it starts from. A loop
    /// whose `cd`s all go to a whole path (`cd /srv/app`) starts each pass
    /// in a folder its first pass may end in (see [`Split::end_body`]).
    pub(super) relative_moves: usize,
    /// The actions that run later in this shell (a `trap`'s script).
    pub(super) later: Vec<Later>,
    /// The values of the variables Ruby loads code through that each loop
    /// body gave, with the units of the body (see [`Split::settle_later`]).
    pub(super) loop_values: Vec<(Range<usize>, Vec<RubyValue>)>,
    /// For each loop and function body the walk is reading, where it began
    /// (see [`Split::end_body`]).
    pub(super) bodies_began: Vec<BodyStart>,
    /// Each function body read: once the line is read, a body a `cd` came
    /// after runs from a folder only known when it runs, and from where each
    /// call is made (see [`Split::settle_bodies`]).
    pub(super) function_runs: Vec<FunctionRun>,
    /// The loops and function bodies that may run again from a folder only
    /// known when it runs (see [`Split::settle_bodies`]).
    pub(super) reruns: Vec<Body>,
    /// Every folder the line may be in when it ends (see
    /// [`Split::note_end`]): where zsh runs a `TRAPEXIT` function.
    pub(super) end: Vec<Dir>,
    /// Where the line was before each folder a wrapper started its program
    /// in (see [`Self::start_in`]), to put it back once that program is
    /// read.
    pub(super) folders: Vec<Place>,
    /// How much nested script text has been read, in bytes (and one for
    /// each script), and how much of the line has been read again (see
    /// [`read_again`]): a line that makes the same script be read again and
    /// again must come back unreadable, not take forever.
    pub(super) nested_read: usize,
    /// How much of the values of the variables a program reads as the
    /// command it runs (`npm_config_call`) has been read as scripts, in
    /// bytes, one for each (see [`read_from_variable`]).
    pub(super) variable_read: usize,
    /// The bytes of text the grammars have parsed for the line, and the
    /// bytes their lexers were handed for it: see [`MAX_LEXED`].
    pub(super) parsed: usize,
    pub(super) lexed: usize,
    /// The pipes the line's scripts hold in all, counted before they are
    /// parsed: see `MAX_LINE_PIPES` in `tangled.rs`.
    pub(super) piped: usize,
    /// Whether the grammar read the line itself (depth 0) with no error, as
    /// the first parse of it in the line's first read found (`split` keeps
    /// it across a read again): `None` while it has not been parsed. Only
    /// the `__testing` feature reads it (`testing::grammar`).
    #[cfg(feature = "__testing")]
    pub(super) grammar: Option<Parsed>,
    /// The characters the lexers of the grammars whose recoveries are
    /// counted moved over for the line, and the recoveries from an error
    /// those grammars started: see [`MAX_SCANNED`] and [`MAX_RECOVERIES`].
    pub(super) scanned: usize,
    pub(super) recoveries: usize,
    /// The reports of its progress the grammars whose recoveries are
    /// counted made for the line without their log: see [`MAX_QUIET`].
    pub(super) quiet: usize,
    /// How many times the line has forked into two readings, each judged
    /// (see [`crate::launch::Launch::Either`]).
    pub(super) forks: usize,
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
    pub(super) fish_codes: usize,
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
    pub(super) repeating: Vec<Repeating>,
    /// The short `repeat` bodies that end with the chain of `&&`, `||` and
    /// `|` their last command is in, or with a statement the walk reads as
    /// a body: the node id of that chain or statement, and where the body
    /// is among `repeating` (see [`Split::left`]).
    pub(super) waits: Vec<(usize, usize)>,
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
pub(super) struct Pwd {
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
pub(super) struct BodyStart {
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
pub(super) struct Body {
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
pub(super) struct FunctionRun {
    body: Body,
    moved: usize,
    name: String,
}

/// Where a command moved the line to, set aside while what the shell
/// expands for it before it runs is read from where it started (see
/// [`Split::enter_start`]).
#[derive(Debug)]
pub(super) struct Moved {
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
pub(super) struct Chain {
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
pub(super) struct Later {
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
}
