//! Following a secret through a line.
//!
//! This follows the copies that carry it, the variables that hold it, the
//! functions that pass it on and the pipeline stages that feed it.

use super::copies::{candidates, copied_by, network_device, Copied};
use super::secrets::{mentions, text_mentions, Lookup};
use super::tables::{COPIERS, NAMES_ONLY, NETWORK, SINKS};
use super::{Copy, Flow, Hit, SendingCall};
use crate::detect::Checker;
use crate::unit::{operands, referenced, Arg, NestedUnits, OptionArgs, OptionSpec, Split, Unit};
use crate::Shell;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

impl Checker<'_> {
    /// Returns every copy the line makes from one file into another.
    ///
    /// A copy here is a copy, a link, a pack or a redirect: what one file
    /// holds, the other then holds. The `bool` says whether some command copies
    /// into more paths than are followed (see [`copied_by`]).
    pub(super) fn all_copies(&self) -> (Vec<Copy>, bool) {
        let units = self.split.units();
        let mut found = Vec::new();
        let mut unlisted = false;
        for (at, unit) in units.iter().enumerate() {
            let Some(key) = unit.key() else { continue };
            let Some(copies) = copied_by(unit, &key) else {
                unlisted = true;
                continue;
            };
            found.extend(
                copies
                    .into_iter()
                    .filter_map(|copied| self.placed_copy(at, copied)),
            );
        }
        // `cat a > b`, `sort < a > b`: what a command reads, its output holds.
        for redirect in self
            .split
            .redirects()
            .iter()
            .filter(|redirect| !redirect.text && !redirect.input)
        {
            let Some(to) = redirect.target.known().filter(|file| !network_device(file)) else {
                continue;
            };
            let inputs = self
                .split
                .redirects()
                .iter()
                .filter(|other| other.input && !other.text && other.units == redirect.units)
                .map(|other| (redirect.units.start, other.target.clone()));
            let read = redirect.units.clone().flat_map(|at| {
                let unit = units.get(at);
                let key = unit.and_then(Unit::key);
                let prints = key.as_deref().is_some_and(|key| NAMES_ONLY.contains(&key));
                unit.filter(|_| !prints)
                    .zip(key)
                    .map(|(unit, key)| candidates(unit, &key))
                    .unwrap_or_default()
                    .into_iter()
                    .map(move |from| (at, from.into_owned()))
            });
            let all: Vec<(usize, Arg)> = read.chain(inputs).collect();
            for (at, from) in all {
                let copied = Copied {
                    from,
                    to: to.to_string(),
                    whole: false,
                    workspace: false,
                };
                found.extend(self.placed_copy(at, copied));
            }
        }
        (found, unlisted)
    }

    /// The copy that the unit at `at` makes, with its paths placed.
    ///
    /// `None` when there is no such unit, or the file it writes has no place.
    fn placed_copy(&self, at: usize, copied: Copied) -> Option<Copy> {
        let Copied {
            from,
            to,
            whole,
            workspace,
        } = copied;
        let unit = self.split.unit(at)?;
        let file = |text: &str| {
            self.resolver.file_key(
                unit.dir.as_deref(),
                &Arg::Known(text.to_string()),
                unit.shell,
            )
        };
        let to_key = file(&to)?;
        let from_key = self
            .resolver
            .file_key(unit.dir.as_deref(), &from, unit.shell);
        Some(Copy {
            at,
            from,
            from_key,
            to: to_key,
            target: to,
            whole,
            workspace,
        })
    }

    /// `written` with every file the copies put a secret into.
    ///
    /// A copy puts a secret into its file when its source is one of these:
    /// - a secret by its name;
    /// - the workspace or the home directory, for a copy of a whole folder;
    /// - a file already known to hold one.
    ///
    /// A copy of that counts too, to any depth, each file once.
    pub(super) fn writes_with_copied_secrets(
        &self,
        copies: &[Copy],
        mut written: HashMap<String, Hit>,
    ) -> HashMap<String, Hit> {
        let mut from: HashMap<&str, Vec<&Copy>> = HashMap::new();
        let mut work: Vec<String> = written.keys().cloned().collect();
        for copy in copies {
            if let Some(key) = &copy.from_key {
                from.entry(key.as_str()).or_default().push(copy);
            }
            if let Some(hit) = self.copied_secret(copy) {
                copy_holds(&mut written, &mut work, copy, hit.words);
            }
        }
        while let Some(key) = work.pop() {
            let Some(words) = written.get(&key).map(|hit| hit.words.clone()) else {
                continue;
            };
            for copy in from.get(key.as_str()).into_iter().flatten() {
                copy_holds(&mut written, &mut work, copy, words.clone());
            }
        }
        written
    }

    /// The secret `copy` copies from, by its source alone.
    ///
    /// It is a secret by its name, or the workspace or home directory copied
    /// whole.
    fn copied_secret(&self, copy: &Copy) -> Option<Hit> {
        let unit = self.split.unit(copy.at)?;
        let lookup = Lookup {
            home: copy.whole,
            glob: true,
        };
        self.secret_named_by_given_writes(unit, &copy.from, lookup, &HashMap::new())
            .or_else(|| {
                copy.workspace
                    .then(|| self.workspace_holder(unit, &copy.from))
                    .flatten()
            })
    }

    /// One pass of [`Self::trace_secrets`].
    ///
    /// It starts with the files known so far to be written from a secret.
    pub(super) fn trace_secrets_once(&self, written: HashMap<String, Hit>) -> Flow {
        let units = self.split.units();
        let nested = self.split.nested_runs();
        let mut flow = Flow {
            active: true,
            parent: self.split.pipeline_parents().clone(),
            own: vec![None; units.len()],
            fed: vec![None; units.len()],
            stdin: vec![None; units.len()],
            to_network: vec![false; units.len()],
            stage_of: units.iter().map(|unit| unit.stage).collect(),
            written,
            ..Flow::default()
        };
        let calls = self.function_calls();
        place_in_stages(&mut flow, self.split);
        self.trace_redirects(&mut flow);
        self.trace_unit_reads(&mut flow);
        for (at, _) in &calls {
            flow.calls.insert(
                *at,
                SendingCall {
                    given: flow.own(*at).cloned(),
                    sends: false,
                },
            );
        }
        self.trace_calls(&mut flow, &calls);
        // What each pipeline's stages and each command's substitutions read
        // so far, for the variables a `read` in a later stage or a `printf
        // -v` sets.
        handed(&mut flow, nested);
        stages(&mut flow);
        flow.sourced = find_sourced(&flow, units);
        // A variable set from what a secret-reading command prints holds
        // the secret, and so does one set from that.
        let held = self.secret_variables(&flow);
        spread_held(&mut flow, units, &held);
        self.trace_here_texts(&mut flow, &held);
        self.trace_calls(&mut flow, &calls);
        handed(&mut flow, nested);
        stages(&mut flow);
        hand_input_to_nested(&mut flow, nested);
        flow
    }

    /// Note what each redirect reads or writes.
    ///
    /// A redirect opens before its units run: its target is read once, from
    /// where its first unit starts, and the hit goes to them all.
    fn trace_redirects(&self, flow: &mut Flow) {
        let units = self.split.units();
        for redirect in self
            .split
            .redirects()
            .iter()
            .filter(|redirect| !redirect.text)
        {
            let Some(first) = units.get(redirect.units.start) else {
                continue;
            };
            if redirect.input {
                let Some(hit) = self.secret_named_by_given_writes(
                    first,
                    &redirect.target,
                    Lookup::FILE,
                    &flow.written,
                ) else {
                    continue;
                };
                // `exec < .env` makes the file the input of the rest of the
                // line.
                let fed = if replaces_input(first) {
                    redirect.units.start..units.len()
                } else {
                    redirect.units.clone()
                };
                for at in fed {
                    if let Some(slot) = flow.stdin.get_mut(at).filter(|slot| slot.is_none()) {
                        *slot = Some(hit.clone());
                    }
                }
            } else if redirect.target.known().is_some_and(network_device) {
                for at in redirect.units.clone() {
                    if let Some(slot) = flow.to_network.get_mut(at) {
                        *slot = true;
                    }
                }
            }
        }
    }

    /// Note the secret each unit reads itself.
    fn trace_unit_reads(&self, flow: &mut Flow) {
        for (at, unit) in self.split.units().iter().enumerate() {
            // Read from each other folder a `cd` before it may have left the
            // line in too, as the rules judge it (see [`Unit::others`]).
            let own = self
                .secret_unit_reads(unit, flow.stdin(at), &flow.written)
                .or_else(|| {
                    unit.others().into_iter().find_map(|dir| {
                        self.secret_unit_reads(&unit.in_folder(dir), flow.stdin(at), &flow.written)
                    })
                })
                // A `for` over words written out reads each in place of its
                // variable, as the read rule reads it.
                .or_else(|| {
                    let enclosing: Vec<_> = self
                        .split
                        .loop_bindings()
                        .iter()
                        .filter(|binding| binding.units.contains(&at))
                        .collect();
                    crate::variable_values::substituted(unit, &enclosing)?
                        .iter()
                        .find_map(|copy| {
                            self.secret_unit_reads(copy, flow.stdin(at), &flow.written)
                        })
                });
            if let Some(slot) = flow.own.get_mut(at) {
                *slot = own;
            }
        }
    }

    /// Note the input of a here-string or here-document that expands a secret.
    ///
    /// The secret is in a variable it expands. It is the input of its units.
    fn trace_here_texts(&self, flow: &mut Flow, held: &HashMap<String, Hit>) {
        for redirect in self
            .split
            .redirects()
            .iter()
            .filter(|redirect| redirect.text)
        {
            let text = redirect.target.text();
            let hit = text_mentions(text, held).or_else(|| {
                let (from, hit) = flow.sourced.as_ref()?;
                (redirect.units.start > *from && !referenced(text).is_empty()).then(|| hit.clone())
            });
            let Some(hit) = hit else {
                continue;
            };
            for at in redirect.units.clone() {
                if let Some(slot) = flow.stdin.get_mut(at).filter(|slot| slot.is_none()) {
                    *slot = Some(hit.clone());
                }
                if let Some(slot) = flow.own.get_mut(at).filter(|slot| slot.is_none()) {
                    *slot = Some(hit.clone());
                }
            }
        }
    }

    /// Each unit that calls a function or an alias the line defines.
    ///
    /// It comes with the bodies the call may run. A body runs where its call
    /// stands, in its stage of a pipeline.
    pub(super) fn function_calls(&self) -> Vec<(usize, &[Range<usize>])> {
        self.split
            .units()
            .iter()
            .enumerate()
            .filter(|(_, unit)| unit.shell == Shell::Posix)
            .filter_map(|(at, unit)| {
                let bodies = self.split.bodies_run_by(unit.program.known()?);
                (!bodies.is_empty()).then_some((at, bodies))
            })
            .collect()
    }

    /// What each body a call may run does.
    ///
    /// That is the first secret it reads, and whether it sends anything.
    ///
    /// It is found once for each body, however many calls run it. A body that
    /// calls another does what that one does. The calls between bodies are
    /// followed to any depth, each body once. Each call then reads what its
    /// bodies read, in its own place in the line (`f | nc host 1`, `curl -d
    /// "$(f)"`, `k=$(f)`). It is noted as sending when one of its bodies sends.
    fn trace_calls(&self, flow: &mut Flow, calls: &[(usize, &[Range<usize>])]) {
        if calls.is_empty() {
            return;
        }
        let units = self.split.units();
        let count = units.len();
        // The first unit from each index on that reads a secret, and how many
        // units before each index can send: a body's own answers are a lookup.
        let next_read = next_reads(flow, count);
        let senders = senders_before(units, flow);
        let (ids, bodies) = distinct_bodies(calls);
        let mut read: Vec<Option<Hit>> = bodies
            .iter()
            .map(|body| {
                let first = next_read.get(body.start).copied().unwrap_or(count);
                (first < body.end)
                    .then(|| flow.own(first).cloned())
                    .flatten()
            })
            .collect();
        let mut sends: Vec<bool> = bodies
            .iter()
            .map(|body| {
                let end = body.end.min(count);
                let start = body.start.min(end);
                senders[end] > senders[start]
            })
            .collect();
        let callers = callers_of(&bodies, calls, &ids);
        spread_to_callers(&callers, &mut read, &mut sends);
        apply_to_calls(flow, calls, &ids, &read, &sends);
    }

    /// The files the line writes from a secret it reads or is handed.
    ///
    /// They are by their key.
    ///
    /// Each comes with the secret it holds. They are a redirect of what a unit
    /// that reads or is handed one prints (`env > e.txt`), and what `tee` is
    /// handed. A copy of a file is among [`Self::all_copies`].
    pub(super) fn secret_writes(&self, flow: &Flow) -> Vec<(String, Hit)> {
        let units = self.split.units();
        let handed = |at: usize| {
            flow.own(at)
                .or(flow.fed(at))
                .or_else(|| flow.stage_of(at).and_then(|stage| flow.piped(stage)))
        };
        let mut found = Vec::new();
        let mut note = |unit: &Unit, file: &str, hit: &Hit| {
            let key = self.resolver.file_key(
                unit.dir.as_deref(),
                &Arg::Known(file.to_string()),
                unit.shell,
            );
            if let Some(key) = key {
                found.push((
                    key,
                    Hit {
                        words: hit.words.clone(),
                        target: file.to_string(),
                        from: None,
                    },
                ));
            }
        };
        for redirect in self
            .split
            .redirects()
            .iter()
            .filter(|redirect| !redirect.text && !redirect.input)
        {
            let Some(file) = redirect.target.known().filter(|file| !network_device(file)) else {
                continue;
            };
            let (Some(first), Some(hit)) = (
                units.get(redirect.units.start),
                redirect.units.clone().find_map(handed),
            ) else {
                continue;
            };
            note(first, file, hit);
        }
        for (at, unit) in units.iter().enumerate() {
            if unit.key().as_deref() != Some("tee") {
                continue;
            }
            let Some(hit) = handed(at) else { continue };
            for file in operands(&unit.args, &[]).into_iter().filter_map(Arg::known) {
                note(unit, file, hit);
            }
        }
        found
    }

    /// Whether any unit of the line can send something away.
    ///
    /// It can when it runs a program this rule sends with, or when a redirect
    /// opens a connection. Without one no secret it reads goes anywhere, and
    /// following them is skipped.
    pub(super) fn can_send(&self) -> bool {
        let program = self.split.units().iter().any(|unit| {
            unit.key().is_some_and(|key| {
                let key = key.as_str();
                NETWORK.contains(&key) || SINKS.contains(&key) || COPIERS.contains(&key)
            })
        });
        program
            || self.split.redirects().iter().any(|redirect| {
                !redirect.text
                    && !redirect.input
                    && redirect.target.known().is_some_and(network_device)
            })
    }

    /// The variables that hold a secret, by name.
    ///
    /// They are:
    /// - one set from a command that reads a secret, or from a variable that
    ///   holds one;
    /// - one a `for` takes from such a command;
    /// - one a `read`, `mapfile` or `printf -v` sets from a secret it is
    ///   handed.
    ///
    /// Each name is settled once, from the first secret found for it, whatever
    /// the order the line sets them in. A loop or a function runs them again.
    pub(super) fn secret_variables(&self, flow: &Flow) -> HashMap<String, Hit> {
        let units = self.split.units();
        let assigned = self.split.substitution_assignments();
        // The names a unit reads in its arguments.
        let mut reads: Vec<Vec<String>> = vec![Vec::new(); units.len()];
        for (at, unit) in units.iter().enumerate() {
            if let Some(names) = reads.get_mut(at) {
                names.extend(unit.variables());
            }
        }
        let fed_names = fed_names(self.split);
        let mut readers: HashMap<&str, Vec<usize>> = HashMap::new();
        let mut work: Vec<(String, Hit)> = Vec::new();
        // Each assignment is handed work once: a name is settled by the
        // first, and whoever reads it is told then.
        let mut queued = vec![false; assigned.len()];
        for (at, one) in assigned.iter().enumerate() {
            let direct = one.inside.clone().find_map(|unit| flow.own(unit).cloned());
            if let Some(hit) = direct {
                queued[at] = true;
                work.push((one.name.clone(), hit));
            }
            let inside = one.inside.clone().filter_map(|unit| reads.get(unit));
            for name in inside.flatten().chain(&one.uses) {
                readers.entry(name).or_default().push(at);
            }
        }
        work.extend(builtin_sets(units, flow));
        let mut held: HashMap<String, Hit> = HashMap::new();
        while let Some((name, hit)) = work.pop() {
            if held.contains_key(&name) {
                continue;
            }
            let in_arguments = readers.get(name.as_str()).into_iter().flatten();
            // An assignment reads what a here-document feeds any unit in its
            // value.
            let in_text = fed_names
                .get(name.as_str())
                .into_iter()
                .flatten()
                .flat_map(|fed| {
                    assigned.iter().enumerate().filter(move |(_, other)| {
                        other.inside.start < fed.end
                            && fed.start < other.inside.end
                            && other.inside.start < other.inside.end
                    })
                })
                .map(|(reader, _)| reader);
            for reader in in_arguments.copied().chain(in_text) {
                if let Some(slot) = queued.get_mut(reader).filter(|slot| !**slot) {
                    *slot = true;
                    if let Some(one) = assigned.get(reader) {
                        work.push((one.name.clone(), hit.clone()));
                    }
                }
            }
            held.insert(name, hit);
        }
        held
    }
}

