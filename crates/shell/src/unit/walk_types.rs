//! What the walk of a line keeps as it goes.
//!
//! It keeps the flags it latches, where a unit opens from, and what a redirect,
//! an opening or a function definition holds.

use std::ops::Range;

use super::cd_target::Dir;
use super::Arg;
use crate::Shell;

/// Whether the line surely does what it is noted for, or may not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Certainty {
    /// It surely does: what it gives takes the place of what came before.
    Sure,
    /// It may not.
    ///
    /// It may be a branch that may not run, or a value a command is handed for
    /// itself only.
    Unsure,
}

impl Certainty {
    /// Gives [`Self::Sure`] when `sure`, otherwise [`Self::Unsure`].
    pub(crate) fn of(sure: bool) -> Self {
        if sure {
            Self::Sure
        } else {
            Self::Unsure
        }
    }

    /// Whether it is [`Self::Sure`].
    pub(crate) fn is_sure(self) -> bool {
        self == Self::Sure
    }
}

/// How much of a word a spot covers.
///
/// The spot is kept for the ranges of the line's findings (see
/// [`crate::located`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WordSpan {
    /// The word is exactly one argument.
    Whole,
    /// The word is one of several arguments it holds.
    Part,
}

impl WordSpan {
    /// Gives [`Self::Whole`] when `whole`, otherwise [`Self::Part`].
    pub(crate) fn whole_if(whole: bool) -> Self {
        if whole {
            Self::Whole
        } else {
            Self::Part
        }
    }
}

/// The two options that let a wildcard match a leading dot.
///
/// They are bash's (`shopt -s dotglob`, `GLOBIGNORE`) and zsh's
/// (`setopt globdots`). Each has its own off switch. That switch is an error in
/// the other shell, and so clears only its own. Dotglob is on when either is
/// on.
///
/// zsh's `extendedglob` (see [`crate::words::extended_glob`]) is kept with them: it
/// does not make a wildcard match a leading dot, but reaches as far and is
/// given back the same way.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct DotglobFlags {
    pub(super) bash: bool,
    pub(super) zsh: bool,
    pub(super) extended: bool,
}

impl DotglobFlags {
    pub(super) const ON: Self = Self {
        bash: true,
        zsh: true,
        extended: false,
    };

    pub(super) fn any(self) -> bool {
        self.bash || self.zsh
    }

    /// Returns each shell's flag on when it is on in `self` or `other`.
    pub(crate) fn or(self, other: Self) -> Self {
        Self {
            bash: self.bash || other.bash,
            zsh: self.zsh || other.zsh,
            extended: self.extended || other.extended,
        }
    }
}

/// The folder a redirect opens its file from.
///
/// A redirect on a `cd` is opened before the `cd` runs, so from the folder the
/// `cd` starts in, not the one it goes to.
#[derive(Debug, Clone, Default)]
pub(crate) enum OpensFrom {
    /// Where the line is when the redirect is read.
    #[default]
    Line,
    /// The folder a unit starts in, with the others the line may be in then.
    ///
    /// See [`Start`].
    Start(Box<Start>),
    /// The folder a unit starts in and its others, and also where the unit goes.
    ///
    /// Where the unit goes is where the line is when the redirect is read.
    /// The folder the unit starts in is not certain. Its body may run more
    /// than once, or an earlier `cd` may not have moved the line. So either
    /// may be the one.
    Both(Box<Start>),
    /// Any of these folders, and also where the line is when the redirect is read.
    ///
    /// A call to a function whose body moves the line starts in the folder the
    /// line is in when it is called, which is not known. The folders it was
    /// defined in are the ones the walk can name.
    Among(Vec<Dir>),
}

