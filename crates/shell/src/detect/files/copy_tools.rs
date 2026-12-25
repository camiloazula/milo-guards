//! The programs that copy to or from another machine or a bucket.
//!
//! They are `scp`, `rsync`, `rclone` and the cloud copiers. This reads their
//! options that take a value and the operands left.

use crate::detect::CONTENTS;
use crate::unit::{has_flag, operands, Arg, Unit};
use crate::Shell;

/// An rsync `host:path` operand, which is not on this machine.
///
/// What a copy that may come from another machine lands as on this one.
///
/// It holds the names of its sources as the file system reads them: a
/// remote one's path, without its host or bucket. It also holds the
/// destination, and whether it goes down into folders.
///
/// - `scp` and `sftp` take `host:path`.
/// - `rclone` takes a remote's `name:path` (`copy`, `copyto`, `sync`,
///   `move`, `moveto`, `copyurl`).
/// - `aws s3`, `gsutil` and `gcloud storage` take a `s3://` or `gs://` URL
///   (`cp`, `mv`, `sync`, `rsync`).
///
/// `None` when the destination is on another machine (a send, the send
/// rule's) or not given.
pub(super) struct Fetched {
    pub(super) sources: Vec<Arg>,
    /// Where it lands: the last operand.
    ///
    /// When an option the guard does not know may have taken a word as its
    /// value, it is every operand on this machine that may be it.
    pub(super) destinations: Vec<Arg>,
    pub(super) recursive: bool,
}

/// The options of each program that take a value as the next word.
///
/// Long ones are named, and short ones are letters. In a cluster, the last
/// letter takes it.
pub(super) struct Valued {
    pub(super) long: &'static [&'static str],
    short: &'static str,
    /// Long options known to take none.
    flags: &'static [&'static str],
    /// The short letters known to take no value.
    ///
    /// It is for a program whose short options are all known. Any other letter
    /// may take the next word.
    letters: Option<&'static str>,
    /// The short letters that take a value after the program's command word.
    ///
    /// An example is `gsutil cp`, whose own options differ from those it takes
    /// before it. It is the same as `short` when there are none.
    after_command: Option<&'static str>,
}

const SCP_VALUED: Valued = Valued {
    long: &[],
    short: "cDFiJloPSX",
    flags: &[],
    letters: None,
    after_command: None,
};

const SFTP_VALUED: Valued = Valued {
    long: &[],
    short: "BbcDFiJloPRSsX",
    flags: &[],
    letters: None,
    after_command: None,
};

const RCLONE_VALUED: Valued = Valued {
    long: &[
        "config",
        "transfers",
        "checkers",
        "bwlimit",
        "exclude",
        "include",
        "filter",
        "filter-from",
        "exclude-from",
        "include-from",
        "files-from",
        "log-file",
        "log-level",
        "max-age",
        "min-age",
        "max-size",
        "min-size",
        "backup-dir",
        "suffix",
        "max-depth",
        "max-transfer",
        "timeout",
        "contimeout",
        "retries",
        "low-level-retries",
        "user-agent",
        "password-command",
        "order-by",
        "compare-dest",
        "copy-dest",
        "header",
        "buffer-size",
        "stats",
        "stats-log-level",
        "tpslimit",
        "cache-dir",
        "temp-dir",
    ],
    short: "",
    flags: &[
        "progress",
        "dry-run",
        "verbose",
        "quiet",
        "interactive",
        "checksum",
        "update",
        "ignore-existing",
        "no-traverse",
        "create-empty-src-dirs",
        "copy-links",
        "links",
        "delete-excluded",
        "size-only",
        "ignore-times",
        "immutable",
        "no-check-dest",
        "stats-one-line",
        "fast-list",
        "recursive",
    ],
    letters: None,
    after_command: None,
};