/// The names a here-string or here-document reads, once for each.
///
/// Each comes with the units it feeds as a range, not copied into every one of
/// them.
fn fed_names(split: &Split) -> HashMap<String, Vec<&Range<usize>>> {
    let mut fed_names: HashMap<String, Vec<&Range<usize>>> = HashMap::new();
    for redirect in split.redirects().iter().filter(|redirect| redirect.text) {
        let names: HashSet<String> = referenced(redirect.target.text()).into_iter().collect();
        for name in names {
            fed_names.entry(name).or_default().push(&redirect.units);
        }
    }
    fed_names
}

/// The names a builtin sets from what it reads or is handed.
///
/// Each comes with the secret it holds then. Examples are `read k < .env`, `cat
/// .env | while read l`, `mapfile -t a < .env` and `printf -v k '%s' "$(cat
/// .env)"`.
fn builtin_sets(units: &[Unit], flow: &Flow) -> Vec<(String, Hit)> {
    let mut sets_from = Vec::new();
    for (at, unit) in units.iter().enumerate() {
        let names = sets(unit);
        if names.is_empty() {
            continue;
        }
        let hit = flow
            .own(at)
            .or(flow.fed(at))
            .or_else(|| flow.stage_of(at).and_then(|stage| flow.piped(stage)));
        if let Some(hit) = hit {
            sets_from.extend(names.into_iter().map(|name| (name, hit.clone())));
        }
    }
    sets_from
}

