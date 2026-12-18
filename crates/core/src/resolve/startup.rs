//! The files a tool runs on its own (the `STARTUP` list) and the test of
//! whether a path or a pattern is one.

use super::matching::{fold, pattern_matches, picks, picks_from_each, same_name, Reach};
use super::{Flavour, Loc};
use crate::spelling::glob::Dotglob;

/// What a reason calls a file a tool runs on its own.
pub(super) const STARTUP_WORDS: &str = "a file a tool runs on its own";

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
/// Each is a run of names and whether it is a folder. For a folder,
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
pub(super) const STARTUP: &[(&[&str], bool)] = &[
    // An editor's tasks and launch configurations, and the servers it starts.
    (&[".vscode", "tasks.json"], false),
    (&[".vscode", "launch.json"], false),
    (&[".vscode", "mcp.json"], false),
    // Its settings run what they name: a terminal profile, a formatter, a
    // language server, an interpreter path.
    (&[".vscode", "settings.json"], false),
    (&[".zed", "tasks.json"], false),
    (&[".cursor", "mcp.json"], false),
    (&[".mcp.json"], false),
    // Other agent tools' hooks and servers, which run a command of their own:
    // each starts what its configuration names when the tool is opened or
    // calls a tool.
    (&[".cursor", "hooks.json"], false),
    (&[".windsurf", "hooks.json"], false),
    (&[".claude", "settings.json"], false),
    (&[".claude", "settings.local.json"], false),
    (&[".gemini", "settings.json"], false),
    (&[".codex", "config.toml"], false),
    (&[".roo", "mcp.json"], false),
    (&[".amazonq", "mcp.json"], false),
    (&[".kiro", "settings", "mcp.json"], false),
    (&[".kiro", "hooks"], true),
    (&[".continue", "mcpServers"], true),
    // A JetBrains editor's run configurations, which a person starts by name
    // and a before-launch step or a startup task can start by itself.
    (&[".idea", "runConfigurations"], true),
    // direnv loads it on `cd`, and mise runs its hooks and sets its
    // environment from its files on `cd`.
    (&[".envrc"], false),
    (&["mise.toml"], false),
    (&[".mise.toml"], false),
    (&["mise.local.toml"], false),
    (&[".mise.local.toml"], false),
    // Hooks git runs.
    (&[".husky"], true),
    (&[".githooks"], true),
    (&[".pre-commit-config.yaml"], false),
    (&["lefthook.yml"], false),
    (&["lefthook.yaml"], false),
    (&[".lefthook.yml"], false),
    (&[".lefthook.yaml"], false),
    (&["lefthook-local.yml"], false),
    (&["lefthook-local.yaml"], false),
    (&[".lefthook-local.yml"], false),
    (&[".lefthook-local.yaml"], false),
    // What CI runs, with the repository's secrets.
    (&[".github", "workflows"], true),
    (&[".github", "actions"], true),
    (&[".gitea", "workflows"], true),
    (&[".forgejo", "workflows"], true),
    (&[".woodpecker"], true),
    (&[".woodpecker.yml"], false),
    (&[".gitlab-ci.yml"], false),
    (&[".circleci"], true),
    (&[".buildkite"], true),
    (&[".travis.yml"], false),
    (&[".drone.yml"], false),
    (&["Jenkinsfile"], false),
    (&["azure-pipelines.yml"], false),
    (&["bitbucket-pipelines.yml"], false),
    // A cloud workspace runs the tasks its file names when it starts.
    (&[".gitpod.yml"], false),
    // What builds a development container, and runs in it.
    (&[".devcontainer"], true),
    (&[".devcontainer.json"], false),
];

/// Names that end like this are on the list whatever comes before: an editor
/// opens a workspace file and runs the tasks and settings it holds.
pub(super) const STARTUP_SUFFIXES: &[&str] = &[".code-workspace"];

/// Whether `part` is a name that ends in one of [`STARTUP_SUFFIXES`], by the
/// widest fold; on Windows also by a short name (`PROJ~1.COD`, which keeps
/// three characters of the extension).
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

/// Whether a pattern part can pick a name that ends in one of
/// [`STARTUP_SUFFIXES`]: it ends in one, or it picks a name made of any stem
/// and the suffix.
pub(super) fn picks_startup_suffix(
    part: &str,
    flavour: Flavour,
    hidden: Dotglob,
    windows: bool,
) -> bool {
    STARTUP_SUFFIXES.iter().any(|suffix| {
        part.to_lowercase().ends_with(suffix)
            || ["x", "xx", ""].iter().any(|stem| {
                pattern_matches(part, &format!("{stem}{suffix}"), flavour, hidden, windows)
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
/// The flag `below` asks for more: that a write can replace anything
/// below the path. Then a path that ends in the first names of a place
/// holds it.
pub(super) fn runs_on_its_own(
    folder: &Loc,
    tail: Option<&[String]>,
    flavour: Flavour,
    hidden: Dotglob,
    below: bool,
) -> bool {
    let windows = folder.windows();
    let names = &folder.parts;
    // A name that ends like a workspace file: among the names, or what a
    // pattern's last part can pick.
    let suffixed = names.iter().any(|part| has_startup_suffix(part, windows))
        || tail.is_some_and(|tail| {
            let hidden = hidden.on(flavour);
            tail.last().is_some_and(|part| {
                !bare(part) && picks_startup_suffix(part, flavour, hidden, windows)
            })
        });
    suffixed
        || STARTUP.iter().any(|(entry, is_folder)| {
            // The place is among the names (a pattern is below it, or is it).
            let spelled = entry.len() <= names.len()
                && names.windows(entry.len()).any(|run| {
                    run.iter()
                        .zip(*entry)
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
                        .zip(*entry)
                        .all(|(part, name)| same_name(part, name, windows));
                if !held {
                    return false;
                }
                match tail {
                    Some(tail) => {
                        let rest: Vec<String> =
                            entry[k..].iter().map(|n| (*n).to_string()).collect();
                        let tail: Vec<&str> = tail.iter().map(String::as_str).collect();
                        let hidden = hidden.on(flavour);
                        let matches = |part: &str, name: &str| {
                            pattern_matches(part, name, flavour, hidden, windows)
                        };
                        // The pattern starts where the names end, so it reads the
                        // rest of the place from its first part. From above the
                        // place it can go down any number of folders first. A
                        // pattern of nothing but wildcards (`src/*`) takes
                        // whatever is there without naming a place.
                        // Every start is read from one table (see
                        // [`picks_from_each`]), so a long pattern costs time
                        // in its length, not in its square.
                        let reach = if below {
                            Reach::OrAFolderAbove
                        } else {
                            Reach::AllNames
                        };
                        if k > 0 {
                            return picks(&tail, &rest, reach, *is_folder, &matches);
                        }
                        let each = picks_from_each(&tail, &rest, reach, *is_folder, &matches);
                        let mut all_bare = true;
                        (0..tail.len()).rev().any(|from| {
                            all_bare &= bare(tail[from]);
                            each[from] && !all_bare
                        })
                    }
                    None => below && k > 0,
                }
            })
        })
}
