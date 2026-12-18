//! What the driver adds for the last launch, once the wrappers are off.
//!
//! [`add_launched`](super::wrapper_loop::add_launched) ends here. The program
//! may be the one the rules judge. Or it runs a script, inline code, commands
//! from its input, or commands named in its arguments. Each outcome adds its
//! units to the split.

use milo_guards_core::reasons::UNSEEN_SCRIPT;

use super::program_steps::{find_exec, loads_foreign};
use super::scripts::enter_shell;
use super::wrapper_loop::{add_flagged, add_launched, add_unjudged};
use crate::finding_message::Message;
use crate::launch::read::commands::{
    coproc_groups, coproc_opens_only, is_assignment_word, opens_group, repeat_opens_only,
    sets_environment, starts_command,
};
use crate::launch::read::families::{inner, Hands};
use crate::launch::read::option_readers::{applet, MULTI_CALL};
use crate::launch::read::split_output_files::split_input;
use crate::launch::read::tools;
use crate::launch::read::wrappers;
use crate::launch::{Launch, MAX_FORKS};
use crate::programs::builtins::STARTS_NOTHING;
use crate::programs::zip_env_options::Names;
use crate::unit::{Arg, Certainty, InputReader, RepeatBody, RunsIn, Split, Unit};
use crate::{inline_code, shell_startup, unit, Rule, Shell};

/// Add `unit`, which reads two ways (`first` and `second`), once for each
/// and with `left` wrappers still to come off, as each may be the one that
/// runs.
pub(super) fn add_either_readings(
    split: &mut Split,
    unit: Unit,
    depth: usize,
    left: usize,
    (first, second): (Launch, Launch),
) {
    if !split.work.fork(MAX_FORKS) {
        add_flagged(
            split,
            unit,
            Rule::Unreadable,
            "reads in too many ways to judge each",
        );
        return;
    }
    // Each reading starts where the line is: a folder the first starts its
    // program in is not the second's.
    let folders = split.locations.folders_mark();
    add_launched(split, unit.clone(), depth, left, Some(first));
    split.leave_folders(folders);
    add_launched(split, unit, depth, left, Some(second));
}

/// Add `unit`, a program that only runs itself, with what it opens or reads
/// besides:
///
/// - the groups a `coproc` or `repeat` opens
/// - the programs `find` runs
/// - the code `NODE_OPTIONS` preloads
pub(super) fn add_itself(split: &mut Split, unit: Unit, key: &str, depth: usize) {
    // `coproc NAME {` with the group's commands on the lines after it runs
    // nothing of its own. What runs is read there, and the walk takes off the
    // `}` that closes the group.
    if key == "coproc" && unit.shell == Shell::Posix && unit.wrappers.is_empty() {
        if let Some(groups) = coproc_opens_only(&unit.args) {
            split.zsh_repeat.note_open_groups(groups);
            return;
        }
    }
    // `repeat 3 {` and `repeat 3 do` with the body on the lines after them,
    // and `repeat 3` with its body the statement after it.
    if key == "repeat" && unit.shell == Shell::Posix {
        if let Some((groups, opens_do)) = repeat_opens_only(&unit.args) {
            split.begin_repeat(if opens_do {
                RepeatBody::Do
            } else {
                RepeatBody::Group
            });
            split.zsh_repeat.note_open_groups(groups);
            return;
        }
        split.zsh_repeat.note_bare_count(unit.args.len() == 1);
    }
    // What `find` picks is handed to the programs its `-exec` runs.
    let first = split.output.next_unit();
    if key == "find" && unit.shell == Shell::Posix {
        find_exec(split, &unit, depth);
    }
    let execs = first..split.output.next_unit();
    // `NODE_OPTIONS='--require ./x.js' npm test`: every node the program
    // starts loads the module first, code the line does not show. A builtin
    // that starts nothing starts no node.
    if !STARTS_NOTHING.contains(&key) {
        if let Some(value) = split.program_env.node_options().preload() {
            let value = value.text().to_string();
            split.problem(
                Rule::Unknown,
                "loads code through NODE_OPTIONS that the guard does not read",
                Some(&value),
            );
        }
    }
    let at = split.output.next_unit();
    split.push(unit);
    split.output.nest(execs, at..at + 1);
}

