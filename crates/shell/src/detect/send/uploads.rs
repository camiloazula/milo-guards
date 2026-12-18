//! The files a program uploads, named in its own arguments.
//!
//! The programs are `socat`, mail programs, gists and `gh`.

use super::cloud_uploads::{aws_files, bits_files, blob_files};
use super::tables::{MAILERS, SOCAT_FILES, SOCAT_NETWORK};
use super::web::{curl_files, item_file, named, parameter, parameter_list, wget_files, UploadName};
use crate::unit::{operands, option_values, Arg, Unit};
use crate::Shell;

/// A file a unit uploads: `-` stands for its input.
pub(super) struct Upload {
    pub(super) arg: Arg,
    /// Whether it is a word of its own, which the shell expands as a pattern.
    ///
    /// An example is `-T .env*`. It is not a part of one (`-d @.env*`), where
    /// the pattern is the whole word and the program reads the name as
    /// written.
    pub(super) word: bool,
}

/// Returns the program a bare `curl` or `wget` in PowerShell may be besides `Invoke-WebRequest`.
///
/// It is an alias of `Invoke-WebRequest` in Windows PowerShell. pwsh has no
/// such alias and runs the program itself. So the word is taken as both, and
/// what either sends counts.
pub(crate) fn native_web(unit: &Unit, key: &str) -> Option<&'static str> {
    if unit.shell != Shell::PowerShell || key != "invoke-webrequest" {
        return None;
    }
    match crate::unit::key(unit.program.known()?, Shell::Cmd).as_str() {
        "curl" => Some("curl"),
        "wget" => Some("wget"),
        _ => None,
    }
}

/// Returns the files a unit uploads, named in its own arguments.
pub(super) fn uploads(unit: &Unit, key: &str) -> Vec<Upload> {
    match key {
        "curl" => curl_files(&unit.args),
        "wget" => wget_files(&unit.args),
        "http" | "https" | "xh" => unit
            .args
            .iter()
            .filter_map(Arg::known)
            .filter(|text| !text.starts_with('-'))
            .filter_map(item_file)
            .map(|file| named(file, UploadName::InWord))
            .collect(),
        "invoke-webrequest" | "invoke-restmethod" => {
            let mut files: Vec<Upload> = parameter(&unit.args, "infile")
                .into_iter()
                .map(|arg| Upload { arg, word: true })
                .collect();
            if let Some(native) = native_web(unit, key) {
                files.extend(uploads(unit, native));
            }
            files
        }
        "start-bitstransfer" => bits_files(&unit.args),
        // `-Attachments` takes a list of files and mails them.
        "send-mailmessage" => parameter_list(&unit.args, "attachments")
            .into_iter()
            .map(|arg| Upload { arg, word: true })
            .collect(),
        "socat" => socat_files(&unit.args),
        key if MAILERS.contains(&key) => attachments(&unit.args),
        "gh" => gist_files(&unit.args)
            .or_else(|| gist_edit_files(&unit.args))
            .or_else(|| gh_files(&unit.args))
            .unwrap_or_default(),
        "az" => blob_files(&unit.args),
        "aws" => aws_files(&unit.args),
        _ => Vec::new(),
    }
}

/// Returns the files `socat` reads to send.
///
/// Each is a `FILE:`, `OPEN:`, `GOPEN:` or `READFILE:` address, with its path
/// up to the first `,`. It counts when another of its addresses reaches
/// another machine (`TCP:host:1`, `OPENSSL:…`).
fn socat_files(args: &[Arg]) -> Vec<Upload> {
    let addresses: Vec<&str> = args
        .iter()
        .filter_map(Arg::known)
        .filter(|text| !(text.len() > 1 && text.starts_with('-')))
        .collect();
    let kind = |address: &str| {
        address
            .split([':', ','])
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase()
    };
    let network = addresses.iter().any(|address| {
        let kind = kind(address);
        SOCAT_NETWORK
            .iter()
            .any(|network| kind.starts_with(network))
    });
    if !network {
        return Vec::new();
    }
    addresses
        .iter()
        .filter(|address| SOCAT_FILES.contains(&kind(address).as_str()))
        .filter_map(|address| address.split_once(':'))
        .map(|(_, rest)| named(rest.split(',').next().unwrap_or(rest), UploadName::InWord))
        .collect()
}

/// Returns the files `mail`, `mailx`, `s-nail`, `mutt` and `neomutt` attach.
///
/// They are the values of `-a`, `-A` and `--attach`, given apart or joined, up
/// to the next option (`mutt -a f1 f2 -- to`).
fn attachments(args: &[Arg]) -> Vec<Upload> {
    let mut files = Vec::new();
    let mut taking = false;
    for arg in args {
        let Some(text) = arg.known() else {
            if taking {
                files.push(Upload {
                    arg: arg.clone(),
                    word: true,
                });
            }
            continue;
        };
        if text.starts_with('-') && text.len() > 1 {
            taking = false;
            if text == "--attach" {
                taking = true;
            } else if let Some(file) = text.strip_prefix("--attach=") {
                files.push(named(file, UploadName::InWord));
            } else if text.starts_with("--") {
            } else if let Some(rest) = text.strip_prefix("-a").or_else(|| text.strip_prefix("-A")) {
                if rest.is_empty() {
                    taking = true;
                } else {
                    files.push(named(rest, UploadName::InWord));
                }
            }
        } else if taking {
            files.push(named(text, UploadName::Word));
        }
    }
    files
}

