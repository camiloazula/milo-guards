//! The steps for one program that need the split, not only its words.
//!
//! Each step reads the walk's state, or notes a finding, as it reads one
//! program. The steps are: the assignments after `time`, the commands a
//! variable names, the options `ZIPOPT` gives `zip`, the programs `find -exec`
//! runs, and the foreign code an interpreter loads.

use std::rc::Rc;

use crate::inline_code::{self, Language};
use crate::launch::read::commands::assignment_at;
use crate::launch::read::find::{find_targets, follows_starts};
use crate::launch::read::interpreters::is_node;
use crate::launch::read::named_commands::{
    besides, commands, NamedCommand, NamedCommands, LEAST_READ, TOO_MANY,
};
use crate::launch::{add, Launch, MAX_WRAPPERS};
use crate::unit::{self, Arg, Split, Unit};
use crate::{Rule, Shell};

/// Notes the command after the assignments a command-starting word steps over.
///
/// An example is `time -p PATH=/tmp/e f`. It is a command with an assignment in
/// front of it.
pub(super) fn note_stepped_assignments(split: &mut Split, unit: &Unit) {
    let fish = split.reads_fish();
    let Some(first) = (0..unit.args.len().min(8)).find(|&at| assignment_at(unit, at, fish)) else {
        return;
    };
    let words: Vec<&str> = unit
        .args
        .iter()
        .enumerate()
        .skip(first)
        .skip_while(|(at, _)| assignment_at(unit, *at, fish))
        .filter_map(|(_, word)| word.known())
        .collect();
    split.note_prefixed(&words);
}

/// Returns `launched`, with the commands the program runs besides.
///
/// `launched` is what the program `key` of `unit` does (see [`commands`]). The
/// line names those commands in a variable it sets or in an option. A value the
/// line sets once may be read at every program that reads it. So those readings
/// are bounded as a line's own text is, and past it the line is unreadable.
pub(super) fn with_commands(split: &mut Split, key: &str, unit: &Unit, launched: Launch) -> Launch {
    let NamedCommands {
        shell,
        commands: named,
        too_many,
        libraries,
    } = commands(key, unit);
    if too_many {
        split.problem(Rule::Unreadable, TOO_MANY, None);
    }
    for library in libraries {
        split.problem(
            Rule::Unknown,
            "loads a library into the program",
            Some(library.text()),
        );
    }
    let mut lines = Vec::new();
    for NamedCommand {
        line,
        from_variable,
    } in named
    {
        if from_variable {
            if let Some(text) = line.known() {
                if !unit::read_variable_command(split, text.len().max(LEAST_READ) + 1) {
                    break;
                }
            }
        }
        lines.push(line);
    }
    if lines.is_empty() {
        return launched;
    }
    besides(launched, shell, lines)
}

/// Puts the options `ZIPOPT` (or `ZIP`) gives in front of `zip`'s own.
///
/// `zip` reads them in that order. A dynamic value may hold any option, `-m`
/// among them.
#[inline(never)]
pub(super) fn zip_options(split: &mut Split, unit: &mut Unit) {
    let read = split.zip_env().read();
    for (reason, text) in read.problems {
        split.problem(Rule::Unknown, reason, text.as_deref());
    }
    let mut words = read.words;
    words.append(&mut unit.args);
    unit.args = words;
}

/// The most work `find -exec` may be read to do for one line.
///
/// It counts all the `find`s inside `find`s, in bytes of the program and
/// arguments built to pass on, with `{}` replaced. Each level runs the
/// program once for each place it searches. So the work could grow as fast
/// as the line is long, or faster. Counting arguments would not do: one
/// holding a thousand `{}` is a thousand times the bytes of one that holds
/// none.
const MAX_EXEC_WORK: usize = 1024 * 1024;