/// Whether `unit` is a program a `find`'s `-exec` runs for each file it finds.
///
/// The same holds for `-execdir`, `-ok` and `-okdir`.
pub(super) fn runs_for_find(unit: &Unit) -> bool {
    unit.wrappers.iter().any(|wrapper| wrapper == "find")
}

/// Places each pipeline inside a command in that command's stage.
///
/// A pipeline inside a command that is a stage of another runs in that stage.
/// The nearest command that holds it says which. Outer commands were noted
/// last, and hand their place down first.
fn place_in_stages(flow: &mut Flow, split: &Split) {
    let units = split.units();
    for nested in split.nested_runs().iter().rev() {
        let outer = nested
            .command
            .clone()
            .find_map(|at| flow.stage_of.get(at).copied().flatten());
        if let Some(outer) = outer {
            for at in nested.inside.clone() {
                if let Some(slot) = flow.stage_of.get_mut(at).filter(|slot| slot.is_none()) {
                    *slot = Some(outer);
                }
            }
        }
    }
    for nested in split.nested_runs() {
        let outer = nested
            .command
            .clone()
            .find_map(|at| flow.stage_of.get(at).copied().flatten());
        let Some(outer) = outer else { continue };
        for at in nested.inside.clone() {
            let inner = units.get(at).and_then(|unit| unit.stage);
            if let Some(inner) = inner.filter(|inner| inner.pipeline > outer.pipeline) {
                flow.parent.entry(inner.pipeline).or_insert(outer);
            }
        }
    }
}

