//! The variable names programs read as arguments, settings, a path or a command
//! line.
//!
//! git, terraform, npm, `psql` and the download tools each read some. A value the
//! line gives one of them is judged for the program that reads it.

use super::ruby::{is_option_loader, ruby_loader, VERSION_MANAGER};
use crate::programs::zip_env_options::Names;
use crate::unit::Arg;

/// Whether terraform reads the variable `name` as arguments to its command.
///
/// It does for `TF_CLI_ARGS`, and for `TF_CLI_ARGS_<command>` for one command.
pub(crate) fn is_tf_cli_args(name: &str) -> bool {
    name == "TF_CLI_ARGS" || name.starts_with("TF_CLI_ARGS_")
}

/// Whether npm reads the variable `name` as its `call` setting.
///
/// That setting is the command `npx` and `npm exec` run in place of a program.
/// npm reads the names of its `npm_config_` variables in any case
/// (`NPM_CONFIG_CALL`).
pub(crate) fn npm_call(name: &str) -> bool {
    name.eq_ignore_ascii_case("npm_config_call")
}

/// The variables whose value `psql` runs as a command line.
///
/// They name the editor of `\e`, the pager of a long result, and the shell of a
/// bare `\!`.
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

/// The variable that names the template folder of `git clone` and `git init`.
///
/// They copy that folder into a new repository, its hooks with it. `--template`
/// takes its place.
pub(crate) const GIT_TEMPLATE_DIR: &str = "GIT_TEMPLATE_DIR";

/// The variable that tells how many `GIT_CONFIG_KEY_<n>` and
/// `GIT_CONFIG_VALUE_<n>` pairs git reads.
pub(crate) const GIT_CONFIG_COUNT: &str = "GIT_CONFIG_COUNT";

/// Whether git reads the variable `name` as config given on its command line.
///
/// One is `GIT_CONFIG_PARAMETERS`, which is how git hands `-c` to a git it
/// starts. Another is `GIT_CONFIG_COUNT`, with each `GIT_CONFIG_KEY_<n>` and
/// `GIT_CONFIG_VALUE_<n>` below it. `<n>` is written as git writes it: in
/// decimal, with no leading zero.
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

/// Whether a program reads the variable `name` as arguments or a command line.
///
/// The command line is one of the program's own.
///
/// These are:
///
/// - the files and folders of config, [`SETTINGS_VARIABLES`];
/// - the variables Ruby's tools read for every program: the loaders
///   ([`ruby_loader`]), `BUNDLE_GEMFILE` and `LOCATION`;
/// - terraform's [`is_tf_cli_args`] and npm's [`npm_call`];
/// - the editor, pager and shell `psql` runs ([`PSQL_PROGRAMS`]);
/// - the config git reads from its environment ([`git_config_variable`]);
/// - the folder git copies into a repository it makes (`GIT_TEMPLATE_DIR`);
/// - the commands other programs run that a variable names (`GIT_SSH_COMMAND`,
///   `LESSOPEN`; see [`crate::launch::is_command_variable`]).
///
/// The line's values of these are noted where it sets them (see
/// `ProgramEnv::argument_variables`).
pub(crate) fn read_as_arguments(name: &str) -> bool {
    SETTINGS_VARIABLES.contains(&name)
        || name.eq_ignore_ascii_case("BUNDLE_GEMFILE")
        || name.eq_ignore_ascii_case("LOCATION")
        || ruby_loader(name, Names::Folded).is_some()
        || is_tf_cli_args(name)
        || npm_call(name)
        || PSQL_PROGRAMS.contains(&name)
        || git_config_variable(name)
        || name == GIT_TEMPLATE_DIR
        || crate::launch::is_command_variable(name)
}