/// Adds the program that each `find` action runs as a unit.
///
/// The actions `-exec`, `-execdir`, `-ok` and `-okdir` run a program for each
/// file found. Each becomes a unit, with `{}` a file under each place it
/// searches.
pub(super) fn find_exec(split: &mut Split, unit: &Unit, depth: usize) {
    // A `find` that runs a `find` that runs a `find` ... would be walked as
    // deep as the line is long.
    if split.find_exec_depth() >= MAX_WRAPPERS {
        split.problem(
            Rule::Unreadable,
            "wraps a program in too many others to read",
            None,
        );
        return;
    }
    split.enter_find_execs(1);
    run_each(split, unit, depth);
    split.leave_find_execs(1);
}

/// Runs [`find_exec`], once it is known how deep it is.
fn run_each(split: &mut Split, unit: &Unit, depth: usize) {
    let targets = find_targets(&unit.args);
    let follows = follows_starts(&unit.args);
    let mut iter = unit.args.iter();
    while let Some(arg) = iter.next() {
        if !matches!(arg.known(), Some("-exec" | "-execdir" | "-ok" | "-okdir")) {
            continue;
        }
        let command: Vec<&Arg> = iter
            .by_ref()
            .take_while(|arg| !matches!(arg.known(), Some(";" | "+")))
            .collect();
        let Some((program, rest)) = command.split_first() else {
            continue;
        };
        let placeholder = rest
            .iter()
            .any(|arg| arg.known().is_some_and(|text| text.contains("{}")));
        // What each argument weighs before the path is put in for its `{}`.
        let shape: Vec<(usize, usize)> = rest
            .iter()
            .map(|arg| {
                let holes = arg.known().map_or(0, |text| text.matches("{}").count());
                (arg.text().len() + 1, holes)
            })
            .collect();
        let fixed = program.text().len() + 1 + shape.iter().map(|(bytes, _)| bytes).sum::<usize>();
        let holes: usize = shape.iter().map(|(_, holes)| holes).sum();
        for target in &targets {
            // The path goes in for each `{}`, or on the end when there is none.
            let path = target.text().len();
            let built = fixed + holes * path + if placeholder { 0 } else { path + 1 };
            if !split.count_find_work(built + 1, MAX_EXEC_WORK) {
                split.problem(Rule::Unreadable, "runs too many programs to read", None);
                return;
            }
            let mut args: Vec<Arg> = rest
                .iter()
                .map(|arg| match (arg.known(), target) {
                    (Some(text), Arg::Known(path)) if text.contains("{}") => {
                        Arg::Known(text.replace("{}", path))
                    }
                    (Some(text), _) if text.contains("{}") => Arg::Unknown(text.to_string()),
                    _ => (*arg).clone(),
                })
                .collect();
            // `-exec rm \;` with no `{}` passes the file as the last argument.
            if !placeholder {
                args.push(target.clone());
            }
            let mut found = Unit::new(Shell::Posix, (*program).clone(), args, None);
            found.wrappers.push("find".to_string());
            found.acts.followed = follows;
            found.startup = Rc::clone(&unit.startup);
            add(split, found, depth);
        }
    }
}

/// Whether node or python is told to load code the guard does not read.
///
/// Node is given code inline or from its input. It may be told to run code from
/// a `data:` URL by its own options, or by the `NODE_OPTIONS` it is given.
/// Python is the same when `PYTHONPATH` puts a folder outside the workspace
/// where its imports look.
pub(in crate::launch) fn loads_foreign(key: &str, unit: &Unit, split: &Split) -> bool {
    match inline_code::language(key) {
        Some(Language::JavaScript) if is_node(key) => {
            inline_code::loads_foreign_code(&unit.args)
                || inline_code::options_load_foreign_code(split.node_options().values())
        }
        Some(Language::Python) => inline_code::path_loads_foreign_code(split.python_path()),
        // `ruby -r lib`, `-I dir`, `-x`: code it loads first, or reads
        // otherwise, which the guard does not read.
        Some(Language::Ruby) => !inline_code::ruby_reads_input(key, &unit.args),
        // `perl -M Mod`, `-I dir`, `-x`, `-d`: code it loads first, or finds
        // elsewhere.
        Some(Language::Perl) => !inline_code::perl_reads_input(&unit.args),
        _ => false,
    }
}
