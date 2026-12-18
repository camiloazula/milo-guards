//! The files a program names as the ones it writes.
//!
//! Such a program is a download, a copy, a `tee`, a `dd`, or a cmdlet that
//! writes content or makes an item.
//!
//! The split stage reads them to match a script the line runs to a file it
//! wrote ([`written_by`]). The rules judge where each lands, in
//! `detect/writes.rs`.

use std::collections::HashSet;

use crate::arg::{may_split, operands, unknown_start, Arg};
use crate::powershell::Params;
use crate::programs::downloaders::{certutil_writes, downloads_to, saved_to};
use crate::programs::item_cmdlets::{named_lists, positionals};
use crate::unit::Unit;
use crate::Shell;

/// Returns a destination given by `-t`, which is a folder.
///
/// It is spelled with a trailing separator, so that what lands in it is read as
/// landing in a folder.
pub(crate) fn folder(arg: &Arg) -> Arg {
    match arg {
        Arg::Known(text) if !text.ends_with('/') => Arg::Known(format!("{text}/")),
        other => other.clone(),
    }
}

/// The options of `cp`, `install`, `mv` and `ln` that take a value.
///
/// That value is not an operand.
pub(crate) const COPY_VALUED: [&str; 8] = [
    "-S", "--suffix", "-m", "--mode", "-o", "--owner", "-g", "--group",
];

/// Returns the sources and the destination of `mv`/`cp`-style operands.
///
/// When given, `-t DIR` (`-tDIR`, `--target-directory[=]DIR`) names the
/// destination. The value of an option that may split into words when it runs
/// (`-S $X`, see [`may_split`]) is an operand too, since a word after the first
/// is one.
pub(crate) fn sources_and_destination<'a>(
    args: &'a [Arg],
    takes_value: &[&str],
    shell: Shell,
) -> (Vec<&'a Arg>, Option<Arg>) {
    let mut operands = Vec::new();
    let mut target = None;
    let mut options = true;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known().filter(|_| options) else {
            match unread_target(arg, shell).filter(|_| options) {
                Some(dir) => target = Some(dir),
                None => operands.push(arg),
            }
            continue;
        };
        let mut value = |value: Option<&'a Arg>| {
            operands.extend(value.filter(|value| may_split(value, shell)));
            value
        };
        if text == "--" {
            options = false;
        } else if text == "-t" || text == "--target-directory" {
            target = value(iter.next()).map(folder);
        } else if let Some(dir) = text.strip_prefix("--target-directory=") {
            target = Some(folder(&Arg::Known(dir.to_string())));
        } else if takes_value.contains(&text) {
            value(iter.next());
        } else if text.starts_with("--") {
        } else if let Some(bundle) = text.strip_prefix('-').filter(|bundle| !bundle.is_empty()) {
            // `-t` in a bundle (`cp -rt DIR`) takes the rest of the bundle,
            // or the next argument when it ends the bundle.
            if let Some(at) = bundle.find('t') {
                let rest = &bundle[at + 1..];
                target = if rest.is_empty() {
                    value(iter.next()).map(folder)
                } else {
                    Some(folder(&Arg::Known(rest.to_string())))
                };
            }
        } else {
            operands.push(arg);
        }
    }
    if target.is_some() {
        return (operands, target);
    }
    match operands.split_last() {
        Some((destination, sources)) if !sources.is_empty() => {
            (sources.to_vec(), Some((*destination).clone()))
        }
        _ => (Vec::new(), None),
    }
}

/// Returns the destination folder a dynamic argument names, when it starts with `-t`.
///
/// The `-t` must be given its value in the argument's readable start. Examples
/// are `--target-directory=$T`, `--target-directory="$T"`, `-t"$T"` and
/// `-rt$T`. It is a dynamic folder, with the value as written.
fn unread_target(arg: &Arg, shell: Shell) -> Option<Arg> {
    let start = unknown_start(arg, shell)?;
    let written = arg.text();
    let value = if start.starts_with("--target-directory=") {
        written.split_once('=')?.1
    } else {
        let bundle = start
            .strip_prefix('-')
            .filter(|bundle| !bundle.starts_with('-'))?;
        let letters = bundle.find('t')?;
        if !bundle[..letters].chars().all(|c| c.is_ascii_alphabetic()) {
            return None;
        }
        written.split_once('t')?.1
    };
    Some(Arg::Unknown(value.to_string()))
}