pub(super) const AWS_VALUED: Valued = Valued {
    long: &[
        "profile",
        "region",
        "endpoint-url",
        "output",
        "query",
        "ca-bundle",
        "cli-read-timeout",
        "cli-connect-timeout",
        "color",
        "cli-binary-format",
        "exclude",
        "include",
        "acl",
        "storage-class",
        "sse",
        "sse-kms-key-id",
        "sse-c",
        "sse-c-key",
        "sse-c-copy-source",
        "sse-c-copy-source-key",
        "content-type",
        "cache-control",
        "expires",
        "metadata",
        "metadata-directive",
        "grants",
        "website-redirect",
        "content-disposition",
        "content-encoding",
        "content-language",
        "source-region",
        "page-size",
        "expected-size",
        "checksum-algorithm",
        "request-payer",
        // What the commands that write an output file take (`s3api
        // get-object`, `lambda invoke`, `apigateway get-sdk` and the others
        // of [`AWS_OUTFILES`]).
        "bucket",
        "key",
        "range",
        "version-id",
        "if-match",
        "if-none-match",
        "if-modified-since",
        "if-unmodified-since",
        "response-cache-control",
        "response-content-disposition",
        "response-content-encoding",
        "response-content-language",
        "response-content-type",
        "response-expires",
        "part-number",
        "sse-customer-algorithm",
        "sse-customer-key",
        "sse-customer-key-md5",
        "checksum-mode",
        "expected-bucket-owner",
        "expression",
        "expression-type",
        "input-serialization",
        "output-serialization",
        "scan-range",
        "function-name",
        "invocation-type",
        "log-type",
        "client-context",
        "payload",
        "qualifier",
        "rest-api-id",
        "stage-name",
        "sdk-type",
        "export-type",
        "parameters",
        "api-id",
        "specification",
        "output-type",
        "export-version",
        "model-id",
        "body",
        "accept",
        "trace",
        "guardrail-identifier",
        "guardrail-version",
        "performance-config-latency",
        "endpoint-name",
        "custom-attributes",
        "target-model",
        "target-variant",
        "target-container-hostname",
        "inference-id",
        "inference-component-name",
        "session-id",
        "stream-name",
        "stream-arn",
        "start-selector",
        "path",
        "domain",
        "domain-owner",
        "repository",
        "format",
        "namespace",
        "package",
        "package-version",
        "asset",
        "package-version-revision",
        "bot-id",
        "bot-alias-id",
        "locale-id",
        "request-content-type",
        "session-state",
        "request-attributes",
        "input-stream",
        "account-id",
        "vault-name",
        "job-id",
        "text",
        "voice-id",
        "output-format",
        "engine",
        "language-code",
        "sample-rate",
        "text-type",
        "cli-input-json",
        "cli-input-yaml",
    ],
    short: "",
    flags: &[
        "recursive",
        "dryrun",
        "quiet",
        "no-progress",
        "follow-symlinks",
        "no-follow-symlinks",
        "delete",
        "exact-timestamps",
        "size-only",
        "only-show-errors",
        "no-guess-mime-type",
        "force-glacier-transfer",
        "ignore-glacier-warnings",
        "debug",
        "no-verify-ssl",
        "no-paginate",
        "no-sign-request",
    ],
    letters: None,
    after_command: None,
};

const AZCOPY_VALUED: Valued = Valued {
    long: &[
        "from-to",
        "include-pattern",
        "exclude-pattern",
        "include-path",
        "exclude-path",
        "include-regex",
        "exclude-regex",
        "include-after",
        "include-before",
        "log-level",
        "overwrite",
        "cap-mbps",
        "block-size-mb",
        "output-type",
        "list-of-files",
        "list-of-versions",
        "blob-type",
        "block-blob-tier",
        "page-blob-tier",
        "content-type",
        "content-encoding",
        "content-language",
        "content-disposition",
        "cache-control",
        "metadata",
        "tags",
        "check-md5",
        "delete-destination",
        "trusted-microsoft-suffixes",
    ],
    short: "",
    flags: &[
        "recursive",
        "dry-run",
        "follow-symlinks",
        "put-md5",
        "as-subdir",
        "preserve-info",
        "preserve-permissions",
        "preserve-smb-info",
        "preserve-smb-permissions",
        "no-guess-mime-type",
        "force-if-read-only",
        "disable-auto-decoding",
        "check-length",
    ],
    letters: None,
    after_command: None,
};