/// The unit a package runner (`launch` replaced it by `replacement`) runs in
/// place of `unit`, the runner `key`.
pub(super) fn replaced(split: &mut Split, unit: &Unit, key: &str, replacement: Unit) -> Unit {
    // A package runner puts a venv or `node_modules/.bin` on `PATH`, passes
    // npm's config on as environment variables and loads `--env-file`; `bun
    // run` loads `.env`. What it starts has an environment the line does not
    // show.
    split.program_env.enter_own_environments(1);
    // `Start-Process -RedirectStandardInput f` feeds the program it starts
    // the file, which is the next unit.
    if key == "start-process" {
        if let Some(file) = wrappers::standard_input(unit) {
            let at = split.output.next_unit();
            split.redirect_input(at..at + 1, file);
        }
    }
    replacement
}

/// The commands a program runs besides itself, as [`Launch::Commands`]
/// holds them (`tar --to-command`, `zip -TT`).
pub(super) struct GivenCommands {
    /// The shell they run through.
    pub(super) shell: Shell,
    /// Each command, as the argument that gives it.
    pub(super) commands: Vec<Arg>,
    /// Whether they run from a folder only known when it runs (`tar -C`).
    pub(super) moves: bool,
}

/// Add `unit`, the archiver `key`, and the commands it is `given` to run
/// besides.
pub(super) fn add_commands(
    split: &mut Split,
    unit: Unit,
    key: &str,
    given: GivenCommands,
    depth: usize,
) {
    // `split --filter` hands each piece of its file to the command's input.
    let input = (key == "split")
        .then(|| split_input(key, &unit.args))
        .flatten();
    let start = split.output.next_unit() + 1;
    // fish's `-c` commands are fish's own.
    let outer_shell = enter_shell(&mut split.reading_shell, key);
    run_commands(split, unit, given, depth);
    split.reading_shell.restore(outer_shell);
    if let Some(file) = input {
        let end = split.output.next_unit();
        if start < end {
            split.redirect_input(start..end, file);
        }
    }
}

/// Add `unit`, the program `key` that runs `code` given inline in
/// `language`.
pub(super) fn add_inline(
    split: &mut Split,
    mut unit: Unit,
    key: &str,
    language: inline_code::Language,
    code: &inline_code::Code,
    depth: usize,
) {
    // The paths in the code are read as POSIX ones, and a command it runs as
    // a POSIX shell line: on Windows they are neither. Code node is told to
    // run from a `data:` URL first is not read either.
    if unit.shell != Shell::Posix || loads_foreign(key, &unit, split) {
        unit.reads = InputReader::Interpreter;
        split.push(unit);
        return;
    }
    let at = split.output.next_unit();
    split.push(unit);
    inline_code::apply_all(split, at, language, code, depth + 1);
    split.placing.launch_done();
}

/// Add `unit`, the program `key` that runs the code it reads from its input.
pub(super) fn add_reading(
    split: &mut Split,
    mut unit: Unit,
    key: &str,
    reads: InputReader,
    depth: usize,
) {
    // `python3 < <(curl -s https://x)`: the code it reads is a download, as
    // `python3 <(curl -s https://x)` runs one.
    if unit
        .stdin
        .as_ref()
        .is_some_and(|input| input.text() == crate::posix::DOWNLOADED_INPUT)
    {
        add_unjudged(split, unit, Rule::RunDownloaded, Message::run_downloaded());
        return;
    }
    // An interpreter given a here-document or here-string of plain text
    // reads that as its code. The exception is when node is also told to
    // load code from a `data:` URL first. That code runs and is not read, so
    // the line stays unknown whatever its input holds.
    let data = loads_foreign(key, &unit, split);
    let source = match (reads, inline_code::language(key), &unit.stdin) {
        (InputReader::Interpreter, Some(language), Some(Arg::Known(code))) if !data => {
            Some((language, code.clone()))
        }
        _ => None,
    };
    if let Some((language, code)) = source {
        split.push(unit);
        inline_code::apply_input(split, language, &code, depth + 1);
        return;
    }
    unit.reads = reads;
    split.push(unit);
}

/// Marks the line unknown for a command given a variable only known when it runs.
///
/// The variable may be one the shell or the program reads (`time
/// RUBYOPT=$X ruby x.rb`). So the line is unknown, as a program only known
/// when it runs was before the word was stepped over. `own` are the words
/// before the command.
pub(super) fn unknown_assignment(split: &mut Split, own: &[Arg]) {
    if let Some(arg) = own
        .iter()
        .find(|arg| arg.is_unknown() && is_assignment_word(arg))
    {
        split.problem(
            Rule::Unknown,
            "sets a variable for the command to a value only known when it runs",
            Some(arg.text()),
        );
    }
}

