//! What a container's command does to the paths of this machine it mounts.
//!
//! An argument at or below a mount's target names a file of this machine. The
//! command is judged by the file rules, with each such argument as the path it
//! is here (`docker run -v ~:/h alpine rm -rf /h` deletes your home
//! directory). A recursive delete above a target (`rm -rf /`) deletes what is
//! mounted there.
//!
//! Every argument keeps its place, so each option keeps its value. An
//! absolute path no mount reaches becomes a stand-in ([`IN_CONTAINER`]). What
//! the rules find about a stand-in, or about a relative word, is dropped:
//! both are the container's own. So a script the command hands a shell
//! (`sh -c`) and a path relative to its folder (`-w`) are not read.

use std::collections::{BTreeMap, HashSet};
use std::ops::Bound;

use super::mounts::{csv_fields, first_field, mount_source, volume_source, MountedBy};
use super::FolderWrites;
use crate::detect::files::sed_files;
use crate::detect::Checker;
use crate::path::whole_folder;
use crate::unit::{has_flag, Arg, Unit};
use crate::Rule;

/// The most words of one line judged as the image before a command.
///
/// An option read both with a value and without one gives more than one.
const MOST_IMAGES: usize = 8;

/// The most parts of a path a target is looked for in.
///
/// A real target has a few. The bound keeps a long path linear to look up.
const MOST_PARTS: usize = 64;

/// The folder a path only the container has is moved into, to keep its place.
///
/// It is relative, so no rule takes it for a path of the machine that a mount
/// names.
const IN_CONTAINER: &str = "__in_container__";

/// The bytes of mounted paths any command may map.
///
/// It may map four more for each byte of its own words. Each argument below a
/// mount takes a copy of the source. So many arguments
/// and a long source would cost their product.
const MOST_MAPPED: usize = 64 * 1024;

/// The words of a `run` that may make its command.
#[derive(Default)]
pub(super) struct ContainerCommand<'a> {
    /// The words from the first option on.
    pub(super) words: &'a [Arg],
    /// Where the image may stand in `words`: the command follows it.
    pub(super) images: Vec<usize>,
    /// The program `--entrypoint` names, which the words after the image are
    /// given to.
    pub(super) entrypoint: Option<Arg>,
}

/// A mount of a container, by its target.
pub(super) struct Bind {
    /// The path in the container, from its root.
    target: String,
    /// The path of this machine the container writes there.
    ///
    /// It is `None` for a mount that changes nothing here: a read-only one, or
    /// a volume of the container's own.
    source: Option<Arg>,
}

/// The mounts of a container, each target with what it is on this machine.
#[derive(Default)]
pub(super) struct Binds {
    by_target: BTreeMap<String, Option<Arg>>,
}

impl Binds {
    /// Adds `bind`.
    ///
    /// Of two mounts of one target, the last counts.
    pub(super) fn add(&mut self, bind: Option<Bind>) {
        if let Some(bind) = bind {
            self.by_target.insert(bind.target, bind.source);
        }
    }

    /// Returns `path` of the container as the path of this machine it names.
    ///
    /// `written` is the argument it was read from. The mount with the longest
    /// target at or above the path decides.
    fn on_this_machine(&self, path: &str, written: &Arg) -> Option<Arg> {
        // The folders from the root down to the path, then the path.
        let ends = std::iter::once(1)
            .chain(path.match_indices('/').skip(1).map(|(at, _)| at))
            .chain((path.len() > 1).then_some(path.len()))
            .take(MOST_PARTS);
        let (end, source) = ends
            .filter_map(|end| self.by_target.get(&path[..end]).map(|source| (end, source)))
            .last()?;
        let below = path[end..].trim_start_matches('/');
        let slash = written_text(written).ends_with('/');
        source
            .as_ref()
            .map(|source| joined(source, below, slash, written))
    }

    /// Returns the mounts whose targets are below `path`, not at it.
    fn below<'a>(&'a self, path: &str) -> impl Iterator<Item = &'a Option<Arg>> {
        let folder = format!("{}/", path.trim_end_matches('/'));
        let from = (Bound::Excluded(folder.clone()), Bound::Unbounded);
        self.by_target
            .range(from)
            .take_while(move |(target, _)| target.starts_with(&folder))
            .map(|(_, source)| source)
    }
}

