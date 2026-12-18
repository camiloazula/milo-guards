//! The files `curl` and `wget` read.
//!
//! They are the operands, the options that name a file and the variables they
//! read from one.

use super::programs::file_url;
use crate::unit::{option_values, Arg};
use crate::Shell;
use std::borrow::Cow;

/// Returns the files `curl` and `wget` read, in every shell.
///
/// - `curl file:///etc/shadow` reads the file it names.
/// - curl's `-K` reads the file it takes its options from.
/// - curl's `-b` reads the file it takes cookies from.
/// - curl's `--netrc-file` reads the logins it sends.
/// - wget reads its options from `--config`, and the addresses it fetches
///   from `-i` (`--input-file`).
/// - wget also reads the cookies, key and certificate it is given.
pub(super) fn fetched<'u>(shell: Shell, key: &str, args: &'u [Arg]) -> Vec<Cow<'u, Arg>> {
    let urls = args
        .iter()
        .filter(|_| key == "curl")
        .filter_map(|arg| file_url(arg.known()?, shell))
        .map(Arg::Known);
    urls.chain(config_files(key, args))
        .chain(credential_files(key, args))
        .map(Cow::Owned)
        .collect()
}

/// Returns the files `curl` and `wget` take their options or addresses from.
///
/// These are curl's `-K` (`--config`) and the files of its `--variable
/// name@file`, and wget's `--config` and `-i` (`--input-file`). Each is read
/// as a word of its own, after `=`, attached, or at the end of a cluster of
/// flags (`-sK f`, `-qi f`). `-` is the input.
pub(crate) fn config_files(key: &str, args: &[Arg]) -> Vec<Arg> {
    let mut files = option_files(key, args);
    if key == "curl" {
        files.extend(curl_variable_files(args));
    } else {
        let args = &crate::programs::downloaders::expanded(key, args);
        files.extend(option_values(
            args,
            "i",
            &["input-file"],
            crate::programs::downloaders::WGET_VALUES,
        ));
    }
    files.retain(|file| file.known() != Some("-"));
    files
}

/// The long options of wget and wget2 that name a credential file.
///
/// The file holds cookies, or a private key or certificate it presents, as
/// aria2c's do. The type of a key or a certificate (`--private-key-type`) is
/// no file. The authorities it trusts are no secret.
const WGET_CREDENTIALS: [&str; 3] = ["load-cookies", "private-key", "certificate"];

/// Returns the files `curl` and `wget` read cookies, saved logins, keys or certificates from.
///
/// - curl's `-b` (`--cookie`) names a file only when its value has no `=`.
///   With one, it is the cookies themselves.
/// - curl's `--netrc-file` is the file of logins it sends to the host that
///   matches the address.
/// - wget's `--load-cookies`, `--private-key` and `--certificate`.
///
/// Each value is read as the option's is: after `=`, attached, or at the end
/// of a cluster of flags.
pub(crate) fn credential_files(key: &str, args: &[Arg]) -> Vec<Arg> {
    let args = &crate::programs::downloaders::expanded(key, args);
    if key == "curl" {
        let mut files = option_values(
            args,
            "b",
            &["cookie"],
            crate::programs::downloaders::CURL_VALUES,
        );
        files.retain(|value| value.known().is_none_or(|text| !text.contains('=')));
        files.extend(option_values(
            args,
            "",
            &["netrc-file"],
            crate::programs::downloaders::CURL_VALUES,
        ));
        files
    } else {
        option_values(
            args,
            "",
            &WGET_CREDENTIALS,
            crate::programs::downloaders::WGET_VALUES,
        )
    }
}

/// Returns the files `curl` and `wget` take options from that the line does not show.
///
/// They are curl's `-K` (`--config`) and wget's `--config`.
pub(crate) fn option_files(key: &str, args: &[Arg]) -> Vec<Arg> {
    let mut files = if key == "curl" {
        // curl's `--expand-config` is `--config`, its value as it is where it
        // runs.
        let args = &crate::programs::downloaders::expanded(key, args);
        option_values(
            args,
            "K",
            &["config"],
            crate::programs::downloaders::CURL_VALUES,
        )
    } else {
        // wget's `--conf` is `--config`, and a value attached to its option
        // is read as a word of its own.
        let args = &crate::programs::downloaders::expanded(key, args);
        option_values(
            args,
            "",
            &["config"],
            crate::programs::downloaders::WGET_VALUES,
        )
    };
    files.retain(|file| file.known() != Some("-"));
    files
}

