//! A client run in a container or on another machine: `docker exec`, `kubectl exec` and `ssh`.

use super::feed::Input;
use super::{is_option, BEHIND, MAX_BEHIND, REMOTE_UNKNOWN};
use crate::detect::{resources, Checker};
use crate::unit::{Arg, Unit};
use crate::{Purpose, Rule, Shell};
use std::rc::Rc;

impl Checker<'_> {
    /// `docker exec CONTAINER COMMAND…` and `docker container exec`, and
    /// `docker compose exec`: the command runs in the container.
    pub(super) fn engine_exec(&mut self, at: usize, unit: &Unit, args: &[Arg]) {
        let Some((command, rest)) = resources::command(args, resources::ENGINE_VALUES) else {
            return;
        };
        // `podman exec --latest` runs in the container made last, and names
        // none.
        let podman = unit.key().as_deref() == Some("podman");
        match command.known() {
            Some("exec") => self.container_exec(at, rest, EXEC_VALUES, podman),
            Some("container") => {
                if let Some((sub, rest)) = resources::command(rest, &[]) {
                    if sub.known() == Some("exec") {
                        self.container_exec(at, rest, EXEC_VALUES, podman);
                    }
                }
            }
            Some("compose") => self.compose_exec(at, rest),
            _ => {}
        }
    }

    /// `docker-compose exec SERVICE COMMAND…`.
    pub(super) fn compose_exec(&mut self, at: usize, args: &[Arg]) {
        let Some((command, rest)) = resources::command(args, resources::COMPOSE_VALUES) else {
            return;
        };
        if command.known() == Some("exec") {
            self.container_exec(at, rest, COMPOSE_EXEC_VALUES, false);
        }
    }

    /// The command after the container of an `exec`, whose options end at
    /// the container; with `podman`'s `-l` (`--latest`) there is no
    /// container, and the command starts after the options.
    fn container_exec(&mut self, at: usize, args: &[Arg], values: &[&str], podman: bool) {
        if podman && takes_latest(args, values) {
            let start = after_options(args, values);
            self.behind(at, args.get(start..).unwrap_or_default());
        } else if let Some((_, command)) = resources::command(args, values) {
            self.behind(at, command);
        }
    }

    /// `kubectl exec POD -- COMMAND…` and `oc exec`.
    pub(super) fn kube_exec(&mut self, at: usize, args: &[Arg]) {
        let Some((command, rest)) = resources::command(args, resources::KUBECTL_VALUES) else {
            return;
        };
        if command.known() != Some("exec") {
            return;
        }
        if let Some(dash) = rest.iter().position(|arg| arg.known() == Some("--")) {
            self.behind(at, rest.get(dash + 1..).unwrap_or_default());
            return;
        }
        // The old form, with no `--`: the pod, then the command.
        let values = [resources::KUBECTL_VALUES, &["-c", "--container"]].concat();
        let Some((_, after)) = resources::command(rest, &values) else {
            return;
        };
        let start = after.iter().position(|arg| !is_option(arg));
        if let Some(start) = start {
            self.behind(at, after.get(start..).unwrap_or_default());
        }
    }

    /// `ssh [OPTIONS] HOST COMMAND…`: the words of the command, joined with
    /// spaces, are a line the remote shell runs.
    pub(super) fn ssh(&mut self, at: usize, args: &[Arg]) {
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
                if self.data.behind >= MAX_BEHIND {
                    self.add(Rule::Unknown, BEHIND, words.first());
                    return;
                }
                let split =
                    crate::unit::split(&line, Shell::Posix, (None, None), Purpose::Classify);
                self.judge_behind(at, &split);
            }
            // A word only known when it runs is part of the code the remote
            // shell reads.
            None => self.add(Rule::Unknown, REMOTE_UNKNOWN, words.first()),
        }
    }

    /// A command run in a container or on another machine, as its words:
    /// read as the line would read it here (wrappers come off, a shell's
    /// `-c` line is split), each database client in it judged as running
    /// there.
    pub(super) fn behind(&mut self, at: usize, words: &[Arg]) {
        let Some((program, args)) = words.split_first() else {
            return;
        };
        if self.data.behind >= MAX_BEHIND {
            self.add(Rule::Unknown, BEHIND, Some(program));
            return;
        }
        let mut split = crate::unit::Split::default();
        let unit = Unit::new(Shell::Posix, program.clone(), args.to_vec(), None);
        crate::launch::add(&mut split, unit, 0);
        self.judge_behind(at, &split);
    }

    /// Judge the database clients of `split`, a line run in a container or
    /// on another machine by the unit at `at`, which hands it its input.
    /// What its grammar cannot read, or a program only known when it runs,
    /// is `unknown` there as it is here.
    fn judge_behind(&mut self, at: usize, split: &crate::unit::Split) {
        let (texts, unseen) = self.passed_on(at);
        let mut inner = Checker::new(split, self.resolver);
        inner.data.behind = self.data.behind + 1;
        inner.data.inherited = Some(Rc::new(Input { texts, unseen }));
        inner.found.extend(
            split
                .output
                .findings
                .iter()
                .filter(|finding| matches!(finding.rule, Rule::Unknown | Rule::Unreadable))
                .cloned(),
        );
        for (index, unit) in split.output.units.iter().enumerate() {
            if let Some(key) = unit.key() {
                inner.data(index, unit, &key);
            }
        }
        self.found.extend(inner.found);
    }
}

/// Whether the options of a `podman exec`, before the first word that is
/// not one, take `-l` (`--latest`), alone or bundled.
fn takes_latest(args: &[Arg], values: &[&str]) -> bool {
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known().filter(|_| is_option(arg)) else {
            return false;
        };
        if text == "--" {
            return false;
        }
        if text == "--latest" {
            return true;
        }
        if values.contains(&text) {
            iter.next();
            continue;
        }
        if let Some(letters) = text.strip_prefix('-').filter(|rest| !rest.starts_with('-')) {
            // The letters up to the first that takes a value.
            for letter in letters.chars() {
                if letter == 'l' {
                    return true;
                }
                if values.contains(&format!("-{letter}").as_str()) {
                    break;
                }
            }
        }
    }
    false
}

/// Where the first word that is not an option is, past the values of the
/// options in `values`.
fn after_options(args: &[Arg], values: &[&str]) -> usize {
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        let Some(text) = arg.known().filter(|_| is_option(arg)) else {
            return at;
        };
        at += 1;
        if text == "--" {
            return at;
        }
        if values.contains(&text) {
            at += 1;
        }
    }
    at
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

/// `ssh`'s options that take a value.
const SSH_VALUES: &str = "BbcDEeFIiJLlmOoPpQRSWw";
