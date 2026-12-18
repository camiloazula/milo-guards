//! Words that start a command, and the assignments that stand before one.
//!
//! The words are `coproc`, `time`, `!`, `{` and zsh's `repeat`. This file also
//! answers three questions the driver asks of a program's words. Does a runner
//! run a variable's value? Does a wrapper pass on an environment? Does a
//! program keep its words from a brace list?

use super::interpreters::ShellFamily;
use super::option_readers::runs;
use crate::launch::Launch;
use crate::unit::{self, Arg, RepeatBody, Unit};
use std::borrow::Cow;

/// Whether another program's output is piped into the unit.
pub(super) fn piped(unit: &Unit) -> bool {
    unit.stage.is_some_and(|stage| stage.index > 0)
}

/// Whether the unit is handed an input of its own.
///
/// The input is another program's output piped into it, or a file, a
/// here-document or a here-string redirected onto it (`python < x.py`).
pub(in crate::launch) fn fed(unit: &Unit) -> bool {
    piped(unit) || unit.stdin.is_some()
}

/// Returns what `coproc` runs: its first word past all of these.
///
/// - an optional name
/// - the `{` words that open a group (`coproc NAME { { cmd; }; }`)
/// - what stands before a command (`NAME=value` words, `!`)
///
/// A loop, a conditional or a function after it is not read (`coproc while …;
/// do …; done`, also inside a group). The grammar cuts it into pieces, with its
/// body behind the program `do`.
pub(crate) fn coproc(words: CommandPrefixArgs<'_>) -> Launch {
    command_after(words, coproc_name(words.args), StartedBy::Other)
}

/// Returns how many words name a `coproc` (`coproc NAME { … }`): one or none.
///
/// A name stands before a group or a compound command; before a simple command
/// the first word is the program.
pub(crate) fn coproc_name(args: &[Arg]) -> usize {
    let word = |at: usize| args.get(at).and_then(Arg::known);
    let opens = |at: usize| word(at).is_some_and(opens_group);
    let compound = |at: usize| word(at).is_some_and(|text| COMPOUND.contains(&text));
    let stuck = |at: usize| word(at).is_some_and(stuck_group);
    usize::from(!opens(0) && !stuck(0) && (opens(1) || stuck(1) || compound(1)))
}

/// Counts the groups a `coproc` opens when its words past the name are only `{`.
///
/// The group's commands are then on the lines after it (`coproc NAME {`, a
/// newline, `ls`). It is `None` when it has other words, or none.
pub(in crate::launch) fn coproc_opens_only(args: &[Arg]) -> Option<usize> {
    let rest = args.get(coproc_name(args)..).unwrap_or_default();
    (!rest.is_empty() && rest.iter().all(|arg| arg.known().is_some_and(opens_group)))
        .then(|| coproc_groups(rest))
}

/// Returns how many groups `args` open for a zsh `repeat`, and the body they start.
///
/// The body is a list after `do`, or else a group. This holds only when
/// nothing comes after them: `repeat 3 {` and `repeat 3 do` with the body on
/// the lines after them.
pub(in crate::launch) fn repeat_opens_only(args: &[Arg]) -> Option<(usize, RepeatBody)> {
    let rest = args.get(1..).unwrap_or_default();
    let mut opens_do = false;
    for arg in rest {
        match arg.known() {
            Some("do") => opens_do = true,
            Some(text) if opens_group(text) => {}
            _ => return None,
        }
    }
    let body = if opens_do {
        RepeatBody::Do
    } else {
        RepeatBody::Group
    };
    (!rest.is_empty()).then(|| (coproc_groups(rest), body))
}

/// Which word started a command of its own, for [`command_after`].
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::launch) enum StartedBy {
    /// zsh's `repeat`, whose list may open with a `do`.
    Repeat,
    /// Any other: `coproc`, `time`, `!`, `{`, `nocorrect`.
    Other,
}