/// Returns the text of an argument, a template's own.
fn written_text(arg: &Arg) -> &str {
    match arg {
        Arg::Template { text, .. } => text,
        _ => arg.text(),
    }
}

/// A command's arguments, as the paths of this machine they name.
struct Mapped<'a> {
    binds: &'a Binds,
    args: Vec<Arg>,
    /// The paths of this machine among `args`.
    host: HashSet<String>,
    /// The words that name nothing of this machine.
    own: HashSet<String>,
    /// The bytes of mounted paths it may still map.
    left: usize,
}

impl Mapped<'_> {
    /// Takes `bytes` from what is left, or returns `None` when too few are.
    fn spend(&mut self, bytes: usize) -> Option<()> {
        self.left = self.left.checked_sub(bytes)?;
        Some(())
    }

    /// Adds `arg`, with the path in it as the path of this machine it names.
    ///
    /// The path is the word, or what follows `=` (`of=/h/x`) or a short
    /// option (`-C/h`). `None` says the bound is passed.
    fn add(&mut self, arg: &Arg) -> Option<()> {
        let text = written_text(arg);
        let (option, path) = text.split_at(path_start(text));
        let Some(absolute) = in_container(path) else {
            if !path.starts_with('-') {
                self.note_own(path);
                self.note_own(text);
                // A finding about a quoted word names it as written.
                self.note_own(arg.text());
            }
            self.args.push(arg.clone());
            return Some(());
        };
        let here = self.binds.on_this_machine(&absolute, arg);
        let mounted = here.is_some();
        let here = here.unwrap_or_else(|| {
            let container = Arg::Known(IN_CONTAINER.to_string());
            let below = absolute.trim_start_matches('/');
            joined(&container, below, text.ends_with('/'), arg)
        });
        if mounted {
            self.spend(here.text().len())?;
            self.host
                .insert(here.text().trim_end_matches('/').to_string());
        }
        self.args.push(if option.is_empty() {
            here
        } else if here.is_unknown() {
            Arg::Unknown(format!("{option}{}", here.text()))
        } else {
            Arg::Known(format!("{option}{}", here.text()))
        });
        Some(())
    }

    /// Notes a word that names nothing of this machine, and its folder.
    fn note_own(&mut self, word: &str) {
        self.own.extend(whole_folder(word).map(str::to_string));
        self.own.insert(word.to_string());
    }

    /// Adds what a recursive delete of `arg` reaches: the mounts below it.
    ///
    /// `rm -rf /` in the container deletes what each mount shows of this
    /// machine.
    fn add_below(&mut self, arg: &Arg) -> Option<()> {
        let Some(mut path) = in_container(written_text(arg)) else {
            return Some(());
        };
        // `/a/*` deletes what `/a` holds.
        if let Some(folder) = path.strip_suffix("/*") {
            path.truncate(folder.len().max(1));
        }
        let binds = self.binds;
        for source in binds.below(&path) {
            let bytes = source.as_ref().map_or(0, |source| source.text().len());
            self.spend(bytes + 1)?;
            if let Some(source) = source {
                self.host
                    .insert(source.text().trim_end_matches('/').to_string());
                self.args.push(source.clone());
            }
        }
        Some(())
    }

    /// Returns whether a finding about `target` is about this machine.
    fn is_host(&self, target: &str) -> bool {
        let target = target.trim_end_matches('/');
        !target.contains(IN_CONTAINER) && (self.host.contains(target) || !self.own.contains(target))
    }
}

/// Returns where the path starts in a word of a command.
///
/// It is after `of=` and `if=`, after the `=` of a long option, and after the
/// letters of a short one. Otherwise it is the word's start.
fn path_start(text: &str) -> usize {
    if text.starts_with("--") || text.starts_with("of=") || text.starts_with("if=") {
        return text.find('=').map_or(0, |at| at + 1);
    }
    let Some(bundle) = text.strip_prefix('-') else {
        return 0;
    };
    bundle
        .find('/')
        .filter(|&at| at > 0 && bundle[..at].chars().all(|c| c.is_ascii_alphabetic()))
        .map_or(0, |at| at + 1)
}

