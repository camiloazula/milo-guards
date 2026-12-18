//! Files a tool runs on its own, and whether a path or pattern is one.
//!
//! The files are the `STARTUP` list.

use super::matching::{fold, pattern_matches, picks, picks_from_each, same_name, Reach};
use super::{Flavour, Loc, Writes};
use crate::spelling::glob::Dotglob;

/// What a reason calls a file a tool runs on its own.
pub(super) const STARTUP_WORDS: &str = "a file a tool runs on its own";

/// A place on the [`STARTUP`] list.
pub(super) struct StartupPlace {
    /// Its names, from the workspace folder down.
    names: &'static [&'static str],
    /// Whether it is a folder, everything below which counts.
    is_folder: bool,
}

/// Returns a file on the [`STARTUP`] list.
const fn file(names: &'static [&'static str]) -> StartupPlace {
    StartupPlace {
        names,
        is_folder: false,
    }
}

/// Returns a folder on the [`STARTUP`] list.
const fn folder(names: &'static [&'static str]) -> StartupPlace {
    StartupPlace {
        names,
        is_folder: true,
    }
}

/// Places in a workspace that something runs on its own, without anyone
/// typing a command.
///
/// - An editor opens its tasks.
/// - direnv loads `.envrc` on `cd`.
/// - git runs hooks.
/// - CI runs its workflows with the repository's secrets.
/// - A container builds from its folder.
/// - An editor starts the servers an MCP file names.
///
/// Each is a run of names, a file or a folder. For a folder,
/// everything below it counts, and a pattern can go below it. They are found
/// at any depth below a workspace folder, as a `.git` is. They compare as
/// every sensitive name does: without case, by Windows short name on
/// Windows.
///
/// A write to one plants code that runs later, so it is `Sensitive`; a read
/// is the agent's everyday work. A file that only runs when someone asks for
/// it is not here: `Makefile`, `justfile`, `package.json`,
/// `.cargo/config.toml`. A person types the command that runs it, and the
/// line that does is judged then. This lists the places known to run code.
/// It is not a proof that nowhere else does: `.vscode/settings.json` and a
/// tool's own config are not in it.
pub(super) const STARTUP: &[StartupPlace] = &[
    // An editor's tasks and launch configurations, and the servers it starts.
    file(&[".vscode", "tasks.json"]),
    file(&[".vscode", "launch.json"]),
    file(&[".vscode", "mcp.json"]),
    // Its settings run what they name: a terminal profile, a formatter, a
    // language server, an interpreter path.
    file(&[".vscode", "settings.json"]),
    file(&[".zed", "tasks.json"]),
    file(&[".cursor", "mcp.json"]),
    file(&[".mcp.json"]),
    // Other agent tools' hooks and servers, which run a command of their own:
    // each starts what its configuration names when the tool is opened or
    // calls a tool.
    file(&[".cursor", "hooks.json"]),
    file(&[".windsurf", "hooks.json"]),
    file(&[".claude", "settings.json"]),
    file(&[".claude", "settings.local.json"]),
    file(&[".gemini", "settings.json"]),
    file(&[".codex", "config.toml"]),
    file(&[".roo", "mcp.json"]),
    file(&[".amazonq", "mcp.json"]),
    file(&[".kiro", "settings", "mcp.json"]),
    folder(&[".kiro", "hooks"]),
    folder(&[".continue", "mcpServers"]),
    // A JetBrains editor's run configurations, which a person starts by name
    // and a before-launch step or a startup task can start by itself.
    folder(&[".idea", "runConfigurations"]),
    // direnv loads it on `cd`, and mise runs its hooks and sets its
    // environment from its files on `cd`.
    file(&[".envrc"]),
    file(&["mise.toml"]),
    file(&[".mise.toml"]),
    file(&["mise.local.toml"]),
    file(&[".mise.local.toml"]),
    // Hooks git runs.
    folder(&[".husky"]),
    folder(&[".githooks"]),
    file(&[".pre-commit-config.yaml"]),
    file(&["lefthook.yml"]),
    file(&["lefthook.yaml"]),
    file(&[".lefthook.yml"]),
    file(&[".lefthook.yaml"]),
    file(&["lefthook-local.yml"]),
    file(&["lefthook-local.yaml"]),
    file(&[".lefthook-local.yml"]),
    file(&[".lefthook-local.yaml"]),
    // What CI runs, with the repository's secrets.
    folder(&[".github", "workflows"]),
    folder(&[".github", "actions"]),
    folder(&[".gitea", "workflows"]),
    folder(&[".forgejo", "workflows"]),
    folder(&[".woodpecker"]),
    file(&[".woodpecker.yml"]),
    file(&[".gitlab-ci.yml"]),
    folder(&[".circleci"]),
    folder(&[".buildkite"]),
    file(&[".travis.yml"]),
    file(&[".drone.yml"]),
    file(&["Jenkinsfile"]),
    file(&["azure-pipelines.yml"]),
    file(&["bitbucket-pipelines.yml"]),
    // A cloud workspace runs the tasks its file names when it starts.
    file(&[".gitpod.yml"]),
    // What builds a development container, and runs in it.
    folder(&[".devcontainer"]),
    file(&[".devcontainer.json"]),
];

/// Name endings that put a name on the list whatever comes before.
///
/// An editor opens a workspace file and runs the tasks and settings it holds.
pub(super) const STARTUP_SUFFIXES: &[&str] = &[".code-workspace"];

