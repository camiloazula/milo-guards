//! The files the cloud command lines and `Start-BitsTransfer` send.

use super::uploads::Upload;
use super::web::{named, parameter, parameter_list, UploadName};
use crate::unit::{operands, option_values, Arg};

/// Returns the file `az storage blob upload` sends: its `-f` (`--file`).
pub(super) fn blob_files(args: &[Arg]) -> Vec<Upload> {
    let all = operands(args, &[]);
    let command: Vec<&str> = all.iter().take(3).filter_map(|arg| arg.known()).collect();
    if command != ["storage", "blob", "upload"] {
        return Vec::new();
    }
    let mut files = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else { continue };
        if matches!(text, "-f" | "--file") {
            files.extend(iter.next().map(|file| Upload {
                arg: file.clone(),
                word: true,
            }));
        } else if let Some(file) = text.strip_prefix("--file=") {
            files.push(named(file, UploadName::InWord));
        }
    }
    files
}

/// Returns the files the AWS command line reads and sends to the service.
///
/// It sends each as a parameter (see [`aws_file`] and [`aws_bodies`]).
pub(super) fn aws_files(args: &[Arg]) -> Vec<Upload> {
    args.iter()
        .filter_map(aws_file)
        .map(|arg| Upload { arg, word: false })
        .chain(aws_bodies(args))
        .collect()
}

/// The `aws` options that take the plain path of a file it uploads.
///
/// The path is written as it is, with no `file://`: a streaming blob. They
/// are keyed by service and operation:
/// - the object of `s3api put-object`;
/// - the part of `s3api upload-part`;
/// - the archive or the part of `glacier`;
/// - the documents of `cloudsearchdomain upload-documents`;
/// - the object of `mediastore-data put-object`.
///
/// A blob that is not streamed is text unless it is written `fileb://`, read
/// by [`aws_file`]. Examples are `lambda update-function-code --zip-file`,
/// `kms encrypt --plaintext` and `apigateway import-rest-api --body`.
const AWS_BODIES: [(&str, &str, &str); 6] = [
    ("s3api", "put-object", "body"),
    ("s3api", "upload-part", "body"),
    ("glacier", "upload-archive", "body"),
    ("glacier", "upload-multipart-part", "body"),
    ("cloudsearchdomain", "upload-documents", "documents"),
    ("mediastore-data", "put-object", "body"),
];

/// The options of `aws` that take a value as the next word.
///
/// Their values are not operands when the service and the operation are
/// looked for.
const AWS_GLOBALS: [&str; 10] = [
    "--profile",
    "--region",
    "--endpoint-url",
    "--output",
    "--query",
    "--ca-bundle",
    "--color",
    "--cli-read-timeout",
    "--cli-connect-timeout",
    "--cli-binary-format",
];

/// Returns the files an `aws` operation in [`AWS_BODIES`] reads from a plain path and sends.
///
/// The path is its option's value (`--body ~/.ssh/id_rsa`), as the next word
/// or after `=`. It is judged as `aws s3 cp`'s is. The operation is the
/// operand after its service, wherever they stand among the operands. An
/// option of `aws` that is not in [`AWS_GLOBALS`] puts its value among them
/// before the service (`aws --new-opt v s3api put-object`). A word that is
/// the name of a service but another option's value is not followed by its
/// operation.
fn aws_bodies(args: &[Arg]) -> Vec<Upload> {
    let all = operands(args, &AWS_GLOBALS);
    let options: Vec<&str> = all
        .windows(2)
        .filter_map(|pair| Some((pair.first()?.known()?, pair.get(1)?.known()?)))
        .flat_map(|(service, operation)| {
            AWS_BODIES
                .iter()
                .filter(move |(at, op, _)| *at == service && *op == operation)
                .map(|(_, _, option)| *option)
        })
        .collect();
    option_values(args, "", &options, "")
        .into_iter()
        .map(|arg| Upload { arg, word: true })
        .collect()
}