/// Returns what runs after a word that starts its own command, from word `at`.
///
/// Such words are `coproc`, `time`, `!`, `{` and zsh's `repeat`. What runs
/// is the first word past the `{` words that open a group, `!` and
/// `NAME=value` words. After `repeat`, it is past the `do` that opens its
/// list too. A loop, a conditional or a function there (`time for …; do …;
/// done`, also inside a group) is not read. The grammar cuts it into pieces,
/// its body behind the program `do`. Nor is a group whose `{` is stuck to a
/// word (`{rm`), a group zsh runs that the grammar reads as a program.
pub(in crate::launch) fn command_after(
    words: CommandPrefixArgs<'_>,
    mut at: usize,
    started_by: StartedBy,
) -> Launch {
    let repeat = started_by == StartedBy::Repeat;
    let args = words.args;
    let word = |at: usize| args.get(at).and_then(Arg::known);
    // An assignment is stepped over whatever its value. A dynamic one
    // (`X=$(f)`, `X="$y"`) is the command's own too. A word that only reads as
    // one by its value (`'X'=v`) is the program. So is a word given to the
    // program a wrapper runs: `command time X=v cmd` runs a program named
    // `X=v`.
    while words.steps_over(at)
        || word(at).is_some_and(|text| opens_group(text) || text == "!" || (repeat && text == "do"))
    {
        at += 1;
    }
    if word(at).is_some_and(|text| COMPOUND.contains(&text)) {
        Launch::Opaque("starts a compound command that cannot be read")
    } else if word(at).is_some_and(stuck_group) {
        Launch::Opaque("starts a group whose commands cannot be read")
    } else if word(at).is_some_and(|text| is_assignment(text) && !text.contains('/')) {
        // A word that reads as an assignment and was not stepped over is a
        // program of that name. No one writes that on purpose (`time 'X'=1
        // cmd`, `command time X=1 cmd`), so the guard does not say the line is
        // safe. A path (`X=/../bin/rm`) is judged where it lands.
        Launch::Unsure(LOOKS_LIKE_ASSIGNMENT, Box::new(runs(args, Some(at))))
    } else {
        runs(args, Some(at))
    }
}

/// Why the line is unknown when the program reads as an assignment.
pub(super) const LOOKS_LIKE_ASSIGNMENT: &str = "runs a program named like a variable assignment";

/// Returns how many groups the words before a `coproc`'s command open.
///
/// This also holds for `time`, `!` and `repeat`. Each `{` of the words
/// [`command_after`] steps over counts (`{ {` is one word, two groups).
pub(in crate::launch) fn coproc_groups(own: &[Arg]) -> usize {
    own.iter()
        .filter_map(Arg::known)
        .filter(|text| opens_group(text))
        .map(|text| text.matches('{').count())
        .sum()
}

/// Whether `key` starts its own command, while the grammar reads it as a
/// program.
///
/// These are bash's and zsh's `time`, `!`, the `{` of a group, and zsh's
/// `repeat`.
///
/// fish's `begin`, `and`, `or` and `not` start one too: each runs the
/// command after the `NAME=value` words it is given, as `time` does.
pub(in crate::launch) fn starts_command(key: &str, dialect: Option<ShellFamily>) -> bool {
    matches!(key, "time" | "!" | "repeat" | "nocorrect")
        || opens_group(key)
        || (dialect == Some(ShellFamily::Fish) && matches!(key, "begin" | "and" | "or" | "not"))
}

/// Whether `text` is a `{` stuck to a word (`{rm`).
///
/// zsh runs it as a group, and the grammar reads it as one word.
pub(super) fn stuck_group(text: &str) -> bool {
    text.starts_with('{') && !opens_group(text)
}

/// The words that open a compound command with a body of its own.
pub(super) const COMPOUND: [&str; 7] =
    ["while", "until", "if", "for", "select", "case", "function"];

/// The words that open the body of a loop or a branch of a conditional.
pub(super) const BODY: [&str; 4] = ["do", "then", "elif", "else"];

/// Whether `text` is the `{` of a group, or several of them in one word.
///
/// The grammar reads `{ {` as one word.
pub(crate) fn opens_group(text: &str) -> bool {
    text.starts_with('{') && text.chars().all(|c| c == '{' || c.is_whitespace())
}

