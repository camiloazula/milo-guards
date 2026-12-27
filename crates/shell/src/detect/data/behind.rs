//! A command run in a container or on another machine.
//!
//! The commands read are `docker exec`, `kubectl exec` and `ssh`. Each is read
//! for its database clients. What `ssh` runs is read for its deletes too.

use super::remote_deletes::{remote_readings, without_stand_in, NestedSsh};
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
    /// runs. With no command, the remote shell runs what it reads from its
    /// input. With `NestedSsh::Left`, the line's database clients are judged
    /// too.
    pub(super) fn judge_ssh(&mut self, at: usize, args: &[Arg], nested: NestedSsh) {
        let shell = self
            .split
            .units()
            .get(at)
            .map_or(Shell::Posix, |unit| unit.shell);
        for (reading, words) in remote_readings(args, shell).into_iter().enumerate() {
            let start = self.found.len();
            self.judge_ssh_words(at, words, nested);
            // A later reading is a guess that the host is an option. Its words
            // may be no command (`ssh $HOST mysql <<< "…;"`), so what it cannot
            // read is no finding.
            if reading > 0 {
                let guessed = self.found.split_off(start);
                self.found.extend(
                    guessed
                        .into_iter()
                        .filter(|found| !matches!(found.rule, Rule::Unknown | Rule::Unreadable)),
                );
            }
        }
    }

    /// Judges `words`, the command `ssh` runs on its host.
    ///
    /// Without words, the host's shell runs what the unit at `at` is given.
    fn judge_ssh_words(&mut self, at: usize, words: &[Arg], nested: NestedSsh) {
        if words.is_empty() {
            self.judge_remote_input(at, None);
            return;
        }
        let Some(known) = words.iter().map(Arg::known).collect::<Option<Vec<&str>>>() else {
            // A dynamic word is part of the code the remote shell reads.
            self.add_finding(Rule::Unknown, REMOTE_UNKNOWN, words.first());
            return;
        };
        if self.database_cache.behind >= MAX_BEHIND {
            self.add_finding(Rule::Unknown, BEHIND, words.first());
            return;
        }
        let split = unit::split(&known.join(" "), Shell::Posix, Purpose::Judge);
        match nested {
            // The walk of the database clients follows a nested `ssh`.
            NestedSsh::Left => self.judge_remote_database_clients(at, &split),
            NestedSsh::Followed => self.add_unread_there(&split),
        }
        self.judge_remote_deletes(at, &split, nested);
    }

    /// Adds what `split`, a line run elsewhere, holds that cannot be read.
    ///
    /// What its grammar cannot read, or a dynamic program, is risky there as it
    /// is here.
    pub(super) fn add_unread_there(&mut self, split: &unit::Split) {
        self.found.extend(
            split
                .findings()
                .iter()
                .filter(|finding| matches!(finding.rule, Rule::Unknown | Rule::Unreadable))
                .cloned()
                .map(without_stand_in),
        );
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
    /// hands it its input. What cannot be read there is judged too (see
    /// [`Checker::add_unread_there`]).
    fn judge_remote_database_clients(&mut self, at: usize, split: &unit::Split) {
        let input = self.input_passed_through(at);
        let mut inner = Checker::new(split, self.resolver);
        inner.database_cache.behind = self.database_cache.behind + 1;
        inner.database_cache.inherited = Some(Rc::new(input));
        inner.database_cache.nest = self.database_cache.nest.clone();
        inner.database_cache.away = Rc::clone(&self.database_cache.away);
        inner.add_unread_there(split);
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
