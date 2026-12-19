//! cmd's built-in commands and the Windows tools that delete or copy.
//!
//! Each is read by the switches it takes.

use crate::detect::Checker;
use crate::path::{Access, Place};
use crate::unit::{switch_names, switch_value, Arg, Unit};
use crate::Rule;
use milo_guards_core::spelling::{glob, verbatim};
use milo_guards_core::Flavour;
use std::borrow::Cow;

impl Checker<'_> {
    /// Judges `del /s` from the workspace folder.
    ///
    /// It deletes the files of every folder below it that its name pattern
    /// matches. It takes `.git`'s own files (`HEAD`, `config`, `index`, ...)
    /// when the pattern can match one. The guard takes cmd to search hidden
    /// folders too. This is not checked on Windows, and a false safe is the
    /// worse mistake. A pattern deeper in the workspace is the agent's, as
    /// `.git` there is not the model's to protect.
    pub(super) fn judge_del_search(&mut self, unit: &Unit, targets: &[Arg]) {
        for target in targets {
            let Arg::Known(text) = target else {
                continue;
            };
            let at = text.rfind(['/', '\\', ':']).map_or(0, |at| at + 1);
            // cmd reads no wildcard in a folder part (`*\x`): the resolver
            // judges the whole path. The `?` of a long-path prefix
            // (`\\?\C:\...`) is not a wildcard.
            let folder_text = &text[..at];
            if glob::has_wildcard(verbatim(folder_text).unwrap_or(folder_text)) {
                continue;
            }
            let reaches = glob::can_match_git_entry(&text[at..], Flavour::Windows);
            let folder = Arg::Known(folder_of(&text[..at]));
            if reaches
                && matches!(
                    self.landing_of(unit.shell, unit.scope(), &folder, Access::Item),
                    Place::Workspace { exact: true }
                )
            {
                self.add_finding(
                    Rule::Delete,
                    "deletes files in every folder below the workspace, the repository's history among them",
                    Some(target),
                );
            }
        }
    }
}

/// Returns whether the program is written with its `.exe`.
///
/// Examples are `sort.exe` and `C:\Windows\System32\SORT.EXE`. Such a name is
/// the program itself, where the bare name may be a PowerShell alias.
pub(super) fn names_exe(unit: &Unit) -> bool {
    unit.program.known().is_some_and(|program| {
        let name = program.rsplit(['/', '\\']).next().unwrap_or(program);
        name.trim_end_matches(['.', ' '])
            .to_ascii_lowercase()
            .ends_with(".exe")
    })
}

/// What `sdelete` is given: its operands, and what it does to them.
pub(super) struct SdeleteArgs<'a> {
    /// The operands, its options and their values left out.
    pub(super) operands: Vec<&'a Arg>,
    /// Whether `-z` or `-c` makes the operands drives whose free space it overwrites.
    ///
    /// Without them, the operands are files it deletes.
    pub(super) wipes_free_space: bool,
}

/// Returns what `sdelete` is given.
///
/// Its options start with `-` or `/` (`-s`, `/q`, `-p 3`). The option `-p`
/// takes the number of passes.
pub(super) fn sdelete(args: &[Arg]) -> SdeleteArgs<'_> {
    let mut operands = Vec::new();
    let mut free = false;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let option = arg
            .known()
            .and_then(|text| text.strip_prefix(['-', '/']))
            .filter(|name| !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric()));
        match option.map(str::to_ascii_lowercase).as_deref() {
            Some("z" | "c") => free = true,
            Some("p") => {
                iter.next();
            }
            Some(_) => {}
            None => operands.push(arg),
        }
    }
    SdeleteArgs {
        operands,
        wipes_free_space: free,
    }
}

/// The switches of `robocopy` that name a log file it writes.
///
/// `/LOG+:` and `/UNILOG+:` add to it, and the others replace it.
pub(super) const ROBOCOPY_LOGS: [&str; 4] = ["log", "log+", "unilog", "unilog+"];

/// Returns whether `arg` is a `/NAME:value` switch with one of `names`.
///
/// Its value may be known or dynamic (`/LOG:%X%`).
pub(super) fn is_switch_with_value(arg: &Arg, names: &[&str]) -> bool {
    written(arg).is_some_and(|text| switch_value(&text, names).is_some())
}