/// The first unit that sources a secret into the shell, and the secret.
///
/// `source .env` sets variables from the file. `export $(cat .env)` sets
/// them from what a substitution prints, which the line does not show. Any
/// variable read after it may hold the secret.
fn find_sourced(flow: &Flow, units: &[Unit]) -> Option<(usize, Hit)> {
    units.iter().enumerate().find_map(|(at, unit)| {
        if unit.shell != Shell::Posix {
            return None;
        }
        let hit = match unit.key()?.as_str() {
            "source" | "." => flow.own(at),
            "export" | "declare" | "typeset" | "local" | "readonly"
                if unit.args.iter().any(sets_from_output) =>
            {
                flow.fed(at)
            }
            _ => None,
        };
        hit.cloned().map(|hit| (at, hit))
    })
}

/// Note the secret a unit gets from a variable or a sourced file.
///
/// The variable holds one (`held`), or the file was sourced before the unit.
/// The secret is noted as what the unit is fed and what it reads.
fn spread_held(flow: &mut Flow, units: &[Unit], held: &HashMap<String, Hit>) {
    for (at, unit) in units.iter().enumerate() {
        if let Some(hit) = mentions(unit, held).or_else(|| sourced(flow, at, unit)) {
            if let Some(slot) = flow.fed.get_mut(at) {
                *slot = Some(hit.clone());
            }
            if let Some(slot) = flow.own.get_mut(at).filter(|slot| slot.is_none()) {
                *slot = Some(hit);
            }
        }
    }
}

