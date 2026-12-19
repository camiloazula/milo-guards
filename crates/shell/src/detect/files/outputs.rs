//! The files a program writes by an option, or by a settings variable.
//!
//! The variable names the program's settings. The programs are the AWS command
//! line, curl, wget and git.

use super::copy_tools::{tool_operands, ToolOperands, AWS_VALUED};
use crate::detect::Checker;
use crate::path::{self, Access, Place, Scope};
use crate::unit::{option_values, Arg, Unit};
use crate::Shell;

/// Returns whether git reads `value` from a place it moved to.
///
/// The line does not show that place.
///
/// git moves to a repository, or the top folder of its work tree (`-C`,
/// `--git-dir`, a repository an operand names, `GIT_DIR`). It reads a
/// relative path from there. So a relative path is never the workspace's.
fn git_unplaced(value: &Arg) -> bool {
    matches!(value, Arg::Known(text)
        if !text.is_empty() && !text.starts_with(['/', '~', '\\'])
            && !matches!(text.as_bytes(), [letter, b':', ..] if letter.is_ascii_alphabetic()))
}

impl Checker<'_> {
    /// Returns the value of a variable the line sets for `key` that names its settings.
    ///
    /// The variable names the options file it reads, or the folder it looks for
    /// one in (see [`settings_variable`]).
    pub(crate) fn settings_from_variable(
        &self,
        key: &str,
        unit: &Unit,
        shell: Shell,
    ) -> Option<Arg> {
        let windows = shell != Shell::Posix || self.split.on_windows();
        let dir = unit.dir.as_deref();
        // The home folder itself, written out, or as the line's own `~` or
        // `$HOME`, bare or in double quotes. A dynamic value is read as it was
        // written. A quoted `~` or a single-quoted `$HOME` is a folder of that
        // name, which is no home. In PowerShell and cmd the home is `$HOME`,
        // `$env:USERPROFILE` or `%USERPROFILE%`, in any case. There a dynamic
        // value is the statement that sets it: what follows its last `=`. A
        // literal `~` there names a folder of that name. So does `%HOME%`,
        // which cmd leaves as it is written where the machine has no variable
        // of that name.
        let at_home = |value: &Arg| match value {
            Arg::Known(text) => {
                !(text.starts_with('~') || key == "git" && git_unplaced(value))
                    && matches!(
                        self.resolver.place_name(
                            Scope {
                                dir,
                                dotglob: unit.standing.dotglob,
                            },
                            value,
                            shell,
                            Access::Item
                        ),
                        Place::Home { exact: true }
                    )
            }
            other if shell == Shell::Posix => matches!(
                other.text().trim_end_matches('/'),
                "~" | "$HOME" | "${HOME}" | "\"$HOME\"" | "\"${HOME}\""
            ),
            other => {
                let text = other.text();
                let text = text.rsplit('=').next().unwrap_or(text).trim();
                matches!(
                    text.trim_matches('"').to_ascii_lowercase().as_str(),
                    "$home"
                        | "${home}"
                        | "$env:home"
                        | "${env:home}"
                        | "$env:userprofile"
                        | "${env:userprofile}"
                        | "%userprofile%"
                )
            }
        };
        let ours = |name: &str, value: &Arg| {
            key == "git" && self.is_git_value_ours(unit, shell, name, value)
        };
        settings_variable(key, unit, windows, &at_home, &ours)
    }

    /// Returns whether `value`, given to git as `name`, is the workspace's own or empty.
    ///
    /// The value is a file of config, a folder git looks for one in, or the
    /// places it runs programs from. What git reads from the workspace is the
    /// project's own, as a script there is. A file that is empty or the null
    /// device holds no config. A descriptor holds what the line opened on it,
    /// which is dynamic.
    pub(crate) fn is_git_value_ours(
        &self,
        unit: &Unit,
        shell: Shell,
        name: &str,
        value: &Arg,
    ) -> bool {
        // An empty value is no file of config, but an empty `HOME` is the
        // root (`/.gitconfig`); on Windows setting a variable to nothing
        // removes it.
        match value {
            Arg::Known(text) if text.is_empty() => {
                shell != Shell::Posix
                    || matches!(
                        name,
                        "GIT_CONFIG_GLOBAL"
                            | "GIT_CONFIG_SYSTEM"
                            | "GIT_CONFIG"
                            | "XDG_CONFIG_HOME"
                            | "GIT_EXEC_PATH"
                    )
            }
            Arg::Known(text) => {
                path::empty_device(text, shell)
                    || self.is_git_user_config(name, text, shell)
                    || (!git_unplaced(value)
                        && self
                            .resolver
                            .workspace_of(unit.dir.as_deref(), value, shell)
                            .is_some())
            }
            other => self.is_working_folder(unit, shell, other),
        }
    }

    /// Returns whether `text`, given to git as `name`, is where the user's config lives.
    ///
    /// It lives where git reads the user's own config from when it is not
    /// given:
    /// - the home folder (`HOME`, `USERPROFILE`);
    /// - `~/.config` (`XDG_CONFIG_HOME`);
    /// - one of the files of global config in it (`GIT_CONFIG_GLOBAL`).
    ///
    /// It is judged by the path it lands on. The walk spells a `~` the shell
    /// leaves (`'~/x'`) as a name in the working folder (`./~/x`), which is no
    /// such place.
    fn is_git_user_config(&self, name: &str, text: &str, shell: Shell) -> bool {
        let defaults: &[&str] = match name {
            "HOME" | "USERPROFILE" => &["~"],
            "XDG_CONFIG_HOME" => &["~/.config"],
            "GIT_CONFIG_GLOBAL" => &["~/.gitconfig", "~/.config/git/config"],
            _ => return false,
        };
        let Some(path) = self.resolver.absolute(text, shell) else {
            return false;
        };
        defaults
            .iter()
            .any(|default| self.resolver.absolute(default, shell).as_ref() == Some(&path))
    }

    /// Returns whether `value` is the working folder, spelled `$PWD` or `$(pwd)`.
    ///
    /// Those are the command's own spellings (see [`crate::unit::from_pwd`]). The
    /// shell expands it to the folder the command runs in before git moves
    /// anywhere. It is the workspace's own when that folder is.
    pub(crate) fn is_working_folder(&self, unit: &Unit, shell: Shell, value: &Arg) -> bool {
        let Arg::Template {
            text,
            source,
            runs: false,
        } = value
        else {
            return false;
        };
        crate::unit::written_from_pwd(text, source)
            && crate::unit::pwd_prints_the_folder(source, || {
                self.split.defines_function("pwd") || self.split.is_alias("pwd")
            })
            && self
                .resolver
                .workspace_of(unit.dir.as_deref(), &Arg::Known(text.clone()), shell)
                .is_some()
    }
}