/// Whether the variable `name` holds one path a program reads.
///
/// The path is a file or a folder, not a list of options or a command.
///
/// An append (`NAME+=x`) the line did not set before joins what the variable
/// already holds. The guard cannot see that, so the path is dynamic.
///
/// These are the variables Ruby's tools read for a path, `BUNDLE_GEMFILE` and
/// `LOCATION` among them. So are those that name a download tool's config
/// ([`SETTINGS_VARIABLES`]), the files a shell runs first (`BASH_ENV`, `ENV`),
/// and `GIT_TEMPLATE_DIR`.
pub(crate) fn names_one_path(name: &str) -> bool {
    SETTINGS_VARIABLES.contains(&name)
        || matches!(name, "BASH_ENV" | "ENV" | GIT_TEMPLATE_DIR)
        || name.eq_ignore_ascii_case("BUNDLE_GEMFILE")
        || name.eq_ignore_ascii_case("LOCATION")
        || ruby_loader(name, Names::Folded).is_some_and(|loader| !is_option_loader(loader))
}

/// Whether the variable `name` holds a command line, or its program, that a
/// program runs.
///
/// These are npm's [`npm_call`] and the editor, pager and shell `psql` runs
/// ([`PSQL_PROGRAMS`]). So are the variables other programs take a command from
/// (`GIT_SSH_COMMAND`, `LESSOPEN`). The libraries a loader loads do not count.
pub(crate) fn holds_command_line(name: &str) -> bool {
    npm_call(name)
        || PSQL_PROGRAMS.contains(&name)
        || (crate::launch::is_command_variable(name)
            && !matches!(name, "LD_PRELOAD" | "LD_AUDIT" | "DYLD_INSERT_LIBRARIES"))
}

/// The variables that name a config file of a download tool or git.
///
/// They may also name the folder the file is looked for in.
///
/// - wget's `WGETRC` and `SYSTEM_WGETRC`, and wget2's `WGET2RC` and
///   `SYSTEM_WGET2RC`;
/// - cargo's `CARGO_HOME`;
/// - the folders of curl's `.curlrc` and `curlrc`: `CURL_HOME`,
///   `XDG_CONFIG_HOME`, and on Windows `USERPROFILE` and `APPDATA`;
/// - the home folder both look in, `HOME`;
/// - git's config files (`GIT_CONFIG_GLOBAL`, `GIT_CONFIG_SYSTEM`, and the
///   older `GIT_CONFIG`), which git also looks for in `HOME` and
///   `XDG_CONFIG_HOME`;
/// - the places git works at, whose config it reads and whose programs it runs:
///   `GIT_DIR`, `GIT_WORK_TREE`, `GIT_EXEC_PATH`.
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

/// Returns `value`, the value of `name`, as a word the shell may leave as is.
///
/// When `name` is one of [`SETTINGS_VARIABLES`], a `~` it starts with is a
/// folder of that name where the program runs (`./~/x`). So a value from the
/// home folder (`~/x`) counts only where the walk saw the shell expand it.
/// Examples: an unquoted `~`, `$HOME`, `$env:USERPROFILE`, `%USERPROFILE%`.
pub(crate) fn literal_settings_tilde(name: &str, value: &str) -> Arg {
    if value.starts_with('~') && SETTINGS_VARIABLES.contains(&name) {
        Arg::Known(format!("./{value}"))
    } else {
        Arg::Known(value.to_string())
    }
}

/// The most values of [`SETTINGS_VARIABLES`] a program is judged against.
///
/// They are the last ones the line gave.
///
/// Each `git`, and each download tool, is judged against them. So the cost of
/// one is this, not the length of the line. Past it, the config the program
/// reads is dynamic.
pub(crate) const MOST_SETTINGS_VALUES: usize = 16;

/// Returns the name a program reads for `name`, one of [`read_as_arguments`]'s.
///
/// The name may be written in any case.
///
/// Windows reads the names of variables in any case. Examples:
///
/// - `$env:tf_cli_args_APPLY` is `TF_CLI_ARGS_apply`;
/// - `$env:NPM_CONFIG_CALL` is `npm_config_call`;
/// - `$env:git_config_count` is `GIT_CONFIG_COUNT`;
/// - `$env:git_ssh_command` is `GIT_SSH_COMMAND`;
/// - `set pager=…` is `PAGER`.
pub(crate) fn argument_variable(name: &str) -> Option<String> {
    if name.eq_ignore_ascii_case("BUNDLE_GEMFILE") {
        return Some("BUNDLE_GEMFILE".to_string());
    }
    if name.eq_ignore_ascii_case("LOCATION") {
        return Some("LOCATION".to_string());
    }
    if let Some(loader) = ruby_loader(name, Names::Folded) {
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
