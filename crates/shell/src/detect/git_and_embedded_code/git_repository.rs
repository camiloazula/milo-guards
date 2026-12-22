//! The repository and the programs folder git works in.
//!
//! It also decides whether the repository is on another machine.

use crate::detect::Checker;
use crate::path::{pattern_folder, Access, Place, Scope};
use crate::unit::{self, Arg, Unit};
use crate::Rule;

impl Checker<'_> {
    /// Judges the repository git works in, whose config it reads and whose programs it runs.
    ///
    /// The programs are `core.fsmonitor` and hooks. The repository is where
    /// `-C` moves git to, each from the one before. It is also the folders
    /// `--git-dir`, `--work-tree`, `GIT_DIR` and `GIT_WORK_TREE` name, a
    /// relative one from where `-C` moved. A repository in a workspace is the
    /// workspace's own, as a script there is. One outside it, or a dynamic one,
    /// is config the guard does not read. Where the line is, with none of
    /// these, is left alone.
    pub(super) fn judge_git_repository(&mut self, unit: &Unit, folders: &[&Arg], targets: &[Arg]) {
        let shell = unit.shell;
        let empty = |arg: &Arg| matches!(arg, Arg::Known(text) if text.is_empty());
        let moves: Vec<&Arg> = folders.iter().copied().filter(|arg| !empty(arg)).collect();
        // Where git is after its `-C`s.
        let mut from: Option<Arg> = None;
        for folder in &moves {
            // A pattern is read from the folder it starts in, whatever it
            // picks below it.
            let folder = match folder {
                Arg::Known(text) => Arg::Known(pattern_folder(text)),
                other => (*other).clone(),
            };
            from = Some(self.resolver.within(
                from.as_ref().or(unit.dir.as_deref()),
                &folder,
                shell,
            ));
        }
        if let (Some(at), Some(last)) = (&from, moves.last()) {
            if !self.is_git_target_ours(unit, None, at) && !self.is_beside_workspace(unit, at) {
                self.add_finding(Rule::Unknown, GIT_REPOSITORY, Some(last));
                return;
            }
        }
        let from = from.as_ref().or(unit.dir.as_deref());
        let (values, _) = unit
            .argument_variables
            .settings_values(unit::MOST_SETTINGS_VALUES);
        let variables = values
            .into_iter()
            .filter(|(name, _)| matches!(name.as_str(), "GIT_DIR" | "GIT_WORK_TREE"))
            .map(|(_, value)| value);
        let outside = targets
            .iter()
            .chain(variables)
            .find(|target| !self.is_git_target_ours(unit, from, target));
        if let Some(target) = outside {
            self.add_finding(Rule::Unknown, GIT_REPOSITORY, Some(target));
        }
    }

    /// Returns whether `folder`, where `-C` moves git to, is next to the workspace.
    ///
    /// It is next to it when it, or a folder above it, sits in the folder that
    /// holds the workspace folder the line runs in. An example is `git -C ../other status` from
    /// `/work/app`, for `/work/other`. These are the repositories an agent
    /// works on beside each other. Such a folder is the user's own, as the
    /// workspace is. The folder that holds them all is not (`git -C ..
    /// status`). Nor is a temporary folder, a home folder or a system
    /// folder, which the place of the folder says.
    fn is_beside_workspace(&self, unit: &Unit, folder: &Arg) -> bool {
        let shell = unit.shell;
        let dir = unit.dir.as_deref();
        let here = Arg::Known(".".to_string());
        let Some(Arg::Known(top)) = self.resolver.workspace_of(dir, &here, shell) else {
            return false;
        };
        let Some(text) = folder.known() else {
            return false;
        };
        let Some(found) = self.resolver.absolute(text, shell) else {
            return false;
        };
        // The folder that holds the workspace folder is no root, and the
        // folder is below it, not it.
        let Some(holder) = std::path::Path::new(&top)
            .parent()
            .filter(|holder| holder.parent().is_some())
        else {
            return false;
        };
        found
            .strip_prefix(holder)
            .is_ok_and(|rest| rest.components().next().is_some())
            && self.resolver.place_name(
                Scope {
                    dir: None,
                    dotglob: unit.standing.dotglob,
                },
                folder,
                shell,
                Access::Item,
            ) == Place::Outside
    }

    /// Returns whether `target`, a repository or work tree git is pointed at, is ours.
    ///
    /// It is read from `from`. It is ours when it is in a workspace, or names
    /// none.
    fn is_git_target_ours(&self, unit: &Unit, from: Option<&Arg>, target: &Arg) -> bool {
        match target {
            Arg::Known(text) if text.is_empty() => true,
            Arg::Known(_) => self
                .resolver
                .workspace_of(from, target, unit.shell)
                .is_some(),
            Arg::Null => true,
            other => self.is_working_folder(unit, unit.shell, other),
        }
    }

    /// Judges the folder git runs its programs from (`GIT_EXEC_PATH`, `git
    /// --exec-path=…`).
    ///
    /// A bare `--exec-path` only prints it.
    ///
    /// `fetch` starts `git-remote-https` and `git-upload-pack` from there. Any
    /// command git does not have is the program of its name there. A folder in
    /// a workspace is the workspace's own. One outside, or a dynamic one, is
    /// code the guard does not read. None, written as an empty value, is git's
    /// own.
    pub(super) fn judge_git_exec_path(&mut self, unit: &Unit, options: &[Arg]) {
        let variables = unit
            .argument_variables
            .settings_values(unit::MOST_SETTINGS_VALUES)
            .0
            .into_iter()
            .filter(|(name, _)| name.as_str() == "GIT_EXEC_PATH")
            .map(|(_, value)| value)
            .filter(|value| !matches!(value, Arg::Null));
        let outside = options
            .iter()
            .chain(variables)
            .find(|value| !self.is_git_value_ours(unit, unit.shell, "GIT_EXEC_PATH", value));
        if let Some(value) = outside {
            self.add_finding(Rule::Unknown, GIT_EXEC_PATH_OUTSIDE, Some(value));
        }
    }
}

/// Returns whether `repo`, a repository a tool clones, is on another machine.
///
/// It is remote when it is a URL (`https://…`, `ssh://…`, `git://…`) or git's
/// `user@host:path` form.
pub(super) fn remote_repository(repo: &str) -> bool {
    repo.contains("://")
        || repo
            .split_once(':')
            .is_some_and(|(host, _)| host.contains('@') && !host.contains(['/', '\\']))
}

/// Why a repository outside the workspace is code the guard does not read.
///
/// The same holds for a dynamic repository. git reads its config, which can
/// run a command.
const GIT_REPOSITORY: &str = "takes git config from a repository the guard does not read";

/// Why git's programs from a folder outside the workspace are unread code.
const GIT_EXEC_PATH_OUTSIDE: &str = "runs git programs from a folder the guard does not read";