const GCLOUD_VALUED: Valued = Valued {
    long: &[
        "project",
        "account",
        "configuration",
        "verbosity",
        "impersonate-service-account",
        "billing-project",
        "format",
        "flags-file",
        "trace-token",
        "cache-control",
        "content-type",
        "content-encoding",
        "content-language",
        "content-disposition",
        "custom-time",
        "storage-class",
        "encryption-key",
        "decryption-keys",
        "additional-headers",
        "exclude",
        "manifest-path",
        "predefined-acl",
    ],
    short: "asLjz",
    flags: &[
        "recursive",
        "quiet",
        "no-clobber",
        "preserve-posix",
        "log-http",
        "continue-on-error",
        "delete-unmatched-destination-objects",
        "dry-run",
        "no-user-output-enabled",
    ],
    letters: Some("rRnPADUJZeIhvq"),
    after_command: None,
};

const GSUTIL_VALUED: Valued = Valued {
    long: &[],
    short: "ohui",
    flags: &[],
    // `-i` and `-u` are flags of `rsync` and `cp`. The letters that take a
    // value are `-a`, `-j`, `-L`, `-s`, `-x` and `-z`. Any other letter the
    // guard does not know may take the next word.
    letters: Some("cCdDeIJnNpPrRUvmMiuq"),
    after_command: Some("ajLsxz"),
};

/// Returns the values an option of `aws` takes, when its value is optional.
///
/// It takes one of them when it takes a value at all.
fn optional_choices(long: &str) -> Option<&'static [&'static str]> {
    match long {
        "sse" => Some(&["AES256", "aws:kms", "aws:kms:dsse"]),
        "sse-c" | "sse-c-copy-source" => Some(&["AES256"]),
        "request-payer" => Some(&["requester"]),
        _ => None,
    }
}

/// The operands of a copy tool, and whether an option may have taken one.
pub(super) struct ToolOperands {
    /// The operands, its options and their values left out.
    pub(super) operands: Vec<Arg>,
    /// Whether an option the guard does not know may have taken the next word.
    ///
    /// Such an option stood where it may have taken that word as its value.
    pub(super) unsure: bool,
}

/// Returns the operands of a copy tool, its options and their values left out.
pub(super) fn tool_operands(args: &[Arg], valued: &Valued) -> ToolOperands {
    let mut operands = Vec::new();
    let mut unsure = false;
    let mut iter = args.iter().peekable();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else {
            operands.push(arg.clone());
            continue;
        };
        if text == "--" {
            operands.extend(iter.cloned());
            break;
        }
        if let Some(long) = text.strip_prefix("--") {
            unsure |= skip_long_value(long, valued, &mut iter);
            continue;
        }
        if let Some(bundle) = text.strip_prefix('-').filter(|bundle| !bundle.is_empty()) {
            let after_command = !operands.is_empty();
            unsure |= skip_bundle_value(bundle, valued, after_command, &mut iter);
            continue;
        }
        operands.push(arg.clone());
    }
    ToolOperands { operands, unsure }
}

/// The words after a transfer tool's argument, still to read.
type ToolWords<'a> = std::iter::Peekable<std::slice::Iter<'a, Arg>>;

/// Takes the value of the long option `long` from `iter`.
///
/// `long` has its `--` taken off, and this is for [`tool_operands`]. It gives
/// whether the next word may be its value or an operand, which the line
/// cannot tell.
fn skip_long_value(long: &str, valued: &Valued, iter: &mut ToolWords<'_>) -> bool {
    if long.contains('=') {
        return false;
    }
    if valued.long.contains(&long) && optional_choices(long).is_some() {
        // The value is optional, from a fixed set: the next word is
        // an operand unless it is one of them.
        let choices = optional_choices(long).unwrap_or_default();
        if iter
            .peek()
            .and_then(|next| next.known())
            .is_some_and(|next| choices.contains(&next))
        {
            iter.next();
        }
    } else if long == "grants" && valued.long.contains(&long) {
        // One or more values: each word after the first may be one.
        iter.next();
        return true;
    } else if valued.long.contains(&long) {
        iter.next();
    } else if !valued.flags.contains(&long) && next_is_no_option(iter) {
        return true;
    }
    false
}

