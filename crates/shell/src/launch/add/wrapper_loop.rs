//! The driver's loop: take the wrappers off a unit, one at a time.
//!
//! Each wrapper comes off, and the program it runs takes its place. When a
//! wrapper runs a script, the script is split in its own grammar. The loop ends
//! at the last launch, which `outcomes.rs` adds.

use milo_guards_core::reasons::UNSEEN_PROGRAM;

use super::alias::add_aliased;
use super::outcomes::{
    add_commands, add_either_readings, add_inline, add_itself, add_reading, output_of, replaced,
    runs_after, runs_from_input, unread_script, GivenCommands,
};
use super::program_steps::{note_stepped_assignments, with_commands, zip_options};
use super::scripts::{add_plain, add_script, both_readings, fish_launch, Launching};
use crate::finding_message::Message;
use crate::launch::read::commands::{
    assigned_before, command_after, fed, keeps_its_words, runs_variable, starts_command,
    CommandPrefixArgs, StartedBy,
};
use crate::launch::read::families::{launch, Launched};
use crate::launch::read::fish_files;
use crate::launch::read::interpreters::{fish_codes, is_ruby, ShellFamily};
use crate::launch::read::named_commands;
use crate::launch::read::tools;
use crate::launch::read::wrappers;
use crate::launch::read::wrappers::{env_sets, ruby_moved, start};
use crate::launch::{Launch, MAX_FISH_CODES};
use crate::programs::builtins::STARTS_NOTHING;
use crate::unit::{Arg, Split, Unit};
use crate::{unit, words::dotglob, Rule, Shell};

/// The note on a program that runs a script given encoded, such as
/// `powershell -EncodedCommand`.
const ENCODED_SCRIPT: &str = "runs an encoded script that cannot be read";

/// Adds a unit and what it launches, taking its wrappers off in a loop.
///
/// At most `wrappers` more may come off. The first launch is `given` when there
/// is one: one reading of a line that [`Launch::Either`] reads two ways. Both
/// readings share the wrappers left. So a line past them is too wrapped,
/// however it forks.
///
/// Each turn reads what the program launches. A wrapper hands the loop the
/// command it runs, which the next turn reads. Any other launch is the last,
/// and its helper adds the unit.
pub(in crate::launch) fn add_launched(
    split: &mut Split,
    mut unit: Unit,
    depth: usize,
    wrappers: usize,
    mut given: Option<Launch>,
) {
    unit.depth = depth;
    for used in 0..wrappers {
        let left = wrappers - used;
        let Some((read, key, launched)) = read_program(split, unit, depth, left, &mut given) else {
            return;
        };
        unit = read;
        match launched {
            // A wrapper: the command it runs is read next.
            Launch::Runs(start) => unit = runs_after(split, unit, key, start, depth),
            Launch::Input { start, replace } => {
                unit = runs_from_input(split, unit, key, start, replace);
            }
            Launch::Replace(replacement) => unit = replaced(split, &unit, &key, *replacement),
            last => return add_last(split, unit, &key, last, depth, left),
        }
    }
    add_unjudged(
        split,
        unit,
        Rule::Unreadable,
        "wraps a program in too many others to read",
    );
}

/// Adds `unit`, whose program `key` launches `launched`, which is no wrapper.
///
/// What it runs is read in its own way. At most `left` wrappers may still come
/// off what it runs.
fn add_last(split: &mut Split, unit: Unit, key: &str, launched: Launch, depth: usize, left: usize) {
    let elsewhere = matches!(launched, Launch::Elsewhere(..));
    match launched {
        // The unit is read again, with the launch this one holds.
        Launch::In(folder, shell, inner) => {
            split.start_in(&folder, shell.unwrap_or(unit.shell));
            add_launched(split, unit, depth, left, Some(*inner));
        }
        Launch::Unsure(reason, inner) => {
            split.problem(Rule::Unknown, reason, Some(unit.program.text()));
            add_launched(split, unit, depth, left, Some(*inner));
        }
        Launch::Plain(inner) => add_plain(split, unit, depth, left, *inner),
        Launch::Either(first, second) => {
            add_either_readings(split, unit, depth, left, (*first, *second));
        }
        // The program runs code the guard reads in its own grammar.
        Launch::Script(shell, script, source) | Launch::Elsewhere(shell, script, source) => {
            let launching = Launching {
                key,
                shell,
                elsewhere,
                depth,
            };
            add_script(split, unit, launching, (script, source));
        }
        Launch::Commands {
            shell,
            commands,
            moves,
        } => {
            let given = GivenCommands {
                shell,
                commands,
                moves,
            };
            add_commands(split, unit, key, given, depth);
        }
        Launch::Inline(language, code) => {
            add_inline(split, unit, key, language, &code, depth);
        }
        Launch::Reads(reads) => add_reading(split, unit, key, reads, depth),
        // The program runs nothing more, or nothing the guard can read.
        Launch::Itself => add_itself(split, unit, key, depth),
        Launch::Encoded => add_unjudged(split, unit, Rule::Unknown, ENCODED_SCRIPT),
        Launch::Downloaded => {
            add_unjudged(split, unit, Rule::RunDownloaded, Message::run_downloaded());
        }
        Launch::Unread(script) => add_unread(split, unit, &script),
        Launch::Opaque(reason) => add_flagged(split, unit, Rule::Unreadable, reason),
        // A wrapper is read by the loop in [`add_launched`], never here.
        Launch::Runs(_) | Launch::Input { .. } | Launch::Replace(_) => {}
    }
}

