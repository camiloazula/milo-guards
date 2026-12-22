//! Copying to another machine.
//!
//! The copiers are `scp`, `rsync`, `sftp`, `rclone` and the cloud copiers.
//! This also finds the files each reads and what a copy leaves out.

use super::archives::{archive, tar_members, Archive};
use super::echo::{ansi_c, printed};
use super::secrets::Lookup;
use super::tables::{
    cloud_values, AZCOPY_VALUES, GSUTIL_VALUES, KEY_USERS, LOGIN_OPTIONS, RSYNC_VALUES, SCP_VALUES,
    SFTP_VALUES,
};
use super::trace::runs_for_find;
use super::web::{named, UploadName};
use super::Hit;
use crate::detect::files::remote;
use crate::detect::Checker;
use crate::launch::{code_options, is_interpreter, valued_options};
use crate::path::{whole_folder, CopyEnd, ShellResolver, DOTGLOB_ON};
use crate::unit::{has_flag, operands, Arg, OptionArgs, OptionSpec, Unit};
use crate::{Rule, Shell};
use milo_guards_core::spelling::glob;
use milo_guards_core::Flavour;
use std::borrow::Cow;
use std::collections::HashSet;

/// How `sftp` reads its options, for its `-b`.
///
/// Every short option of its `getopt` string that takes a value takes the rest
/// of the word or the next word, whatever it looks like.
const SFTP_BATCH: OptionSpec<'static> = OptionSpec::new().shorts("bBcDFiJloPRsSX");

