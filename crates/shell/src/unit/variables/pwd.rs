//! Values written from the folder the line is in: `$PWD`, `${PWD}`, `~+` and
//! `$(pwd)`.
//!
//! A settings variable given such a value is kept as a path from the folder the
//! command runs in.

use super::known_names::SETTINGS_VARIABLES;
use crate::unit::Arg;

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
