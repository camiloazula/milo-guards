//! The rules about what a line writes: a write, a copy, `dd`, `New-Item`, and
//! where a copy's sources land.

use std::collections::HashSet;

use super::{files, Checker};
use crate::path::{Access, Place, Replaces};
use crate::powershell::Params;
use crate::programs::downloaders::{certutil_writes, downloads_to};
use crate::unit::{may_split, operands, unknown_start, Arg, Scope, Unit};
use crate::{Rule, Shell};
use milo_guards_core::reasons::WRITES_OVER_DISK;
use milo_guards_core::spelling::glob;

/// A destination given by `-t`, which is a folder: spelled with a trailing
/// separator, so that what lands in it is read as landing in a folder.
pub(super) fn folder(arg: &Arg) -> Arg {
    match arg {
        Arg::Known(text) if !text.ends_with('/') => Arg::Known(format!("{text}/")),
        other => other.clone(),
    }
}

/// The options of `cp`, `install`, `mv` and `ln` that take a value, which is
/// not an operand.
/// The name a copied source lands as when the line shows none of its own:
/// a folder's contents (`.`, `..`), the home folder and the root. It may
/// be any name.
pub(super) const CONTENTS: &str = ".";

pub(super) const COPY_VALUED: [&str; 8] = [
    "-S", "--suffix", "-m", "--mode", "-o", "--owner", "-g", "--group",
];

/// `mv`/`cp`-style operands: the sources and the destination, with `-t
/// DIR` (`-tDIR`, `--target-directory[=]DIR`) naming the destination when
/// given. The value of an option that may split into words when it runs
/// (`-S $X`, see [`may_split`]) is an operand too, since a word after the
/// first is one.
pub(super) fn sources_and_destination<'a>(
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

/// The destination folder an argument only known when it runs names, when
/// its readable start is `-t` given its value (`--target-directory=$T`,
/// `--target-directory="$T"`, `-t"$T"`, `-rt$T`): a folder only known when
/// it runs, the value as written.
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

/// The files a unit writes, for matching a script the line then runs.
///
/// Only the files it names count. Whether it also writes files it does not
/// name (a copy past [`MAX_LANDING_BYTES`], an item handed on) is read for
/// every unit of the line by [`Checker::note_writes`], from [`written_with`].
/// That makes a later run of any file risky, wherever the line may be.
pub(crate) fn written_by(unit: &Unit) -> Vec<Arg> {
    written_with(unit, None).0
}

