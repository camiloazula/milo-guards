//! The aliases a line defines, and the uses of them it has after.

use super::wrapper_loop::add_launched;
use crate::launch::read::alias_words::{aliases, fish_aliases};
use crate::launch::MAX_FORKS;
use crate::unit::{RunsIn, Split, Unit};
use crate::words::fish_words::Spelling;
use crate::{unit, words::fish_words, Rule, Shell};

/// An alias's name and value, and the argument of the `alias` the value is
/// in, with where in it the value starts.
type Definition = (String, String, Option<(usize, usize)>);

/// Read each `NAME=VALUE` of the `alias` at `shell_at` as a body of its own.
///
/// A use of the name runs the value in this shell, where the line is then, as a
/// call runs a function's body. So it is read as one (see [`Split::end_body`]),
/// and its `cd` moves the line.
///
/// This is a function of its own, so that what it holds is not on the stack of
/// [`add_launched`]. That matters in the deepest walk of a nested line.
#[inline(never)]
pub(super) fn define_aliases(split: &mut Split, shell_at: usize, shell: Shell, depth: usize) {
    // Each name and value, and where the value is: the argument it is a
    // part of, by where it is in memory, and from where in it.
    let fish = split.reading_shell.is_fish();
    let definitions: Vec<Definition> = split
        .output
        .unit(shell_at)
        .map(|alias| {
            if fish {
                fish_aliases(&alias.args)
            } else {
                aliases(&alias.args)
            }
            .into_iter()
            .map(|(name, value)| {
                let within = alias.args.iter().enumerate().find_map(|(at, arg)| {
                    let word = arg.known()?;
                    let offset = (value.as_ptr() as usize).checked_sub(word.as_ptr() as usize)?;
                    (offset + value.len() <= word.len()).then_some((at, offset))
                });
                (name.to_string(), value.to_string(), within)
            })
            .collect()
        })
        .unwrap_or_default();
    for (name, value, within) in definitions {
        // What fish's alias holds is fish code, spelled as the grammar reads
        // it; what cannot be is read as written, and the line is unknown.
        let (value, within) = match fish.then(|| fish_words::to_posix(&value)) {
            Some(Spelling::Other(spelled)) => (spelled, None),
            _ => (value, within),
        };
        // One the line surely runs, in this shell, takes the place of those
        // before it.
        let replaces = split.depth.runs_once_here();
        let first = split.output.next_unit();
        split.depth.enter_branches(1);
        split.depth.enter_bodies(1);
        split.depth.enter_repeats(1);
        split.begin_body();
        split.definitions.note_last_read(0..0);
        if let Some((at, offset)) = within {
            split.launch_at(shell_at, at, offset);
        }
        unit::script_in(split, &value, shell, depth + 1, RunsIn::ThisShell);
        split.placing.launch_done();
        let command = split.definitions.take_last_read();
        split.alias_command(&name, command, replaces);
        split.end_body(Some(&name));
        split.depth.leave_repeats(1);
        split.depth.leave_bodies(1);
        split.depth.leave_branches(1);
        split
            .definitions
            .alias_body(&name, first..split.output.next_unit());
    }
}

/// The words in front of a command after which zsh and bash still expand
/// an alias in its place: `time` (and `!`, which is no wrapper), and zsh's
/// `nocorrect`. Behind any other (`sudo x`, `env x`, `command x`,
/// `builtin x`, `noglob x`) the name is a program's.
pub(super) fn expands_alias(wrappers: &[String]) -> bool {
    wrappers
        .iter()
        .all(|wrapper| matches!(wrapper.as_str(), "time" | "nocorrect"))
}

/// The most commands one use of an alias is read as, through the aliases
/// its value's last command names in turn.
pub(super) const MAX_ALIAS_READINGS: usize = 16;

