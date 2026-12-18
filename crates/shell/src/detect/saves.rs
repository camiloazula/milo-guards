//! The files a few programs write that their line names.
//!
//! - `sort -o`, and Windows' `sort /o`;
//! - the files and folders of `git`'s `config --file`, `clone`, `archive`,
//!   `format-patch`, `bundle create` and `--output` of its diffs;
//! - the local file a copy writes from a bucket (`s3cmd get` and `sync`, `mc
//!   cp`, `s5cmd cp`) or a storage account (`az storage blob download`);
//! - the local file a copy writes from a pod (`kubectl cp`) or a release (`gh
//!   release download`).
//!
//! Each is judged as a write where it lands, as the file of a copy is.

use crate::path;
use crate::unit::{self, has_flag, operands, option_values, Arg};
use crate::Shell;

/// Returns the files and folders `key`, a program of this module, writes.
///
/// It writes them when it is given `args`. `sort` is read as GNU reads its
/// long options (see [`crate::programs::gnu_long_options`]). A dynamic file is
/// kept as it is.
pub(super) fn saved_files(key: &str, args: &[Arg], shell: Shell) -> Vec<Arg> {
    match key {
        // GNU `sort`, with the long option as any start of its name.
        "sort" if shell == Shell::Posix => option_values(args, "o", &["output"], "ktST"),
        "sort" => windows_sort(args),
        "git" => git(args, shell),
        "s3cmd" => fetched_last(args, &["get", "sync"]),
        "mc" | "s5cmd" => fetched_last(args, &["cp", "mv", "mirror", "sync"]),
        "az" => azure(args),
        "kubectl" | "oc" => kubectl_cp(args),
        "gh" => github(args),
        _ => Vec::new(),
    }
}

/// Returns the file Windows' `sort.exe` writes: the word after `/O` (`/OUTPUT`), in any case.
fn windows_sort(args: &[Arg]) -> Vec<Arg> {
    let mut files = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg.known().is_some_and(|text| {
            text.eq_ignore_ascii_case("/o") || text.eq_ignore_ascii_case("/output")
        }) {
            files.extend(iter.next().cloned());
        }
    }
    files
}

/// Returns the local file a copy `verbs` names writes.
///
/// It is the operands after the command word, when two follow it. The last
/// is the one that lands (see [`landing`]).
fn fetched_last(args: &[Arg], verbs: &[&str]) -> Vec<Arg> {
    let words = words(args);
    let Some(at) = words
        .iter()
        .position(|word| word.arg.known().is_some_and(|word| verbs.contains(&word)))
    else {
        return Vec::new();
    };
    landing(&words[at + 1..], is_remote)
}

/// Returns where the last operand of `operands` lands, the one a copy writes.
///
/// Nothing lands when it is `remote`, which is an upload. It is the last
/// word, and the last that no option of unknown arity may have taken as its
/// value. An option after the destination may take the last word that way.
/// An option only shifts what follows it, and never makes a source the
/// destination. When the last word no option could have taken is remote and
/// the last word is not, the last word is still a place written. A flag
/// between the operands may be a boolean one, and the word after it the
/// destination.
fn landing(operands: &[SavedOperand], remote: fn(&Arg) -> bool) -> Vec<Arg> {
    let Some(last) = operands.last() else {
        return Vec::new();
    };
    if operands.len() < 2 {
        return Vec::new();
    }
    let Some(kept) = operands.iter().rev().find(|word| !word.shifted) else {
        return Vec::new();
    };
    let mut places = Vec::new();
    // The last word, when an option of unknown arity may have taken it, may
    // also be a boolean flag's neighbour: the destination after all.
    if !remote(&kept.arg) {
        places.push(kept.arg.clone());
    }
    if !remote(&last.arg) && last.arg != kept.arg {
        places.push(last.arg.clone());
    }
    places
}

/// A word of a command that is no option.
struct SavedOperand {
    /// The word itself.
    arg: Arg,
    /// Whether an option of unknown arity comes right before it.
    ///
    /// That option may have taken the word as its value.
    shifted: bool,
}

/// Returns the words of `args` that are no options.
///
/// Any option that is not a flag by itself may take the word after it.
fn words(args: &[Arg]) -> Vec<SavedOperand> {
    let mut words = Vec::new();
    let mut shifted = false;
    let mut ended = false;
    for arg in args {
        match arg.known() {
            Some("--") if !ended => {
                ended = true;
                shifted = false;
            }
            Some(text) if !ended && text.len() > 1 && text.starts_with('-') => {
                // An option that has its value joined (`--x=y`, `-xy`) takes
                // none of the words; `-r` and `--recursive` alone may.
                shifted = !text.contains('=');
            }
            _ => {
                words.push(SavedOperand {
                    arg: arg.clone(),
                    shifted,
                });
                shifted = false;
            }
        }
    }
    words
}

/// Returns whether a word names a place on another machine.
///
/// Such a word is an address with a scheme (`s3://b/k`).
fn is_remote(arg: &Arg) -> bool {
    arg.known().is_some_and(|text| text.contains("://"))
}