/// Returns the files a unit writes, for matching a script the line then runs.
///
/// Only the files it names count. Whether it also writes files it does not name
/// (a copy past [`MAX_LANDING_BYTES`], an item passed on) is read separately.
/// For every unit in the line, `Checker::note_writes` in `detect/judge.rs`
/// reads it from [`written_with`]. That makes a later run of any file risky,
/// wherever the line may be.
pub(crate) fn written_by(unit: &Unit) -> Vec<Arg> {
    written_with(unit, None).files
}

/// The files a unit writes, and whether it may write others it does not name.
pub(crate) struct WrittenFiles {
    /// The files the unit names.
    pub(crate) files: Vec<Arg>,
    /// Whether it may also write a file it does not name.
    ///
    /// Examples are an item passed on that the guard cannot name, or a copy
    /// into a folder whose paths are too long to read.
    pub(crate) unnamed: bool,
}

impl WrittenFiles {
    /// Returns the files `files`, with no file written that they do not name.
    fn named(files: Vec<Arg>) -> Self {
        Self {
            files,
            unnamed: false,
        }
    }
}

/// Returns what [`written_by`] reads, with what the stage before passes on.
///
/// `handed` gives what the stage before hands to `unit`. A `Copy-Item` or
/// `Move-Item` given no path copies those items. Without `handed`, the items
/// are dynamic.
pub(crate) fn written_with(unit: &Unit, handed: Option<&dyn Fn() -> Vec<Arg>>) -> WrittenFiles {
    let Some(key) = unit.key() else {
        return WrittenFiles::named(Vec::new());
    };
    if matches!(key.as_str(), "copy-item" | "move-item") {
        return copy_written(unit, handed);
    }
    let args = unit.args.as_slice();
    let written = match key.as_str() {
        // In PowerShell a bare `curl` or `wget` is `Invoke-WebRequest`; the
        // key is `curl` only for the program itself (`curl.exe`).
        "curl" | "wget" => downloads_to(&key, args),
        "aria2c" | "http" | "https" | "xh" | "bitsadmin" | "start-bitstransfer" => {
            saved_to(&key, args)
        }
        "certutil" => certutil_writes(args),
        "invoke-webrequest" | "invoke-restmethod" => Params::read(args)
            .values(&["outfile"])
            .into_iter()
            .cloned()
            .collect(),
        "cp" | "install" | "mv" | "ln" if unit.shell != Shell::PowerShell => {
            let (sources, destination) = sources_and_destination(args, &COPY_VALUED, unit.shell);
            return destination.map_or_else(
                || WrittenFiles::named(Vec::new()),
                |destination| into_folder(&destination, &sources),
            );
        }
        "tee" if unit.shell != Shell::PowerShell => {
            operands(args, &[]).into_iter().cloned().collect()
        }
        "set-content" | "add-content" | "out-file" | "tee-object" => content_files(args),
        "new-item" => new_item_files(args),
        "dd" => dd_outputs(args, unit.shell),
        _ => Vec::new(),
    };
    WrittenFiles::named(written)
}

/// Returns the files a `Copy-Item` or `Move-Item` writes, as [`written_with`]
/// reads them.
fn copy_written(unit: &Unit, handed: Option<&dyn Fn() -> Vec<Arg>>) -> WrittenFiles {
    let params = Params::read(&unit.args);
    let mut sources = named_lists(unit, &params, &["path", "literalpath"]);
    // A list is one position (`Copy-Item a.ps1,b.ps1`).
    let mut positional = positionals(unit, &params).into_iter();
    // `Copy-Item a b` is `-Path a -Destination b`: a positional is the
    // source first, then the destination, each only where no parameter
    // names it.
    if sources.is_empty() {
        sources.extend(positional.next().unwrap_or_default());
    }
    // With no path, the items the stage before passes on.
    let piped: Vec<Arg> = if sources.is_empty() && unit.stage.is_some_and(|stage| stage.index > 0) {
        handed.map_or_else(
            || vec![Arg::Unknown("<input>".to_string())],
            |handed| handed(),
        )
    } else {
        Vec::new()
    };
    sources.extend(piped.iter());
    // With no destination the item goes to the folder the line is in.
    let here = Arg::Known(".".to_string());
    let destination = params
        .values(&["destination"])
        .first()
        .copied()
        .or_else(|| positional.next().and_then(|list| list.first().copied()))
        .or_else(|| (!sources.is_empty()).then_some(&here));
    let unnamed = piped.iter().any(|item| item.known().is_none());
    let written = destination.map_or_else(
        || WrittenFiles::named(Vec::new()),
        |destination| into_folder(&or_here(destination), &sources),
    );
    WrittenFiles {
        files: written.files,
        unnamed: unnamed || written.unnamed,
    }
}