/// The folder a unit starts in, as [`OpensFrom`] names it.
///
/// Kept behind a box, so an [`OpensFrom`], which the walk holds at every level
/// it recurses through, stays small.
#[derive(Debug, Clone)]
pub(crate) struct Start {
    /// Gives the folder the unit runs in, as [`Unit::dir`] does.
    ///
    /// It is `None` for where the line began.
    pub(super) dir: Dir,
    /// The other folders the line may be in then (as [`Unit::others`]).
    pub(super) others: Vec<Dir>,
    /// Whether a `cd` that may not have run is among what left it there.
    ///
    /// See [`Output::unsure_writes`].
    pub(super) unsure: bool,
    /// For [`OpensFrom::Both`], where the unit went.
    pub(super) went: Went,
}

/// Where a unit that [`OpensFrom::Both`] names went.
#[derive(Debug, Clone)]
pub(super) enum Went {
    /// Where the line is when the redirect is read.
    Here,
    /// This folder (`None`: where the line began).
    ///
    /// It is not where the line is while what the unit's command expands is
    /// read from where it started (see [`Split::enter_start`]).
    To(Dir),
}

impl OpensFrom {
    /// Returns the folder `dir` a unit starts in, with `others` the line may be in.
    ///
    /// No `cd` that may not have run left it there.
    pub(super) fn sure_start(dir: Dir, others: Vec<Dir>) -> Self {
        Self::Start(Box::new(Start {
            dir,
            others,
            unsure: false,
            went: Went::Here,
        }))
    }

    /// Starts a location as [`Self::sure_start`] does, or as one that may not
    /// have run.
    ///
    /// `unsure` is set for a `cd` that may not have run.
    ///
    /// `unsure` says such a `cd` is among what left the line there.
    pub(super) fn start(dir: Dir, others: Vec<Dir>, unsure: bool) -> Self {
        Self::Start(Box::new(Start {
            dir,
            others,
            unsure,
            went: Went::Here,
        }))
    }

    pub(super) fn both(dir: Dir, others: Vec<Dir>, went: Went) -> Self {
        Self::Both(Box::new(Start {
            dir,
            others,
            unsure: true,
            went,
        }))
    }
}

/// A redirect of a file onto the units of a statement.
///
/// Examples are `cmd < f` and `cmd > f`.
#[derive(Debug, Clone)]
pub(crate) struct Redirect {
    /// The units it applies to, by index in [`Output::units`].
    pub(crate) units: Range<usize>,
    pub(crate) target: Arg,
    /// Whether it feeds the units' input (`<`), and not their output.
    pub(crate) input: bool,
    /// Whether the line surely runs it once (see [`Opening::once`]).
    pub(crate) once: bool,
    /// Whether the target is the text fed, and not a file.
    ///
    /// The text fed is a here-string or a here-document.
    pub(crate) text: bool,
    /// The word of its file, when the line is read for its ranges (see
    /// [`Write::spot`]).
    pub(crate) spot: Option<usize>,
}

/// A redirect written on a descriptor by number.
///
/// Examples are `3< file`, `3<<< text` and `3> file`. It is for the script a
/// command is given as that descriptor (`bash /dev/fd/3`).
#[derive(Debug, Clone)]
pub(crate) struct Opening {
    /// The units it applies to, by index in [`Output::units`].
    ///
    /// They are those the shell opens it for. A redirect after a list or a
    /// pipeline is the last command's alone (see [`RedirectForm::placed`]).
    pub(crate) units: Range<usize>,
    /// The number of the descriptor.
    pub(crate) number: u64,
    /// The width in bytes of the command, group or loop it is written on.
    ///
    /// Of two redirects on one descriptor, the shell opens the one on the
    /// wider one first. So the narrower one is what the command gets.
    pub(crate) width: usize,
    /// Its index in [`Redirections::files`] when it names a file.
    ///
    /// It is `None` when it feeds text, copies or closes a descriptor. What it
    /// opens is then not a file the line shows.
    pub(crate) redirect: Option<usize>,
    /// The descriptor it copies, when it is a copy by number (`>&3`, `<&3`).
    pub(crate) copies: Option<u64>,
    /// Whether the line surely runs it once, in no branch, loop or subshell.
    ///
    /// The split sets it as it notes the opening.
    pub(crate) once: bool,
    /// The folders the shell opens its file from (see [`OpensFrom`]).
    ///
    /// For a group they are where it starts, not where its commands go. It is
    /// empty when it names no file.
    pub(crate) from: Vec<Dir>,
}