/// Returns the file or folder a download writes, for these commands:
///
/// - `az storage blob download --file F`
/// - `az storage file download --dest D`
/// - `az storage blob download-batch -d D`
/// - `az storage blob directory download -d D`
fn azure(args: &[Arg]) -> Vec<Arg> {
    let words = words(args);
    let words: Vec<&str> = words.iter().filter_map(|word| word.arg.known()).collect();
    // `download` is the subcommand, after the service and its kind (`storage
    // blob`, `storage fs file`), not any word: it may be the value of an
    // option (`-n download`).
    let download = words
        .iter()
        .position(|word| *word == "storage")
        .is_some_and(|at| {
            let mut verb = at
                + if words.get(at + 1) == Some(&"fs") {
                    3
                } else {
                    2
                };
            // A folder of blobs has the kind `directory` before its verb
            // (`storage blob directory download`).
            if words.get(verb) == Some(&"directory") {
                verb += 1;
            }
            matches!(words.get(verb), Some(&("download" | "download-batch")))
        });
    if !download {
        return Vec::new();
    }
    option_values(
        args,
        "fd",
        &["file", "dest", "destination", "destination-path"],
        AZ_VALUED,
    )
}

/// Judges `kubectl cp POD:PATH LOCAL`, a copy out of a pod.
///
/// It gives the local file or folder the copy writes. A pod's path starts
/// with its name and a `:`.
fn kubectl_cp(args: &[Arg]) -> Vec<Arg> {
    let words = words(args);
    let Some(at) = words.iter().position(|word| word.arg.known() == Some("cp")) else {
        return Vec::new();
    };
    // `kubectl` itself takes options before the verb, and `cp` may be the value
    // of one. So `cp` is the verb only as the first word, or after a word an
    // option may have taken.
    if words[..at].iter().any(|word| !word.shifted) {
        return Vec::new();
    }
    let operands = &words[at + 1..];
    if !operands.iter().any(|word| is_pod_path(&word.arg)) {
        return Vec::new();
    }
    landing(operands, is_pod_path)
}

/// Returns whether a word is a pod's path, `[NAMESPACE/]POD:PATH`.
///
/// A word is one when a `:` comes before any `/` that is not the namespace's.
fn is_pod_path(arg: &Arg) -> bool {
    let Some(text) = arg.known() else {
        return false;
    };
    let name = text.split_once(':').map(|(name, _)| name);
    name.is_some_and(|name| !name.is_empty() && name.matches('/').count() <= 1)
}

/// The short options of `az storage blob download` that take a value.
///
/// None of them names the files it writes:
///
/// - the container (`-c`)
/// - the blob (`-n`)
/// - the source (`-s`)
/// - the group (`-g`)
/// - the output format (`-o`)
/// - a pattern (`-p`)
const AZ_VALUED: &str = "cnsgop";

/// The short options of `gh release download` and `gh run download` with values.
///
/// They are `-R`, `-p`, `-A` and `-n`, and none names the files they write.
const GH_VALUED: &str = "RpAn";

/// The short options of `git format-patch` that take a value.
///
/// None of them names its folder. They are the diff's `-S`, `-G`, `-O`, `-U`
/// and `-L`, and `-v`, the number of the reroll.
const FORMAT_PATCH_VALUED: &str = "SGOULv";

/// Returns what `gh release download` and `gh run download` save.
///
/// They are `-D DIR` and `-O FILE` (`--dir`, `--output`), and the `-D DIR` of `gh run download`.
fn github(args: &[Arg]) -> Vec<Arg> {
    let words = words(args);
    let download = matches!(
        (
            words.first().and_then(|word| word.arg.known()),
            words.get(1).and_then(|word| word.arg.known()),
        ),
        (Some("release" | "run"), Some("download"))
    );
    if !download {
        return Vec::new();
    }
    option_values(args, "DO", &["dir", "output"], GH_VALUED)
        .into_iter()
        .filter(|file| file.known() != Some("-"))
        .collect()
}

/// Returns the files and folders the subcommand of git writes (see [`saved_files`]).
fn git(args: &[Arg], shell: Shell) -> Vec<Arg> {
    let global = crate::launch::git_global(args);
    let Some(sub) = args.get(global.at).and_then(Arg::known) else {
        return Vec::new();
    };
    let rest: Vec<Arg> = args.get(global.at + 1..).unwrap_or_default().to_vec();
    let found = match sub {
        "config" => config_file(&rest),
        "clone" => clone_folders(&rest),
        "archive" => {
            let rest = whole(&rest, &["output"]);
            option_values(&rest, "o", &["output"], "")
        }
        "format-patch" => {
            let rest = whole(&rest, &["output-directory"]);
            option_values(&rest, "o", &["output-directory"], FORMAT_PATCH_VALUED)
        }
        // Every command that takes the options of a diff: `--output=FILE`.
        "diff" | "log" | "show" | "diff-tree" | "diff-index" | "diff-files" | "range-diff"
        | "whatchanged" | "stash" | "reflog" => {
            let rest = whole(&rest, &["output"]);
            option_values(&rest, "", &["output"], "")
        }
        "bundle" => bundle_file(&rest),
        _ => Vec::new(),
    };
    // The paths are from the folder `-C` moves git to.
    found
        .into_iter()
        .map(|file| path::within(global.repository, &file, shell))
        .collect()
}