/// Takes the value of the last letter of the bundle `bundle` from `iter`.
///
/// `bundle` has its `-` taken off, and this is for [`tool_operands`].
/// `after_command` says an operand came before it. It gives whether the next
/// word may be the value of a letter the guard does not know.
fn skip_bundle_value(
    bundle: &str,
    valued: &Valued,
    after_command: bool,
    iter: &mut ToolWords<'_>,
) -> bool {
    let short = match valued.after_command {
        Some(after) if after_command => after,
        _ => valued.short,
    };
    let takes = bundle
        .char_indices()
        .find(|(_, letter)| short.contains(*letter));
    if let Some((at, letter)) = takes {
        if at + letter.len_utf8() == bundle.len() {
            iter.next();
        }
    }
    // A letter the guard does not know of a program whose short
    // options it knows all of may take the next word.
    let Some(known) = valued.letters else {
        return false;
    };
    let before = takes.map_or(bundle.len(), |(at, _)| at);
    bundle[..before]
        .chars()
        .any(|letter| !known.contains(letter) && !short.contains(letter))
        && next_is_no_option(iter)
}

/// Returns whether the next word is none, or does not start with `-`.
fn next_is_no_option(iter: &mut ToolWords<'_>) -> bool {
    iter.peek()
        .and_then(|next| next.known())
        .is_none_or(|next| !next.starts_with('-'))
}

/// Returns what the transfer tool `key` copies down to this machine.
///
/// It is none when the command is no such copy.
pub(super) fn fetched(key: &str, args: &[Arg]) -> Option<Fetched> {
    let FetchArgs {
        mut operands,
        unsure,
        url,
        recursive,
    } = fetch_args(key, args)?;
    // A word that names a place of this machine as a remote one is the place.
    for operand in &mut operands {
        if let Some(local) = crate::programs::cloud_copies::local_form(key, operand) {
            *operand = local;
        }
    }
    if operands.len() < 2 {
        return None;
    }
    let elsewhere = |arg: &Arg| {
        if url {
            arg.known().is_some_and(|text| {
                text.starts_with("s3://")
                    || text.starts_with("gs://")
                    || (key == "azcopy" && text.contains("://"))
            })
        } else {
            remote(arg)
        }
    };
    let destinations: Vec<Arg> = if unsure {
        // Any operand on this machine may be where it lands.
        operands
            .iter()
            .filter(|arg| !elsewhere(arg))
            .cloned()
            .collect()
    } else {
        let last = operands.pop()?;
        if elsewhere(&last) {
            return None;
        }
        vec![last]
    };
    if destinations.is_empty() {
        return None;
    }
    let sources = operands
        .iter()
        .map(
            |source| match source.known().filter(|_| elsewhere(source)) {
                Some(text) => Arg::Known(remote_path(text, url).to_string()),
                None => source.clone(),
            },
        )
        .collect();
    Some(Fetched {
        sources,
        destinations,
        recursive,
    })
}

/// Returns the path on the other machine that the remote operand `text` names.
///
/// For a `url` it is the key from its bucket's root (`s3://bucket/key`).
/// Otherwise it is what follows the host (`host:path`).
fn remote_path(text: &str, url: bool) -> &str {
    if url {
        text.split_once("://")
            .and_then(|(_, rest)| rest.split_once('/'))
            .map_or("", |(_, key)| key)
    } else {
        text.split_once(':').map_or(text, |(_, path)| path)
    }
}

pub(crate) fn remote(arg: &Arg) -> bool {
    arg.known().is_some_and(|text| {
        text.find(':')
            .is_some_and(|colon| colon > 1 && !text[..colon].contains('/'))
    })
}