/// Returns which of `args` a program deletes with everything below them.
///
/// They are the operands of `rm -r`, and the folders a `find … -delete`
/// starts in. It takes none when the program stays off other file systems, or
/// when `find` prunes.
fn deleted_whole(key: &str, args: &[Arg]) -> Vec<bool> {
    let given = |word: &str| args.iter().any(|arg| arg.known() == Some(word));
    let mut whole = vec![false; args.len()];
    match key {
        "rm" if has_flag(args, Some('r'), Some("recursive")) || has_flag(args, Some('R'), None) => {
            if !given("--one-file-system") {
                for (slot, arg) in whole.iter_mut().zip(args) {
                    *slot = !arg.text().starts_with('-');
                }
            }
        }
        "find" if given("-delete") && !["-prune", "-xdev", "-mount"].into_iter().any(given) => {
            let starts = args
                .iter()
                .enumerate()
                .skip_while(|(_, arg)| matches!(arg.known(), Some("-H" | "-L" | "-P")))
                .take_while(|(_, arg)| !arg.text().starts_with(['-', '(', '!']));
            for (at, _) in starts {
                whole[at] = true;
            }
        }
        _ => {}
    }
    whole
}

/// Returns `below`, a path under a mount's target, as a path under its `source`.
///
/// It is dynamic when the source or the argument `written` is.
fn joined(source: &Arg, below: &str, slash: bool, written: &Arg) -> Arg {
    let mut path = source.text().to_string();
    if !below.is_empty() {
        path.truncate(path.trim_end_matches(['/', '\\']).len());
        path.push('/');
        path.push_str(below);
    }
    if slash && !path.ends_with('/') {
        path.push('/');
    }
    if source.is_unknown() || written.is_unknown() {
        Arg::Unknown(path)
    } else {
        Arg::Known(path)
    }
}

/// Returns a path of the container from its root, with `.` and `..` applied.
///
/// A relative path is `None`.
fn in_container(text: &str) -> Option<String> {
    if !text.starts_with('/') {
        return None;
    }
    let mut parts = Vec::new();
    for part in text.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    Some(format!("/{}", parts.join("/")))
}

/// Returns a word's text without its quotes.
fn unquoted(text: &str) -> String {
    text.replace(['"', '\''], "")
}

/// Returns the mount the value of `-v` (`SOURCE:TARGET[:OPTIONS]`) makes.
///
/// A value with no target is a volume of the container's own at that path.
/// `ro` mounts it read-only, and podman's `O` keeps its writes in an overlay.
pub(super) fn volume_bind(value: &Arg, folders: FolderWrites) -> Option<Bind> {
    let text = match value.known() {
        Some(text) => text.to_string(),
        None => unquoted(value.text()),
    };
    // A dynamic source may hold a colon of its own (`${X:-/srv}`), so the
    // target is found from the end.
    let split = match value.known() {
        Some(_) => Some(first_field(&text).len()).filter(|end| *end < text.len()),
        None => text.rfind(":/"),
    };
    let Some(end) = split else {
        return in_container(&text).map(|target| Bind {
            target,
            source: None,
        });
    };
    let rest = &text[end + 1..];
    let target = first_field(rest);
    let read_only = rest[target.len()..]
        .trim_start_matches(':')
        .split(',')
        .any(|option| matches!(option, "ro" | "O"));
    let source = volume_source(value, folders)
        .filter(|_| !read_only)
        .map(|source| {
            if source == *value && value.is_unknown() {
                Arg::Unknown(text[..end].to_string())
            } else {
                source
            }
        });
    Some(Bind {
        target: in_container(target)?,
        source,
    })
}