/// Returns the path a word of the AWS command line names with `file://` or `fileb://`.
///
/// `file://PATH` is read as text and `fileb://PATH` as bytes, the scheme in any
/// case. The word may be an operand, the value of an option, or after the `=`
/// of one (`--payload=fileb://f`). The CLI sends what the file holds as the
/// parameter. The path is what follows the scheme, read as a path is: `~`, a
/// dynamic folder, relative to where the line is. The CLI opens it as written,
/// with no `localhost` host and no wildcard. A scheme later in a value
/// (`'{"a":"file://f"}'`) is text, not a file.
pub(super) fn aws_file(arg: &Arg) -> Option<Arg> {
    let path = |text: &str| {
        let value = crate::unit::attached(text).map_or(text, |(_, value)| value);
        let scheme = ["fileb://", "file://"].into_iter().find(|scheme| {
            value
                .get(..scheme.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
        })?;
        value.get(scheme.len()..).map(str::to_string)
    };
    match arg {
        Arg::Known(text) => path(text).map(Arg::Known),
        Arg::Template { text, .. } => path(text).map(|path| Arg::Template {
            source: path.as_str().into(),
            text: path,
            runs: false,
        }),
        _ => None,
    }
}

/// Returns what `Start-BitsTransfer` uploads when `-TransferType` is `Upload`.
///
/// It uploads its `-Source` files. Without `-Source`, any word that is not a
/// parameter or the value of one may be a source given by position. A word
/// after a switch (`-Asynchronous`, `-Dynamic`), or after a parameter the
/// guard does not know, is one (see [`bits_takes_value`]).
pub(super) fn bits_files(args: &[Arg]) -> Vec<Upload> {
    let upload = parameter(args, "transfertype").iter().any(|kind| {
        kind.known()
            .is_some_and(|kind| kind.to_ascii_lowercase().starts_with("upload"))
    });
    if !upload {
        return Vec::new();
    }
    let mut sources = parameter_list(args, "source");
    if sources.is_empty() {
        let positional = args.iter().enumerate().filter(|(at, arg)| {
            arg.known().is_none_or(|text| !text.starts_with('-'))
                && (*at == 0
                    || args
                        .get(*at - 1)
                        .and_then(Arg::known)
                        .is_none_or(|before| !bits_takes_value(before)))
        });
        sources.extend(positional.map(|(_, arg)| arg.clone()));
    }
    sources
        .into_iter()
        .map(|arg| Upload { arg, word: true })
        .collect()
}

/// The parameters of `Start-BitsTransfer` that take a value.
///
/// They are its own and the common ones, with the common ones' aliases.
const BITS_VALUES: [&str; 47] = [
    "source",
    "destination",
    "authentication",
    "credential",
    "description",
    "displayname",
    "priority",
    "proxyauthentication",
    "proxybypass",
    "proxycredential",
    "proxylist",
    "proxyusage",
    "retryinterval",
    "retrytimeout",
    "transferpolicy",
    "transfertype",
    "usestoredcredential",
    "certstorelocation",
    "certstorename",
    "certhash",
    "customheaders",
    "httpmethod",
    "maxdownloadtime",
    "securityflags",
    "notifyflags",
    "notifycmdline",
    "aclflags",
    "erroraction",
    "errorvariable",
    "warningaction",
    "warningvariable",
    "informationaction",
    "informationvariable",
    "outvariable",
    "outbuffer",
    "pipelinevariable",
    "progressaction",
    "ea",
    "ev",
    "wa",
    "wv",
    "infa",
    "iv",
    "ov",
    "ob",
    "pv",
    "proga",
];

/// The switches of `Start-BitsTransfer`, which take no value.
///
/// They are its own and the common ones, with the common ones' aliases.
const BITS_SWITCHES: [&str; 12] = [
    "asynchronous",
    "suspended",
    "dynamic",
    "customheaderswriteonly",
    "confirm",
    "whatif",
    "verbose",
    "debug",
    "cf",
    "wi",
    "vb",
    "db",
];

/// Returns whether `word` is a `Start-BitsTransfer` parameter that takes the next word.
///
/// That is one of [`BITS_VALUES`] by its name, or by an abbreviation that no
/// switch also begins with. It is also any parameter bound to the next word
/// by a colon (`-Asynchronous:$true`). A parameter the guard does not know is
/// not one, so the word after it is read as a source.
fn bits_takes_value(word: &str) -> bool {
    let Some(param) = word.strip_prefix('-') else {
        return false;
    };
    if param.ends_with(':') {
        return true;
    }
    let param = param.to_ascii_lowercase();
    if BITS_VALUES.contains(&param.as_str()) {
        return true;
    }
    !param.is_empty()
        && BITS_VALUES.iter().any(|value| value.starts_with(&param))
        && !BITS_SWITCHES
            .iter()
            .any(|switch| switch.starts_with(&param))
}