/// Returns what the program of `unit` runs, when `unit` is read one more time.
///
/// It gives `unit` with the key of its program, and what that program launches.
/// The notes the program calls for are made on the way. It is `None` when the
/// unit is added here, as it is, or is not read at all.
fn read_program(
    split: &mut Split,
    mut unit: Unit,
    depth: usize,
    left: usize,
    given: &mut Option<Launch>,
) -> Option<(Unit, String, Launch)> {
    // What the unit does besides what it runs is noted once, when it is first
    // read: not again for each way it reads.
    let first_reading = given.is_none();
    if first_reading && expand_alias(split, &mut unit, depth, left) {
        return None;
    }
    // `env GLOBIGNORE=x bash -c '…'` hands the option to what it runs.
    if unit.args.iter().any(dotglob::assigns_hiding) {
        split.hand_dotglob_on();
    }
    let (mut unit, key) = named_program(split, unit)?;
    // `ruby -C DIR x.rb` runs the script in another folder.
    if first_reading && is_ruby(&key) && ruby_moved(&key, &unit).is_some() {
        split.starts_elsewhere();
    }
    if skips_spelled_reading(split, &unit, &key) {
        return None;
    }
    settle_program(split, &mut unit, &key);
    let input = fed(&unit) || split.inherits_input();
    if first_reading {
        note_beside_the_program(split, &unit, &key, depth);
    }
    // `repeat 3; do rm -rf build; done`: the `do` the walk read as the list
    // of the `repeat` before it runs the command after it.
    if key == "do" && unit.shell == Shell::Posix && split.take_expected_do() {
        *given = Some(command_after(
            CommandPrefixArgs::of(&unit, split.reads_fish()),
            0,
            StartedBy::Repeat,
        ));
    }
    if first_reading && gives_fish_too_many_commands(split, &unit, &key) {
        split.push(unit);
        return None;
    }
    let launched = next_launch(split, &unit, &key, input, given.take());
    note_launched(split, &unit, &key);
    if reads_unread_variable(split, &unit, &key, &launched) {
        split.push(unit);
        return None;
    }
    note_assignments(split, &unit, &key, &launched);
    Some((unit, key, launched))
}

/// Adds `unit` with a finding about its program, which cannot be read as it is.
///
/// Nothing more of it is added.
pub(super) fn add_flagged(split: &mut Split, unit: Unit, rule: Rule, said: impl Into<Message>) {
    split.problem(rule, said, Some(unit.program.text()));
    split.push(unit);
}

/// Adds `unit`, whose program runs `script`, which the guard cannot read.
fn add_unread(split: &mut Split, unit: Unit, script: &Arg) {
    unread_script(split, script);
    split.push(unit);
}

/// Adds `unit` with a finding about the line as a whole, not about its program.
pub(super) fn add_unjudged(split: &mut Split, unit: Unit, rule: Rule, said: impl Into<Message>) {
    split.problem(rule, said, None);
    split.push(unit);
}

/// Reads `unit`, a use of an alias the line defines, as what the alias runs.
///
/// An example is `alias g=git; g clean -fdx`, which runs `git clean -fdx`.
/// The answer is whether that added the unit. It did when the alias has more
/// than one reading.
fn expand_alias(split: &mut Split, unit: &mut Unit, depth: usize, left: usize) -> bool {
    !unit.read_as.aliased
        && unit.shell == Shell::Posix
        && !unit.args.is_empty()
        && unit
            .program
            .known()
            .is_some_and(|name| split.is_alias(name))
        && add_aliased(split, unit, depth, left)
}