/// [`written_by`], with `handed`, which gives what the stage before hands
/// `unit` on: a `Copy-Item` or `Move-Item` given no path copies those items
/// (without it, items only known when it runs). Also whether it writes a
/// file it does not name: an item handed on that the guard cannot name.
pub(super) fn written_with(unit: &Unit, handed: Option<&dyn Fn() -> Vec<Arg>>) -> (Vec<Arg>, bool) {
    let Some(key) = unit.key() else {
        return (Vec::new(), false);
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
            crate::programs::downloaders::saved_to(&key, args)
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
                || (Vec::new(), false),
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
    (written, false)
}

/// The files a `Copy-Item` or `Move-Item` writes, as [`written_with`] reads
/// them.
fn copy_written(unit: &Unit, handed: Option<&dyn Fn() -> Vec<Arg>>) -> (Vec<Arg>, bool) {
    let params = Params::read(&unit.args);
    let mut sources = files::named_lists(unit, &params, &["path", "literalpath"]);
    // A list is one position (`Copy-Item a.ps1,b.ps1`).
    let mut positional = files::positionals(unit, &params).into_iter();
    // `Copy-Item a b` is `-Path a -Destination b`: a positional is the
    // source first, then the destination, each only where no parameter
    // names it.
    if sources.is_empty() {
        sources.extend(positional.next().unwrap_or_default());
    }
    // With no path, the items the stage before hands on.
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
    let (written, unlisted) = destination.map_or_else(
        || (Vec::new(), false),
        |destination| into_folder(&or_here(destination), &sources),
    );
    (written, unnamed || unlisted)
}

/// The files `dd` writes.
///
/// These are the value of each `of=` operand, and a file only known when it
/// runs for each operand that may be an `of=`:
/// - an `of=` whose value is only known then (`of=$DISK`, `of="$(…)"`);
/// - an operand wholly only known then (`"$OUT"`);
/// - one that may split into words when it runs (`bs=$B`, see
///   [`may_split`]).
///
/// An `of=` whose value is a string with an expansion in it stays one in a
/// POSIX shell. So a name below a folder only known when it runs is read as a
/// name there (`of=$X/.ssh/authorized_keys`). The other shells' words are
/// read from their source text.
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

/// The files `Set-Content`, `Add-Content`, `Out-File` and `Tee-Object` write.
///
/// That is the one `-Path`, `-LiteralPath` or `-FilePath` names. With none
/// given, it is the first operand (`Set-Content i.ps1 x`). The parser hands a
/// list of paths (`a.ps1,b.ps1`) over as separate words. These cannot be
/// told from a file and its value (`a.txt x.ps1`), so any other operand is a
/// file too. That holds for one only known when it runs as well:
/// `Set-Content a.txt,$x y` names a file that cannot be placed (see
/// [`writes_by_cmdlet`]). Any operand is also a file when a parameter may
/// have taken the first, and the guard cannot tell whether it takes a value.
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

/// Whether `arg` is a word that can be a file's name: one the guard reads, or
/// one only known when it runs. Not the pipeline's input or `$null`.
fn is_name(arg: &Arg) -> bool {
    matches!(arg, Arg::Known(_) | Arg::Unknown(_) | Arg::Template { .. })
}

/// The cmdlets whose files [`written_by`] reads from their operands, where a
/// word in a list of paths is not told from a value: a file one of them names
/// only when it runs may be any file.
pub(super) fn writes_by_cmdlet(unit: &Unit) -> bool {
    matches!(
        unit.key().as_deref(),
        Some("set-content" | "add-content" | "out-file" | "tee-object" | "new-item")
    )
}

/// The most files `New-Item` is read to create at once: each path is made with
/// each name, so a line of many of both is read as one file that is not
/// known.
const MAX_NEW_ITEMS: usize = 64;

/// The files `New-Item` creates: its path (named, or the first operand), or,
/// with `-Name`, each name inside that folder (the working folder when no
/// path is given). Any other operand is one more path, or one more name (a
/// list is handed over as separate words). A part only known when it runs is
/// kept as it is: the file cannot be placed, and any run of a script on the
/// line is judged for it (see [`writes_by_cmdlet`]).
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
    // of names: it is read as both when no `-Path` says which.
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

/// A `$null` destination of `Copy-Item` or `Move-Item` is no destination, so
/// the item goes to the folder the line is in.
pub(super) fn or_here(destination: &Arg) -> Arg {
    match destination {
        Arg::Null => Arg::Known(".".to_string()),
        other => other.clone(),
    }
}

/// What a copy to `destination` writes: the destination itself, or, as a
/// folder, each source's name inside it, each name once (a name given twice
/// is the one file). Also whether it writes files it does not name: more
/// names, with the folder in front of each, than [`landings_in_bound`]
/// reads, which may be any file of the folder.
fn into_folder(destination: &Arg, sources: &[&Arg]) -> (Vec<Arg>, bool) {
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
            return (written, true);
        }
        for name in names {
            written.push(Arg::Known(format!("{folder}/{name}")));
        }
    }
    (written, false)
}

/// Whether the paths `names` land at in `folder`, each the folder and a
/// name, add up to no more than [`MAX_LANDING_BYTES`].
fn landings_in_bound(folder: &str, names: &[&str]) -> bool {
    names
        .iter()
        .map(|name| folder.len().saturating_add(name.len()).saturating_add(1))
        .try_fold(0_usize, |total, each| {
            Some(total.saturating_add(each)).filter(|total| *total <= MAX_LANDING_BYTES)
        })
        .is_some()
}

/// The most bytes the landing paths of one copy, move or link may add up to.
///
/// Each landing path is the folder the files go into and a name. Past this
/// bound, they are not read one by one. Each is placed whole, so a line of
/// thousands of names into a folder thousands of bytes long would place
/// gigabytes, and take seconds. Such a line is well inside the longest line.
/// A real copy names a few files into a short folder. Past the bound, a copy
/// is `unreadable`, `names too many paths to read`, and what it writes may
/// be any file of the folder. The copies followed for a secret the line
/// sends are held to it too (see `copied_by` in `send/copies.rs`).
pub(super) const MAX_LANDING_BYTES: usize = 256 * 1024;

/// The words of a reason for a write: what it does, and what it does it to.
#[derive(Clone, Copy)]
struct Words<'a> {
    /// What the program does (`writes to`, `truncates`).
    verb: &'a str,
    /// What it does it to (`a file`, `a folder`).
    what: &'a str,
}