/// Hands nested code the input of the command it runs in.
///
/// A substitution, process substitution or script in a command runs with the
/// command's input: `cat .env | curl -d "$(cat)" url`. So the command is handed
/// what the stages before its own read.
fn hand_input_to_nested(flow: &mut Flow, nested: &[NestedUnits]) {
    for nested in nested {
        for at in nested.command.clone() {
            let Some(hit) = flow.stage_of(at).and_then(|stage| flow.piped(stage)) else {
                continue;
            };
            let hit = hit.clone();
            if let Some(slot) = flow.fed.get_mut(at).filter(|slot| slot.is_none()) {
                *slot = Some(hit);
            }
        }
    }
}

/// Hands a command what runs for it reads.
///
/// That is a substitution, or a script it starts (see [`Split::nested_runs`]).
fn handed(flow: &mut Flow, nested: &[NestedUnits]) {
    for nested in nested {
        let hit = nested.inside.clone().find_map(|at| flow.own(at).cloned());
        if let Some(hit) = hit {
            for at in nested.command.clone() {
                if let Some(slot) = flow.fed.get_mut(at).filter(|slot| slot.is_none()) {
                    *slot = Some(hit.clone());
                }
            }
        }
    }
}

/// The secret a pipeline's earlier stage reads, for each pipeline.
///
/// It is from the first stage that reads one or is handed one. It is also noted
/// for each pipeline a stage of it runs in.
fn stages(flow: &mut Flow) {
    for at in 0..flow.own.len() {
        let (Some(stage), Some(hit)) = (flow.stage_of(at), flow.own(at).or(flow.fed(at))) else {
            continue;
        };
        let hit = hit.clone();
        // From the stage up through the stages of the pipelines it runs in,
        // while this is the earliest read. An outer pipeline's entry is set
        // once for each inner one. So what an earlier read already set is as
        // far as the walk needs to go.
        let mut stage = stage;
        loop {
            let first = flow
                .stage
                .get(&stage.pipeline)
                .is_none_or(|(first, _)| stage.index < *first);
            if !first {
                break;
            }
            flow.stage
                .insert(stage.pipeline, (stage.index, hit.clone()));
            match flow.parent.get(&stage.pipeline) {
                Some(outer) => stage = *outer,
                None => break,
            }
        }
    }
}

