//! The paths a word can be.
//!
//! This covers a brace list spelled out, a name partly known and `~alice`.

use crate::detect::listed;
use crate::effect::operands as table;
use crate::powershell::Params;
use crate::unit::{Arg, Split, Unit};
use crate::words::brace_expansion::{braces, spelled_out};
use crate::words::QuotedChar;
use crate::Shell;
use std::borrow::Cow;

/// Returns what a listing hands on, as places.
///
/// The listings are `ls ~/.ssh`, `find ~/.ssh`, `fd`, `git ls-files` and `Get-ChildItem`.
pub(super) fn lister(unit: &Unit) -> Option<Vec<Arg>> {
    if let Some(found) = listed(unit) {
        return Some(found);
    }
    let key = unit.key()?;
    let places = match key.as_str() {
        // What a line writes out as words is a list of paths when a reader is
        // handed it (`echo ~/.ssh/id_rsa | xargs cat`). A word the guard cannot
        // place is no finding.
        "echo" if unit.shell == Shell::Posix => {
            let words = unit.args.iter().skip_while(|arg| {
                arg.known().is_some_and(|text| {
                    text.len() > 1
                        && text.starts_with('-')
                        && text[1..].chars().all(|c| matches!(c, 'n' | 'e' | 'E'))
                })
            });
            return Some(words.cloned().collect());
        }
        "printf" if unit.shell == Shell::Posix => {
            return Some(unit.args.iter().skip(1).cloned().collect());
        }
        "write-output" | "echo" if unit.shell == Shell::PowerShell => {
            let params = Params::read(&unit.args);
            return Some(params.positional.into_iter().cloned().collect());
        }
        "fd" if unit.shell == Shell::Posix => table::path_places(unit, "fd"),
        "git" if table::lists(unit) => table::git_reads(&unit.args),
        _ => return None,
    };
    let mut found: Vec<Arg> = places.into_iter().map(Cow::into_owned).collect();
    if found.is_empty() {
        found.push(Arg::Known(".".to_string()));
    }
    Some(found)
}

/// Returns whether a word is the one path it is written as.
///
/// It has no brace list, no `~name` and no partly known value.
pub(super) fn one_path(arg: &Arg, shell: Shell) -> bool {
    shell != Shell::Posix
        || matches!(arg, Arg::Known(text)
            if !text.contains('{')
                && (!text.starts_with('~') || text == "~" || text.starts_with("~/")))
}

/// Returns the paths an argument can be, for the places to be judged.
///
/// - Itself.
/// - A brace list in a POSIX shell (`~/.ssh/{id_rsa,x}`), spelled out.
/// - Another user's home directory (`~alice/.ssh/id_rsa`), wherever a
///   system keeps one.
/// - The folder a word is under when it only ends in something dynamic
///   (`~/.ssh/$f`). That lands in that folder whatever `$f` is.
pub(super) fn candidates(arg: &Arg, shell: Shell, split: &Split) -> Vec<Arg> {
    if shell != Shell::Posix {
        return vec![arg.clone()];
    }
    let listed: Vec<Arg> = match arg {
        Arg::Unknown(source) if source.contains(['{', '\'']) => {
            braces(source, split).unwrap_or_default()
        }
        Arg::Known(text) if text.contains('{') => words(text).unwrap_or_else(|| vec![arg.clone()]),
        Arg::Template { text, .. } => {
            let known = text
                .find(crate::arg::OPAQUE)
                .map_or(text.as_str(), |at| &text[..at]);
            if known.ends_with('/') {
                vec![Arg::Known(known.to_string())]
            } else {
                Vec::new()
            }
        }
        other => vec![other.clone()],
    };
    listed.into_iter().flat_map(homes).collect()
}

/// Returns the folder a word is a name in, when the name is partly known.
///
/// Part of the name is dynamic. The folder is what is written up to the last
/// separator before the part that is not. It is `None` for any other word, and
/// for one whose name is wholly unknown, which [`candidates`] reads.
pub(super) fn partial_folder(arg: &Arg, shell: Shell) -> Option<Arg> {
    let Arg::Template { text, .. } = arg else {
        return None;
    };
    if shell != Shell::Posix {
        return None;
    }
    let known = text.find(crate::arg::OPAQUE).map(|at| &text[..at])?;
    if known.ends_with('/') {
        return None;
    }
    known
        .rfind('/')
        .map(|at| Arg::Known(known[..=at].to_string()))
}

