//! What a container's command does to the paths of this machine it mounts.
//!
//! An argument at or below a mount's target names a file of this machine. The
//! command is judged by the file rules, with each such argument as the path it
//! is here (`docker run -v ~:/h alpine rm -rf /h` deletes your home
//! directory). Other arguments are the container's own. A script the command
//! hands a shell (`sh -c`) and a path relative to its folder (`-w`) are not
//! read.

use std::collections::HashMap;

use super::mounts::{csv_fields, first_field, mount_source, volume_source, MountedBy};
use super::FolderWrites;
use crate::detect::Checker;
use crate::unit::{Arg, Unit};

/// The most words of one line judged as the image before a command.
///
/// An option read both with a value and without one gives more than one.
const MOST_IMAGES: usize = 8;

/// The most parts of a path a target is looked for in.
///
/// A real target has a few. The bound keeps a long path linear to look up.
const MOST_PARTS: usize = 64;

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
    by_target: HashMap<String, Option<Arg>>,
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

    /// Returns `arg` as the path of this machine it names, if any.
    ///
    /// The mount with the longest target at or above it decides.
    fn on_this_machine(&self, arg: &Arg) -> Option<Arg> {
        let text = match arg {
            Arg::Template { text, .. } => text,
            _ => arg.text(),
        };
        let path = in_container(text)?;
        // The folders from the root down to the path, then the path.
        let ends = std::iter::once(1)
            .chain(path.match_indices('/').skip(1).map(|(at, _)| at))
            .chain((path.len() > 1).then_some(path.len()))
            .take(MOST_PARTS);
        let (end, source) = ends
            .filter_map(|end| self.by_target.get(&path[..end]).map(|source| (end, source)))
            .last()?;
        let below = path[end..].trim_start_matches('/');
        source
            .as_ref()
            .map(|source| joined(source, below, text.ends_with('/'), arg))
    }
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
    /// names with them. It is judged with its options and the arguments that
    /// name a mounted path, when it has any of those.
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
            let mut mounted = false;
            let args: Vec<Arg> = args
                .iter()
                .filter_map(|arg| {
                    if arg.text().starts_with('-') {
                        return Some(arg.clone());
                    }
                    let here = binds.on_this_machine(arg);
                    mounted |= here.is_some();
                    here
                })
                .collect();
            if !mounted {
                continue;
            }
            let mut run = Unit::new(unit.shell, program.clone(), args, None);
            run.dir.clone_from(&unit.dir);
            run.standing = unit.standing.clone();
            if let Some(key) = run.key() {
                self.judge_file_ops(&run, &key);
            }
        }
    }
}