impl Checker<'_> {
    /// Judges the files an `sftp` batch puts on the other machine.
    ///
    /// The batch is its input, unless `-b` names a file other than its input
    /// (`-`, `/dev/stdin`). The input is a here-string, an ANSI-C one
    /// included, a here-document, or what an `echo` or a `printf` before it
    /// prints. A process substitution it reads (`-b <(echo …)`, `< <(echo
    /// …)`) is read as well. A `put -r` of a folder that holds the workspace
    /// sends it.
    pub(super) fn judge_sftp_batch(&mut self, at: usize, unit: &Unit) {
        let mut batches = Vec::new();
        if let Some(Arg::Known(text)) = &unit.stdin {
            batches.push(text.clone());
        }
        // A here-string the shell expands, of which an ANSI-C string is
        // read: `<<< $'cd x\nput .env'`.
        batches.extend(
            self.split
                .redirects()
                .iter()
                .filter(|redirect| redirect.text && redirect.units.contains(&at))
                .filter_map(|redirect| ansi_c(redirect.target.text())),
        );
        let batch = OptionArgs::read(&unit.args, SFTP_BATCH).last_value("b", &[]);
        let from_input = batch.as_ref().is_none_or(|file| {
            file.known()
                .is_some_and(|file| named(file, UploadName::InWord).arg.known() == Some("-"))
        });
        if from_input {
            batches.extend(self.text_printed_before(unit));
        }
        for nested in self
            .split
            .nested_runs()
            .iter()
            .filter(|nested| nested.command.contains(&at))
        {
            for inside in nested.inside.clone() {
                if let Some(text) = self.split.unit(inside).and_then(printed) {
                    batches.push(text);
                }
            }
        }
        for text in batches {
            for SftpPut { file, recursive } in sftp_puts(&text) {
                let file = Arg::Known(file);
                let hit = self
                    .secret_named_by(unit, &file, Lookup::FOLDER)
                    .or_else(|| {
                        recursive
                            .then(|| self.hit_if_holds_workspace(unit, &file))
                            .flatten()
                    });
                if let Some(hit) = hit {
                    self.add_secret_sent(&hit);
                }
            }
        }
    }

    /// Returns what an `echo` or a `printf` in the stage before `unit` prints.
    ///
    /// It is given when its words are known. It is the lines a program reading
    /// its input is given.
    fn text_printed_before(&self, unit: &Unit) -> Option<String> {
        let stage = unit.stage.filter(|stage| stage.index > 0)?;
        let first = self
            .pipeline_index
            .first_unit_at((stage.pipeline, stage.index - 1))?;
        printed(self.split.unit(first)?)
    }

    /// Judges a copier given a destination on another machine.
    ///
    /// The copiers are `scp`, `rsync`, `sftp`, `rclone` and the cloud copiers.
    /// What they take from here goes. A copy of a whole folder that holds the
    /// workspace sends what it holds, unless it leaves out `.env` files.
    pub(super) fn judge_remote_copy(&mut self, unit: &Unit, key: &str) {
        let cloud;
        let values: &[&str] = match key {
            "scp" => &SCP_VALUES,
            "sftp" => &SFTP_VALUES,
            "rsync" => &RSYNC_VALUES,
            "rclone" | "aws" | "gcloud" => {
                cloud = cloud_values(key);
                &cloud
            }
            "gsutil" => &GSUTIL_VALUES,
            "azcopy" => &AZCOPY_VALUES,
            _ => return,
        };
        let all = operands(&unit.args, values);
        let Some(skip) = copy_verbs(key, &all) else {
            return;
        };
        let args = unit.args.as_slice();
        let whole = copies_whole_folder(key, &all, args, skip);
        let from_input = matches!(key, "gsutil" | "gcloud")
            && verb_at(&all, skip - 1, &["cp", "mv"])
            && has_flag(args, Some('I'), Some("read-paths-from-stdin"));
        // A word that names a place of this machine as a remote one is the
        // place.
        let all: Vec<Cow<'_, Arg>> = all
            .into_iter()
            .map(|arg| {
                crate::programs::cloud_copies::local_form(key, arg)
                    .map_or(Cow::Borrowed(arg), Cow::Owned)
            })
            .collect();
        let Some((destination, sources)) = all.get(skip..).and_then(<[Cow<'_, Arg>]>::split_last)
        else {
            return;
        };
        // `scp` and `sftp` copy to another machine, whatever it is.
        let unknown = if matches!(key, "scp" | "sftp") {
            UnknownHost::Remote
        } else {
            UnknownHost::ByColon
        };
        let end = CopyEnd::Destination;
        if !copied_to_other_machine(self.resolver, destination, unknown, unit, end) {
            return;
        }
        self.judge_copied_sources_sent(unit, sources, whole);
        // `gsutil cp -I` and `gcloud storage cp -I` upload the files their
        // input names, which are not on the line.
        if from_input {
            self.judge_input_sources(unit);
        }
    }

    /// Judges each source a copy sends to another machine, when it is one of these:
    ///
    /// - a secret it names
    /// - the workspace, when `whole` copies a folder that holds it
    /// - a secret a search found
    fn judge_copied_sources_sent(&mut self, unit: &Unit, sources: &[Cow<'_, Arg>], whole: bool) {
        self.copy_follows_links.set(Some(
            unit.key()
                .is_some_and(|key| crate::effect::follows_links(unit, &key)),
        ));
        for source in sources {
            let (unknown, end) = (UnknownHost::ByColon, CopyEnd::Source);
            if copied_to_other_machine(self.resolver, source, unknown, unit, end) {
                continue;
            }
            let hit = self
                .secret_named_by(unit, source, Lookup::FOLDER)
                .or_else(|| {
                    whole
                        .then(|| self.hit_if_holds_workspace(unit, source))
                        .flatten()
                })
                .or_else(|| self.secret_found_by_find(unit, source));
            if let Some(hit) = hit {
                self.add_secret_sent(&hit);
            }
        }
        self.copy_follows_links.set(None);
    }

    /// Returns the secret a name the stage before `unit` lists is.
    ///
    /// It is the name itself. For a folder it passes on whole (`find .env`,
    /// `find .`), it is the folder too. That folder is the secret it names
    /// (`find .env`). Or it holds the workspace and its `.env` file (`find .`,
    /// `find ..`), when the listing shows names that start with a dot
    /// ([`Dotfiles::Listed`]).
    pub(super) fn listed_secret(
        &self,
        unit: &Unit,
        file: &Arg,
        lookup: Lookup,
        dotfiles: Dotfiles,
    ) -> Option<Hit> {
        self.secret_named_by(unit, file, lookup).or_else(|| {
            let root = Arg::Known(whole_folder(file.known()?)?.to_string());
            self.secret_named_by(unit, &root, lookup).or_else(|| {
                (dotfiles == Dotfiles::Listed)
                    .then(|| self.hit_if_holds_workspace(unit, &root))
                    .flatten()
            })
        })
    }

    /// Returns the workspace a file `find -exec` passes on stands for.
    ///
    /// `{}` is each file found. For a folder `find` passes on whole (`find .`,
    /// `find ..`), the folder holds the workspace and its `.env` file, as
    /// `find` lists names that start with a dot. A secret named as that folder
    /// (`find .env`) is the unit's own read, for the senders that read one.
    pub(super) fn workspace_found_by_find(&self, unit: &Unit, file: &Arg) -> Option<Hit> {
        let root = Arg::Known(whole_folder(file.known()?)?.to_string());
        runs_for_find(unit).then(|| self.hit_if_holds_workspace(unit, &root))?
    }

    /// Returns the secret a file `find -exec` passes on stands for.
    ///
    /// It is for a copier that names that file in its sources. It is the listing
    /// the piped form is (see [`Self::listed_secret`]), with the names that
    /// start with a dot.
    fn secret_found_by_find(&self, unit: &Unit, file: &Arg) -> Option<Hit> {
        runs_for_find(unit)
            .then(|| self.listed_secret(unit, file, Lookup::FOLDER, Dotfiles::Listed))
            .flatten()
    }

    /// Returns whether the stage before `unit` lists names that start with a dot.
    ///
    /// Every listing does but `ls` without `-a` or `-A`.
    pub(super) fn lists_dotfiles(&self, unit: &Unit) -> Dotfiles {
        let producer = self
            .feeding_stage(unit)
            .and_then(|stage| self.pipeline_index.first_unit_at(stage))
            .and_then(|first| self.split.unit(first));
        let listed = producer.is_none_or(|producer| {
            producer.key().as_deref() != Some("ls")
                || has_flag(&producer.args, Some('a'), Some("all"))
                || has_flag(&producer.args, Some('A'), Some("almost-all"))
        });
        if listed {
            Dotfiles::Listed
        } else {
            Dotfiles::Hidden
        }
    }

    /// Judges the files a copy that reads its sources from its input uploads.
    ///
    /// They are the ones the stage before it lists, as for `xargs`. A secret
    /// among them is sent, a folder that holds the home folder included. A
    /// dynamic list may hold any.
    fn judge_input_sources(&mut self, unit: &Unit) {
        let listed = self.pipeline_places(unit, &Arg::Input).places;
        let dotfiles = self.lists_dotfiles(unit);
        for file in &listed {
            if let Some(hit) = self.listed_secret(unit, file, Lookup::FOLDER, dotfiles) {
                self.add_secret_sent(&hit);
            } else if file.known().is_none() {
                self.add_finding(Rule::Unknown, "uploads the files its input names", None);
            }
        }
    }
}

/// A file an `sftp` batch puts.
struct SftpPut {
    /// The file, as the batch names it.
    file: String,
    /// Whether it is put whole, with its folders (`put -r`).
    recursive: bool,
}

/// Returns the files an `sftp` batch puts.
///
/// They are the first operand of each `put` and `reput`, and every operand of
/// `mput`. The second operand of `put` and `reput` is where the file lands. A
/// line is split into words as sftp splits it, with quotes and backslashes
/// read.
fn sftp_puts(text: &str) -> Vec<SftpPut> {
    let mut files = Vec::new();
    for line in text.lines() {
        let words = sftp_words(line);
        let Some((command, rest)) = words.split_first() else {
            continue;
        };
        let recursive = rest
            .iter()
            .any(|word| word.starts_with('-') && word.contains(['r', 'R']));
        let operands = rest.iter().filter(|word| !word.starts_with('-'));
        let put = |file: &String| SftpPut {
            file: file.clone(),
            recursive,
        };
        match command.trim_start_matches(['-', '@']) {
            "put" | "reput" => files.extend(operands.take(1).map(put)),
            "mput" => files.extend(operands.map(put)),
            _ => {}
        }
    }
    files
}

/// Returns the words of one line of an `sftp` batch, as sftp reads them.
///
/// They are split on blanks. Single and double quotes hold blanks, and a
/// backslash escapes the next letter.
fn sftp_words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut started = false;
    let mut quote: Option<char> = None;
    let mut chars = line.chars();
    while let Some(letter) = chars.next() {
        match (quote, letter) {
            (_, '\\') => {
                started = true;
                word.extend(chars.next());
            }
            (Some(open), letter) if letter == open => quote = None,
            (Some(_), letter) => word.push(letter),
            (None, '\'' | '"') => {
                started = true;
                quote = Some(letter);
            }
            (None, letter) if letter.is_whitespace() => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            (None, letter) => {
                started = true;
                word.push(letter);
            }
        }
    }
    if started {
        words.push(word);
    }
    words
}

/// Names of secret files a folder sent whole may hold, one of each kind.
///
/// An exclude list has to leave every one out.
const SECRET_SAMPLES: [&str; 4] = [".env", ".env.local", ".envrc", "prod.env"];

/// Returns whether a copy leaves out every file that holds secrets by its name.
///
/// It does when its `--exclude` patterns together match each of
/// [`SECRET_SAMPLES`] (`--exclude '.env*' --exclude '*.env'`). A lone
/// `--exclude .env` still sends `.env.local` and `.envrc`.
fn leaves_out_dotenv(args: &[Arg]) -> bool {
    let mut patterns = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else { continue };
        let pattern = if text == "--exclude" {
            iter.next().and_then(Arg::known)
        } else {
            text.strip_prefix("--exclude=")
        };
        patterns.extend(pattern.map(str::to_string));
    }
    leaves_out_secrets(&patterns)
}

