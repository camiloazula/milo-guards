//! Where a `cd`, `pushd` or `popd` moves the shell.
//!
//! It holds the target a unit moves to, how the dots in it fold, and the lists
//! of folders the walk keeps.

use std::borrow::Cow;
use std::ops::Range;
use std::rc::Rc;

use super::limits::{MAX_DIR_LEN, MAX_DIR_PARTS, MAX_ELSEWHERE};
use super::{Arg, Unit};
use crate::arg::has_flag;
use crate::arg::{operands, plain};
use crate::Shell;

/// Whether a name may hold code or stand for other names as the working directory.
///
/// The name may do so once the shell has it as the working folder. It holds:
/// - `$(…)` or a backtick;
/// - a backslash (`\044(…)`);
/// - a wildcard, which matches a name the line made but did not write out (`*`,
///   `?`, `[`, and an extglob's `+(`, `@(`, `!(`).
pub(super) fn holds_code(name: &str) -> bool {
    name.contains(['$', '`', '\\', '*', '?', '['])
        || ["+(", "@(", "!("].iter().any(|glob| name.contains(glob))
}

/// Whether `unit` makes the shell keep the physical path as its working
/// directory.
///
/// Such units are `cd -P` and `pushd -P`, `set -P`, `set -o physical`, `shopt
/// -so physical`, and a bash that starts with the same option. It is read
/// loosely: an option turned off again still counts.
pub(super) fn makes_physical(unit: &Unit) -> bool {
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

/// Returns the drive a cmd unit switches to.
///
/// `D:` is read as the program `D` given `:`.
pub(super) fn cmd_drive_switch(unit: &Unit) -> Option<char> {
    let program = unit.program.known()?;
    let mut chars = program.chars();
    let letter = chars.next().filter(char::is_ascii_alphabetic)?;
    (chars.next().is_none() && unit.args.first().and_then(Arg::known) == Some(":"))
        .then_some(letter)
}

/// Returns the folders in `elsewhere` and `stayed` that are not `dir`, each once.
///
/// A dynamic folder is among them when the line is `adrift` (see
/// [`Unit::others`]).
pub(super) fn others(
    dir: Option<&Arg>,
    elsewhere: &[Dir],
    stayed: &[Dir],
    adrift: bool,
) -> Vec<Dir> {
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

/// Adds `folder` to `folders`, while they are fewer than [`MAX_ELSEWHERE`].
///
/// It is not added when it is there already, or is dynamic. A loop's or a
/// body's dynamic folder stands for every one.
pub(super) fn add_folder(folders: &mut Vec<Dir>, folder: &Dir) {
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

/// Returns the ranges of indices `bodies` cover, each once and in order, with their folders.
///
/// Each range comes with the folders of every body that holds it. Bodies nest,
/// so each one's folders are joined once with those of the one around it. An
/// index is read once however deep it is. Each range has at most
/// [`MAX_ELSEWHERE`] known folders, and the dynamic one.
pub(super) fn spread(
    bodies: impl Iterator<Item = (Range<usize>, Vec<Dir>)>,
) -> Vec<(Range<usize>, Folders)> {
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

/// A folder the line is in.
///
/// It is `None` where the line began, and otherwise where a `cd` moved.
///
/// It is shared, not copied. Every unit after a `cd` holds the folder it is in.
/// A dynamic folder keeps its whole text, such as a path of 30 KB, which no
/// `cd` follows. So a copy per unit made the memory of a line grow with the
/// square of its length.
pub(crate) type Dir = Option<Rc<Arg>>;

/// The folders a unit may run again from, shared by every unit of a body.
///
/// See [`Unit::rerun`].
pub(crate) type Folders = Rc<Vec<Dir>>;

/// Where a loop pass or a call before a unit may have left the line.
///
/// The pass is one of a loop, and the call is one of a function. See
/// [`Unit::again`].
pub(super) const AGAIN: &str = "where a pass or a call before it left the line";

/// Whether `a` and `b` are the same folder to judge a path from.
///
/// They are when they are the same one. They are too when both are dynamic.
/// From those every relative path is dynamic too, whatever their text says.
pub(super) fn same_folder(a: Option<&Arg>, b: Option<&Arg>) -> bool {
    a == b || matches!((a, b), (Some(a), Some(b)) if a.known().is_none() && b.known().is_none())
}

/// Returns the folder `folder` names, as a key two spellings of one folder share.
///
/// The `..` a `cd` folds is folded under the rules of `folds`, the shell whose
/// spelling it is (`None`: not folded). So two spellings of one folder compare
/// equal, as do any two dynamic folders. `None` is where the line began.
pub(super) fn folder_key(folder: Option<&Arg>, folds: Option<Shell>) -> Option<Cow<'_, Arg>> {
    match (folder, folds) {
        // Every dynamic folder is one (see [`same_folder`]).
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

/// Whether `unit` may turn on bash's `cdable_vars` or zsh's `cdablevars`.
///
/// Examples are `shopt -s cdable_vars`, `setopt CDABLE_VARS`,
/// `set -o cdablevars` and `unsetopt nocdablevars`. It counts any word that
/// names the option, however zsh spells it and whichever way it is
/// switched. A dynamic option counts too.
pub(super) fn cdable(unit: &Unit) -> bool {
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

/// Whether `unit` is a PowerShell cmdlet that names
/// `$PSDefaultParameterValues` when it sets a variable.
///
/// It sets a variable, or an item of the `Variable:` drive, by its name.
/// Examples are `Set-Variable PSDefaultParameterValues @{…}` and `Set-Item
/// Variable:PSDefaultParameterValues $d`. See
/// [`PowerShellState::sets_defaults`].
pub(super) fn names_defaults(unit: &Unit) -> bool {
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

/// Returns where a POSIX `cd` or `pushd` to `target` goes when the line sets `CDPATH`.
///
/// A relative name that does not start with `.` or `..` is looked up in each
/// folder `CDPATH` names before the working folder. So it goes to a dynamic
/// place. So it does with `cdable_vars` on (see [`ShellOptions::cdable`]),
/// which takes a name that is not a folder for a variable that holds one.
pub(super) fn by_cdpath(unit: &Unit, target: Arg) -> Arg {
    let searched = (unit.read_as.autocd
        || matches!(unit.key().as_deref(), Some("cd" | "chdir" | "pushd")))
        && target.known().is_some_and(|text| {
            let first = text.split('/').next().unwrap_or_default();
            !text.is_empty() && !matches!(first, "" | "." | "..") && !text.starts_with('~')
        });
    match target {
        Arg::Known(text) if searched => Arg::Unknown(text),
        other => other,
    }
}

/// Whether a `cd` to `target` only steps up (`..`, `../..`) or stays (`.`).
///
/// It goes back through folders the shell came through, so it is taken as run
/// (see [`Locations::stayed`]).
pub(super) fn steps_up(target: &Arg, shell: Shell) -> bool {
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

/// Whether a `cd` to `target` goes to a whole path the line writes out.
///
/// It goes there wherever it starts from. Examples are `/srv/app` or `~/app` in
/// a POSIX shell, and `C:\app` in PowerShell and cmd.
pub(super) fn whole_path(target: &Arg, shell: Shell) -> bool {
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
pub(super) fn names_after_dots(text: &str) -> bool {
    text.split('/')
        .skip_while(|part| *part != "..")
        .any(|part| !matches!(part, "" | "." | ".."))
}

/// Whether the folder `text`, the `cd`s joined, is too long or too deep.
///
/// It is too long past [`MAX_DIR_LEN`], and too deep past [`MAX_DIR_PARTS`].
pub(super) fn too_long(text: &str) -> bool {
    text.len() > MAX_DIR_LEN || text.matches(['/', '\\']).count() > MAX_DIR_PARTS
}

/// Returns `text`, a folder the `cd`s joined, with its `..` parts folded.
///
/// They are folded as a `cd` folds them.
///
/// Each `..` after a name is folded into it, so `a/b/../..` is `.`. Each
/// empty part past the first is dropped. The part after a root (`/`, `C:`,
/// `~`) is not folded, so the folder stays one below it.
///
/// `None` for a text the walk does not fold: one that starts with two
/// separators (`\\server\share`, `//x`) or names a provider path (`a::b`).
pub(super) fn fold_dots(text: &str, shell: Shell) -> Option<String> {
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

/// Returns where a `cd` (`pushd`, `Set-Location`) moves to, when `unit` is one.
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
    // A block or a script run by a dynamic name may hold a `cd` of the
    // session.
    if unit.acts.relocates {
        return Some(Arg::Unknown(unit.program.text().to_string()));
    }
    let program = unit.program.known()?;
    // zsh's `autocd` runs a command of one word as a `cd` to it.
    if unit.read_as.autocd {
        return Some(Arg::Known(program.to_string()));
    }
    if let Some(moved) = moved_by_name(unit, program) {
        return Some(moved);
    }
    let key = unit.key()?;
    builtin_target(unit, key)
}

/// Returns where a program name that is itself a move goes.
///
/// It goes to a drive (`D:`), or it is a `cd` joined to its folder (`cd..`,
/// `cd\`).
fn moved_by_name(unit: &Unit, program: &str) -> Option<Arg> {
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
    None
}

/// Returns where the builtin or cmdlet `key` of `unit` moves to.
///
/// It is set when the builtin or cmdlet is one that moves.
fn builtin_target(unit: &Unit, key: String) -> Option<Arg> {
    match (unit.shell, key.as_str()) {
        (Shell::Posix, "cd" | "chdir") => match operands(&unit.args, &[]).first() {
            Some(Arg::Known(dash)) if dash == "-" => Some(Arg::Unknown(dash.clone())),
            // A directory stack entry is a dynamic folder.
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
        // session (see `launch`), whose `cd` moves the line. Any other may
        // hold one the guard does not see.
        (Shell::PowerShell, "invoke-expression") => {
            let params = crate::powershell::Params::read(&unit.args);
            match params
                .values(&["command"])
                .first()
                .or(params.positional.first())
            {
                Some(Arg::Known(_)) if !unit.acts.downloaded => None,
                Some(script) => Some(Arg::Unknown(script.text().to_string())),
                None => Some(Arg::Unknown(key)),
            }
        }
        _ => None,
    }
}

/// Returns where a PowerShell `Set-Location` or `Push-Location` moves to.
///
/// `None` when it does not move. The command is read by its own
/// parameters, so the value of `-StackName` is not the folder. A `--` ends
/// the parameters, so it is not the path: `cd -- -` is the history step and
/// `cd -- X` goes to X.
///
/// With no path:
/// - a stage after the first takes it from the pipeline;
/// - the first `Set-Location` goes home;
/// - a `Set-Location -StackName` only picks the stack `Pop-Location` takes
///   from;
/// - a `Push-Location` saves where the line is and stays there.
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

/// Whether `unit` sets an alias that may stand in for a location cmdlet.
///
/// `unit` is a PowerShell command whose name is `key`. The alias may stand
/// in for a location cmdlet when it is:
/// - named as one (`Set-Alias popd Get-Date`);
/// - one that stands for one under another name;
/// - one whose name is dynamic (`Set-Alias $n …`, `Import-Alias`).
pub(super) fn renames_location(unit: &Unit, key: &str) -> bool {
    match key {
        "set-alias" | "new-alias" | "sal" | "nal" => unit.args.iter().any(|arg| match arg {
            Arg::Known(word) => crate::powershell::names_location(word),
            _ => true,
        }),
        "import-alias" | "ipal" => true,
        _ => false,
    }
}

/// Returns where a POSIX `pushd` moves to, `None` when it does not move.
///
/// Its options come before the folder, as `cd`'s do, and none is the folder:
/// - `-n`: the stack is changed and the shell stays where it is;
/// - `-L` and `-P`: how a link in the folder is followed. A shell may take
///   them and another refuse; they are read as taken.
///
/// What names no folder is not guessed at:
/// - `pushd` alone swaps the top of the stack;
/// - `pushd +1` and `pushd -1` rotate it;
/// - `-` goes back;
/// - an option the guard does not know (`-q`, `--help`), or a dynamic word, may
///   be any of them. So the folder is dynamic.
///
/// A `--` ends the options.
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

/// The builtins and reserved words of zsh.
///
/// With `autocd` on, a command of one of these names runs as itself, never as a
/// `cd` (see [`Autocd::on`]).
pub(super) const ZSH_BUILTINS: &[&str] = &[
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