/// Returns the files `dd` writes.
///
/// These are the value of each `of=` operand, and a dynamic file for each
/// operand that may be an `of=`:
/// - an `of=` whose value is dynamic (`of=$DISK`, `of="$(…)"`);
/// - an operand that is wholly dynamic (`"$OUT"`);
/// - one that may split into words when it runs (`bs=$B`, see [`may_split`]).
///
/// An `of=` whose value is a string with an expansion in it stays one in a
/// POSIX shell. So a name below a dynamic folder is read as a name there
/// (`of=$X/.ssh/authorized_keys`). The other shells' words are read from their
/// source text.
pub(crate) fn dd_outputs(args: &[Arg], shell: Shell) -> Vec<Arg> {
    args.iter()
        .filter_map(|arg| {
            let readable = match arg {
                Arg::Known(text) => {
                    return text
                        .strip_prefix("of=")
                        .map(|file| Arg::Known(file.to_string()));
                }
                Arg::Null => return None,
                Arg::Unknown(text) | Arg::Template { text, .. } => text.as_str(),
                Arg::Input => "",
            };
            let key = readable
                .split_once('=')
                .map(|(key, _)| key)
                .filter(|key| !key.is_empty() && key.bytes().all(|b| b.is_ascii_alphabetic()));
            let written = arg.text();
            match key {
                Some("of") => Some(match arg {
                    Arg::Template { text, source, runs } if shell == Shell::Posix => {
                        Arg::Template {
                            text: text.strip_prefix("of=").unwrap_or(text).to_string(),
                            source: source.strip_prefix("of=").unwrap_or(source).into(),
                            runs: *runs,
                        }
                    }
                    _ => Arg::Unknown(written.strip_prefix("of=").unwrap_or(written).to_string()),
                }),
                Some(_) if !may_split(arg, shell) => None,
                _ => Some(Arg::Unknown(written.to_string())),
            }
        })
        .collect()
}

/// Returns the files `Set-Content`, `Add-Content`, `Out-File` and `Tee-Object` write.
///
/// The file is the one `-Path`, `-LiteralPath` or `-FilePath` names. With none
/// given, it is the first operand (`Set-Content i.ps1 x`). The parser hands a
/// list of paths (`a.ps1,b.ps1`) over as separate words. These cannot be told
/// from a file and its value (`a.txt x.ps1`), so any other operand is a file
/// too. That holds for a dynamic one as well: `Set-Content a.txt,$x y` names a
/// file that cannot be placed (see `writes_by_cmdlet` in `detect/writes.rs`).
/// Any operand is also a file when a parameter may have taken the first, and
/// the guard cannot tell whether it takes a value.
fn content_files(args: &[Arg]) -> Vec<Arg> {
    let params = Params::read(args);
    let mut files: Vec<Arg> = params
        .values(&["path", "literalpath", "filepath"])
        .into_iter()
        .cloned()
        .collect();
    let unclear = params.unclear();
    for (at, operand) in params.positional.iter().enumerate() {
        let first = at == 0 && files.is_empty();
        if first || unclear || is_name(operand) {
            files.push((*operand).clone());
        }
    }
    files
}

/// Whether `arg` is a word that can be a file's name.
///
/// It is one the guard reads, or a dynamic one. It is not the pipeline's input
/// or `$null`.
fn is_name(arg: &Arg) -> bool {
    matches!(arg, Arg::Known(_) | Arg::Unknown(_) | Arg::Template { .. })
}

