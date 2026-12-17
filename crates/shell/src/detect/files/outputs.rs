//! The files a program writes by an option, or by a variable that names its settings: the AWS
//! command line, the download tools, git and wget.

use super::copy_tools::{tool_operands, AWS_VALUED};
use crate::detect::Checker;
use crate::path::{self, Access, Place};
use crate::powershell::Params;
use crate::unit::{option_values, Arg, Unit};
use crate::Shell;

/// Whether git reads `value` from a place it moved to, which the line does not show.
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
    /// The value of a variable the line sets for `key` that names the options
    /// file it reads, or the folder it looks for one in (see
    /// [`settings_variable`]).
    pub(crate) fn settings_from_variable(
        &self,
        key: &str,
        unit: &Unit,
        shell: Shell,
    ) -> Option<Arg> {
        let windows = shell != Shell::Posix || self.split.platform.on_windows();
        let dir = unit.dir.as_deref();
        // The home directory itself, written out, or as the line's own `~` or
        // `$HOME`, bare or in double quotes. A value only known when it runs
        // is read as it was written. A quoted `~` or a single-quoted `$HOME`
        // is a folder of that name, which is no home.
        // In PowerShell and cmd the home is `$HOME`, `$env:USERPROFILE` or
        // `%USERPROFILE%`, in any case. There a value only known when it runs
        // is the statement that sets it: what follows its last `=`. A literal
        // `~` there names a folder of that name. So does `%HOME%`, which cmd
        // leaves as it is written where the machine has no variable of that
        // name.
        let at_home = |value: &Arg| match value {
            Arg::Known(text) => {
                !(text.starts_with('~') || key == "git" && git_unplaced(value))
                    && matches!(
                        self.resolver.place_name(
                            dir,
                            value,
                            shell,
                            unit.standing.hidden,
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
        let ours =
            |name: &str, value: &Arg| key == "git" && self.git_value_ours(unit, shell, name, value);
        settings_variable(key, unit, windows, &at_home, &ours)
    }

    /// Whether `value`, given to git as `name`, is the workspace's own or empty.
    ///
    /// The value is a file of config, a folder git looks for one in, or the
    /// places it runs programs from. What git reads from the workspace is the
    /// project's own, as a script there is. A file that is empty or the null
    /// device holds no config. A descriptor holds what the line opened on it,
    /// which is only known when it runs.
    pub(crate) fn git_value_ours(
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
                    || self.git_default(name, text, shell)
                    || (!git_unplaced(value)
                        && self
                            .resolver
                            .workspace_of(unit.dir.as_deref(), value, shell)
                            .is_some())
            }
            other => self.is_working_folder(unit, shell, other),
        }
    }

    /// Whether `text`, given to git as `name`, is where the user's config lives.
    ///
    /// That is where git reads the user's own config from when it is not
    /// given:
    /// - the home directory (`HOME`, `USERPROFILE`);
    /// - `~/.config` (`XDG_CONFIG_HOME`);
    /// - one of the files of global config in it (`GIT_CONFIG_GLOBAL`).
    ///
    /// It is judged by the path it lands on. The walk spells a `~` the shell
    /// leaves (`'~/x'`) as a name in the working folder (`./~/x`), which is no
    /// such place.
    fn git_default(&self, name: &str, text: &str, shell: Shell) -> bool {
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

    /// Whether `value` is the working folder, as a command's own `$PWD` or
    /// `$(pwd)` spell it (see [`crate::unit::from_pwd`]): the shell expands it
    /// to the folder the command runs in before git moves anywhere. It is
    /// the workspace's own when that folder is.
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
                self.split.definitions.defines_function("pwd")
                    || self.split.definitions.is_alias("pwd")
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

/// The file a command of the AWS command line writes what it gets into
/// ([`AWS_OUTFILES`]): its last operand, or, when an option the guard does
/// not know may have taken a word as its value, every operand after the
/// command.
pub(super) fn outfiles(key: &str, args: &[Arg]) -> Vec<Arg> {
    if key != "aws" {
        return Vec::new();
    }
    let (all, unsure) = tool_operands(args, &AWS_VALUED);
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

/// The files a download tool other than curl and wget saves to.
///
/// - aria2c's `-o`, in its `-d` folder or in the working directory;
/// - `HTTPie`'s and xh's `-o` (`--output`) when it downloads;
/// - `bitsadmin /transfer`'s local name, the word after each URL;
/// - the `-Destination` of a `Start-BitsTransfer` that downloads, its
///   `-Source` an address.
pub(crate) fn saved_to(key: &str, args: &[Arg]) -> Vec<Arg> {
    match key {
        // Its `-d` folder, and in it its `-o` name, the names `-O` gives the
        // files of a torrent, or the last part of each address it fetches;
        // past what the guard can name, the folder. And the files it logs to
        // and keeps state in.
        "aria2c" => {
            let (dir, out, indexed) = crate::detect::transfers::aria2c_where(args);
            let mut names: Vec<Arg> = out.into_iter().chain(indexed).collect();
            if names.is_empty() {
                names.extend(
                    args.iter()
                        .filter_map(Arg::known)
                        .filter(|text| text.contains("://"))
                        .filter_map(crate::detect::remote_name)
                        .map(|name| Arg::Known(name.to_string())),
                );
            }
            let mut files = match dir {
                Some(dir) if names.is_empty() => vec![match dir.known() {
                    Some(dir) => Arg::Known(format!("{dir}/")),
                    None => Arg::Unknown(format!("{}/", dir.text())),
                }],
                Some(dir) => names
                    .iter()
                    .map(|name| match (dir.known(), name.known()) {
                        (Some(dir), Some(name)) => Arg::Known(format!("{dir}/{name}")),
                        _ => Arg::Unknown(format!("{}/{}", dir.text(), name.text())),
                    })
                    .collect(),
                None => names,
            };
            files.extend(crate::detect::transfers::aria2c_logged_to(args));
            files
        }
        // `-o` (`--output`), alone or in a cluster after `-d` (`-do f`).
        "http" | "https" | "xh" => option_values(args, "o", &["output"], "oaAps"),
        "bitsadmin" => {
            let transfer = args.iter().any(|arg| {
                arg.known()
                    .is_some_and(|text| text.eq_ignore_ascii_case("/transfer"))
            });
            if !transfer {
                return Vec::new();
            }
            args.windows(2)
                .filter(|pair| pair[0].known().is_some_and(|text| text.contains("://")))
                .map(|pair| pair[1].clone())
                .collect()
        }
        // A download: its source is an address, and it is no upload.
        "start-bitstransfer" => {
            let params = Params::read(args);
            let source = params
                .values(&["source"])
                .first()
                .copied()
                .or_else(|| params.positional.first().copied());
            let upload = params.values(&["transfertype"]).iter().any(|kind| {
                kind.known()
                    .is_some_and(|kind| kind.eq_ignore_ascii_case("upload"))
            });
            if upload
                || !source
                    .and_then(Arg::known)
                    .is_some_and(|text| text.contains("://"))
            {
                return Vec::new();
            }
            let mut files: Vec<Arg> = params
                .values(&["destination"])
                .into_iter()
                .cloned()
                .collect();
            if files.is_empty() {
                files.extend(params.positional.get(1).map(|arg| (*arg).clone()));
            }
            files
        }
        _ => Vec::new(),
    }
}

/// The value of a variable naming the options file `key` reads, or its folder.
///
/// This is when the line sets the variable for the program. The variables
/// are:
/// - wget's `WGETRC` and `SYSTEM_WGETRC`;
/// - curl's `CURL_HOME` and `XDG_CONFIG_HOME`;
/// - the `HOME` both look in;
/// - on a Windows machine (`windows`), `USERPROFILE` too, and for curl
///   `APPDATA`;
/// - git's files of config (`GIT_CONFIG_GLOBAL`, `GIT_CONFIG_SYSTEM`,
///   `GIT_CONFIG`), and the same two folders.
///
/// A home or profile folder set to the home directory itself (`at_home`)
/// moves nothing. A value `ours` says is the workspace's own, or holds
/// nothing, is none the guard does not read. Only the values of those
/// variables are walked, and no more than
/// [`MOST_SETTINGS_VALUES`](crate::unit::MOST_SETTINGS_VALUES) of them.
/// Past that, the answer is a value only known when it runs.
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
    // More values than are judged one by one: where the config is read from
    // is only known when it runs.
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

/// A wgetrc command `wget -e` runs that the guard does not read.
///
/// That is any command but these:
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
    // A command only known when it runs is one the guard does not read.
    let written = &crate::detect::transfers::expanded("wget", args);
    if let Some(unknown) =
        option_values(written, "e", &["execute"], crate::detect::send::WGET_VALUES)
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