/// Returns the text of `arg` as the program reads a switch.
///
/// It is its value. For a dynamic one, it is its text with each expansion as
/// written and without the quotes a program never sees (`/LOG:%X%`,
/// `"/LOG:%X%"`). It is `None` for the input of a pipeline and for `$null`.
pub(super) fn written(arg: &Arg) -> Option<Cow<'_, str>> {
    match arg {
        Arg::Known(text) => Some(Cow::Borrowed(text)),
        Arg::Unknown(text) | Arg::Template { text, .. } => Some(Cow::Owned(text.replace('"', ""))),
        Arg::Input | Arg::Null => None,
    }
}

/// Returns whether `text` is a switch that `program` takes.
///
/// `program` is one of cmd's built-in commands, or `xcopy`. A switch has its
/// shape (see [`crate::unit::is_switch`]), and its every name is one of the
/// program's. The built-ins of cmd never read a quoted word as a switch, and
/// the quotes are gone by here. So `rd /s /q "/Users"` names the folder
/// `\Users`. A name the program does not take is a path, judged where it lands
/// (`del /Users` is no switch either, only an error).
pub(super) fn takes(program: &str, text: &str) -> bool {
    let names: &[&str] = match program {
        "del" | "erase" => &["p", "f", "s", "q"],
        "rd" | "rmdir" => &["s", "q"],
        "copy" => &["a", "b", "d", "v", "n", "y", "-y", "z", "l"],
        "move" => &["y", "-y"],
        "mklink" => &["d", "h", "j"],
        "xcopy" => &[
            "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q",
            "r", "s", "t", "u", "v", "w", "x", "y", "-y", "z", "exclude", "compress",
        ],
        _ => &[],
    };
    switch_names(text).is_some_and(|run| {
        run.iter().all(|name| {
            let name = name.to_ascii_lowercase();
            names.contains(&name.as_str())
                // `del /a`, `/ah`, `/a-h`: the attributes of the files to
                // delete.
                || (matches!(program, "del" | "erase")
                    && name
                        .strip_prefix('a')
                        .is_some_and(|rest| rest.chars().all(|c| "rhsailo-".contains(c))))
        })
    })
}

/// Returns the arguments of `program` that are not switches it takes (see [`takes`]).
pub(super) fn taken<'a>(program: &str, args: &'a [Arg]) -> Vec<&'a Arg> {
    args.iter()
        .filter(|arg| !arg.known().is_some_and(|text| takes(program, text)))
        .collect()
}

/// Returns the operands of cmd's built-in commands (`del`, `rd`, `copy`, `move`).
///
/// These commands also end an argument at `,`, `;` and `=`. So
/// `rd /s /q x,C:\Users\me` is two folders. Each part is a switch `program`
/// takes (see [`takes`]) or an operand of its own. So `/q;//evil/s` is the
/// switch `/q` and a share.
pub(super) fn builtin<'a>(
    program: &str,
    args: impl IntoIterator<Item = &'a Arg>,
) -> Vec<Cow<'a, Arg>> {
    args.into_iter()
        .flat_map(|arg| match arg {
            // A word cmd does not split is the argument itself.
            Arg::Known(text) if !text.is_empty() && !text.contains([',', ';', '=']) => {
                vec![Cow::Borrowed(arg)]
            }
            Arg::Known(text) => text
                .split([',', ';', '='])
                .filter(|part| !part.is_empty())
                .map(|part| Cow::Owned(Arg::Known(part.to_string())))
                .collect::<Vec<_>>(),
            other => vec![Cow::Borrowed(other)],
        })
        .filter(|arg| !arg.known().is_some_and(|text| takes(program, text)))
        .collect()
}

/// Returns the folder a `del` pattern is searched from.
///
/// It depends on what comes before the pattern's name:
///
/// - `.` for none
/// - the text without its last separator
/// - the root of a drive (`C:\`) or a drive's own folder (`C:`), as written
pub(super) fn folder_of(before: &str) -> String {
    match before {
        "" => ".".to_string(),
        text if text.ends_with(':') => text.to_string(),
        text => {
            let trimmed = &text[..text.len() - 1];
            if trimmed.is_empty() || trimmed.ends_with(':') {
                text.to_string()
            } else {
                trimmed.to_string()
            }
        }
    }
}