/// Returns the files `New-Item` creates:
///
/// - its path, named or the first operand
/// - with `-Name`, each name inside that folder instead, or inside the working
///   folder when no path is given
///
/// Any other operand is one more path, or one more name (a list is handed over
/// as separate words). A dynamic part is kept as it is. The file cannot then be
/// placed, and any run of a script on the line is judged for it (see
/// `writes_by_cmdlet` in `detect/writes.rs`).
fn new_item_files(args: &[Arg]) -> Vec<Arg> {
    let params = Params::read(args);
    let mut folders = params.values(&["path", "literalpath"]);
    let mut names = params.values(&["name"]);
    let mut operands = params.positional.iter().copied();
    if names.is_empty() {
        if folders.is_empty() {
            folders.extend(operands.next());
        }
        folders.extend(operands.filter(|operand| is_name(operand)));
        return folders.into_iter().cloned().collect();
    }
    // With `-Name` the first operand is the folder, or the first of a list
    // of names: it is read as both when no `-Path` tells which.
    let here = Arg::Known(".".to_string());
    if folders.is_empty() {
        folders.push(&here);
        folders.extend(operands.clone().next());
    }
    names.extend(operands.filter(|operand| is_name(operand)));
    if folders.len().saturating_mul(names.len()) > MAX_NEW_ITEMS {
        return vec![Arg::Unknown("the files New-Item creates".to_string())];
    }
    let mut files = Vec::new();
    for folder in folders {
        for name in &names {
            match (folder, name) {
                (Arg::Known(folder), Arg::Known(name)) => {
                    let folder = folder.trim_end_matches(['/', '\\']);
                    files.push(Arg::Known(format!("{folder}/{name}")));
                }
                (Arg::Known(_), unknown) => files.push((*unknown).clone()),
                (unknown, _) => files.push(unknown.clone()),
            }
        }
    }
    files
}

/// The most files `New-Item` is read to create at once.
///
/// Each path is made with each name, so a line of many of both is read as one
/// file that is not known.
const MAX_NEW_ITEMS: usize = 64;

/// Returns where a `Copy-Item` or `Move-Item` to `destination` puts the item.
///
/// A `$null` destination is no destination, so the item goes to the folder the
/// line is in.
pub(crate) fn or_here(destination: &Arg) -> Arg {
    match destination {
        Arg::Null => Arg::Known(".".to_string()),
        other => other.clone(),
    }
}

/// Returns what a copy to `destination` writes.
///
/// It writes the destination itself or, as a folder, each source's name inside
/// it. Each name counts once, since a name given twice is the one file. When
/// the names, with the folder in front of each, are more than
/// [`landings_in_bound`] reads, it may write any file of the folder. Then the
/// answer says it writes files it does not name.
fn into_folder(destination: &Arg, sources: &[&Arg]) -> WrittenFiles {
    let mut written = vec![destination.clone()];
    if let Arg::Known(folder) = destination {
        let folder = folder.trim_end_matches(['/', '\\']);
        let mut seen = HashSet::new();
        let names: Vec<&str> = sources
            .iter()
            .filter_map(|source| {
                source
                    .known()
                    .and_then(|path| path.rsplit(['/', '\\']).next())
                    .filter(|name| !name.is_empty())
            })
            .filter(|name| seen.insert(*name))
            .collect();
        if !landings_in_bound(folder, &names) {
            return WrittenFiles {
                files: written,
                unnamed: true,
            };
        }
        for name in names {
            written.push(Arg::Known(format!("{folder}/{name}")));
        }
    }
    WrittenFiles::named(written)
}

/// Whether the landing paths of `names` in `folder` fit the byte bound.
///
/// Each path is the folder and a name. Together they must add up to no more
/// than [`MAX_LANDING_BYTES`].
pub(crate) fn landings_in_bound(folder: &str, names: &[&str]) -> bool {
    names
        .iter()
        .map(|name| folder.len().saturating_add(name.len()).saturating_add(1))
        .try_fold(0_usize, |total, each| {
            Some(total.saturating_add(each)).filter(|total| *total <= MAX_LANDING_BYTES)
        })
        .is_some()
}

/// The byte limit on the landing paths of one copy, move or link, together.
///
/// Each landing path is the folder the files go into and a name. Past this
/// bound, they are not read one by one. Each is placed whole, so a line of
/// thousands of names into a folder thousands of bytes long would place
/// gigabytes, and take seconds. Such a line is well inside the longest line.
/// A real copy names a few files into a short folder. Past the bound, a copy
/// is `unreadable`, `names too many paths to read`, and what it writes may
/// be any file of the folder. The copies followed for a secret the line
/// sends are held to it too (see `copied_by` in `send/copies.rs`).
pub(crate) const MAX_LANDING_BYTES: usize = 256 * 1024;