/// Returns whether the operand at `at` is one of `verbs`.
fn verb_at(all: &[&Arg], at: usize, verbs: &[&str]) -> bool {
    all.get(at)
        .and_then(|arg| arg.known())
        .is_some_and(|word| verbs.contains(&word))
}

/// Returns how many operands of a copier `key` name its verb, before its sources.
///
/// It is `None` when the verb is not a copy.
fn copy_verbs(key: &str, all: &[&Arg]) -> Option<usize> {
    let verb = |at: usize, verbs: &[&str]| verb_at(all, at, verbs);
    // gcloud's release track stands before its group.
    let track =
        crate::programs::cloud_copies::gcloud_track(key, all.first().and_then(|arg| arg.known()));
    let skip = match key {
        "rclone" if verb(0, &["copy", "sync", "move", "copyto", "moveto", "bisync"]) => 1,
        "aws" if verb(0, &["s3"]) && verb(1, &["cp", "mv", "sync"]) => 2,
        "gsutil" if verb(0, &["cp", "mv", "rsync"]) => 1,
        "gcloud" if verb(track, &["storage"]) && verb(track + 1, &["cp", "mv", "rsync"]) => {
            track + 2
        }
        "azcopy" if verb(0, &["copy", "cp", "sync"]) => 1,
        "scp" | "sftp" | "rsync" => 0,
        _ => return None,
    };
    Some(skip)
}