/// What a separator at the end of a source names.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TrailingSlash {
    /// The folder itself, as `cp` reads it.
    Folder,
    /// What the folder holds, as `rsync` reads it.
    Contents,
}

/// Returns the name each source lands as inside a folder it is copied into.
///
/// The name is its last part.
///
/// Some sources land as a name that could be anything (`*`): one that is not
/// known, what a pipeline passes on, or what `find` found (`-exec cp {} dest
/// \;`). A dynamic source that ends in a name written out (`$D/passwd`) lands
/// as that name. Others have no name of their own the line shows, and each is
/// [`CONTENTS`]: `.` or `..` (the contents of a folder), `~` and the root.
pub(super) fn leaves(unit: &Unit, sources: &[&Arg]) -> Vec<String> {
    leaves_read(unit, sources, TrailingSlash::Folder)
}

/// Returns [`leaves`] of the sources `rsync` is given.
///
/// A dynamic source that ends in a separator (`"$D/x/"`) stands for what the
/// folder holds, so it has no name of its own.
pub(super) fn rsync_leaves(unit: &Unit, sources: &[&Arg]) -> Vec<String> {
    leaves_read(unit, sources, TrailingSlash::Contents)
}

/// Returns [`leaves`], with a separator at a source's end read as `slash`.
fn leaves_read(unit: &Unit, sources: &[&Arg], slash: TrailingSlash) -> Vec<String> {
    let shell = unit.shell;
    let found = unit.wrappers.iter().any(|wrapper| wrapper == "find");
    let separators: &[char] = if shell == Shell::Posix {
        &['/']
    } else {
        &['/', '\\']
    };
    sources
        .iter()
        .flat_map(|source| {
            let text = match source.known() {
                Some(text) if !found => text,
                _ => {
                    let name = written_name(source.text(), separators, slash).filter(|_| !found);
                    return vec![Some(name.unwrap_or("*").to_string())];
                }
            };
            // cmd's `copy a+b dest` joins files into one named like the first.
            let texts: Vec<&str> = if shell == Shell::Cmd {
                text.split('+').collect()
            } else {
                vec![text]
            };
            texts
                .into_iter()
                .map(
                    |text| match text.trim_end_matches(separators).rsplit(separators).next() {
                        None | Some("" | "." | ".." | "~") => Some(CONTENTS.to_string()),
                        Some(name) => Some(name.to_string()),
                    },
                )
                .collect()
        })
        .flatten()
        .collect()
}

/// Returns the name a dynamic path ends in, when the line writes it out.
///
/// It is the part after the last separator, with no expansion and no pattern in
/// it. Quotes around it are dropped. So is a separator at the end, unless
/// `slash` says it names the folder's contents.
fn written_name<'a>(text: &'a str, separators: &[char], slash: TrailingSlash) -> Option<&'a str> {
    let quotes = ['"', '\''];
    let text = text.trim_end_matches(|c| {
        quotes.contains(&c) || (slash == TrailingSlash::Folder && separators.contains(&c))
    });
    let (_, name) = text.rsplit_once(separators)?;
    let name = name.trim_matches(quotes);
    let plain = |c: char| c.is_alphanumeric() || matches!(c, '.' | '_' | '-');
    (!matches!(name, "" | "." | "..") && name.chars().all(plain)).then_some(name)
}

/// Returns what rsync is given to copy and where.
///
/// It copies its operands, not the values of its options that take one.
pub(crate) fn rsync_operands(args: &[Arg]) -> Vec<&Arg> {
    operands(
        args,
        &[
            "-e",
            "--rsh",
            "--exclude",
            "--include",
            "--filter",
            "-f",
            "--files-from",
            "--exclude-from",
            "--include-from",
            "--log-file",
            "--password-file",
            "--port",
            "--backup-dir",
            "--suffix",
            "-T",
            "--temp-dir",
            "--chmod",
            "--chown",
            "--compare-dest",
            "--copy-dest",
            "--link-dest",
            "--partial-dir",
            "--timeout",
            "--bwlimit",
        ],
    )
}