/// Returns the arguments with each long option prefix read by its whole name.
///
/// An option written as the start of one of `names`, and no other of them, is
/// read so. Git takes it the same way.
fn whole(args: &[Arg], names: &[&str]) -> Vec<Arg> {
    let mut ended = false;
    args.iter()
        .map(|arg| {
            let Some(text) = arg.known() else {
                // `--out=$X`: the name is read whole, the value as written.
                let value = names.iter().find_map(|full| {
                    unit::unknown_joined(arg, |name| {
                        name.strip_prefix("--")
                            .is_some_and(|name| !name.is_empty() && full.starts_with(name))
                    })
                    .map(|value| (full, value))
                });
                return match value {
                    Some((full, value)) => Arg::Unknown(format!("--{full}={}", value.text())),
                    None => arg.clone(),
                };
            };
            if text == "--" {
                ended = true;
            }
            let Some(long) = text.strip_prefix("--").filter(|_| !ended) else {
                return arg.clone();
            };
            let (name, value) = long
                .split_once('=')
                .map_or((long, None), |(name, value)| (name, Some(value)));
            let full = names
                .iter()
                .find(|full| !name.is_empty() && full.starts_with(name));
            match (full, value) {
                (Some(full), Some(value)) => Arg::Known(format!("--{full}={value}")),
                (Some(full), None) => Arg::Known(format!("--{full}")),
                (None, _) => arg.clone(),
            }
        })
        .collect()
}

/// Returns the file `git config --file FILE KEY VALUE` (also `-f`) writes.
///
/// It writes none when it only reads.
///
/// It only reads with a read option (`--get`, `--list`), the verb `get` or
/// `list`, or no value to give a key. The repository's own config
/// (`.git/config`) is `--local`'s.
fn config_file(rest: &[Arg]) -> Vec<Arg> {
    let rest = whole(rest, &["file", "get", "get-all", "get-regexp", "list"]);
    // The repository's own config is `--local`'s, which the rules of the
    // keys judge.
    let mut files = option_values(&rest, "f", &["file"], "");
    files.retain(|file| {
        let text = file.known().map(|text| text.trim_start_matches("./"));
        text != Some(".git/config")
    });
    if files.is_empty() {
        return files;
    }
    let reads = rest.iter().filter_map(Arg::known).any(|text| {
        matches!(
            text,
            "--get" | "--get-all" | "--get-regexp" | "--get-urlmatch" | "--list" | "-l"
        ) || text.starts_with("--get-color")
    }) || has_flag(&rest, Some('l'), Some("list"));
    let positionals = operands(&rest, &["-f", "--file", "--blob", "--default", "--type"]);
    let verb = positionals.first().and_then(|word| word.known());
    let reads = reads || matches!(verb, Some("get" | "list"));
    let writes_option = rest.iter().filter_map(Arg::known).any(|text| {
        matches!(
            text,
            "--add"
                | "--replace-all"
                | "--unset"
                | "--unset-all"
                | "--edit"
                | "-e"
                | "--remove-section"
                | "--rename-section"
        )
    }) || matches!(verb, Some("set" | "unset" | "edit"));
    if writes_option || (!reads && positionals.len() >= 2) {
        files
    } else {
        Vec::new()
    }
}

/// Returns the folders `git clone URL DIR` writes.
///
/// They are the folder, and the one `--separate-git-dir` names.
///
/// Every operand but the first, which is the repository, may be the folder,
/// whatever an option the guard does not know may have taken.
fn clone_folders(rest: &[Arg]) -> Vec<Arg> {
    let rest = whole(rest, &["separate-git-dir"]);
    let mut folders = option_values(&rest, "", &["separate-git-dir"], "");
    let value_options = [
        "-o",
        "-b",
        "-c",
        "-j",
        "-u",
        "--origin",
        "--branch",
        "--config",
        "--jobs",
        "--reference",
        "--reference-if-able",
        "--depth",
        "--template",
        "--separate-git-dir",
        "--filter",
        "--server-option",
        "--shallow-since",
        "--shallow-exclude",
        "--bundle-uri",
        "--upload-pack",
        "--revision",
        "--ref-format",
    ];
    folders.extend(operands(&rest, &value_options).into_iter().skip(1).cloned());
    folders
}

/// Returns the file `git bundle create FILE REV…` writes.
fn bundle_file(rest: &[Arg]) -> Vec<Arg> {
    let words = operands(rest, &[]);
    match words.as_slice() {
        [create, file, ..] if create.known() == Some("create") => vec![(*file).clone()],
        _ => Vec::new(),
    }
}