/// Returns whether a copier `key` copies whole folders, and keeps their `.env` files.
fn copies_whole_folder(key: &str, all: &[&Arg], args: &[Arg], skip: usize) -> bool {
    let verb = |at: usize, verbs: &[&str]| verb_at(all, at, verbs);
    let whole = match key {
        "scp" => has_flag(args, Some('r'), None),
        "rsync" => {
            has_flag(args, Some('r'), Some("recursive"))
                || has_flag(args, Some('a'), Some("archive"))
        }
        "rclone" => true,
        "aws" => verb(1, &["sync"]) || has_flag(args, None, Some("recursive")),
        "azcopy" => verb(0, &["sync"]) || has_flag(args, None, Some("recursive")),
        "gsutil" | "gcloud" => {
            verb(skip - 1, &["rsync"])
                || has_flag(args, Some('r'), Some("recursive"))
                || has_flag(args, Some('R'), None)
        }
        _ => false,
    };
    whole && !leaves_out_dotenv(args)
}

/// Returns whether the exclude patterns together match each of [`SECRET_SAMPLES`].
///
/// They match by the last part of each pattern.
pub(super) fn leaves_out_secrets(patterns: &[String]) -> bool {
    SECRET_SAMPLES.iter().all(|sample| {
        patterns.iter().any(|pattern| {
            let pattern = pattern.trim_end_matches('/');
            let name = pattern.rsplit('/').next().unwrap_or(pattern);
            glob::matches(name, sample, Flavour::Posix, DOTGLOB_ON)
        })
    })
}