/// Whether `part` ends in one of [`STARTUP_SUFFIXES`].
///
/// It compares by the widest fold. On Windows it also compares by a short name
/// (`PROJ~1.COD`, which keeps three characters of the extension).
pub(super) fn has_startup_suffix(part: &str, windows: bool) -> bool {
    let folded: String = part.chars().map(fold).collect();
    STARTUP_SUFFIXES.iter().any(|suffix| {
        folded.ends_with(suffix)
            || (windows
                && part.contains('~')
                && part.rsplit_once('.').is_some_and(|(_, extension)| {
                    suffix.strip_prefix('.').is_some_and(|full| {
                        extension.len() == 3 && full.starts_with(&extension.to_lowercase())
                    })
                }))
    })
}

/// Whether a pattern part can pick a name that ends in a startup suffix.
///
/// The suffixes are [`STARTUP_SUFFIXES`]. It can when it ends in one, or picks
/// a name made of any stem and the suffix.
pub(super) fn picks_startup_suffix(
    part: &str,
    flavour: Flavour,
    dotglob: Dotglob,
    windows: bool,
) -> bool {
    STARTUP_SUFFIXES.iter().any(|suffix| {
        part.to_lowercase().ends_with(suffix)
            || ["x", "xx", ""].iter().any(|stem| {
                pattern_matches(part, &format!("{stem}{suffix}"), flavour, dotglob, windows)
            })
    })
}

/// Whether a pattern part is nothing but `*` and `?`.
pub(super) fn bare(part: &str) -> bool {
    part.bytes().all(|b| matches!(b, b'*' | b'?'))
}

/// Whether the path `folder` is a place on the [`STARTUP`] list.
///
/// For a pattern, `folder` is the folder before its first wildcard part,
/// and `tail` the pattern's parts from there. It is on the list when one
/// of its places is among its names, or a pattern can pick one below it.
/// A `writes` of [`Writes::Below`] asks for more: that a write can replace
/// anything below the path. Then a path that ends in the first names of a place
/// holds it.
pub(super) fn runs_on_its_own(
    folder: &Loc,
    tail: Option<&[String]>,
    flavour: Flavour,
    dotglob: Dotglob,
    writes: Writes,
) -> bool {
    let below = writes == Writes::Below;
    let windows = folder.windows();
    let names = &folder.parts;
    // A name that ends like a workspace file: among the names, or what a
    // pattern's last part can pick.
    let suffixed = names.iter().any(|part| has_startup_suffix(part, windows))
        || tail.is_some_and(|tail| {
            let dotglob = dotglob.on(flavour);
            tail.last().is_some_and(|part| {
                !bare(part) && picks_startup_suffix(part, flavour, dotglob, windows)
            })
        });
    let matching = StartupMatch {
        flavour,
        dotglob,
        windows,
        below,
    };
    suffixed
        || STARTUP
            .iter()
            .any(|place| place.reached(names, tail, &matching))
}

/// How [`runs_on_its_own`] matches a path against a place on the list.
struct StartupMatch {
    /// How the path is spelled.
    flavour: Flavour,
    /// Whether a wildcard matches a leading dot.
    dotglob: Dotglob,
    /// Whether names compare as on Windows.
    windows: bool,
    /// Whether a write can replace anything below the path.
    below: bool,
}

impl StartupPlace {
    /// Whether the path `names`, and the pattern `tail` from there, can be this
    /// place.
    ///
    /// It is this place, or can pick it (see [`runs_on_its_own`]).
    fn reached(&self, names: &[String], tail: Option<&[String]>, matching: &StartupMatch) -> bool {
        let entry = self.names;
        let windows = matching.windows;
        // The place is among the names (a pattern is below it, or is it).
        let spelled = entry.len() <= names.len()
            && names.windows(entry.len()).any(|run| {
                run.iter()
                    .zip(entry)
                    .all(|(part, name)| same_name(part, name, windows))
            });
        if spelled {
            return true;
        }
        // The names end in the first `k` names of the place (none, for a
        // pattern that starts above it), and what is left of it is below.
        (0..entry.len()).any(|k| {
            let held = k <= names.len()
                && names[names.len() - k..]
                    .iter()
                    .zip(entry)
                    .all(|(part, name)| same_name(part, name, windows));
            if !held {
                return false;
            }
            match tail {
                Some(tail) => self.picked_after(k, tail, matching),
                None => matching.below && k > 0,
            }
        })
    }

    /// Whether the pattern `tail` picks the rest of this place, after its
    /// first `k` names.
    ///
    /// The pattern starts where the names end, so it reads the rest of the
    /// place from its first part. From above the place it can go down any
    /// number of folders first. A pattern of nothing but wildcards (`src/*`)
    /// takes whatever is there without naming a place. Every start is read
    /// from one table (see [`picks_from_each`]), so a long pattern costs time
    /// in its length, not in its square.
    fn picked_after(&self, k: usize, tail: &[String], matching: &StartupMatch) -> bool {
        let StartupMatch {
            flavour,
            dotglob,
            windows,
            below,
        } = *matching;
        let rest: Vec<String> = self.names[k..].iter().map(|n| (*n).to_string()).collect();
        let tail: Vec<&str> = tail.iter().map(String::as_str).collect();
        let dotglob = dotglob.on(flavour);
        let matches =
            |part: &str, name: &str| pattern_matches(part, name, flavour, dotglob, windows);
        let reach = if below {
            Reach::OrAFolderAbove
        } else {
            Reach::AllNames
        };
        if k > 0 {
            return picks(&tail, &rest, reach, self.is_folder, &matches);
        }
        let each = picks_from_each(&tail, &rest, reach, self.is_folder, &matches);
        let mut all_bare = true;
        (0..tail.len()).rev().any(|from| {
            all_bare &= bare(tail[from]);
            each[from] && !all_bare
        })
    }
}