/// A secret that sourcing a secret file may have set in a variable `unit`
/// reads.
///
/// The `source` of that file is earlier on the line.
pub(super) fn sourced(flow: &Flow, at: usize, unit: &Unit) -> Option<Hit> {
    let (from, hit) = flow.sourced.as_ref()?;
    let reads = unit
        .args
        .iter()
        .any(|arg| arg.is_unknown() && !referenced(arg.text()).is_empty());
    (at > *from && reads).then(|| hit.clone())
}

/// Whether a word of `export` or `declare` sets names from a substitution's
/// output.
///
/// The substitution's output is read as `NAME=VALUE` words (`export $(cat .env
/// | xargs)`). Such a word is not an assignment of its own (`export k=$(cat
/// .env)`, which sets `k` alone). The same holds for their like.
fn sets_from_output(arg: &Arg) -> bool {
    let text = arg.text().trim_start_matches('"');
    arg.is_unknown() && (text.starts_with("$(") || text.starts_with('`'))
}

/// Whether `unit` is `exec` with no program.
///
/// That makes its redirects the shell's own for the rest of the line: `exec <
/// .env`, and with only options, `exec -a name < .env`, `exec -- < .env`.
fn replaces_input(unit: &Unit) -> bool {
    unit.form.bare_exec
}