/// The AWS commands that take the file they write into as their last operand.
///
/// Each is keyed by its service and name. The operand comes after the
/// options the command takes. The file gets one of these:
/// - the object of a bucket (`s3api`'s and `mediastore-data`'s);
/// - a function's response;
/// - an API's export or SDK;
/// - a Glacier job's output;
/// - speech;
/// - a model's, an endpoint's or a bot's answer;
/// - a stream's media;
/// - a package's asset.
const AWS_OUTFILES: [(&str, &str); 15] = [
    ("s3api", "get-object"),
    ("s3api", "get-object-torrent"),
    ("s3api", "select-object-content"),
    ("lambda", "invoke"),
    ("apigateway", "get-sdk"),
    ("apigateway", "get-export"),
    ("apigatewayv2", "export-api"),
    ("glacier", "get-job-output"),
    ("polly", "synthesize-speech"),
    ("bedrock-runtime", "invoke-model"),
    ("sagemaker-runtime", "invoke-endpoint"),
    ("kinesis-video-media", "get-media"),
    ("mediastore-data", "get-object"),
    ("codeartifact", "get-package-version-asset"),
    ("lexv2-runtime", "recognize-utterance"),
];

/// Returns the file an AWS command writes what it gets into ([`AWS_OUTFILES`]).
///
/// It is its last operand. When an option the guard does not know may have
/// taken a word as its value, it is every operand after the command.
pub(super) fn outfiles(key: &str, args: &[Arg]) -> Vec<Arg> {
    if key != "aws" {
        return Vec::new();
    }
    let ToolOperands {
        operands: all,
        unsure,
    } = tool_operands(args, &AWS_VALUED);
    let (Some(service), Some(name)) = (
        all.first().and_then(Arg::known),
        all.get(1).and_then(Arg::known),
    ) else {
        return Vec::new();
    };
    if !AWS_OUTFILES.contains(&(service, name)) {
        return Vec::new();
    }
    let rest = all.get(2..).unwrap_or_default();
    if unsure {
        rest.to_vec()
    } else {
        rest.last().cloned().into_iter().collect()
    }
}