/// Returns the files curl's `--variable name@file` reads into a variable.
///
/// `-` is the input. A value (`name=text`) with an `@` in its text is no file.
/// A value of `--variable` or `--expand-variable` may be dynamic: `"$X"`,
/// `k@"$F"`, or one that holds `{{`, which is expanded where the line runs.
/// Such a value is read as it is written. A name that holds an expansion may be
/// any `name@file`, so any file. A file that holds one is a dynamic file.
pub(crate) fn curl_variable_files(args: &[Arg]) -> Vec<Arg> {
    let args = &crate::programs::downloaders::expanded("curl", args);
    option_values(
        args,
        "",
        &["variable"],
        crate::programs::downloaders::CURL_VALUES,
    )
    .into_iter()
    .filter_map(|value| match &value {
        Arg::Unknown(_) | Arg::Template { .. } => {
            let (text, template) = match &value {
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
            // A file that holds a variable the guard cannot name is the
            // template it is, its target the word as written.
            match (expanded_variable_file(text, template)?, &value) {
                (Arg::Unknown(file), Arg::Template { source, .. }) => {
                    let written = crate::words::expansions::as_written(&file, text, source);
                    Some(Arg::Template {
                        text: file,
                        source: written.into(),
                        runs: false,
                    })
                }
                (file, _) => Some(file),
            }
        }
        _ => {
            let text = value.known()?;
            let (name, file) = text.split_once('@')?;
            // A name of its own before the `@`: `%NAME` imports one, and
            // `name=text` sets one.
            (!name.contains('=') && !file.is_empty()).then(|| Arg::Known(file.to_string()))
        }
    })
    .collect()
}

/// Returns the file a dynamic `--variable` value reads, as written.
///
/// It is any file when the name before the first `=` or `@` holds an
/// expansion, since what it expands to may be `name@file`. Otherwise it is
/// the part after an `@`, which holds one or is written out (`k@build.log`).
/// A written-out part counts only when the value is a `template` the guard
/// read: any other is not known past its text. `%NAME` imports a variable of
/// the environment.
fn expanded_variable_file(text: &str, template: bool) -> Option<Arg> {
    if text.starts_with('%') {
        return None;
    }
    let separator = text.find(['@', '=']);
    let name = &text[..separator.unwrap_or(text.len())];
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
    {
        return Some(Arg::Unknown(text.to_string()));
    }
    let file = text[separator?..].strip_prefix('@')?;
    if file.is_empty() {
        return None;
    }
    Some(
        if !template || file.contains(['$', '`', '%', '!', '(', '"', '\'', '{']) {
            Arg::Unknown(file.to_string())
        } else {
            Arg::Known(file.to_string())
        },
    )
}

/// How the word of a unit is read by the program it is given to.
#[derive(Clone, Copy)]
pub(crate) enum Via {
    /// A word as it is, for a program that may read a mark in it.
    ///
    /// Examples are `f=@…` and `f@…`. All that is written before the part that
    /// holds the variable stays.
    Plain,
    /// A word as it is, for a program that opens the file it names.
    ///
    /// A name and `=` before the variable (`if=$d/…`) stay. What follows `=` is
    /// the file.
    Read,
    /// A word of curl, maybe the value of an option that reads a file.
    ///
    /// Those options are `-d`, `-F`, `--data-urlencode` and `-H`, each with its
    /// kind as curl reads it (see [`curl_kind`]). Any other word's kind is `None`.
    Curl(Option<char>),
}

/// Returns whether `option` is curl's `--variable` or `--expand-variable`.
///
/// Each takes `name@file` to read a file into a variable.
pub(super) fn is_variable_option(option: &str) -> bool {
    matches!(option, "--variable" | "--expand-variable")
}

/// Returns the kind of file-reading option the curl word `option` is.
///
/// The kind is a letter of `curl_file`:
/// - `d` for `-d` and the options that read data like it;
/// - `u` for `--data-urlencode`;
/// - `F` for a form field;
/// - `H` for a header.
///
/// `None` for any other, `-T` among them, since it names the file as a word
/// of its own.
pub(crate) fn curl_kind(option: &str) -> Option<char> {
    match option {
        "--data" | "--data-binary" | "--data-ascii" | "--json" => Some('d'),
        "--data-urlencode" => Some('u'),
        "--form" => Some('F'),
        "--header" => Some('H'),
        // A variable read from a file is `name@file`, as a value to urlencode.
        option if is_variable_option(option) => Some('u'),
        long if long.starts_with("--") => None,
        short => {
            let bundle = short.strip_prefix('-')?;
            let at = bundle.find(['d', 'F', 'T', 'H'])?;
            match bundle.get(at..at + 1)? {
                "d" => Some('d'),
                "F" => Some('F'),
                "H" => Some('H'),
                _ => None,
            }
        }
    }
}

/// Returns a short option of curl with the value attached to it (`-T…`, `-sd@…`,
/// `-Ff=@…`).
///
/// It is split into the letters up to the option that reads a file (see
/// [`curl_kind`]) and the value after it. Nothing for any other word. Nothing
/// either for an option written with `=` after the letter, which is read at the
/// `=`.
fn attached_short(text: &str) -> Option<(&str, &str)> {
    if text.starts_with("--") {
        return None;
    }
    let bundle = text.strip_prefix('-')?;
    let at = bundle.find(['d', 'F', 'T', 'H'])?;
    let (option, value) = text.split_at(at + 2);
    (!value.is_empty() && !value.starts_with('=')).then_some((option, value))
}

/// Returns the letters of a short option and the value attached to them.
///
/// It is given when the value starts with the word's first expansion. In
/// `-f$d/…` they are `-f` and `$__v/…`. Only a dash and ASCII letters may
/// come before the expansion.
fn letters_before_variable(text: &str) -> Option<(&str, &str)> {
    let at = text.find(crate::arg::OPAQUE)?;
    let (option, value) = text.split_at(at);
    let letters = option.strip_prefix('-')?;
    letters
        .chars()
        .all(|c| c.is_ascii_alphabetic())
        .then_some((option, value))
}

/// Returns what a word of a program is written as, up to its first expansion.
///
/// That is the text before the part that holds the variable. An expansion of
/// PowerShell or cmd stands there as [`crate::arg::OPAQUE`].
fn written_head(text: &str, shell: Shell) -> &str {
    let held;
    let seen = if shell == Shell::Posix {
        text
    } else {
        held = crate::path::with_holes(text, shell);
        held.as_str()
    };
    // What is before the first expansion is the same text in both.
    seen.find(crate::arg::OPAQUE)
        .and_then(|variable| text.get(..variable))
        .unwrap_or_default()
}

/// Returns a dynamic word that a program reads a file field from (see [`mark_end`]).
///
/// It is the text of its mark and the text after it, unquoted (see
/// [`Via::Plain`]). Only a word of PowerShell or cmd is one. A POSIX word's
/// text keeps its variables as written, not as [`crate::arg::OPAQUE`]. So it
/// names none before the first.
fn unknown_mark(arg: &Arg, via: Via, shell: Shell) -> Option<(&str, &str)> {
    let Arg::Unknown(source) = arg else {
        return None;
    };
    if !matches!(via, Via::Plain) {
        return None;
    }
    let text = source.trim_matches(['"', '\'']);
    let end = mark_end(written_head(text, shell), DriveLike::Path)?;
    Some((text.get(..end)?, text.get(end..)?))
}

/// What a letter and a colon after the `@` of a file field are (`f@C:/x`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum DriveLike {
    /// A drive, as a shell of Windows reads it: the path of a file.
    Path,
    /// A host, as a POSIX shell's `scp` reads it.
    Host,
}

