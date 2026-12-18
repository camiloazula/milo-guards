//! The files `curl`, `wget`, `http` and `xh` send, and the PowerShell parameters read for them.

use super::copies::{to_other_machine, UnknownHost};
use super::tables::{cloud_values, SINKS};
use super::trace::is_parameter;
use super::uploads::{gist_files, Upload};
use super::MAX_CURL_GLOB;
use crate::programs::downloaders::{CURL_VALUES, WGET_VALUES};
use crate::unit::{has_flag, operands, option_values, Arg, Unit};

/// How the name of a file a unit uploads stands on the line.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum UploadName {
    /// A word of its own, which the shell expands as a pattern (`-T .env*`).
    Word,
    /// A part of a word (`-d @.env*`), which the program reads as written.
    InWord,
}

impl UploadName {
    /// Gives [`UploadName::Word`] when `word`, else [`UploadName::InWord`].
    pub(super) fn word_if(word: bool) -> Self {
        if word {
            Self::Word
        } else {
            Self::InWord
        }
    }
}

/// Returns a file named in text; a device that is the input is `-`.
pub(super) fn named(text: &str, name: UploadName) -> Upload {
    let stdin = matches!(text, "/dev/stdin" | "/dev/fd/0");
    Upload {
        arg: Arg::Known(if stdin { "-" } else { text }.to_string()),
        word: name == UploadName::Word,
    }
}

/// Returns what `curl` takes from a file.
///
/// It takes a file for `-d @f` (also `--data`, `--data-binary`, `--data-ascii`,
/// `--json`), `--data-urlencode name@f`, `-F name=@f` or `name=<f`, `-T f`
/// and `-H @f`.
pub(super) fn curl_files(written: &[Arg]) -> Vec<Upload> {
    // curl's `--expand-NAME` is `--NAME`, its value as it is where it runs.
    let args = &crate::programs::downloaders::expanded("curl", written);
    let mut files = curl_options(args);
    // A variable read from a file (`--variable k@f`) is sent where an
    // `--expand-…` option puts it, which the guard does not follow.
    let expands = written
        .iter()
        .filter_map(Arg::known)
        .any(|text| text.starts_with("--expand-"));
    if expands {
        files.extend(
            crate::detect::secrets::curl_variable_files(args)
                .into_iter()
                .map(|arg| Upload { arg, word: true }),
        );
    }
    files
}

/// Returns the files curl's own options send: data, forms, uploads and headers.
fn curl_options(args: &[Arg]) -> Vec<Upload> {
    // curl expands `{a,b}` in an upload's name itself, unless told not to.
    let globs = !args
        .iter()
        .any(|arg| matches!(arg.known(), Some("-g" | "--globoff")));
    let mut files = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else { continue };
        if let Some(long) = text.strip_prefix("--") {
            let (name, attached) = long
                .split_once('=')
                .map_or((long, None), |(name, value)| (name, Some(value)));
            let kind = match name {
                "data" | "data-binary" | "data-ascii" | "json" => 'd',
                "data-urlencode" => 'u',
                "form" => 'F',
                "upload-file" => 'T',
                "header" => 'H',
                _ => continue,
            };
            let value = match attached {
                Some(value) => Some(Arg::Known(value.to_string())),
                None => iter.next().cloned(),
            };
            curl_value(
                &mut files,
                kind,
                value,
                UploadName::word_if(attached.is_none()),
                globs,
            );
        } else if let Some(bundle) = text.strip_prefix('-') {
            for (at, letter) in bundle.char_indices() {
                let value = |rest: &str, iter: &mut std::slice::Iter<'_, Arg>| {
                    if rest.is_empty() {
                        iter.next().cloned()
                    } else {
                        Some(Arg::Known(rest.to_string()))
                    }
                };
                let rest = bundle.get(at + letter.len_utf8()..).unwrap_or_default();
                if matches!(letter, 'd' | 'F' | 'T' | 'H') {
                    let value = value(rest, &mut iter);
                    curl_value(
                        &mut files,
                        letter,
                        value,
                        UploadName::word_if(rest.is_empty()),
                        globs,
                    );
                    break;
                }
                if CURL_VALUES.contains(letter) {
                    value(rest, &mut iter);
                    break;
                }
            }
        }
    }
    files
}

/// Adds to `files` the files the value of one of curl's options of `kind`
/// names.
///
/// `name` says whether the value is a word of its own or a part of the
/// option's word. With `globs`, curl expands `{a,b}` in an upload's name.
fn curl_value(
    files: &mut Vec<Upload>,
    kind: char,
    value: Option<Arg>,
    name: UploadName,
    globs: bool,
) {
    match value {
        Some(Arg::Known(value)) => {
            if kind == 'T' && globs {
                for expanded in curl_glob(&value) {
                    files.extend(curl_file(kind, &expanded, name));
                }
            } else {
                files.extend(curl_file(kind, &value, name));
            }
        }
        // A dynamic value (`@"$F"`, `f=@$F`, a value an `--expand-…` option
        // makes of a variable, `{{HOME}}`) names the files it names where it
        // runs.
        Some(value @ (Arg::Unknown(_) | Arg::Template { .. })) => {
            files.extend(unknown_curl_files(kind, &value, name));
        }
        _ => {}
    }
}

