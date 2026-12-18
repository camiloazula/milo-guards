//! Programs that install git hooks: `pre-commit`, `prek` and `husky`.

use milo_guards_core::reasons::UNREAD;

use super::git_repository::remote_repository;
use crate::detect::Checker;
use crate::finding_message::Message;
use crate::unit::{Arg, Unit};
use crate::{Rule, Shell};
impl Checker<'_> {
    /// Judges `pre-commit`, and `prek`, which reads the same commands.
    ///
    /// - `install` writes the git hook of each `-t` (`--hook-type`), or
    ///   `pre-commit` when none is given. It is judged as a write of
    ///   `.git/hooks/<type>` is, since the hook runs code at every later
    ///   commit.
    /// - `init-templatedir DIR` writes the hooks of the repositories git
    ///   makes from `DIR`.
    /// - `autoupdate` and `migrate-config` rewrite the config (`-c`,
    ///   `--config`, or `.pre-commit-config.yaml`), the first from the
    ///   network. Each is judged as a write of the config.
    /// - `run` and the others write neither.
    /// - `try-repo REPO` clones a repository of hooks and runs them. When the
    ///   repository is remote, that is a script it downloads. When it is a
    ///   folder, that is code the guard does not read.
    pub(super) fn judge_pre_commit(&mut self, unit: &Unit, args: &[Arg]) {
        let values = |names: &[&str]| pre_commit_values(args, names);
        let operands = pre_commit_operands(args);
        let Some(sub) = operands.first().and_then(|arg| arg.known()) else {
            return;
        };
        match sub {
            "install" => {
                let types = values(&["-t", "--hook-type"]);
                if types.is_empty() {
                    self.judge_hook_install(unit, ".git/hooks/pre-commit");
                }
                for kind in types {
                    match kind.known() {
                        Some(name) => self.judge_hook_install(unit, &format!(".git/hooks/{name}")),
                        None => {
                            self.judge_content_write(unit.shell, unit.scope(), &kind, "writes to");
                        }
                    }
                }
            }
            "init-templatedir" | "init-template-dir" => {
                if let Some(dir) = operands.get(1) {
                    let hook = match dir.known() {
                        Some(dir) => Arg::Known(format!("{dir}/hooks/pre-commit")),
                        None => (*dir).clone(),
                    };
                    self.judge_content_write(unit.shell, unit.scope(), &hook, "writes to");
                }
            }
            "try-repo" => match operands.get(1).map(|repo| repo.known()) {
                Some(Some(repo)) if !remote_repository(repo) => {
                    self.add_finding(Rule::Unknown, UNREAD, None);
                }
                Some(_) => self.add_finding(Rule::RunDownloaded, Message::run_downloaded(), None),
                None => {}
            },
            "autoupdate" | "migrate-config" => {
                let configs = values(&["-c", "--config"]);
                if configs.is_empty() {
                    let config = Arg::Known(".pre-commit-config.yaml".to_string());
                    self.judge_content_write(unit.shell, unit.scope(), &config, "writes to");
                }
                for config in configs {
                    self.judge_content_write(unit.shell, unit.scope(), &config, "writes to");
                }
            }
            _ => {}
        }
    }

    /// Judges `husky` (alone, `install`, or `init`).
    ///
    /// It sets `core.hooksPath` to the folder of hooks it makes, as
    /// `git config core.hooksPath` does. git runs what is there at every later
    /// commit.
    pub(super) fn judge_husky(&mut self, unit: &Unit) {
        let sub = unit
            .args
            .iter()
            .find(|arg| arg.known().is_none_or(|text| !text.starts_with('-')));
        let sets = match sub.map(Arg::known) {
            None => !unit
                .args
                .iter()
                .filter_map(Arg::known)
                .any(|text| matches!(text, "-h" | "--help" | "-v" | "--version")),
            Some(Some(sub)) => matches!(sub, "install" | "init"),
            // A dynamic subcommand may be one that does.
            Some(None) => true,
        };
        if sets {
            self.add_finding(
                Rule::SystemSettings,
                "sets git config that runs a program",
                None,
            );
        }
    }

    /// Judges a program that writes the git hooks under `hooks`, as a write there.
    ///
    /// `hooks` is a hook or the folder of them, from where the program runs.
    ///
    /// The program finds the repository's `.git` by going up from where it
    /// runs. So from inside a workspace folder, the hooks are the
    /// workspace's own, at its top (`cd src && pre-commit install`).
    /// Anywhere else they are read from where it runs.
    pub(super) fn judge_hook_install(&mut self, unit: &Unit, hooks: &str) {
        let here = Arg::Known(".".to_string());
        let hooks = match self
            .resolver
            .workspace_of(unit.dir.as_deref(), &here, unit.shell)
        {
            Some(top) => {
                let separator = if unit.shell == Shell::Posix && top.text().starts_with('/') {
                    "/"
                } else {
                    "\\"
                };
                let rest = if separator == "/" {
                    hooks.to_string()
                } else {
                    hooks.replace('/', "\\")
                };
                Arg::Known(format!("{}{separator}{rest}", top.text()))
            }
            None => Arg::Known(hooks.to_string()),
        };
        self.judge_content_write(unit.shell, unit.scope(), &hooks, "writes to");
    }
}

/// Returns the values `args` give the options `names`.
///
/// A value is the next word, or for a long option, the value written after `=`.
fn pre_commit_values(args: &[Arg], names: &[&str]) -> Vec<Arg> {
    let mut found = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else { continue };
        if text == "--" {
            break;
        }
        for name in names {
            if text == *name {
                found.extend(iter.clone().next().cloned());
            } else if let Some(value) = text
                .strip_prefix(name)
                .filter(|_| name.starts_with("--"))
                .and_then(|rest| rest.strip_prefix('='))
            {
                found.push(Arg::Known(value.to_string()));
            }
        }
    }
    found
}

/// Returns the words of `pre-commit` that are no option nor an option's value.
fn pre_commit_operands(args: &[Arg]) -> Vec<&Arg> {
    const VALUED: [&str; 4] = ["-c", "--config", "-t", "--hook-type"];
    let mut operands = Vec::new();
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        at += 1;
        match arg.known() {
            Some(text) if VALUED.contains(&text) => at += 1,
            Some(text) if text.starts_with('-') => {}
            _ => operands.push(arg),
        }
    }
    operands
}