/// The variables a builtin sets from what it reads:
///
/// - `read`'s names (or `REPLY`) and the array of `-a`
/// - `mapfile`'s and `readarray`'s array (or `MAPFILE`)
/// - the name `printf -v` prints into
/// - in PowerShell, the variable `Set-Variable` sets from what it is handed
///   (`gc .env | sv k`)
/// - in PowerShell, the one a cmdlet's `-OutVariable` or `-PipelineVariable`
///   sets from what it prints (see [`crate::powershell::variables_set`])
fn sets(unit: &Unit) -> Vec<String> {
    if unit.shell == Shell::PowerShell {
        return unit
            .key()
            .map(|key| crate::powershell::variables_set(&key, &unit.args))
            .unwrap_or_default();
    }
    if unit.shell != Shell::Posix {
        return Vec::new();
    }
    let Some(key) = unit.key() else {
        return Vec::new();
    };
    let args = unit.args.as_slice();
    let known = |found: Vec<&Arg>| -> Vec<String> {
        found
            .into_iter()
            .filter_map(Arg::known)
            .map(str::to_string)
            .collect()
    };
    match key.as_str() {
        "read" => {
            let mut names = known(operands(
                args,
                &["-a", "-d", "-i", "-n", "-N", "-p", "-t", "-u"],
            ));
            names.extend(
                array_option(args)
                    .as_ref()
                    .and_then(Arg::known)
                    .map(str::to_string),
            );
            if names.is_empty() {
                names.push("REPLY".to_string());
            }
            names
        }
        "mapfile" | "readarray" => {
            let names = known(operands(args, &["-d", "-n", "-O", "-s", "-u", "-C", "-c"]));
            vec![names
                .last()
                .cloned()
                .unwrap_or_else(|| "MAPFILE".to_string())]
        }
        "printf" => OptionArgs::read(args, OptionSpec::new().shorts("v"))
            .last_value("v", &[])
            .as_ref()
            .and_then(Arg::known)
            .map(str::to_string)
            .into_iter()
            .collect(),
        _ => Vec::new(),
    }
}

/// Whether a word is one of a function's parameters as it is written.
///
/// Those are `$1`, `${2}`, `$@` and `$*`, in double quotes or not.
pub(super) fn is_parameter(text: &str) -> bool {
    let text = text
        .strip_prefix('"')
        .and_then(|inner| inner.strip_suffix('"'))
        .unwrap_or(text);
    let name = text.strip_prefix('$').map(|name| {
        name.strip_prefix('{')
            .and_then(|name| name.strip_suffix('}'))
            .unwrap_or(name)
    });
    name.is_some_and(|name| {
        matches!(name, "@" | "*") || (!name.is_empty() && name.chars().all(|c| c.is_ascii_digit()))
    })
}

/// The array `read -a` fills: the value of its last `-a`.
///
/// The `-a` may stand alone, in a bundle (`-ra arr`) or attached (`-aarr`). It
/// is found past the values of the options of `read` that take one.
fn array_option(args: &[Arg]) -> Option<Arg> {
    let spec = OptionSpec::new().shorts("a").looking_at("dinNptu");
    OptionArgs::read(args, spec).last_value("a", &[])
}

/// Each body's id, by the start and end of its range of units.
type BodyIds = HashMap<(usize, usize), usize>;

/// For each unit index, the first unit from there on that reads a secret.
///
/// It must read it itself. It is `count` when none does.
fn next_reads(flow: &Flow, count: usize) -> Vec<usize> {
    let mut next_read = vec![count; count + 1];
    for at in (0..count).rev() {
        next_read[at] = if flow.own(at).is_some() {
            at
        } else {
            next_read[at + 1]
        };
    }
    next_read
}