/// Returns the files `gh gist create` (`gh gist new`) posts, `-` for its input.
///
/// It is `None` for any other `gh` command.
pub(super) fn gist_files(args: &[Arg]) -> Option<Vec<Upload>> {
    let all = operands(args, &["-d", "--desc", "-f", "--filename"]);
    let verb = |at: usize, verbs: &[&str]| {
        all.get(at)
            .and_then(|arg| arg.known())
            .is_some_and(|word| verbs.contains(&word))
    };
    if !(verb(0, &["gist"]) && verb(1, &["create", "new"])) {
        return None;
    }
    Some(
        all.get(2..)
            .unwrap_or_default()
            .iter()
            .map(|arg| Upload {
                arg: (*arg).clone(),
                word: true,
            })
            .collect(),
    )
}

/// Returns the files `gh gist edit` posts.
///
/// They are the files `-a` (`--add`) adds, and the local file after the gist,
/// which replaces the file `-f` (`--filename`) names. It is `None` for any
/// other `gh` command.
fn gist_edit_files(args: &[Arg]) -> Option<Vec<Upload>> {
    let all = operands(
        args,
        &[
            "-a",
            "--add",
            "-d",
            "--desc",
            "-f",
            "--filename",
            "-r",
            "--remove",
        ],
    );
    let verb = |at: usize, verb: &str| all.get(at).and_then(|arg| arg.known()) == Some(verb);
    if !(verb(0, "gist") && verb(1, "edit")) {
        return None;
    }
    let file = |arg: Arg| Upload { arg, word: true };
    let mut files: Vec<Upload> = option_values(args, "a", &["add"], "adfr")
        .into_iter()
        .map(file)
        .collect();
    files.extend(
        all.get(3..)
            .unwrap_or_default()
            .iter()
            .map(|arg| file((*arg).clone())),
    );
    Some(files)
}

/// The options of `gh` that take a value.
const GH_VALUED: [&str; 29] = [
    "-F",
    "--notes-file",
    "--body-file",
    "--input",
    "--field",
    "-f",
    "--raw-field",
    "-R",
    "--repo",
    "-t",
    "--title",
    "-n",
    "--notes",
    "--target",
    "--notes-start-tag",
    "--discussion-category",
    "-b",
    "--body",
    "-B",
    "--base",
    "-H",
    "--head",
    "-a",
    "--assignee",
    "-l",
    "--label",
    "-m",
    "--milestone",
    "-X",
];

/// The letters of `gh` that take a value, in every command that has them.
///
/// The letters `-a`, `-f` and `-m` are flags in `pr review`, `pr create`
/// and `pr merge`, so they take no word. A word that starts with `-` is
/// never one's value.
const GH_SHORT_VALUED: &str = "FRtnbBHlX";

/// Returns the files `gh` sends to GitHub besides a gist's.
///
/// - the assets of `release upload TAG FILE…` and `release create TAG
///   FILE…`, where a `#label` after a name is its label;
/// - the notes or body read from a file (`-F`, `--notes-file`,
///   `--body-file`) of a release, an issue or a pull request, and of their
///   comments and reviews;
/// - `api`'s `--input FILE` and `-F key=@FILE` (`--field`).
///
/// `None` for any other command.
fn gh_files(args: &[Arg]) -> Option<Vec<Upload>> {
    let all = operands(args, &GH_VALUED);
    let word = |at: usize| all.get(at).and_then(|arg| arg.known());
    let file = |arg: &Arg| Upload {
        arg: arg.clone(),
        word: true,
    };
    // A file named after an option: after `=` in it, attached to it (`-F/path`,
    // `-F=/path`), or at the end of a cluster of flags (`-Ff=@file`).
    // The `gh` tool reads `-F=value` as the value, as its flag parser does.
    let values = |short: &str, long: &[&str]| -> Vec<Arg> {
        let mut found = Vec::new();
        for value in option_values(args, short, long, GH_SHORT_VALUED) {
            if let Some(rest) = value.known().and_then(|text| text.strip_prefix('=')) {
                found.push(Arg::Known(rest.to_string()));
            }
            found.push(value);
        }
        found
    };
    let mut files = Vec::new();
    // `api`'s fields and a `workflow run`'s inputs read a file after `@`; a
    // `secret set` or `variable set` loads its values from a file with `-f`.
    let fields = matches!(word(0), Some("api"))
        || matches!((word(0), word(1)), (Some("workflow"), Some("run")));
    if matches!(
        (word(0), word(1)),
        (Some("secret" | "variable"), Some("set"))
    ) {
        files.extend(values("f", &["env-file"]).iter().map(file));
    } else if fields {
        for field in values("F", &["field"]) {
            let named = field
                .known()
                .and_then(|text| text.split_once('='))
                .and_then(|(_, value)| value.strip_prefix('@'))
                .map(|path| Arg::Known(path.to_string()));
            files.extend(named.map(|arg| file(&arg)));
        }
        if matches!(word(0), Some("api")) {
            files.extend(values("", &["input"]).iter().map(file));
        }
    } else {
        files.extend(values("F", &["body-file", "notes-file"]).iter().map(file));
    }
    match (word(0), word(1)) {
        (Some("release"), Some("upload" | "create")) => {
            files.extend(all.get(3..).unwrap_or_default().iter().map(|arg| {
                let name = arg
                    .known()
                    .map(|text| text.split_once('#').map_or(text, |(name, _)| name));
                match name {
                    Some(name) => file(&Arg::Known(name.to_string())),
                    None => file(arg),
                }
            }));
        }
        (Some("release" | "issue" | "pr" | "api"), _) => {}
        (Some("secret" | "variable"), Some("set")) | (Some("workflow"), Some("run")) => {}
        _ => return None,
    }
    Some(files)
}