/// Returns the file a program that prints names reads its list of names from.
///
/// The options are `file -f` (`--files-from`), and `--files0-from` of `du` and `wc`.
pub(super) fn list_file(args: &[Arg], key: &str) -> Option<Arg> {
    let mut iter = args.iter();
    let mut found = None;
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else { continue };
        if text == "--" {
            break;
        }
        let (name, value) = text
            .split_once('=')
            .map_or((text, None), |(name, value)| (name, Some(value)));
        let lists = match key {
            "file" => matches!(name, "-f" | "--files-from"),
            "du" | "wc" => name == "--files0-from",
            _ => false,
        };
        if lists {
            found = match value {
                Some(value) => Some(Arg::Known(value.to_string())),
                None => iter.next().cloned(),
            };
        } else if key == "file" {
            if let Some(value) = text.strip_prefix("-f").filter(|value| !value.is_empty()) {
                found = Some(Arg::Known(value.to_string()));
            }
        }
    }
    found
}

/// Returns the copies one command makes on this machine.
///
/// Each is the file it reads, the file it writes, and whether it copies a
/// whole folder. The commands are:
/// - `cp`, `mv`, `install`, `ditto` and `ln`, into a folder, under the
///   source's name there;
/// - `dd if= of=`;
/// - an `rsync` to a place on this machine;
/// - the archive `tar` or `zip` writes to a file.
///
/// Each source is taken once, however often it is given. `None` when the
/// paths the copies land at add up to more than
/// [`crate::programs::written_files::MAX_LANDING_BYTES`]. Each is placed
/// whole, so thousands of names into a folder (or an archive) thousands of
/// bytes long would place gigabytes. With `None`, the files the command writes are not named.
pub(super) fn copied_by(unit: &Unit, key: &str, resolver: &ShellResolver) -> Option<Vec<Copied>> {
    let args = unit.args.as_slice();
    let mut copies = Copies::default();
    match key {
        "cp" | "mv" | "install" | "ditto" | "ln" => {
            let (sources, destination) = crate::detect::sources_and_destination(
                args,
                &crate::detect::COPY_VALUED,
                unit.shell,
            );
            let whole = key == "ditto"
                || has_flag(args, Some('r'), Some("recursive"))
                || has_flag(args, Some('R'), None)
                || has_flag(args, Some('a'), Some("archive"));
            if let Some(destination) = destination.as_ref().and_then(Arg::known) {
                copies.note_into_folder(
                    sources,
                    destination,
                    CopyReach {
                        whole,
                        workspace: whole,
                    },
                );
            }
        }
        "rsync" => copies.rsync_here(unit, resolver),
        "dd" => {
            let value = |name: &str| {
                args.iter()
                    .filter_map(Arg::known)
                    .filter_map(|text| text.strip_prefix(name))
                    .next_back()
            };
            if let (Some(from), Some(to)) = (value("if="), value("of=")) {
                copies.found.push(Copied {
                    from: Arg::Known(from.to_string()),
                    to: to.to_string(),
                    whole: false,
                    workspace: false,
                });
            }
        }
        _ => {
            if let Some(archive) = archive(unit, key) {
                copies.archive_members(&archive)?;
            }
        }
    }
    (!copies.over).then_some(copies.found)
}

/// One copy a command makes, with its paths as written.
///
/// [`Copy`](super::Copy) is the same copy with its paths placed.
pub(super) struct Copied {
    /// The file it reads.
    pub(super) from: Arg,
    /// The file it writes.
    pub(super) to: String,
    /// Whether it copies a whole folder.
    pub(super) whole: bool,
    /// Whether that folder may hold the workspace.
    pub(super) workspace: bool,
}

/// How much of the folders it is given a copy into a folder takes.
#[derive(Clone, Copy)]
struct CopyReach {
    /// Whether it copies a whole folder.
    whole: bool,
    /// Whether that folder may hold the workspace.
    workspace: bool,
}