/// Returns the files one `curl` option's value names, when it is dynamic.
///
/// See [`curl_file`]. The value is read as it is written. A file that holds an
/// expansion is dynamic. So is any file of a value the guard cannot read, such
/// as a word of the code an interpreter runs. Only a file written out beside an
/// expansion elsewhere in the value is the file it names (`-F "$N=@.env"`).
fn unknown_curl_files(kind: char, value: &Arg, name: UploadName) -> Vec<Upload> {
    let (text, template) = match value {
        Arg::Template { text, .. } => (text.as_str(), true),
        other => {
            let text = other.text();
            let text = text
                .strip_prefix('"')
                .and_then(|inner| inner.strip_suffix('"'))
                .filter(|inner| !inner.contains('"'))
                .unwrap_or(text);
            (text, false)
        }
    };
    // What the value names, as it is written, when that is a parameter.
    let source = value.text().replace('"', "");
    let parameter = source
        .rsplit(['@', '<', '='])
        .next()
        .filter(|name| is_parameter(name))
        .map(str::to_string);
    curl_file(kind, text, name)
        .into_iter()
        .map(|file| {
            let name = file.arg.text();
            let written = template && !name.contains(['$', '`', '%', '!', '(', '"', '\'', '{']);
            Upload {
                arg: if written {
                    file.arg
                } else {
                    // As the word was written, not as the guard reads it.
                    Arg::Unknown(parameter.clone().unwrap_or_else(|| {
                        crate::words::expansions::as_written(name, text, value.text())
                    }))
                },
                word: file.word,
            }
        })
        .collect()
}

/// Returns the files one `curl` option's value names, by the option's kind.
///
/// The kinds are `d` data, `u` `--data-urlencode`, `F` a form field, `T` an
/// upload and `H` a header. Only `-T f` may name its file as a word of its own,
/// as `name` says.
fn curl_file(kind: char, value: &str, name: UploadName) -> Vec<Upload> {
    match kind {
        'd' | 'H' => value
            .strip_prefix('@')
            .map(|path| named(path, UploadName::InWord))
            .into_iter()
            .collect(),
        'u' => value
            .split_once('@')
            .filter(|(name, _)| !name.contains('='))
            .map(|(_, path)| named(path, UploadName::InWord))
            .into_iter()
            .collect(),
        'F' => value
            .split_once('=')
            .and_then(|(_, field)| field.strip_prefix('@').or_else(|| field.strip_prefix('<')))
            .map(|field| {
                field
                    .split(';')
                    .next()
                    .unwrap_or(field)
                    .split(',')
                    .map(|path| named(path, UploadName::InWord))
                    .collect()
            })
            .unwrap_or_default(),
        // `-T .` uploads what is on the input.
        _ => vec![named(if value == "." { "-" } else { value }, name)],
    }
}

/// Returns the names curl makes of an upload's name by its own `{a,b}` lists.
///
/// For example, `{.env,README}` is `.env` and `README`. Past
/// [`MAX_CURL_GLOB`] names, or with a list left open, it is the name as
/// written.
fn curl_glob(value: &str) -> Vec<String> {
    let mut names = vec![String::new()];
    let mut rest = value;
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open..].find('}').map(|close| open + close) else {
            break;
        };
        let before = &rest[..open];
        let mut next = Vec::new();
        for name in &names {
            for choice in rest[open + 1..close].split(',') {
                if next.len() >= MAX_CURL_GLOB {
                    return vec![value.to_string()];
                }
                next.push(format!("{name}{before}{choice}"));
            }
        }
        names = next;
        rest = &rest[close + 1..];
    }
    names.into_iter().map(|name| name + rest).collect()
}

/// Returns what `wget` posts from a file: `--post-file f` and `--body-file f`.
///
/// Each option counts by any start of its name that no other option is. A
/// dynamic file is taken as curl's is (see [`unknown_curl_files`]).
pub(super) fn wget_files(written: &[Arg]) -> Vec<Upload> {
    let mut files: Vec<Upload> = wget_commands(written)
        .into_iter()
        .filter(|(name, _)| matches!(name.as_str(), "postfile" | "bodyfile"))
        .map(|(_, file)| named(&file, UploadName::Word))
        .collect();
    let args = &crate::programs::downloaders::expanded("wget", written);
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else { continue };
        if text == "--" {
            break;
        }
        let Some(long) = text.strip_prefix("--") else {
            continue;
        };
        let (name, attached) = long
            .split_once('=')
            .map_or((long, None), |(name, value)| (name, Some(value)));
        if !matches!(name, "post-file" | "body-file") {
            continue;
        }
        let value = match attached {
            Some(value) => Some(Arg::Known(value.to_string())),
            None => iter.next().cloned(),
        };
        match value {
            Some(Arg::Known(file)) => {
                files.push(named(&file, UploadName::word_if(attached.is_none())));
            }
            Some(value @ (Arg::Unknown(_) | Arg::Template { .. })) => {
                files.extend(unknown_curl_files(
                    'T',
                    &value,
                    UploadName::word_if(attached.is_none()),
                ));
            }
            _ => {}
        }
    }
    files
}