impl DriveLike {
    /// Returns how `shell` reads it.
    ///
    /// A POSIX shell reads it as a host, the others as a drive.
    fn of(shell: Shell) -> Self {
        if shell == Shell::Posix {
            Self::Host
        } else {
            Self::Path
        }
    }
}

/// Returns where a file field's mark ends in the text before a variable.
///
/// The mark follows a field name. It is one of:
/// - `f=@`, the file's content as a value;
/// - `f:=@`, JSON from a file;
/// - `f@`, a file upload.
///
/// `-Ff=@` and `--field=f=@` count for the field an option of `gh` takes. The
/// text up to the first separator holds nothing but the name and the mark.
/// So `me@box:/…`, a host of `scp`, is none, and a name with an `=` or a `:`
/// in it is none. An upload (`f@`) is a mark only when a path, a separator
/// or the variable itself follows it. As `drive_like` says, `h:/` may follow
/// it too, as a drive of Windows (`C:\`), or is a host, as in a POSIX shell.
fn mark_end(head: &str, drive_like: DriveLike) -> Option<usize> {
    let lead = head.split(['/', '\\']).next().unwrap_or(head);
    let at = lead.find('@')?;
    let name = lead.get(..at)?;
    let (name, valued) = name
        .strip_suffix(":=")
        .or_else(|| name.strip_suffix('='))
        .map_or((name, false), |field| (field, true));
    // `--field=f`: the field is what follows the option's own `=`.
    let field = if name.starts_with("--") {
        name.split_once('=').map_or("", |(_, field)| field)
    } else {
        name
    };
    let rest = head.get(at + 1..)?;
    let drive = rest
        .strip_prefix(|c: char| c.is_ascii_alphabetic())
        .and_then(|after| after.strip_prefix(':'))
        .is_some_and(|after| after.is_empty() || after.starts_with(['/', '\\']));
    let path = rest.is_empty()
        || rest.starts_with(['/', '\\'])
        || (drive_like == DriveLike::Path && drive);
    let plain = !field.is_empty() && !field.contains(['=', ':']);
    (plain && (valued || path)).then_some(at + 1)
}