/// Returns the key of the program of `unit`, when the guard can read it.
///
/// See [`Unit::key`]. A program a brace list names, or a dynamic one, is added
/// as it is, and `None` comes back.
fn named_program(split: &mut Split, mut unit: Unit) -> Option<(Unit, String)> {
    if unit.shell == Shell::Posix {
        if let Some(program) = unit.program.known() {
            // `command {rm,-rf,~}`: the shell spells the list out into
            // words, and the first is the program.
            if crate::path::brace_expansion(program) {
                add_flagged(
                    split,
                    unit,
                    Rule::Unreadable,
                    "runs a program a brace list names, which cannot be read",
                );
                return None;
            }
            // `env ./* -rf /`: the first name a wildcard matches is the
            // program. Where nothing wraps the program, the line's own
            // grammar has said whether its wildcard is quoted.
            if !unit.wrappers.is_empty() && unit::pattern(program) {
                unit.program = Arg::Unknown(program.to_string());
            }
        }
    }
    let Some(key) = unit.key() else {
        add_flagged(split, unit, Rule::Unknown, UNSEEN_PROGRAM);
        return None;
    };
    Some((unit, key))
}

/// Whether `unit` is a reading to leave out.
///
/// It is a reading with the words a brace list makes, for a command whose
/// own change to the line they would make again or undo. Such a change is
/// an option it sets, a variable, a folder, or a name it defines. It is read
/// as written, and a list in it is unknown.
fn skips_spelled_reading(split: &mut Split, unit: &Unit, key: &str) -> bool {
    // A move to a folder a variable holds is read with each value, as one
    // the line may make.
    let moves = matches!(key, "cd" | "chdir" | "pushd");
    if !(split.in_spelled_reading()
        && keeps_its_words(key, unit)
        && !(split.in_valued_reading() && moves))
    {
        return false;
    }
    // The reading with the values of variables is no list the guard fails
    // to spell out: it only is not made twice.
    if !split.in_valued_reading() {
        split.unspelled(Some(unit.program.text()));
    }
    true
}

/// Settles what the line says about the program `key` of `unit`:
///
/// - the options of `zip` its environment gives
/// - the variables a runner reads
/// - the long options by their whole names
/// - whether `time` is the program
fn settle_program(split: &mut Split, unit: &mut Unit, key: &str) {
    // `ZIPOPT=-m zip …`: zip reads its options from there first, on Windows
    // too (`$env:ZIPOPT`, `set ZIPOPT=`).
    if key == "zip" && !split.zip_env().is_empty() {
        zip_options(split, unit);
    }
    // What the line sets for the program where it runs, which a runner reads
    // (`npm_config_call='…' npx`).
    unit.argument_variables = split.argument_variables().clone();
    // The long options of the GNU programs the guard reads the options of
    // are read by their whole names (`cp --target=DIR`).
    if let Some(args) = crate::programs::gnu_long_options::whole(key, &unit.args) {
        unit.args = args;
    }
    // `time` is the shell's word only where it is written bare and the shell
    // has it. A path (`/usr/bin/time`) and a plain `sh`'s `time` are the
    // program, which runs its first word.
    if key == "time" && (split.has_no_time_word() || unit.program.text() != key) {
        unit.form.plain_time = true;
    }
}

/// Notes what the program `key` of `unit` does besides what it runs.
///
/// It may load a library, write files, or pipe its output to a command. The
/// note is made once for the unit, however many ways it reads.
fn note_beside_the_program(split: &mut Split, unit: &Unit, key: &str, depth: usize) {
    // `LD_PRELOAD=x.so cmd`: the program loads a library the line does not
    // show.
    if !STARTS_NOTHING.contains(&key) {
        if let Some(library) = named_commands::loaded_library(unit) {
            split.problem(
                Rule::Unknown,
                "loads a library into the program",
                Some(&library),
            );
        }
    }
    if unit.shell == Shell::Cmd {
        return;
    }
    // What a tracer, `script` or `time` writes its own output to.
    for output in tools::outputs(key, &unit.args) {
        output_of(split, unit, output, depth);
    }
    // What fish writes besides: its own output files, and what it keeps for
    // later shells.
    let code = if split.reads_fish() {
        fish_files::LineShell::Fish
    } else if split.reads_known_non_fish() {
        fish_files::LineShell::Other
    } else {
        fish_files::LineShell::Unknown
    };
    for file in fish_files::written(key, &unit.args, unit.shell == Shell::Posix, code) {
        split.write(unit.shell, file);
    }
}