/// Returns the wgetrc commands `wget -e` (`--execute`) runs, as wget reads them.
///
/// Each is a name and its value after `=`, with white space around either taken
/// off. The case of the name, and `_` and `-` in it, do not count (`post_file`,
/// `postFile`, `post-file` are `postfile`).
pub(crate) fn wget_commands(args: &[Arg]) -> Vec<(String, String)> {
    let args = &crate::programs::downloaders::expanded("wget", args);
    option_values(args, "e", &["execute"], WGET_VALUES)
        .iter()
        .filter_map(Arg::known)
        .map(|command| {
            let (name, value) = command.split_once('=').unwrap_or((command, ""));
            let name: String = name
                .chars()
                .filter(|c| !matches!(c, '_' | '-') && !c.is_whitespace())
                .flat_map(char::to_lowercase)
                .collect();
            (name, value.trim().to_string())
        })
        .collect()
}

/// Returns the file a request item names for `http` and `xh`.
///
/// `field@f` uploads it. `field=@f` and `field:=@f` read it as a value, and
/// `@f` is the body.
pub(super) fn item_file(text: &str) -> Option<&str> {
    if text.contains("://") {
        return None;
    }
    let (name, path) = text.split_once('@')?;
    let field = name
        .strip_suffix(":=")
        .or_else(|| name.strip_suffix('='))
        .unwrap_or(name);
    (!field.contains(['=', ':', '@', '/'])).then_some(path)
}

/// Returns the values of a PowerShell parameter, by its name or an abbreviation of it.
pub(super) fn parameter(args: &[Arg], name: &str) -> Vec<Arg> {
    let mut values = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(param) = arg.known().and_then(|text| text.strip_prefix('-')) else {
            continue;
        };
        let param = param.trim_end_matches(':').to_ascii_lowercase();
        if param.len() >= 2 && name.starts_with(&param) {
            values.extend(iter.next().cloned());
        }
    }
    values
}

/// Returns the values of a PowerShell parameter that takes a list.
///
/// An example is `-Attachments a,b`, which the split reads as
/// `-Attachments a b`. The values are the words after it, up to the next
/// parameter.
pub(super) fn parameter_list(args: &[Arg], name: &str) -> Vec<Arg> {
    let mut values = Vec::new();
    let mut taking = false;
    for arg in args {
        match arg.known().and_then(|text| text.strip_prefix('-')) {
            Some(param) => {
                let param = param.trim_end_matches(':').to_ascii_lowercase();
                taking = param.len() >= 2 && name.starts_with(&param);
            }
            None if taking => values.push(arg.clone()),
            None => {}
        }
    }
    values
}

/// Returns whether `unit` sends its input on.
///
/// It does for a program that does whatever it is given. It also does for one
/// given an option that reads its body from the input.
pub(super) fn takes_input(unit: &Unit, key: &str) -> bool {
    let args = unit.args.as_slice();
    let stdin = |files: Vec<Upload>| files.iter().any(|file| file.arg.known() == Some("-"));
    match key {
        "curl" => stdin(curl_files(args)),
        "wget" => stdin(wget_files(args)),
        // They read a body from their input unless told not to.
        "http" | "https" | "xh" => {
            !has_flag(args, Some('I'), Some("ignore-stdin"))
                && !has_flag(args, None, Some("offline"))
        }
        "openssl" => args.iter().any(|arg| arg.known() == Some("s_client")),
        // `gh gist create` with no file, or `-`, posts its input.
        "gh" => gist_files(args).is_some_and(|files| files.is_empty() || stdin(files)),
        "rclone" => operands(args, &[]).first().and_then(|arg| arg.known()) == Some("rcat"),
        // `gcloud storage cp - gs://b/x` too, as `gsutil cp -` is.
        "aws" | "gsutil" | "gcloud" => {
            let words = operands(args, &cloud_values(key));
            let verb = |at: usize, verbs: &[&str]| {
                words
                    .get(at)
                    .and_then(|arg| arg.known())
                    .is_some_and(|word| verbs.contains(&word))
            };
            let track = crate::programs::cloud_copies::gcloud_track(
                key,
                words.first().and_then(|arg| arg.known()),
            );
            (key != "gcloud" || (verb(track, &["storage"]) && verb(track + 1, &["cp", "mv"])))
                && args.iter().any(|arg| arg.known() == Some("-"))
                && operands(args, &[])
                    .iter()
                    .any(|arg| to_other_machine(arg, UnknownHost::ByColon, unit.shell))
        }
        _ => SINKS.contains(&key),
    }
}