/// Note the groups and the `repeat` body that the wrapper `key` of `unit`
/// opens, with its own words `own`.
fn open_groups(split: &mut Split, unit: &Unit, key: &str, own: &[Arg]) {
    // To the grammar, the `}` that closes a group is a command of its own, and
    // it runs nothing. Examples are `coproc { … }`, `time { … }`, `! { … }` and
    // `repeat 3 { … }`.
    // So is the `done` that closes the list of a `do` the walk read as a
    // `repeat`'s (`repeat 3; do { …; }; done`).
    if unit.shell == Shell::Posix
        && (key == "coproc" || key == "do" || starts_command(key, split.reading_shell.family()))
    {
        // zsh's `repeat N` runs what comes after its count again and again:
        // a loop whose body the grammar does not see. Its body is a group
        // or a list after `do` when one follows the count, or else the
        // chain of `&&`, `||` and `|` the command after it starts.
        if key == "repeat" {
            let after = own.get(1).and_then(Arg::known);
            split.begin_repeat(if after == Some("do") {
                RepeatBody::Do
            } else if after.is_some_and(opens_group) {
                RepeatBody::Group
            } else {
                RepeatBody::Short
            });
        }
        let program = if opens_group(key) {
            key.matches('{').count()
        } else {
            0
        };
        split
            .zsh_repeat
            .note_open_groups(program + coproc_groups(own));
        unknown_assignment(split, own);
    }
}

/// Note the environment the wrapper `key` of `unit` hands the program at
/// `start`: whether it sets one, and the values of `NODE_OPTIONS`,
/// `PYTHONPATH`, `ZIPOPT` and `ZIP` it gives.
fn hand_environment(split: &mut Split, key: &str, unit: &Unit, start: usize) {
    split
        .program_env
        .enter_own_environments(usize::from(sets_environment(
            key,
            &unit,
            start,
            split.reading_shell.family(),
        )));
    split
        .program_env
        .add_node_options(wrappers::node_options(&unit.args, start));
    split
        .program_env
        .add_python_paths(wrappers::python_path(&unit.args, start));
    for (name, value) in wrappers::zip_env(&unit.args, start) {
        split
            .program_env
            .set_zip_variable(name, &value, Names::Exact, Certainty::Sure);
    }
}

/// What `unit` runs, after noting what it hands that program. The unit is a
/// wrapper `key` that runs the program at `start` with the arguments after it
/// (`sudo rm -rf x`, `env X=1 cmd`).
///
/// This is a function of its own, so that what it holds is not on the stack of
/// [`add_launched`]. That matters in the deepest walk of a nested line.
#[inline(never)]
pub(super) fn runs_after(
    split: &mut Split,
    mut unit: Unit,
    key: String,
    start: usize,
    depth: usize,
) -> Unit {
    note_wrapper(split, &key, &unit, start);
    let own = unit.args.get(..start).unwrap_or_default();
    open_groups(split, &unit, &key, own);
    // `env X=$(f) cmd`, `env PATH=$PATH:/x make`: as `time` does.
    if key == "env" && unit.shell == Shell::Posix {
        unknown_assignment(split, own);
    }
    hand_environment(split, &key, &unit, start);
    // `env -u ZIPOPT zip`: the variable is out of the program's environment.
    if key == "env" {
        for name in wrappers::env_unset(&unit.args, start) {
            split.program_env.forget(name.as_deref(), Certainty::Sure);
        }
    }
    for (name, value) in wrappers::tf_cli_args(&unit.args, start) {
        // The wrapper's own, which the program has and the line does not.
        split.note_argument_variable_as(name, value, Certainty::Unsure);
    }
    // `env BASH_ENV=f bash`: the shell it starts runs `f`.
    let files = if key == "env" && unit.shell == Shell::Posix {
        shell_startup::env(split, &unit.args[..start], depth)
    } else {
        Vec::new()
    };
    let multi_call = MULTI_CALL.contains(&key.as_str());
    unit = inner(unit, key, start, &Hands::Nothing);
    if multi_call {
        applet(&mut unit);
    }
    for file in files {
        if !shell_startup::push(&mut unit.startup, file) {
            split.startup_overflow();
        }
    }
    unit
}

