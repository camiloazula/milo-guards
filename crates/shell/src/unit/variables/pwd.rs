//! Values written from the folder the line is in: `$PWD`, `${PWD}`, `~+` and
//! `$(pwd)`.
//!
//! A settings variable given such a value is kept as a path from the folder the
//! command runs in.

use super::known_names::SETTINGS_VARIABLES;
use crate::unit::Arg;

/// Returns the value of the settings variable `name`, kept as a path when from `$PWD`.
///
/// The path is from the command's folder. It is kept so when the value is
/// written from `$PWD`.
///
/// This is for a command's own assignment in front of git, such as
/// `HOME=$PWD git` or `GIT_CONFIG_GLOBAL=${PWD}/gitconfig git`; `~+` and
/// `$(pwd)` count too.
///
/// The `value` is the word as the walk read it (`.`, `./gitconfig`). The
/// `written` text is the assignment as written, `NAME=value`.
///
/// The shell that starts git expands `$PWD` to the folder the command runs in.
/// The folder is an absolute path, wherever git moves to. A relative `.` is not
/// that. So the value is kept as a template: its text is the path, and its
/// source is the `$PWD` it was written from. The function [`written_from_pwd`]
/// tells such a template.
///
/// Only [`SETTINGS_VARIABLES`] are kept so. Any other way a value reaches git
/// is relative, and dynamic, as any relative path is. Examples: `export`,
/// `env`, `sudo`, an inline shell, cmd's `%CD%`.
pub(crate) fn from_pwd(name: &str, value: Arg, written: &str) -> Arg {
    let source = written.split_once('=').map_or(written, |(_, value)| value);
    let unquoted = source.trim_matches('"');
    let text = match &value {
        Arg::Known(text) => text.as_str(),
        // The folder as `$(pwd)` prints it. A function or an alias of the name
        // may print any folder. So may one the line defines after this (a
        // function called later, a loop, a trap). The walk tells this where the
        // value is judged, after the whole line ([`pwd_prints_the_folder`]).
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

/// Whether the value written as `source` prints the folder the command runs in.
///
/// `$PWD` and `~+` always do, even when the line defines `pwd`. `$(pwd)` and ``
/// `pwd` `` run a function or an alias of that name, if there is one. So they
/// print the folder only when `pwd_is_defined` is false.
pub(crate) fn pwd_prints_the_folder(source: &str, pwd_is_defined: impl Fn() -> bool) -> bool {
    let unquoted = source.trim_matches('"');
    !(unquoted.starts_with("$(pwd)") || unquoted.starts_with("`pwd`")) || !pwd_is_defined()
}

/// Whether a template with the text `text` and the source `source` is one
/// [`from_pwd`] kept.
///
/// Such a template is a path from the folder the command runs in, with no
/// expansion left in it.
pub(crate) fn written_from_pwd(text: &str, source: &str) -> bool {
    let unquoted = source.trim_matches('"');
    (text == "." || text.starts_with("./"))
        && !text.contains(['$', '`'])
        && ["$PWD", "${PWD}", "~+", "$(pwd)", "`pwd`"]
            .iter()
            .any(|folder| unquoted.starts_with(folder))
}