/// The copies one command makes, gathered by [`copied_by`].
///
/// It also holds the bytes of the paths they land at.
#[derive(Default)]
struct Copies {
    /// Each copy.
    found: Vec<Copied>,
    /// The bytes of the paths found so far.
    landed: usize,
    /// Whether they went past the bound.
    over: bool,
}

impl Copies {
    /// Counts `bytes` more of the paths found; `false` once they are past
    /// the bound.
    fn land(&mut self, bytes: usize) -> bool {
        self.landed = self.landed.saturating_add(bytes);
        self.over |= self.landed > crate::detect::MAX_LANDING_BYTES;
        !self.over
    }

    /// Notes a copy of each of `sources` into `destination`.
    ///
    /// The copy is noted as the folder itself and under the source's name there.
    fn note_into_folder(&mut self, sources: Vec<&Arg>, destination: &str, reach: CopyReach) {
        let CopyReach { whole, workspace } = reach;
        let folder = destination.trim_end_matches('/');
        let mut seen = HashSet::new();
        for source in sources {
            if source.known().is_some_and(|text| !seen.insert(text)) {
                continue;
            }
            let name = source.known().map(|text| {
                let name = text.trim_end_matches('/');
                name.rsplit('/').next().unwrap_or(name)
            });
            let name = name.filter(|name| !name.is_empty() && !matches!(*name, "." | ".."));
            let bytes = name.map_or(0, |name| folder.len().saturating_add(name.len()) + 1);
            if !self.land(destination.len().saturating_add(bytes)) {
                return;
            }
            self.found.push(Copied {
                from: source.clone(),
                to: destination.to_string(),
                whole,
                workspace,
            });
            if let Some(name) = name {
                self.found.push(Copied {
                    from: source.clone(),
                    to: format!("{folder}/{name}"),
                    whole,
                    workspace,
                });
            }
        }
    }

    /// Notes the copies an `rsync` to a place on this machine makes.
    fn rsync_here(&mut self, unit: &Unit, resolver: &ShellResolver) {
        let remote = |arg: &Arg, end| {
            copied_to_other_machine(resolver, arg, UnknownHost::ByColon, unit, end)
        };
        let args = unit.args.as_slice();
        let all = operands(args, &RSYNC_VALUES);
        if let Some((destination, sources)) = all.split_last() {
            if !remote(destination, CopyEnd::Destination) {
                let whole = has_flag(args, Some('r'), Some("recursive"))
                    || has_flag(args, Some('a'), Some("archive"));
                let sources = sources
                    .iter()
                    .copied()
                    .filter(|source| !remote(source, CopyEnd::Source))
                    .collect();
                if let Some(destination) = destination.known() {
                    self.note_into_folder(
                        sources,
                        destination,
                        CopyReach {
                            whole,
                            workspace: whole && !leaves_out_dotenv(args),
                        },
                    );
                }
            }
        }
    }

    /// Notes each member of `archive` as copied into each file it writes.
    ///
    /// It gives `None` once the paths are past the bound.
    fn archive_members(&mut self, archive: &Archive) -> Option<()> {
        for name in archive.to.iter().filter(|name| *name != "-") {
            let mut seen = HashSet::new();
            for member in &archive.members {
                if member.known().is_some_and(|text| !seen.insert(text)) {
                    continue;
                }
                if !self.land(name.len()) {
                    return None;
                }
                self.found.push(Copied {
                    from: member.clone(),
                    to: name.clone(),
                    whole: archive.whole,
                    workspace: archive.whole && !archive.leaves_out,
                });
            }
        }
        Some(())
    }
}

/// Returns whether the path is a network connection bash opens in its own redirects.
///
/// An example is `> /dev/tcp/host/1`. A program that opens it as a path finds
/// no such file.
pub(super) fn network_device(text: &str) -> bool {
    text.starts_with("/dev/tcp/") || text.starts_with("/dev/udp/")
}

/// Whether the stage before a unit lists names that start with a dot.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Dotfiles {
    /// It does, as every listing does but a plain `ls`.
    Listed,
    /// It does not (`ls` without `-a` or `-A`).
    Hidden,
}

/// What a dynamic destination is to [`to_other_machine`].
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum UnknownHost {
    /// On another machine, as for `scp` and `sftp`.
    Remote,
    /// On another machine only when it holds a colon (`$H:x`).
    ByColon,
}

