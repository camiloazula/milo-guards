//! The aliases a line defines, and the uses of them it has after.

use super::wrapper_loop::add_launched;
use crate::launch::read::alias_words::{aliases, fish_aliases};
use crate::launch::MAX_FORKS;
use crate::unit::{RunsIn, Split, Unit};
use crate::words::fish_words::Spelling;
use crate::{unit, words::fish_words, Rule, Shell};

/// An alias's name and value, and the `alias` argument the value is in.
///
/// The last part also tells where in that argument the value starts.
type Definition = (String, String, Option<(usize, usize)>);

/// Reads each `NAME=VALUE` of the `alias` at `shell_at` as a body of its own.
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
    let fish = split.reads_fish();
    let definitions: Vec<Definition> = split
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
        // it; what cannot be is taken as written, and the line is unknown.
        let (value, within) = match fish.then(|| fish_words::to_posix(&value)) {
            Some(Spelling::Other(spelled)) => (spelled, None),
            _ => (value, within),
        };
        // One the line surely runs, in this shell, takes the place of those
        // before it.
        let replaces = split.runs_once_here();
        let first = split.next_unit();
        split.enter_branches(1);
        split.enter_bodies(1);
        split.enter_repeats(1);
        split.begin_body();
        split.note_last_read(0..0);
        if let Some((arg, byte)) = within {
            split.launch_at(shell_at, arg, byte);
        }
        unit::script_in(split, &value, shell, depth + 1, RunsIn::ThisShell);
        split.launch_done();
        let command = split.take_last_read();
        split.alias_command(&name, command, replaces);
        split.end_body(Some(&name));
        split.leave_repeats(1);
        split.leave_bodies(1);
        split.leave_branches(1);
        split.note_alias_body(&name, first..split.next_unit());
    }
}

/// Whether zsh and bash still expand aliases after the command's front words
/// `wrappers`.
///
/// The words are `time` (and `!`, which is no wrapper), and zsh's `nocorrect`.
/// Behind any other (`sudo x`, `env x`, `command x`, `builtin x`, `noglob x`)
/// the name is a program's.
pub(super) fn expands_alias(wrappers: &[String]) -> bool {
    wrappers
        .iter()
        .all(|wrapper| matches!(wrapper.as_str(), "time" | "nocorrect"))
}

/// The most commands one use of an alias is read as.
///
/// The count follows the aliases its value's last command names in turn.
pub(super) const MAX_ALIAS_READINGS: usize = 16;

/// Returns what a use of a line-defined alias with its own words runs.
///
/// It is read as the shell expands it: the last command of the alias's
/// value, with the use's words after its own. So `alias x='rm -rf'; x /etc`
/// runs `rm -rf /etc`, and `alias x='env '; x rm -rf /etc` runs `env rm
/// -rf /etc`. There is one for each value the alias may have. When that
/// command names an alias in turn, it is expanded too. But it never expands
/// an alias the expansion has already gone through (`alias rm='rm -i'; rm
/// -rf build` runs `rm -i -rf build`).
///
/// It is `None` when `unit` is no such use. A use without words runs the value
/// as it is. The value is read where the alias is defined, and placed from
/// where the use is made (see `Split::note_alias_body`).
#[inline(never)]
pub(super) fn alias_readings(split: &mut Split, unit: &Unit) -> Option<Vec<Unit>> {
    if unit.shell != Shell::Posix || unit.args.is_empty() || !expands_alias(&unit.wrappers) {
        return None;
    }
    split.alias_commands(unit.program.known()?)?;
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
            let Some(words) = split.unit(at).map(|last| last.args.len()) else {
                continue;
            };
            if !split.count_alias_words(words, unit::MAX_ALIAS_WORDS)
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
            if let Some(last) = split.unit(at) {
                todo.push((joined(&current, last), seen.clone()));
            }
        }
    }
    Some(readings)
}

/// Returns the alias `current` uses, by name, with the commands of its value.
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
    let commands = match split.alias_commands(name)? {
        unit::AliasCommands::Known(known) => Some(known.to_vec()),
        unit::AliasCommands::Unread => None,
    };
    Some((name.to_string(), commands))
}

/// Returns the last command of an alias's value, with a use's words after its own.
///
/// `last` is that command, and `used` is a use of the alias. It runs where the
/// use is.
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

/// Adds `unit` and its readings when it is a use of an alias with words.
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
    split.enter_branches(1);
    for (index, reading) in readings.into_iter().enumerate() {
        if index > 0 && !split.count_fork(MAX_FORKS) {
            split.problem(
                Rule::Unreadable,
                "reads in too many ways to judge each",
                Some(&program),
            );
            break;
        }
        add_launched(split, reading, depth, wrappers, None);
    }
    split.leave_branches(1);
    true
}