/// Whether `text` is a `NAME=value` assignment.
///
/// The shell takes it off before the command. `NAME+=value` and `NAME[i]=value`
/// count too.
pub(crate) fn is_assignment(text: &str) -> bool {
    let Some((name, _)) = text.split_once('=') else {
        return false;
    };
    let name = name.strip_suffix('+').unwrap_or(name);
    let name = name.split_once('[').map_or(name, |(name, _)| name);
    name.chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Whether `text` is a `NAME=value` assignment to fish.
///
/// Its name is letters, digits and `_`, directly followed by `=`. Before a
/// command, fish has no `NAME+=value` and no `NAME[i]=value`; such a word is
/// the program.
pub(super) fn is_fish_assignment(text: &str) -> bool {
    text.split_once('=').is_some_and(|(name, _)| {
        name.chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// Whether `arg` is a `NAME=value` assignment as it is written.
///
/// It starts with a name that is not quoted, an optional `+`, and an `=`. The
/// value may be anything, including a dynamic one (`X=$(f)`, `X="$y"`, `X=$y`).
pub(crate) fn is_assignment_word(arg: &Arg) -> bool {
    match arg {
        Arg::Known(text) => is_assignment(text),
        Arg::Unknown(text) => is_assignment(text),
        Arg::Template { source, .. } => is_assignment(source),
        Arg::Input | Arg::Null => false,
    }
}

/// Whether the argument at `at` of `unit` is a `NAME=value` assignment as written.
///
/// It is not one that only reads as one by its value (`'X'=v`, `X\=v`); the
/// shell takes that for the program. The `fish` shell takes only a plain name
/// before the `=`, and `+=` and `[i]=` are not plain names.
pub(in crate::launch) fn assignment_at(unit: &Unit, at: usize, fish: bool) -> bool {
    unit.args.get(at).is_some_and(|arg| {
        let word = if fish {
            match arg {
                Arg::Known(text) | Arg::Unknown(text) => is_fish_assignment(text),
                Arg::Template { source, .. } => is_fish_assignment(source),
                Arg::Input | Arg::Null => false,
            }
        } else {
            is_assignment_word(arg)
        };
        word && !unit.lookalike(at)
    })
}

/// Whether `wrapper`, a word taken off in front of a program, is the shell's own.
///
/// Such a word runs the command after it and steps over its `NAME=value`
/// words. They are `time`, `!`, a `{` that opens a group, `coproc`, zsh's
/// `repeat` and its `do`, and fish's `begin`, `and`, `or` and `not`.
///
/// Any other wrapper (`command`, `env`, `sudo`, `timeout`, `xargs`, `find
/// -exec`, ...) runs a program. A `time`, `!` or `not` after one is a program
/// of that name, which takes no assignments; its first word is the program. The
/// wrappers include fish's `command` and `builtin`, and whatever the guard does
/// not know.
pub(super) fn is_shell_word(wrapper: &str) -> bool {
    matches!(
        wrapper,
        "time" | "!" | "coproc" | "repeat" | "do" | "begin" | "and" | "or" | "not" | "nocorrect"
    ) || opens_group(wrapper)
}

/// The arguments of a word that starts a command of its own.
///
/// Such words are `time`, `!`, `{`, `coproc` and fish's `not`. It holds what
/// is needed to step over the words before the program:
/// - which of them are assignments as they are written (`fish`: as fish
///   takes them);
/// - whether the word is a program a wrapper runs, one that steps over
///   nothing.
#[derive(Clone, Copy)]
pub(crate) struct CommandPrefixArgs<'a> {
    args: &'a [Arg],
    unit: Option<&'a Unit>,
    fish: bool,
}

/// Returns the variables a `coproc`, `time`, `!` or `{` sets for the command it runs.
///
/// They are the assignments before the program `launched` starts. This is for
/// `effect`.
pub(in crate::launch) fn assigned_before(
    unit: &Unit,
    launched: &Launch,
    fish: bool,
) -> Vec<String> {
    let Launch::Runs(start) = *launched else {
        return Vec::new();
    };
    unit.args
        .iter()
        .enumerate()
        .take(start)
        .filter(|(at, _)| assignment_at(unit, *at, fish))
        .filter_map(|(_, arg)| arg.text().split(['=', '+', '[']).next())
        .map(str::to_string)
        .collect()
}

/// Returns the files `source` and `.` run, from their `args`.
///
/// The file is the first operand after a `--`. With `-p PATH` (bash 5.3), it is
/// the file of that name in each folder of the list `PATH` names. When the
/// `PATH` word is dynamic, it is that word.
pub(crate) fn sourced(args: &[Arg]) -> Vec<Cow<'_, Arg>> {
    fn skip(args: &[Arg]) -> &[Arg] {
        match args.first().and_then(Arg::known) {
            Some("--") => args.get(1..).unwrap_or_default(),
            _ => args,
        }
    }
    let args = skip(args);
    if args.first().and_then(Arg::known) != Some("-p") {
        return args.first().map(Cow::Borrowed).into_iter().collect();
    }
    let Some((dirs, rest)) = args.get(1..).and_then(<[Arg]>::split_first) else {
        return Vec::new();
    };
    let Some(file) = skip(rest).first() else {
        return vec![Cow::Borrowed(dirs)];
    };
    match (dirs.known(), file.known()) {
        (Some(dirs), Some(name)) if !name.contains('/') => dirs
            .split(':')
            .map(|dir| match dir {
                "" => Arg::Known(name.to_string()),
                dir => Arg::Known(format!("{}/{name}", dir.trim_end_matches('/'))),
            })
            .map(Cow::Owned)
            .collect(),
        (None, Some(name)) if !name.contains('/') => vec![Cow::Borrowed(dirs)],
        _ => vec![Cow::Borrowed(file)],
    }
}

/// Whether a script path is the program's own input: what is piped into it.
pub(crate) fn is_stdin(path: &str) -> bool {
    matches!(path, "-" | "/dev/stdin" | "/dev/fd/0" | "/proc/self/fd/0")
}

impl<'a> CommandPrefixArgs<'a> {
    /// Returns the arguments of `unit`, read as fish's when `fish`.
    pub(crate) fn of(unit: &'a Unit, fish: bool) -> Self {
        Self {
            args: &unit.args,
            unit: Some(unit),
            fish,
        }
    }

    /// Returns the arguments of `unit`, read as fish's.
    pub(crate) fn of_fish(unit: &'a Unit) -> Self {
        Self {
            args: &unit.args,
            unit: Some(unit),
            fish: true,
        }
    }

    /// Returns `args`, of which nothing is known but their values.
    pub(crate) fn of_values(args: &'a [Arg]) -> Self {
        Self {
            args,
            unit: None,
            fish: false,
        }
    }

    /// Whether the word at `at` is one that is stepped over.
    ///
    /// Such a word is an assignment as written. The word must be the shell's,
    /// and every wrapper in front of it a word of the shell too, never a
    /// program's.
    fn steps_over(&self, at: usize) -> bool {
        match self.unit {
            Some(unit) => {
                assignment_at(unit, at, self.fish)
                    && !unit.form.plain_time
                    && unit.wrappers.iter().all(|wrapper| is_shell_word(wrapper))
            }
            None => self.args.get(at).is_some_and(is_assignment_word),
        }
    }
}

/// Whether `script`, which the runner `key` of `unit` runs, is a variable's
/// value.
///
/// The variable is one the line sets (`npm_config_call`). The script is not
/// text of its own.
pub(in crate::launch) fn runs_variable(key: &str, unit: &Unit, script: &Arg) -> bool {
    matches!(key, "npx" | "npm")
        && unit
            .argument_variables
            .iter()
            .any(|(name, value)| unit::npm_call(name) && value == script)
}

/// Whether the wrapper `key` may hand its program an environment of its own.
///
/// Examples are `env FOO=1`, `sudo FOO=1` and `xargs`.
///
/// Every wrapper may, except the few that only change how the program runs
/// (`nice`, `timeout`). The words that start a command of their own (`time`,
/// `!`, `{`, zsh's `repeat`) hand it the assignments among `own`. Those are the
/// words before it (`time FOO=1 cmd`).
pub(in crate::launch) fn sets_environment(
    key: &str,
    unit: &Unit,
    start: usize,
    dialect: Option<ShellFamily>,
) -> bool {
    if starts_command(key, dialect) {
        return (0..start).any(|at| assignment_at(unit, at, dialect == Some(ShellFamily::Fish)));
    }
    !matches!(
        key,
        "nice"
            | "ionice"
            | "nohup"
            | "builtin"
            | "timeout"
            | "gtimeout"
            | "gtime"
            | "command"
            | "exec"
            | "setsid"
            | "unbuffer"
            | "winpty"
            | "stdbuf"
            | "caffeinate"
            | "and"
            | "or"
            | "not"
            | "noglob"
            | "-"
    )
}

/// Whether the words of a brace list are left unread for the program `key`.
///
/// `key` is the program a command runs once its wrappers are off. Its words
/// are not read when it changes how the shell reads the rest of the line (an
/// option, a variable, a name, the folder). Nor are they when it reads its
/// words again as code (`eval`). Its second reading would make the change
/// twice, or undo what the first made.
pub(in crate::launch) fn keeps_its_words(key: &str, unit: &Unit) -> bool {
    match key {
        "shopt" | "setopt" | "unsetopt" | "emulate" | "export" | "declare" | "typeset"
        | "local" | "readonly" | "read" | "mapfile" | "readarray" | "alias" | "unalias"
        | "hash" | "enable" | "unset" | "let" | "eval" | "cd" | "chdir" | "pushd" | "popd" => true,
        // The words after `set --` are only the positional parameters.
        "set" => unit.args.first().and_then(Arg::known) != Some("--"),
        "printf" => unit
            .args
            .iter()
            .filter_map(Arg::known)
            .any(|arg| arg.starts_with("-v")),
        _ => false,
    }
}