/// Returns the operands the transfer tool `key` is given, and what its line says.
///
/// It is none when the command is no copy of files.
fn fetch_args(key: &str, args: &[Arg]) -> Option<FetchArgs> {
    match key {
        "scp" => {
            let ToolOperands { operands, unsure } = tool_operands(args, &SCP_VALUED);
            Some(FetchArgs {
                operands,
                unsure,
                url: false,
                recursive: has_flag(args, Some('r'), None),
            })
        }
        "sftp" => {
            let ToolOperands { operands, unsure } = tool_operands(args, &SFTP_VALUED);
            // `sftp host:file [local]`: with no local name the file lands in
            // the working folder under its own.
            if operands.len() < 2 {
                return None;
            }
            Some(FetchArgs {
                operands,
                unsure,
                url: false,
                recursive: has_flag(args, Some('r'), None),
            })
        }
        "rclone" => rclone_args(args),
        "azcopy" => azcopy_args(args),
        "aws" | "gsutil" | "gcloud" => cloud_copy_args(key, args),
        _ => None,
    }
}

/// Reads `rclone`'s copy and sync verbs for [`fetch_args`].
fn rclone_args(args: &[Arg]) -> Option<FetchArgs> {
    let ToolOperands {
        operands: all,
        unsure,
    } = tool_operands(args, &RCLONE_VALUED);
    let verb = all.first()?.known()?;
    if !matches!(
        verb,
        "copy" | "copyto" | "sync" | "move" | "moveto" | "copyurl"
    ) {
        return None;
    }
    let recursive = !verb.ends_with("to");
    Some(FetchArgs {
        operands: all[1..].to_vec(),
        unsure,
        url: false,
        recursive,
    })
}

/// Reads `azcopy`'s `copy` (`cp`) and `sync` for [`fetch_args`].
fn azcopy_args(args: &[Arg]) -> Option<FetchArgs> {
    let ToolOperands {
        operands: all,
        unsure,
    } = tool_operands(args, &AZCOPY_VALUED);
    let verb = all.first()?.known()?;
    if !matches!(verb, "copy" | "cp" | "sync") {
        return None;
    }
    let recursive = verb == "sync" || has_flag(args, None, Some("recursive"));
    Some(FetchArgs {
        operands: all[1..].to_vec(),
        unsure,
        url: true,
        recursive,
    })
}

/// Runs [`fetch_args`] for the clouds' tools.
///
/// They are `aws s3`, `gcloud storage` and `gsutil`, with their `cp`, `mv`,
/// `sync` and `rsync`.
fn cloud_copy_args(key: &str, args: &[Arg]) -> Option<FetchArgs> {
    let valued = match key {
        "aws" => &AWS_VALUED,
        "gcloud" => &GCLOUD_VALUED,
        _ => &GSUTIL_VALUED,
    };
    let ToolOperands {
        operands: all,
        unsure,
    } = tool_operands(args, valued);
    // gcloud's release track stands before its group.
    let track = crate::programs::cloud_copies::gcloud_track(key, all.first().and_then(Arg::known));
    let rest = match (key, all.get(track)?.known()?) {
        ("aws", "s3") | ("gcloud", "storage") => &all[track + 1..],
        ("gsutil", _) => &all[..],
        _ => return None,
    };
    let verb = rest.first()?.known()?;
    if !matches!(verb, "cp" | "mv" | "sync" | "rsync") {
        return None;
    }
    let recursive = matches!(verb, "sync" | "rsync")
        || has_flag(args, Some('r'), Some("recursive"))
        || has_flag(args, Some('R'), None);
    Some(FetchArgs {
        operands: rest[1..].to_vec(),
        unsure,
        url: true,
        recursive,
    })
}

/// The operands of a transfer tool's copy.
struct FetchArgs {
    operands: Vec<Arg>,
    /// Whether the tool may take any operand as the destination.
    unsure: bool,
    /// Whether a remote operand is a URL (`s3://…`) and not `host:path`.
    url: bool,
    recursive: bool,
}