/// Which way a file redirect moves data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RedirectFlow {
    /// The file feeds the command's input (`<`, `<>`).
    Input,
    /// The command's output goes to the file.
    Output,
}

/// How a redirect is written on a descriptor.
///
/// It holds the descriptor's number, the one it copies, and the width in bytes
/// of what it is written on (see [`Opening`]). It also holds the folders the
/// shell opens its file from. The number is `None` when the redirect writes none and the operator names none
/// either. The operator `<&` names the input's, and `>&` the output's. The
/// number is also `None` when it is no number (`{fd}`).
#[derive(Debug, Clone, Default)]
pub(crate) struct RedirectForm {
    pub(crate) descriptor: Option<u64>,
    /// The descriptor it copies (see [`Opening::copies`]).
    pub(crate) copies: Option<u64>,
    pub(crate) width: usize,
    pub(crate) from: Vec<Dir>,
    /// The units the shell opens it on, when fewer than the redirect is held on.
    ///
    /// Those are the last command of a list or a pipeline that ends in it. So
    /// `a | b 3< f` opens `f` for `b` only, though the redirect is held on
    /// both. It is `None` when they are the same.
    pub(crate) placed: Option<Range<usize>>,
}

/// Units a command is handed the result of.
///
/// These are what runs in its `$(…)` and `<(…)`, in its here-document, and in
/// the value of an argument.
#[derive(Debug, Clone)]
pub(crate) struct NestedUnits {
    /// The command's own units, by index in [`Output::units`].
    pub(crate) command: Range<usize>,
    /// The units that run for it.
    pub(crate) inside: Range<usize>,
}

/// The last commands of the values an `alias` gives one name (see
/// [`Definitions::alias_commands`]).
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

/// Returns the variables `text` names, as `$k`, `${k}` and `${k:-x}` do (`$key` is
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

/// Returns the variables PowerShell `text` names, in lower case, without a scope.
///
/// PowerShell matches them in lower case. `$k`, `${K}` and `$script:k` all name
/// `k`, and `$env:k` names the environment, `env`.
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

/// Returns the variables `text` names in `shell`: see [`referenced`] and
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
    pub(super) dir: Dir,
    /// How many `cd`s this shell had run, and how many units the walk had.
    ///
    /// The `cd`s are as the walk counts them, and a subshell gives them back.
    pub(super) moves: usize,
    pub(super) first: usize,
    /// Whether where the line is then is not certain (see
    /// [`Split::opens_here`]).
    pub(super) unsure: bool,
    /// Whether the definition has a redirect of a file named by a folder.
    pub(super) opens: bool,
    /// Whether the definition surely runs in the line's own shell.
    ///
    /// Then it takes the place of an earlier definition of the same name.
    pub(super) replaces: bool,
    /// Where the definition's redirect opens its file from.
    ///
    /// At each call, it opens it from the folder the call is made in.
    pub(crate) here: OpensFrom,
}

/// A function that a call reaches from a folder the walk cannot always name.
///
/// Either its body moves the line, which the walk applies once, where the
/// function is defined. Or its definition is redirected, which is opened at
/// each call.
#[derive(Debug)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each flag is a separate fact about the function that the walk latches"
)]
pub(super) struct Reaching {
    pub(super) name: String,
    /// Where the line was when the definition began.
    pub(super) dir: Dir,
    /// How many `cd`s the walk had read when the definition ended.
    pub(super) moved: usize,
    /// Whether where the line was then is not certain.
    pub(super) unsure: bool,
    /// Whether the body moves the line, or calls a function that does.
    pub(super) moves: bool,
    /// Whether the definition has a redirect of a file named by a folder.
    pub(super) opens: bool,
    /// How many units that may call it the walk has read.
    pub(super) calls: usize,
    /// Whether it is called in a loop or a function body.
    pub(super) looped: bool,
    /// Whether a finding has said so already.
    pub(super) flagged: bool,
}