/// Returns the mount the value of `--mount` (`type=bind,source=P,target=T`) makes.
pub(super) fn mount_bind(value: &Arg, folders: FolderWrites) -> Option<Bind> {
    let text = match value.known() {
        Some(text) => text.to_string(),
        None => unquoted(value.text()),
    };
    let mut target = None;
    let mut written_source = None;
    let mut read_only = false;
    for field in csv_fields(&text) {
        let (name, setting) = field.split_once('=').unwrap_or((field.as_str(), ""));
        let setting = setting.trim();
        match name.trim().to_ascii_lowercase().as_str() {
            "target" | "dst" | "destination" => target = in_container(setting),
            "source" | "src" => written_source = Some(setting.to_string()),
            "readonly" | "ro" => {
                read_only = !matches!(setting.to_ascii_lowercase().as_str(), "false" | "0");
            }
            _ => {}
        }
    }
    let source = mount_source(value, folders, MountedBy::Mount)
        .filter(|_| !read_only)
        .and_then(|source| {
            if source == *value && value.is_unknown() {
                written_source.map(Arg::Unknown)
            } else {
                Some(source)
            }
        });
    Some(Bind {
        target: target?,
        source,
    })
}

impl Checker<'_> {
    /// Judges what a container's command does to the paths of this machine it mounts.
    ///
    /// The command is the words after the image, or the program `--entrypoint`
    /// names with them. It is judged when an argument of it names a mounted
    /// path.
    pub(super) fn judge_container_command(
        &mut self,
        unit: &Unit,
        command: &ContainerCommand<'_>,
        binds: &Binds,
    ) {
        if binds.by_target.values().all(Option::is_none) {
            return;
        }
        let mut images = command.images.clone();
        images.sort_unstable();
        images.dedup();
        let written: usize = command.words.iter().map(|word| word.text().len()).sum();
        let mut left = MOST_MAPPED + 4 * written;
        for image in images.into_iter().take(MOST_IMAGES) {
            let mut after = command.words.get(image + 1..).unwrap_or_default();
            // `buildah run CONTAINER -- COMMAND`.
            if after.first().and_then(Arg::known) == Some("--") {
                after = &after[1..];
            }
            let entrypoint = command
                .entrypoint
                .as_ref()
                .filter(|program| program.known() != Some(""));
            let (program, args) = match (entrypoint, after.split_first()) {
                (Some(program), _) => (program, after),
                (None, Some((program, args))) => (program, args),
                (None, None) => continue,
            };
            let mut run = Unit::new(unit.shell, program.clone(), Vec::new(), None);
            run.dir.clone_from(&unit.dir);
            run.standing = unit.standing.clone();
            let Some(key) = run.key() else {
                continue;
            };
            let Some(mapped) = map_args(&key, args, binds, left) else {
                self.add_finding(Rule::Unreadable, "names too many paths to read", None);
                return;
            };
            left = mapped.left;
            if mapped.host.is_empty() {
                continue;
            }
            run.args.clone_from(&mapped.args);
            let mark = self.findings_mark();
            self.judge_file_ops(&run, &key);
            let mut found = self.take_findings_since(mark);
            found.retain(|finding| {
                finding
                    .target
                    .as_deref()
                    .is_none_or(|target| mapped.is_host(target))
            });
            self.found.extend(found);
        }
    }
}

/// Returns the arguments `args` of the program `key`, mapped by `binds`.
///
/// `None` says they take more than `left` bytes of mounted paths.
fn map_args<'a>(key: &str, args: &[Arg], binds: &'a Binds, left: usize) -> Option<Mapped<'a>> {
    let mut mapped = Mapped {
        binds,
        args: Vec::new(),
        host: HashSet::new(),
        // What a program reads or writes when it is given no path.
        own: HashSet::from([".".to_string()]),
        left,
    };
    // A `sed` script may start with `/`; only its files are paths.
    let files: Option<HashSet<*const Arg>> = matches!(key, "sed" | "gsed").then(|| {
        sed_files(args)
            .into_iter()
            .map(std::ptr::from_ref)
            .collect()
    });
    for (arg, whole) in args.iter().zip(deleted_whole(key, args)) {
        let script = files.as_ref().is_some_and(|files| {
            !arg.text().starts_with('-') && !files.contains(&std::ptr::from_ref(arg))
        });
        if script {
            mapped.args.push(arg.clone());
            continue;
        }
        mapped.add(arg)?;
        if whole {
            mapped.add_below(arg)?;
        }
    }
    Some(mapped)
}