/// Returns the value of a variable naming the options file `key` reads, or its folder.
///
/// It returns one only when the line sets the variable for the program. The variables
/// are:
/// - wget's `WGETRC` and `SYSTEM_WGETRC`;
/// - curl's `CURL_HOME` and `XDG_CONFIG_HOME`;
/// - the `HOME` both look in;
/// - on a Windows machine (`windows`), `USERPROFILE` too, and for curl
///   `APPDATA`;
/// - git's files of config (`GIT_CONFIG_GLOBAL`, `GIT_CONFIG_SYSTEM`,
///   `GIT_CONFIG`), and the same two folders.
///
/// A home or profile folder set to the home folder itself (`at_home`) moves
/// nothing. A value `ours` says is the workspace's own, or holds nothing, is
/// none the guard does not read. Only the values of those variables are walked,
/// and no more than [`MOST_SETTINGS_VALUES`](crate::unit::MOST_SETTINGS_VALUES)
/// of them. Past that, the answer is a dynamic value.
fn settings_variable(
    key: &str,
    unit: &Unit,
    windows: bool,
    at_home: &dyn Fn(&Arg) -> bool,
    ours: &dyn Fn(&str, &Arg) -> bool,
) -> Option<Arg> {
    let wanted: &[&str] = if key == "git" {
        &[
            "GIT_CONFIG_GLOBAL",
            "GIT_CONFIG_SYSTEM",
            "GIT_CONFIG",
            "XDG_CONFIG_HOME",
            "HOME",
            "USERPROFILE",
        ]
    } else if key == "cargo" {
        &["CARGO_HOME", "HOME", "USERPROFILE"]
    } else if key == "aria2c" {
        &["HOME", "XDG_CONFIG_HOME", "USERPROFILE"]
    } else if key == "curl" {
        &[
            "CURL_HOME",
            "XDG_CONFIG_HOME",
            "HOME",
            "USERPROFILE",
            "APPDATA",
        ]
    } else {
        &[
            "WGETRC",
            "SYSTEM_WGETRC",
            "WGET2RC",
            "SYSTEM_WGET2RC",
            "HOME",
            "USERPROFILE",
        ]
    };
    let (values, over) = unit
        .argument_variables
        .settings_values(crate::unit::MOST_SETTINGS_VALUES);
    // More values than are judged one by one: where the config is read from is
    // dynamic.
    if over {
        let last = values.last().map_or("", |(_, value)| value.text());
        return Some(Arg::Unknown(last.to_string()));
    }
    values
        .into_iter()
        .find(|(name, value)| {
            let name = name.as_str();
            wanted.contains(&name)
                && !matches!(value, Arg::Null)
                && (windows || !matches!(name, "USERPROFILE" | "APPDATA"))
                && (!matches!(name, "HOME" | "USERPROFILE") || !at_home(value))
                && !ours(name, value)
        })
        .map(|(_, value)| value.clone())
}

/// Returns a wgetrc command `wget -e` runs that the guard does not read.
///
/// Every command is one the guard does not read, but these:
/// - a send of a file it reads (`post_file`, `body_file`);
/// - the few that only change how wget fetches: `robots = off`, retries,
///   waits, timeouts, the user agent, certificate checks, recursion and its
///   depth.
pub(super) fn unread_wget_command(args: &[Arg]) -> Option<Arg> {
    const READ: [&str; 29] = [
        "postfile",
        "bodyfile",
        "robots",
        "tries",
        "timeout",
        "wait",
        "waitretry",
        "randomwait",
        "useragent",
        "checkcertificate",
        "recursive",
        "reclevel",
        "noparent",
        "retryconnrefused",
        "verbose",
        // Where wget connects through, and how it reports and paces.
        "useproxy",
        "httpproxy",
        "httpsproxy",
        "ftpproxy",
        "noproxy",
        "quiet",
        "limitrate",
        "dnstimeout",
        "connecttimeout",
        "readtimeout",
        "inet4only",
        "inet6only",
        "continue",
        "timestamping",
    ];
    // A dynamic command is one the guard does not read.
    let written = &crate::programs::downloaders::expanded("wget", args);
    if let Some(unknown) = option_values(
        written,
        "e",
        &["execute"],
        crate::programs::downloaders::WGET_VALUES,
    )
    .into_iter()
    .find(|command| command.known().is_none())
    {
        return Some(unknown);
    }
    crate::detect::send::wget_commands(args)
        .into_iter()
        .find(|(name, _)| !READ.contains(&name.as_str()))
        .map(|(name, value)| Arg::Known(format!("{name}={value}")))
}
