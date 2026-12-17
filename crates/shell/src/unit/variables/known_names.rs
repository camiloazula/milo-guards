//! The variable names programs read as arguments, settings, a path or a command
//! line.
//!
//! git, terraform, npm, `psql` and the download tools each read some. A value the
//! line gives one of them is judged for the program that reads it.

use super::ruby::{is_option_loader, ruby_loader, VERSION_MANAGER};
use crate::unit::Arg;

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

/// Whether a program reads the variable `name` as arguments or a command
/// line of its own: terraform's [`tf_cli_args`], npm's [`npm_call`], the
/// editor, pager and shell `psql` runs ([`PSQL_PROGRAMS`]), the config git
/// reads from its environment ([`git_config_variable`]), the folder it copies
/// into a repository it makes (`GIT_TEMPLATE_DIR`), and the commands
/// other programs run that a variable names (`GIT_SSH_COMMAND`,
/// `LESSOPEN`; see [`crate::launch::is_command_variable`]). The line's
/// values of these are noted where it sets them (see
/// [`ProgramEnv::argument_variables`]).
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