/// Returns what stands before the file `arg` names, and the rest of the word.
///
/// What stands before is an option's name and `=` (`--post-file=…`). In the
/// value of a curl option that reads a file, it is also what marks the file
/// (`@`, `name=@`, `name=<`, `name@`). That mark is put back with any name.
/// Nothing when such an option's value has no mark, and so names no file.
pub(super) fn before_file(arg: &Arg, via: Via, shell: Shell) -> Option<(String, Arg)> {
    let kind = match via {
        Via::Curl(kind) => kind,
        Via::Plain | Via::Read => None,
    };
    let Peeled { prefix, word, kind } = peel_name(arg, via, shell, kind);
    let Some(kind) = kind else {
        return Some((prefix, word));
    };
    let (mark, rest) = split_mark(kind, &word)?;
    Some((format!("{prefix}{mark}"), rest))
}

/// A word with what stands before its file taken off.
///
/// It comes with the kind of curl option it is the value of.
struct Peeled {
    prefix: String,
    word: Arg,
    kind: Option<char>,
}

/// Returns a word of text that runs no program, as the value of a file.
fn plain_template(value: &str) -> Arg {
    Arg::Template {
        text: value.to_string(),
        source: value.into(),
        runs: false,
    }
}

/// Returns the value of the word, as the kind of word it was.
///
/// A template stays one, and any other dynamic word stays dynamic.
fn value_like(arg: &Arg, value: &str) -> Arg {
    match arg {
        Arg::Template { .. } => plain_template(value),
        _ => Arg::Unknown(value.to_string()),
    }
}

