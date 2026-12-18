//! A database client run in a container or on another machine.
//!
//! The commands read are `docker exec`, `kubectl exec` and `ssh`.

use super::{is_option, BEHIND, MAX_BEHIND, REMOTE_UNKNOWN};
use crate::detect::{resources, Checker};
use crate::unit::{self, Arg, OptionArgs, OptionSpec, Unit};
use crate::{Purpose, Rule, Shell};
use std::rc::Rc;

/// The engine whose `exec` runs a command in a container.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ExecEngine {
    /// Marks `podman`, whose `-l` (`--latest`) names no container.
    Podman,
    /// Any other, which reads no `--latest`.
    Other,
}

impl Checker<'_> {
    /// Judges `docker exec CONTAINER COMMAND…` and its kin.
    ///
    /// The kin are `docker container exec` and `docker compose exec`. The command
    /// runs in the container.
    pub(super) fn judge_engine_exec(&mut self, at: usize, unit: &Unit, args: &[Arg]) {
        let Some((command, rest)) = resources::command(args, resources::ENGINE_VALUES) else {
            return;
        };
        // `podman exec --latest` runs in the container made last, and names
        // none.
        let engine = if unit.key().as_deref() == Some("podman") {
            ExecEngine::Podman
        } else {
            ExecEngine::Other
        };
        match command.known() {
            Some("exec") => self.judge_container_exec(at, rest, EXEC_VALUES, engine),
            Some("container") => {
                if let Some((sub, rest)) = resources::command(rest, &[]) {
                    if sub.known() == Some("exec") {
                        self.judge_container_exec(at, rest, EXEC_VALUES, engine);
                    }
                }
            }
            Some("compose") => self.judge_compose_exec(at, rest),
            _ => {}
        }
    }

    /// Judges `docker-compose exec SERVICE COMMAND…`.
    pub(super) fn judge_compose_exec(&mut self, at: usize, args: &[Arg]) {
        let Some((command, rest)) = resources::command(args, resources::COMPOSE_VALUES) else {
            return;
        };
        if command.known() == Some("exec") {
            self.judge_container_exec(at, rest, COMPOSE_EXEC_VALUES, ExecEngine::Other);
        }
    }

    /// Judges the command after the container of an `exec`.
    ///
    /// The options of the `exec` end at the container. With `podman`'s `-l`
    /// (`--latest`) there is no container, and the command starts after the
    /// options.
    fn judge_container_exec(
        &mut self,
        at: usize,
        args: &[Arg],
        values: &[&str],
        engine: ExecEngine,
    ) {
        let latest = latest_start(args, values).filter(|_| engine == ExecEngine::Podman);
        if let Some(start) = latest {
            self.judge_remote_command(at, args.get(start..).unwrap_or_default());
        } else if let Some((_, command)) = resources::command(args, values) {
            self.judge_remote_command(at, command);
        }
    }

    /// Judges `kubectl exec POD -- COMMAND…` and `oc exec`.
    pub(super) fn judge_kube_exec(&mut self, at: usize, args: &[Arg]) {
        let Some((command, rest)) = resources::command(args, resources::KUBECTL_VALUES) else {
            return;
        };
        if command.known() != Some("exec") {
            return;
        }
        if let Some(dash) = rest.iter().position(|arg| arg.known() == Some("--")) {
            self.judge_remote_command(at, rest.get(dash + 1..).unwrap_or_default());
            return;
        }
        // The old form, with no `--`: the pod, then the command.
        let values = [resources::KUBECTL_VALUES, &["-c", "--container"]].concat();
        let Some((_, after)) = resources::command(rest, &values) else {
            return;
        };
        let start = after.iter().position(|arg| !is_option(arg));
        if let Some(start) = start {
            self.judge_remote_command(at, after.get(start..).unwrap_or_default());
        }
    }

    /// Judges `ssh [OPTIONS] HOST COMMAND…`.
    ///
    /// The words of the command, joined with spaces, are a line the remote shell
    /// runs.
    pub(super) fn judge_ssh(&mut self, at: usize, args: &[Arg]) {
        let mut host = false;
        let mut at_command = None;
        let mut index = 0;
        while let Some(arg) = args.get(index) {
            index += 1;
            let Some(text) = arg.known() else {
                if host {
                    at_command = Some(index - 1);
                    break;
                }
                host = true;
                continue;
            };
            if text == "--" {
                if host {
                    at_command = Some(index);
                    break;
                }
                continue;
            }
            match text.strip_prefix('-').filter(|rest| !rest.is_empty()) {
                Some(letters) => {
                    // The first letter that takes a value takes the rest of
                    // the word, or the next word.
                    if let Some(at) = letters.find(|c: char| SSH_VALUES.contains(c)) {
                        if at + 1 == letters.len() {
                            index += 1;
                        }
                    }
                }
                None if host => {
                    at_command = Some(index - 1);
                    break;
                }
                None => host = true,
            }
        }
        let Some(start) = at_command else {
            return;
        };
        let words = args.get(start..).unwrap_or_default();
        let known: Option<Vec<&str>> = words.iter().map(Arg::known).collect();
        match known {
            Some(known) => {
                let line = known.join(" ");
                if self.database_cache.behind >= MAX_BEHIND {
                    self.add_finding(Rule::Unknown, BEHIND, words.first());
                    return;
                }
                let split = unit::split(&line, Shell::Posix, Purpose::Judge);
                self.judge_remote_database_clients(at, &split);
            }
            // A dynamic word is part of the code the remote shell reads.
            None => self.add_finding(Rule::Unknown, REMOTE_UNKNOWN, words.first()),
        }
    }

    /// Judges a command run in a container or on another machine, as its words.
    ///
    /// It is read as the line would read it here: wrappers come off, and a
    /// shell's `-c` line is split. Each database client in it is judged as
    /// running there.
    pub(super) fn judge_remote_command(&mut self, at: usize, words: &[Arg]) {
        let Some((program, args)) = words.split_first() else {
            return;
        };
        if self.database_cache.behind >= MAX_BEHIND {
            self.add_finding(Rule::Unknown, BEHIND, Some(program));
            return;
        }
        let mut split = unit::Split::default();
        let unit = Unit::new(Shell::Posix, program.clone(), args.to_vec(), None);
        crate::launch::add(&mut split, unit, 0);
        self.judge_remote_database_clients(at, &split);
    }

    /// Judges the database clients of `split`, a line run in a container or elsewhere.
    ///
    /// The unit at `at` runs the line on another machine or in a container, and
    /// hands it its input. What its grammar cannot read, or a dynamic program, is
    /// `unknown` there as it is here.
    fn judge_remote_database_clients(&mut self, at: usize, split: &unit::Split) {
        let input = self.input_passed_through(at);
        let mut inner = Checker::new(split, self.resolver);
        inner.database_cache.behind = self.database_cache.behind + 1;
        inner.database_cache.inherited = Some(Rc::new(input));
        inner.found.extend(
            split
                .findings()
                .iter()
                .filter(|finding| matches!(finding.rule, Rule::Unknown | Rule::Unreadable))
                .cloned(),
        );
        for (index, unit) in split.units().iter().enumerate() {
            if let Some(key) = unit.key() {
                inner.judge_databases(index, unit, &key);
            }
        }
        self.found.extend(inner.found);
    }
}