/// Whether `unit`, a fish, is given more commands than the line may give fish.
///
/// The limit is [`MAX_FISH_CODES`] in all. It is noted when it is passed.
fn gives_fish_too_many_commands(split: &mut Split, unit: &Unit, key: &str) -> bool {
    if ShellFamily::of(key) != Some(ShellFamily::Fish) {
        return false;
    }
    let codes = fish_codes(&unit.args).codes.len();
    if codes <= 1 || split.count_fish_codes(codes, MAX_FISH_CODES) {
        return false;
    }
    split.problem(
        Rule::Unknown,
        "gives fish more commands than are read",
        Some(unit.program.text()),
    );
    true
}

/// Returns what the program `key` of `unit` runs.
///
/// It is the launch `given`, when the line is read that way. Otherwise it is
/// what the program says.
fn next_launch(
    split: &mut Split,
    unit: &Unit,
    key: &str,
    input: bool,
    given: Option<Launch>,
) -> Launch {
    if let Some(given) = given {
        return given;
    }
    if key == "start"
        && unit.shell == Shell::Posix
        && (split.on_windows() || split.drives_mounted())
    {
        return git_bash_start(split, unit);
    }
    let fish = split.reads_fish();
    let launched = launch(key, unit, Launched { input, fish });
    let launched = if fish {
        fish_launch(key, unit, launched)
    } else {
        launched
    };
    both_readings(key, with_commands(split, key, unit, launched))
}

/// Reads Git Bash's `start`, which runs `cmd //c start`.
///
/// cmd's `start` runs the program after its title and options. A `//d`
/// among them is the `/d` the shell hands it, where the walk did not read it
/// so. That happens on a host that only names the mount. There the line
/// without the mount does not know `start`, so its effect is not known.
fn git_bash_start(split: &mut Split, unit: &Unit) -> Launch {
    if !split.on_windows() {
        split.note_mounted_start();
    }
    let args: Vec<Arg> = unit
        .args
        .iter()
        .map(|arg| {
            arg.known()
                .and_then(crate::posix::msys_switch)
                .map_or_else(|| arg.clone(), Arg::Known)
        })
        .collect();
    start(&args)
}

/// Notes what the program `key` of `unit` has besides what it runs:
///
/// - the assignments a word that starts a command steps over
/// - the project files a runner sets up from
/// - what a runner of bundler notes
fn note_launched(split: &mut Split, unit: &Unit, key: &str) {
    // `time PATH=/tmp/e f`, `repeat 2 PATH=/tmp/e f`: the assignments the
    // word steps over are in front of the command after them.
    if unit.shell == Shell::Posix
        && (key == "coproc" || key == "do" || starts_command(key, split.reading_shell_family()))
    {
        note_stepped_assignments(split, unit);
    }
    // A runner that sets a project up from a file outside the workspace runs
    // that file's code (`bundle exec --gemfile=/x/Gemfile`, `uv run
    // --project /x`).
    for folder in wrappers::project_folders(key, unit) {
        split.project_file(
            &folder.value,
            unit.program.text(),
            unit.shell,
            folder.other_case,
        );
    }
    if let Some(reason) = wrappers::bundle_note(key, unit) {
        split.problem(Rule::Unknown, reason, Some(unit.program.text()));
    }
}

/// Whether `launched`, the script the runner `key` of `unit` runs, is the
/// command `npm_config_call` sets.
///
/// That command runs once for each `npx`, and its readings are bounded as a
/// line's own text is.
fn reads_unread_variable(split: &mut Split, unit: &Unit, key: &str, launched: &Launch) -> bool {
    let Launch::Script(_, script, _) = launched else {
        return false;
    };
    runs_variable(key, unit, script) && !unit::read_from_variable(split, script.text())
}

/// Notes the assignments a wrapper hands the program's environment.
///
/// `env X=1 cmd` and `env -u X cmd` change the program's environment, as
/// `coproc X=1 cmd` and `time X=1 cmd` do.
fn note_assignments(split: &mut Split, unit: &Unit, key: &str, launched: &Launch) {
    if !split.is_read_for_effect() || unit.shell == Shell::Cmd {
        return;
    }
    let names = match key {
        "env" => env_sets(&unit.args),
        key if unit.shell == Shell::Posix
            && (key == "coproc" || starts_command(key, split.reading_shell_family())) =>
        {
            assigned_before(unit, launched, split.reads_fish())
        }
        _ => Vec::new(),
    };
    for name in names {
        split.note_set_for_effect(&name);
    }
}