/// What `unit` runs, after noting what it hands that program. The unit is a
/// wrapper `key` that runs the program at `start` with what it reads on its
/// input (`xargs rm`). Each item it reads takes the place of the word
/// `replace`. This is a function of its own, as [`runs_after`] is.
#[inline(never)]
pub(super) fn runs_from_input(
    split: &mut Split,
    mut unit: Unit,
    key: String,
    start: usize,
    replace: Option<String>,
) -> Unit {
    note_wrapper(split, &key, &unit, start);
    // `xargs -a FILE cmd`: the program's arguments are what the
    // file holds, as if it were redirected onto its input.
    if key == "xargs" {
        if let Some(file) = wrappers::arg_file(unit.args.get(..start).unwrap_or_default()) {
            let at = split.output.next_unit();
            split.read(unit.shell, file.clone());
            split.redirect_input(at..at + 1, file);
        }
    }
    hand_environment(split, &key, &unit, start);
    for (name, value) in wrappers::tf_cli_args(&unit.args, start) {
        // The wrapper's own, which the program has and the line does not.
        split.note_argument_variable_as(name, value, Certainty::Unsure);
    }
    let hands = replace.map_or(Hands::After, Hands::Where);
    unit = inner(unit, key, start, &hands);
    unit
}

/// Add what a wrapper writes its own output to (see [`tools::outputs`]).
///
/// A file is written as a redirect writes it, from where the wrapper runs. A
/// command it pipes the output to is a script of its own for a POSIX shell.
pub(super) fn output_of(split: &mut Split, unit: &Unit, output: tools::ScriptOutput, depth: usize) {
    let shell = unit.shell;
    match output {
        tools::ScriptOutput::File(file) => split.write(shell, file),
        tools::ScriptOutput::Command(Arg::Known(command)) => {
            // Placed at the command: what it pipes to is no argument of
            // its own.
            split.placing.launch_done();
            unit::script_in(split, &command, Shell::Posix, depth + 1, RunsIn::OwnProcess);
        }
        tools::ScriptOutput::Command(command) => split.problem(
            Rule::Unknown,
            "pipes its output to a command only known when it runs",
            Some(command.text()),
        ),
    }
}

/// A script only known when it runs: a download when it is a process
/// substitution that downloads (`bash <(curl …)`), and not read otherwise.
pub(super) fn unread_script(split: &mut Split, script: &Arg) {
    if split.output.is_download(script.text()) {
        split.problem(Rule::RunDownloaded, Message::run_downloaded(), None);
    } else {
        split.problem(Rule::Unknown, UNSEEN_SCRIPT, Some(script.text()));
    }
}

/// Add `unit`, an archiver, and the commands it is `given` to run besides,
/// each nested under it.
///
/// This is a function of its own, so that its locals are not on the stack of
/// [`add_launched`] in the deepest walk of a nested line.
#[inline(never)]
pub(super) fn run_commands(split: &mut Split, unit: Unit, given: GivenCommands, depth: usize) {
    let GivenCommands {
        shell,
        commands,
        moves,
    } = given;
    let at = split.output.next_unit();
    split.push(unit);
    for command in commands {
        let Arg::Known(text) = command else {
            split.problem(
                Rule::Unknown,
                "runs a command only known when it runs",
                Some(command.text()),
            );
            continue;
        };
        // Each runs in a shell of its own, which a `GLOBIGNORE` in front of
        // the program hands the option to.
        let outer = split.options.hidden_snapshot();
        if split.options.scoped_hidden() {
            split.options.hide_for_script();
        }
        // `tar -C dir` runs it from `dir`, or from where the line was:
        // which, only the order of the run shows.
        let outer_dir = moves.then(|| split.dir_snapshot());
        if moves {
            split.move_unknown("the folder it runs in");
        }
        let first = split.output.next_unit();
        // Placed at the command: the archiver's arguments say what it
        // runs, not where in them it is.
        split.placing.launch_done();
        unit::script_in(split, &text, shell, depth + 1, RunsIn::OwnProcess);
        if let Some(place) = outer_dir {
            split.restore_dir(place);
        }
        split
            .output
            .nest(at..at + 1, first..split.output.next_unit());
        split.options.restore_hidden(outer);
    }
}

/// Say what the options of the wrapper `key`, the arguments before the
/// program at `start`, do: `time -o FILE` writes, an option the guard does
/// not know is not read. For `effect` only.
pub(super) fn note_wrapper(split: &mut Split, key: &str, unit: &Unit, start: usize) {
    if split.effect_only.is_on() {
        let own = unit.args.get(..start).unwrap_or_default();
        split
            .effect_only
            .wrapped(crate::programs::option_effects::wrapper(key, own));
    }
}