/// Returns where the command starts when a `podman exec` is given `-l`.
///
/// The option `-l` (`--latest`) may stand alone or be bundled. The options
/// are the words before the first word that is not one. The command then
/// starts at the first operand of the same read. It is `None` without `-l`.
fn latest_start(args: &[Arg], values: &[&str]) -> Option<usize> {
    let shorts: String = values
        .iter()
        .filter_map(|value| value.strip_prefix('-'))
        .filter(|name| name.chars().count() == 1)
        .collect();
    let longs: Vec<&str> = values
        .iter()
        .filter_map(|value| value.strip_prefix("--"))
        .collect();
    let spec = OptionSpec::getopt(&shorts, &longs);
    let read = OptionArgs::read(args, spec);
    read.flag(Some('l'), Some("latest"))
        .then(|| read.first_operand().unwrap_or(args.len()))
}

/// Options of `docker exec` and `podman exec` that take a value.
const EXEC_VALUES: &[&str] = &[
    "-e",
    "--env",
    "--env-file",
    "-u",
    "--user",
    "-w",
    "--workdir",
    "--detach-keys",
    "--preserve-fds",
    "--preserve-fd",
];

/// Options of `docker compose exec` that take a value.
const COMPOSE_EXEC_VALUES: &[&str] = &["-e", "--env", "-u", "--user", "-w", "--workdir", "--index"];

/// Lists the options of `ssh` that take a value.
const SSH_VALUES: &str = "BbcDEeFIiJLlmOoPpQRSWw";