/// For each unit index, how many units before it can send anything.
fn senders_before(units: &[Unit], flow: &Flow) -> Vec<usize> {
    let mut senders = vec![0usize; units.len() + 1];
    for (at, unit) in units.iter().enumerate() {
        let sends = unit.key().is_some_and(|key| {
            let key = key.as_str();
            NETWORK.contains(&key) || SINKS.contains(&key) || COPIERS.contains(&key)
        }) || flow.to_network.get(at).copied().unwrap_or(false);
        senders[at + 1] = senders[at] + usize::from(sends);
    }
    senders
}

/// Every body the calls may run, once.
///
/// It gives each body's id by its range, and the bodies in the order of their
/// ids.
fn distinct_bodies(calls: &[(usize, &[Range<usize>])]) -> (BodyIds, Vec<Range<usize>>) {
    let mut ids: BodyIds = HashMap::new();
    let mut bodies: Vec<Range<usize>> = Vec::new();
    for (_, called) in calls {
        for body in *called {
            ids.entry((body.start, body.end)).or_insert_with(|| {
                bodies.push(body.clone());
                bodies.len() - 1
            });
        }
    }
    (ids, bodies)
}

/// Which bodies call each body: a call that stands inside a body.
fn callers_of(
    bodies: &[Range<usize>],
    calls: &[(usize, &[Range<usize>])],
    ids: &BodyIds,
) -> Vec<Vec<usize>> {
    let mut callers: Vec<Vec<usize>> = vec![Vec::new(); bodies.len()];
    for (caller, body) in bodies.iter().enumerate() {
        let first = calls.partition_point(|(at, _)| *at < body.start);
        for (_, called) in calls[first..].iter().take_while(|(at, _)| *at < body.end) {
            for callee in *called {
                if let Some(&callee) = ids.get(&(callee.start, callee.end)) {
                    if let Some(list) = callers.get_mut(callee) {
                        list.push(caller);
                    }
                }
            }
        }
    }
    callers
}

/// Pass what each body reads and sends on to every body that calls it.
///
/// Each body is settled once, so a cycle of calls ends.
fn spread_to_callers(callers: &[Vec<usize>], read: &mut [Option<Hit>], sends: &mut [bool]) {
    let mut work: Vec<usize> = (0..callers.len()).collect();
    while let Some(callee) = work.pop() {
        let hit = read.get(callee).cloned().flatten();
        let sending = sends.get(callee).copied().unwrap_or(false);
        for &caller in callers.get(callee).into_iter().flatten() {
            let mut changed = false;
            if let (Some(hit), Some(slot)) = (&hit, read.get_mut(caller)) {
                if slot.is_none() {
                    *slot = Some(hit.clone());
                    changed = true;
                }
            }
            if let Some(slot) = sends.get_mut(caller).filter(|slot| sending && !**slot) {
                *slot = true;
                changed = true;
            }
            if changed {
                work.push(caller);
            }
        }
    }
}

/// Give each call what its bodies read, in its own place in the line.
///
/// Note the call as sending when one of its bodies sends.
fn apply_to_calls(
    flow: &mut Flow,
    calls: &[(usize, &[Range<usize>])],
    ids: &BodyIds,
    read: &[Option<Hit>],
    sends: &[bool],
) {
    for (at, called) in calls {
        let ids: Vec<usize> = called
            .iter()
            .filter_map(|body| ids.get(&(body.start, body.end)).copied())
            .collect();
        let hit = ids.iter().find_map(|&id| read.get(id).cloned().flatten());
        if let (Some(hit), Some(slot)) = (hit, flow.own.get_mut(*at)) {
            if slot.is_none() {
                *slot = Some(hit);
            }
        }
        if ids
            .iter()
            .any(|&id| sends.get(id).copied().unwrap_or(false))
        {
            flow.calls.entry(*at).or_default().sends = true;
        }
    }
}

/// Records that the file `copy` writes holds the secret `words` name.
///
/// It is queued so a copy of it counts too. A file already recorded keeps its
/// first secret.
fn copy_holds(
    written: &mut HashMap<String, Hit>,
    work: &mut Vec<String>,
    copy: &Copy,
    words: Cow<'static, str>,
) {
    if written.contains_key(&copy.to) {
        return;
    }
    written.insert(
        copy.to.clone(),
        Hit {
            words,
            target: copy.target.clone(),
            from: None,
        },
    );
    work.push(copy.to.clone());
}