/// Returns the arguments of a POSIX unit with each brace list spelled out.
///
/// Each list becomes the words it makes, which is what the program is given.
/// So `cp ~/.ssh/id_rsa{,.bak} /tmp` has three operands, not two. It is
/// `None` when no argument has a brace list.
///
/// With `wild_links`, a link the caller names has a brace in its name. A word
/// is then also the name it spells.
pub(super) fn brace_expanded_args(
    unit: &Unit,
    split: &Split,
    wild_links: bool,
) -> Option<Vec<Arg>> {
    let braced = |arg: &Arg| match arg {
        Arg::Known(text) => text.contains('{'),
        Arg::Unknown(source) => source.contains(['{', '\'']),
        Arg::Template { .. } | Arg::Input | Arg::Null => false,
    };
    if unit.shell != Shell::Posix || !unit.args.iter().any(braced) {
        return None;
    }
    let mut changed = false;
    let mut args = Vec::with_capacity(unit.args.len());
    for arg in &unit.args {
        let list = match arg {
            Arg::Unknown(source) => braces(source, split),
            Arg::Known(text) => words(text),
            Arg::Template { .. } | Arg::Input | Arg::Null => None,
        };
        // A list that makes no word is read as the word it is written as.
        match list.filter(|list| !list.is_empty()) {
            Some(list) => {
                changed = true;
                // With a link named, a word with braces is also the name it
                // spells: a link may be named so, and a quoted word is that
                // name.
                if wild_links && matches!(arg, Arg::Known(_)) && !list.contains(arg) {
                    args.push(arg.clone());
                }
                args.extend(list);
            }
            None => args.push(arg.clone()),
        }
    }
    changed.then_some(args)
}

/// Returns the words a POSIX word stands for once its brace list is spelled out.
///
/// `~/.ssh/id_rsa{,.pub}` is `~/.ssh/id_rsa` and `~/.ssh/id_rsa.pub`. They
/// are read as the read rule reads them, for a sender handed one. `None` for
/// a word with none, and for a list too big to spell out.
pub(crate) fn brace_words(arg: &Arg, split: &Split) -> Option<Vec<Arg>> {
    let list = match arg {
        Arg::Known(text) if text.contains('{') => words(text),
        Arg::Unknown(source) if source.contains(['{', '\'']) => braces(source, split),
        _ => None,
    }?;
    (!list.is_empty() && list.as_slice() != std::slice::from_ref(arg)).then_some(list)
}

/// Returns the words a brace list in `text` stands for.
///
/// `text` is a word whose quotes are off. A brace in it is read as a bare one,
/// as the shell reads `{a,b}`.
pub(super) fn words(text: &str) -> Option<Vec<Arg>> {
    let chars: Vec<QuotedChar> = text.chars().map(QuotedChar::bare).collect();
    spelled_out(&chars).map(|found| found.into_iter().map(Arg::Known).collect())
}

/// Returns the paths a word that starts with `~` can be.
///
/// `~alice/.ssh/id_rsa` stands for the paths it can be (see
/// [`crate::path::user_homes`]). `~-/.ssh/id_rsa`, a dynamic folder, stands
/// for the home directory it may be (see [`crate::path::stack_home`]). Any
/// other word is itself.
pub(super) fn homes(arg: Arg) -> Vec<Arg> {
    let Arg::Known(text) = &arg else {
        return vec![arg];
    };
    let mut found: Vec<Arg> = crate::path::stack_home(text)
        .into_iter()
        .map(Arg::Known)
        .collect();
    if let Some(homes) = crate::path::user_homes(text, milo_guards_core::Flavour::Posix) {
        found.extend(homes.into_iter().map(Arg::Known));
    }
    if found.is_empty() {
        vec![arg]
    } else {
        found
    }
}