/// Returns [`to_other_machine`] for `arg`, a word of a copy `unit` makes.
///
/// The Windows reading may take `C:` as a drive of this machine (see
/// [`ShellResolver::drive_shell`]).
fn copied_to_other_machine(
    resolver: &ShellResolver,
    arg: &Arg,
    unknown: UnknownHost,
    unit: &Unit,
    end: CopyEnd,
) -> bool {
    to_other_machine(arg, unknown, resolver.drive_shell(arg, unit.shell, end))
}

/// Returns whether `arg` is on another machine.
///
/// It is for `host:path`, a URL, or a dynamic destination that holds a colon.
/// With [`UnknownHost::Remote`], any dynamic destination is. On POSIX there
/// are no drives, so a one-letter host is a host too: `h:`, `h:/tmp`.
pub(super) fn to_other_machine(arg: &Arg, unknown: UnknownHost, shell: Shell) -> bool {
    let posix = shell == Shell::Posix;
    match arg {
        Arg::Known(text) => {
            remote(arg)
                || (posix
                    && text.find(':') == Some(1)
                    && text.starts_with(|first: char| first.is_ascii_alphanumeric()))
                || text.contains("://")
                || text.starts_with(':')
                || (text.starts_with('[') && text.contains("]:"))
        }
        Arg::Unknown(_) | Arg::Template { .. } => {
            unknown == UnknownHost::Remote || arg.text().contains(':')
        }
        Arg::Input | Arg::Null => false,
    }
}

/// Returns the arguments of `unit` that may name a file it reads.
///
/// It leaves out the ones that name a key it logs in with, or are code an
/// interpreter is given (`node -p 'process.env'`). It adds the value of each
/// `name=value`, and for `tar` and `zip` packing an archive, its members.
pub(super) fn candidates<'u>(unit: &'u Unit, key: &str) -> Vec<Cow<'u, Arg>> {
    // What an archive packs is its members, not its options' patterns.
    if let Some(archive) = archive(unit, key) {
        return archive.members.into_iter().map(Cow::Owned).collect();
    }
    let logs_in = KEY_USERS.contains(&key);
    let interprets = is_interpreter(key) || key.starts_with("python");
    let mut found = Vec::new();
    let mut iter = unit.args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else { continue };
        if interprets && takes_code(key, text) {
            iter.next();
            continue;
        }
        if logs_in {
            if LOGIN_OPTIONS.contains(&text) {
                iter.next();
                continue;
            }
            if text
                .split_once('=')
                .is_some_and(|(option, _)| LOGIN_OPTIONS.contains(&option))
            {
                continue;
            }
        }
        // The argument itself, which says which word names the secret.
        found.push(Cow::Borrowed(arg));
        if let Some((_, value)) = text.split_once('=').filter(|(_, value)| !value.is_empty()) {
            found.push(Cow::Owned(Arg::Known(value.to_string())));
        }
    }
    if key == "tar" {
        found.extend(tar_members(&unit.args).into_iter().map(Cow::Owned));
    }
    found
}

/// Returns whether the interpreter `key`'s option or command takes its code as the next word.
///
/// It does for an option that carries code (see [`crate::launch::code_options`]),
/// alone or ending a bundle of short options (`perl -lne`). It is not one after
/// an option that takes a value of its own (`php -d e`, `python3 -Wignore`).
/// The `-F` of php names a file it runs, which it reads. Both `deno eval` and
/// `bun -p` take code too.
fn takes_code(key: &str, text: &str) -> bool {
    if (key == "deno" && text == "eval") || (key == "bun" && text == "-p") {
        return true;
    }
    let (short, long) = code_options(key);
    if long.contains(&text) {
        return true;
    }
    let Some(bundle) = text
        .strip_prefix('-')
        .filter(|bundle| !bundle.is_empty() && !bundle.starts_with('-'))
    else {
        return false;
    };
    let valued = valued_options(key);
    for (at, letter) in bundle.char_indices() {
        if short.contains(&letter) && !(key == "php" && letter == 'F') {
            return at + letter.len_utf8() == bundle.len();
        }
        if valued.contains(&letter) {
            return false;
        }
    }
    false
}