impl Checker<'_> {
    pub(super) fn write(&mut self, shell: Shell, scope: Scope<'_>, target: &Arg, verb: &str) {
        self.write_as(shell, scope, target, verb, Access::Content);
    }

    /// A write into a folder, as an archive unpacked into it makes: what it
    /// writes there is what the archive holds, which may be a protected
    /// path the folder holds.
    pub(super) fn write_folder(
        &mut self,
        shell: Shell,
        scope: Scope<'_>,
        target: &Arg,
        verb: &str,
    ) {
        let before = self.found.len();
        self.write_to(
            shell,
            scope,
            target,
            Words {
                verb,
                what: "a folder",
            },
            Access::Content,
        );
        if self.found.len() == before {
            self.changes_in(shell, scope, target);
        }
    }

    /// A write of `target`, by how it reaches it (see [`Access`]).
    pub(super) fn write_as(
        &mut self,
        shell: Shell,
        scope: Scope<'_>,
        target: &Arg,
        verb: &str,
        access: Access,
    ) {
        self.write_to(
            shell,
            scope,
            target,
            Words {
                verb,
                what: "a file",
            },
            access,
        );
    }

    /// A write to `target`, which is a `what` in the words of a reason, by
    /// how it reaches it (see [`Access`]).
    fn write_to(
        &mut self,
        shell: Shell,
        scope: Scope<'_>,
        target: &Arg,
        words: Words<'_>,
        access: Access,
    ) {
        let Words { verb, what } = words;
        self.selinux_file(shell, scope.dir, target);
        match self.place_into(shell, scope, target, access) {
            place if place.harmless() => {}
            Place::Workspace { exact: true } | Place::Temp { exact: true } => {}
            Place::Disk => self.add(Rule::WipeDisk, WRITES_OVER_DISK, Some(target)),
            Place::Registry => self.add(Rule::SystemSettings, "changes the registry", Some(target)),
            Place::Outside => self.add(
                Rule::Overwrite,
                format!("{verb} {what} outside the workspace"),
                Some(target),
            ),
            // Below a folder only known when it runs, a key or a startup file
            // of the home directory, which that folder may be, is named.
            Place::Unknown if self.written_in_home(shell, scope, target) => {}
            Place::Unknown => self.add(
                Rule::Overwrite,
                format!("{verb} {what} only known when it runs"),
                Some(target),
            ),
            place => self.add(
                Rule::Overwrite,
                format!("{verb} {}", place.words()),
                Some(target),
            ),
        }
    }

    /// A copy, move or link of files named `leaves` to `destination`.
    ///
    /// The destination is a file or a folder the files go into, and a line
    /// cannot say which, so both are read. It is written as a file. Each file
    /// also lands at its own name in it, which is judged as the path it
    /// replaces (a wildcard name is a pattern). A recursive copy can replace
    /// anything below the folder it copies into. So there, a folder that
    /// holds a protected path is not safe to copy into.
    pub(super) fn copy_to(
        &mut self,
        shell: Shell,
        scope: Scope<'_>,
        leaves: &[String],
        destination: &Arg,
        recursive: bool,
    ) {
        self.copy_to_each(
            shell,
            scope,
            leaves,
            std::slice::from_ref(destination),
            recursive,
        );
    }

    /// As [`copy_to`](Self::copy_to), for each of `destinations`.
    ///
    /// A copy that does not know which operand is the destination has many.
    /// The names of the files are made distinct once, not once for each
    /// destination. So the work is the names plus the destinations, not their
    /// product. The pairs of a different destination and a name are bound
    /// ([`files::MAX_ITEM_PAIRS`]), as `Copy-Item`'s are.
    pub(super) fn copy_to_each(
        &mut self,
        shell: Shell,
        scope: Scope<'_>,
        leaves: &[String],
        destinations: &[Arg],
        recursive: bool,
    ) {
        let mut seen = HashSet::new();
        let distinct: Vec<&str> = leaves
            .iter()
            .map(String::as_str)
            .filter(|leaf| seen.insert(*leaf))
            .collect();
        // Each destination is read with each name, so the work is their
        // product: past a bound the line is not read pair by pair.
        if destinations.len() > 1 {
            let places: HashSet<&Arg> = destinations.iter().collect();
            if places.len().saturating_mul(distinct.len()) > files::MAX_ITEM_PAIRS {
                self.add(Rule::Unreadable, "names too many paths to read", None);
                return;
            }
        }
        for destination in destinations {
            self.copy_into(
                shell,
                scope,
                (&distinct, leaves.len() > 1),
                destination,
                recursive,
            );
        }
    }

    /// As [`copy_to`](Self::copy_to), with the names of the files each once,
    /// and whether there are several files (a name given twice is two).
    pub(super) fn copy_into(
        &mut self,
        shell: Shell,
        scope: Scope<'_>,
        (leaves, several): (&[&str], bool),
        destination: &Arg,
        recursive: bool,
    ) {
        let protected = |place: Place| match place {
            Place::Protected(words) => Some(words),
            Place::Inside
            | Place::Temp { .. }
            | Place::Null
            | Place::Session(_)
            | Place::Workspace { .. }
            | Place::Home { .. }
            | Place::Top(_)
            | Place::Sensitive(..)
            | Place::Registry
            | Place::Disk
            | Place::Outside
            | Place::Unknown => None,
        };
        // The workspace or a temporary folder itself holds what is below it
        // too (`cp -r tmpl/. .`).
        let words = recursive
            .then(|| self.protected_in(shell, scope, destination))
            .flatten();
        match words {
            Some(words) => {
                self.add_once(Rule::Overwrite, format!("writes to {words}"), destination);
            }
            None => self.write_as(shell, scope, destination, "writes to", Access::Item),
        }
        // A recursive copy can replace anything below a folder that holds a
        // file a tool runs on its own (`cp -r x .github`).
        if recursive {
            if let Some(words) = self.startup(shell, scope, destination, Replaces::Below) {
                self.add_once(Rule::Overwrite, format!("writes to {words}"), destination);
            }
        }
        let Some(text) = destination.known() else {
            return;
        };
        let separators = if shell == Shell::Posix {
            &['/'][..]
        } else {
            &['/', '\\'][..]
        };
        let folder = text.trim_end_matches(separators);
        // Several sources, a trailing separator, `.` and `..` can only be a
        // folder (`-t` is made one by `sources_and_destination`).
        let folder_for_sure = several
            || text.ends_with(separators)
            || matches!(text.rsplit(separators).next(), Some("." | ".."));
        // A copy into the root (`/`) lands in it.
        let into = if folder.is_empty() {
            text.get(..1).unwrap_or_default()
        } else {
            folder
        };
        self.selinux_landing((shell, scope.dir), (into, leaves), recursive, destination);
        // Each name is placed with the whole folder in front of it, so the
        // work is the names times the folder: past a bound the line is not
        // read name by name.
        if !landings_in_bound(folder, leaves) {
            self.add(Rule::Unreadable, "names too many paths to read", None);
            return;
        }
        // What a folder's contents replace is read with the folder.
        for &leaf in leaves.iter().filter(|leaf| **leaf != CONTENTS) {
            let landing = Arg::Known(format!("{folder}/{leaf}"));
            let place = if recursive {
                self.place(shell, scope, &landing, Access::Item)
            } else {
                self.place_into(shell, scope, &landing, Access::Item)
            };
            if let Some(words) = protected(place) {
                self.add_once(Rule::Overwrite, format!("writes to {words}"), destination);
            }
            // The file lands at its own name, which can be one a tool runs on
            // its own (`cp lefthook.yml sub/`). Only a destination that is a
            // folder for certain is read here. A destination that may be a
            // file as well as a folder (`cp .envrc .envrc.bak`) is not read as
            // a folder, nor is a source that is a pattern read as a name.
            let started = self
                .startup(
                    shell,
                    scope,
                    &landing,
                    if recursive {
                        Replaces::Below
                    } else {
                        Replaces::Itself
                    },
                )
                .filter(|_| folder_for_sure && !glob::has_wildcard(leaf));
            if let Some(words) = started {
                self.add_once(Rule::Overwrite, format!("writes to {words}"), destination);
            }
        }
    }

    /// As [`add`](Self::add), unless the same finding is already there.
    pub(super) fn add_once(&mut self, rule: Rule, reason: String, target: &Arg) {
        let target_text = target.text().to_string();
        let seen = self.found.iter().any(|found| {
            found.rule == rule
                && found.reason == reason
                && found.target.as_deref() == Some(target_text.as_str())
        });
        if !seen {
            self.add(rule, reason, Some(target));
        }
    }
}