/// What a use of an alias the line defines runs, when it has words of its own.
///
/// It is read as the shell expands it: the last command of the alias's
/// value, with the use's words after its own. So `alias x='rm -rf'; x /etc`
/// runs `rm -rf /etc`, and `alias x='env '; x rm -rf /etc` runs `env rm
/// -rf /etc`. There is one for each value the alias may have. When that
/// command names an alias in turn, it is expanded too. But it never expands
/// an alias the expansion has already gone through (`alias rm='rm -i'; rm
/// -rf build` runs `rm -i -rf build`).
///
/// `None` when `unit` is no such use. A use without words runs the value as
/// it is. That is read where the alias is defined, and placed from where the
/// use is made (see `Definitions::alias_body`).
#[inline(never)]
pub(super) fn alias_readings(split: &mut Split, unit: &Unit) -> Option<Vec<Unit>> {
    if unit.shell != Shell::Posix || unit.args.is_empty() || !expands_alias(&unit.wrappers) {
        return None;
    }
    split.definitions.alias_commands(unit.program.known()?)?;
    let mut readings = Vec::new();
    let mut todo = vec![(unit.clone(), Vec::<String>::new())];
    while let Some((mut current, mut seen)) = todo.pop() {
        let Some((name, commands)) = alias_of(split, &current, &seen) else {
            current.read_as.aliased = true;
            readings.push(current);
            continue;
        };
        let Some(commands) = commands else {
            split.problem(
                Rule::Unknown,
                "runs an alias the line defines more times than the guard reads",
                Some(&name),
            );
            current.read_as.aliased = true;
            readings.push(current);
            continue;
        };
        if commands.is_empty() {
            current.read_as.aliased = true;
            readings.push(current);
            continue;
        }
        seen.push(name);
        for at in commands {
            let Some(last) = split.output.unit(at) else {
                continue;
            };
            if !split
                .definitions
                .count_alias_words(last.args.len(), unit::MAX_ALIAS_WORDS)
                || readings.len() + todo.len() >= MAX_ALIAS_READINGS
            {
                split.problem(
                    Rule::Unreadable,
                    "uses aliases in more ways than the guard reads",
                    unit.program.known(),
                );
                current.read_as.aliased = true;
                readings.push(current);
                return Some(readings);
            }
            todo.push((joined(&current, last), seen.clone()));
        }
    }
    Some(readings)
}

/// The alias `current` uses, by name, with the commands of its value.
///
/// The commands are `None` for a value the guard does not read. The answer
/// is `None` when it uses no alias, or one the expansion has already gone
/// through (`seen`).
fn alias_of(
    split: &Split,
    current: &Unit,
    seen: &[String],
) -> Option<(String, Option<Vec<usize>>)> {
    let name = current
        .program
        .known()
        .filter(|name| expands_alias(&current.wrappers) && !seen.iter().any(|seen| seen == name))?;
    let commands = match split.definitions.alias_commands(name)? {
        unit::AliasCommands::Known(known) => Some(known.to_vec()),
        unit::AliasCommands::Unread => None,
    };
    Some((name.to_string(), commands))
}

/// `last`, the last command of an alias's value, with the words of `used`, a
/// use of the alias, after its own, run where the use is.
#[inline(never)]
pub(super) fn joined(used: &Unit, last: &Unit) -> Unit {
    let mut unit = used.clone();
    unit.program = last.program.clone();
    unit.form.plain_time = last.form.plain_time;
    unit.args = last.args.iter().chain(&used.args).cloned().collect();
    // Which words only read as assignments, when both units know theirs.
    let (last_looks, used_looks) = (last.arg_marks.lookalikes(), used.arg_marks.lookalikes());
    unit.arg_marks.set_lookalikes(
        if last_looks.len() == last.args.len() && used_looks.len() == used.args.len() {
            last_looks.iter().chain(&used_looks).copied().collect()
        } else {
            Vec::new()
        },
    );
    unit.wrappers.extend(last.wrappers.iter().cloned());
    unit
}

/// When `unit` is a use of an alias with words, add it and its readings.
///
/// See [`alias_readings`]. The use itself, by its name, is a call of the
/// alias's value, placed where it is made. Each reading is judged as a
/// command written there, with at most `wrappers` more to come off. One
/// reading takes the place of `unit`, which [`add_launched`] goes on with
/// (`false`). With two or more, each may be the one that runs. So each is
/// read as a branch, and all are added (`true`).
/// A function of its own, so that what it holds is not on the stack of
/// [`add_launched`] in the deepest walk of a nested line.
#[inline(never)]
pub(super) fn add_aliased(
    split: &mut Split,
    unit: &mut Unit,
    depth: usize,
    wrappers: usize,
) -> bool {
    let Some(mut readings) = alias_readings(split, unit) else {
        return false;
    };
    split.push(unit.clone());
    if readings.len() < 2 {
        if let Some(only) = readings.pop() {
            *unit = only;
        }
        return false;
    }
    let program = unit.program.text().to_string();
    split.depth.enter_branches(1);
    for (index, reading) in readings.into_iter().enumerate() {
        if index > 0 && !split.work.fork(MAX_FORKS) {
            split.problem(
                Rule::Unreadable,
                "reads in too many ways to judge each",
                Some(&program),
            );
            break;
        }
        add_launched(split, reading, depth, wrappers, None);
    }
    split.depth.leave_branches(1);
    true
}