/// Returns a dynamic word with the option's name, operand name or short letters taken off.
fn peel_name(arg: &Arg, via: Via, shell: Shell, kind: Option<char>) -> Peeled {
    let mut peeled = Peeled {
        prefix: String::new(),
        word: arg.clone(),
        kind,
    };
    let (Arg::Template { text, .. } | Arg::Unknown(text)) = arg else {
        return peeled;
    };
    // A dynamic word of PowerShell or cmd is kept as written, with its quotes.
    // A quoted option is read as the option (`"--upload-file=$d\…"` as
    // `--upload-file=$d\…`).
    let text = match arg {
        Arg::Unknown(_) => text.trim_matches(['"', '\'']),
        _ => text.as_str(),
    };
    // A short option of curl with its value attached (`-T…`, `-d@…`,
    // `-sd@…`, `-Ff=@…`): the option's letters stay before the file, as
    // curl reads them.
    let attached = matches!(via, Via::Curl(_))
        .then(|| attached_short(text))
        .flatten();
    if let Some((option, value)) = attached {
        peeled.kind = curl_kind(option);
        peeled.prefix = option.to_string();
        peeled.word = value_like(arg, value);
    } else if let Some((mark, file)) = unknown_mark(arg, via, shell) {
        // A file field a dynamic word of PowerShell or cmd holds, quoted or
        // with a drive before the variable (`"f=@$d\…"`, `f=@C:\Users\%U%\…`):
        // its name and mark stay.
        peeled.prefix = mark.to_string();
        peeled.word = Arg::Unknown(file.to_string());
    } else if !text.starts_with('-')
        && matches!(via, Via::Plain | Via::Read)
        && matches!(arg, Arg::Template { .. })
    {
        let keep = name_kept_before_variable(text, via, shell);
        if let (Some(before), Some(value)) = (text.get(..keep), text.get(keep..)) {
            if !before.is_empty() {
                peeled.prefix = before.to_string();
                peeled.word = plain_template(value);
            }
        }
    } else if let Some(end) = matches!((via, arg), (Via::Plain, Arg::Template { .. }))
        .then(|| mark_end(written_head(text, shell), DriveLike::Host))
        .flatten()
    {
        // A file field the option of a program takes, attached to it (`gh api
        // -Ff=@$d/…`, `--field=f=@$d/…`). Any other word is an operand, read
        // above. The option and the mark stay before the file.
        peeled.prefix = text.get(..end).unwrap_or_default().to_string();
        peeled.word = plain_template(text.get(end..).unwrap_or_default());
    } else if let Some((option, value)) =
        letters_before_variable(text).filter(|_| matches!(via, Via::Plain | Via::Read))
    {
        // A short option of any other program with its value attached
        // (`-f$d/…`, `-A$d/…`, `-nf$d/…`). The letters stay before the file, as
        // the program reads them. The program's opener decides which letter
        // takes the file.
        peeled.prefix = option.to_string();
        peeled.word = plain_template(value);
    } else if text.starts_with('-') {
        if let Some((option, value)) = text.split_once('=') {
            if matches!(via, Via::Curl(_)) {
                peeled.kind = curl_kind(option);
            }
            peeled.prefix = format!("{option}=");
            peeled.word = value_like(arg, value);
        }
    }
    peeled
}

/// Returns how much of an operand's text stays before the variable it holds.
///
/// This is for an operand with a name before the variable (`if=$d/…`,
/// `f=@$d/…`, `f@$d/…`). The name stays, as the program reads the operand.
/// For a program that reads a mark in it ([`Via::Plain`]), all that is
/// written before the part that holds the variable stays, its mark among it.
/// A value of a curl option is read by its own marks.
fn name_kept_before_variable(text: &str, via: Via, shell: Shell) -> usize {
    let marked = matches!(via, Via::Plain);
    let head = text
        .find(crate::arg::OPAQUE)
        .and_then(|variable| text.get(..variable))
        .unwrap_or_default();
    let named = head
        .find('=')
        .filter(|equals| !head.get(..*equals).unwrap_or(head).contains(['/', '\\']));
    let keep = match (named, head.contains(['/', '\\'])) {
        (Some(_), false) if marked => head.len(),
        (Some(equals), _) => equals + 1,
        (None, false) if marked && head.contains('@') => head.len(),
        (None, _) => 0,
    };
    // The mark of a file field stays with its name even when a path is
    // written after it and before the variable (`f=@/home/$U/…`). It is read
    // the same in PowerShell and cmd, whose words keep their variables as
    // written, so that `head` is empty.
    marked
        .then(|| mark_end(written_head(text, shell), DriveLike::of(shell)))
        .flatten()
        .unwrap_or(keep)
}

/// Returns the mark before the file in a curl option's value, and the file.
///
/// The option is of this kind. The file is the word it was.
fn split_mark(kind: char, word: &Arg) -> Option<(&'static str, Arg)> {
    let (text, template) = match word {
        Arg::Template { text, .. } => (text.as_str(), true),
        Arg::Unknown(source) => (source.trim_matches(['"', '\'']), false),
        _ => return None,
    };
    let (mark, rest) = match kind {
        'd' | 'H' => ("@", text.strip_prefix('@')?),
        'u' => {
            let (name, rest) = text.split_once('@')?;
            if name.contains('=') {
                return None;
            }
            ("f@", rest)
        }
        'F' => {
            let (_, field) = text.split_once('=')?;
            match field.chars().next()? {
                '@' => ("f=@", field.get(1..)?),
                '<' => ("f=<", field.get(1..)?),
                _ => return None,
            }
        }
        _ => return None,
    };
    let rest = if template {
        plain_template(rest)
    } else {
        Arg::Unknown(rest.to_string())
    };
    Some((mark, rest))
}
