//! Taking the wrappers off a program, and reading the scripts it runs.
//!
//! `sudo rm` is `rm`, run as root. A program started with a script (`bash -c`,
//! `cmd /c`, `powershell -Command`, `eval`, `trap`, `Invoke-Expression`) has
//! that script split in its own grammar. A package runner (`npx`, `uvx`,
//! `bunx`) is a wrapper for the program it names.
//!
//! The work is in two layers. `read/` tells what a program does with its
//! arguments, as a [`Launch`], and never touches the split. The folder `add/`
//! is the driver: it takes `&mut Split` and applies each `Launch`. This file
//! holds the entry points, `Launch`, the limits, and the names the rest of the
//! crate reads.

use crate::inline_code::{Code, Language};
use crate::located::Source;
use crate::unit::{Arg, InputReader, Split, Unit};
use crate::{Rule, Shell};

mod add;
mod read;

use add::wrapper_loop::add_launched;
use read::families::{launch, Launched};
use read::wrappers::start_process;

// What the rules and the walkers read of a program's arguments. Each name is
// defined in `read/`; this list is the only way in from outside `launch`.
pub(super) use read::commands::{coproc, is_stdin, sourced};
pub(crate) use read::commands::{coproc_name, is_assignment, opens_group, CommandPrefixArgs};
pub(crate) use read::find::{
    find_may_act_on, find_outputs, find_starts, find_targets, find_unread_primary, FIND_VALUED,
};
pub(crate) use read::git::{
    global as git_global, is_long as git_long, is_submodule, Global, Unread,
};
pub(crate) use read::interpreters::{
    after_run, cluster, code_options, dashed_options, fish_codes, has_shell_syntax, is_gem,
    is_interpreter, is_ipython, is_irb, is_node, is_py_launcher, is_python, is_ruby, is_shell,
    is_ts_node, java_loads, loads_ruby_libraries, long_option, option_loads, options, own_args,
    pattern_places, perl_edits, py_picks_three, rails_rc, rake_arguments, rake_options, ruby_tail,
    rubyopt_loads, runs_rake, runs_template, single_dash, spec_loads, testopts_loads, tool_loads,
    valued_options, Dashed, FishCodes, InterpreterOptions, Load, ShellFamily, BUN_VALUES,
    DENO_VALUES,
};
pub(crate) use read::named_commands::{
    cargo_config_file, command_variable, is_command_variable, loads_library, ssh_config_file,
    ssh_written_files,
};
pub(crate) use read::option_readers::after_getopt;
pub(super) use read::option_readers::{after_options, join};
pub(crate) use read::programs::expression_script;
pub(crate) use read::split_output_files::{pieces_names, split_input};
pub(crate) use read::sudo::sudo_edits;
pub(crate) use read::wrappers::{
    gem_config_files, gem_local_files, powershell_file, rbenv_definition, ruby_moved, rvm_in,
    uv_script, MOST_MOVES, RUNNERS,
};

/// How many wrappers may stand in front of a program.
///
/// Past this, the line is too wrapped to read.
const MAX_WRAPPERS: usize = 16;

/// How many times one line may fork into two readings (see [`Launch::Either`]).
///
/// Each fork is one more reading to judge. So this bounds the work, whatever
/// the line does. A plain line has none or a few.
const MAX_FORKS: usize = 32;

/// The most commands a line may give fish in all, nested ones too.
///
/// This holds when each unit gives fish more than one. Each is read alone and
/// with the others.
const MAX_FISH_CODES: usize = 16;

/// What a program does with the rest of its arguments.
#[derive(Clone, PartialEq)]
pub(super) enum Launch {
    /// It is the program the rules judge.
    Itself,
    /// It runs the program at `start` with the arguments after it.
    Runs(usize),
    /// Runs the program at `start` with what its input gives, as `xargs` does.
    ///
    /// The input is put where `replace` stands, or after the arguments.
    Input {
        start: usize,
        replace: Option<String>,
    },
    /// It runs another unit, built from its own parameters.
    Replace(Box<Unit>),
    /// It runs `script` in `shell`.
    ///
    /// The [`Source`] tells which of its arguments the script is, for the ranges
    /// of the line's findings.
    Script(Shell, Arg, Source),
    /// It runs `script` in `shell`, in a folder the line does not say.
    ///
    /// The program chooses the folder (`git submodule foreach`).
    Elsewhere(Shell, Arg, Source),
    /// It runs a script given encoded.
    Encoded,
    /// It reads its commands from its input.
    Reads(InputReader),
    /// It is the program the rules judge.
    ///
    /// Besides, it runs each of these commands through `shell` (`tar
    /// --to-command`, `zip -TT`). It runs them from a dynamic folder when
    /// `moves` (`tar -C`).
    Commands {
        shell: Shell,
        commands: Vec<Arg>,
        moves: bool,
    },
    /// It runs `code`, given inline, in `language`.
    Inline(Language, Code),
    /// It runs a script it downloads.
    Downloaded,
    /// It runs a dynamic script.
    ///
    /// The script is a variable, a substitution, or a process substitution. A
    /// process substitution is a download when what it runs downloads (`python3
    /// <(curl …)`).
    Unread(Arg),
    /// It runs commands the grammar cannot read, said in the reason.
    Opaque(&'static str),
    /// It is read as the inner launch gives, as far as it can be.
    ///
    /// The line is unknown for the reason: what is read is not all it says
    /// (fish syntax the guard cannot spell as POSIX).
    Unsure(&'static str, Box<Launch>),
    /// The line reads two ways and each is judged, so the riskier one
    /// counts.
    Either(Box<Launch>, Box<Launch>),
    /// It does what the inner launch sets, with `time` read as the program.
    ///
    /// In the script it runs, `time` is the program and not the shell's word.
    /// This is the second reading of a script handed to a `sh`, which may be
    /// dash (see `both_readings`, in `add/scripts.rs`).
    Plain(Box<Launch>),
    /// It does what the inner launch sets, started in the folder its own option names.
    ///
    /// Examples are `env -C DIR`, `pnpm --dir DIR` and `start /d DIR`. What
    /// it runs has its relative paths judged from there, and the rest of the
    /// line from where it was. The folder is read as a path of the shell
    /// given, or of the line's own shell when none is. `wsl --cd` names a
    /// folder of its Linux shell.
    In(Arg, Option<Shell>, Box<Launch>),
}

pub(crate) fn add(split: &mut Split, unit: Unit, depth: usize) {
    let outer = split.dotglob_scope();
    // What a wrapper in front of the program sets is the program's only,
    // and so is the folder it starts the program in.
    let values = split.variables_mark();
    let environment = split.own_environments();
    let folders = split.wrapper_folders_mark();
    add_unit(split, unit, depth);
    split.leave_folders(folders);
    split.leave_variables(&values);
    split.restore_carried();
    split.back_to_own_environments(environment);
    split.unscope_dotglob(outer);
}

/// Whether the program a `Start-Process` unit starts may start node.
///
/// If so, a `NODE_OPTIONS` among the variables it is given reaches a node.
/// Such programs are:
/// - node itself, and a runner of its packages;
/// - a shell (`cmd`, `powershell`, `pwsh`, `bash`, `sh` and the rest), by
///   name or path, with or without `.exe`;
/// - a wrapper that runs the program after it (`env`, `sudo`, `wsl`,
///   `timeout`, `xargs` and the others [`launch`] reads);
/// - a dynamic program.
///
/// Any other program is the program the rules judge, and starts nothing the
/// guard reads.
pub(crate) fn starts_node(unit: &Unit) -> bool {
    let Launch::Replace(started) = start_process(unit) else {
        return true;
    };
    let Some(key) = started.key() else {
        return true;
    };
    is_node(&key)
        || matches!(
            key.as_str(),
            "npm" | "npx" | "pnpm" | "pnpx" | "pnx" | "yarn" | "bunx" | "corepack"
        )
        || is_shell(&key)
        || matches!(key.as_str(), "cmd" | "powershell" | "pwsh")
        || !matches!(
            launch(
                &key,
                &started,
                Launched {
                    input: false,
                    fish: false,
                },
            ),
            Launch::Itself | Launch::Reads(_) | Launch::Inline(..)
        )
}

/// Adds `units`, the readings of one command (cmd's `echo\x.exe` may run `echo`
/// or the file).
///
/// Each is judged, so the riskier one counts. Each of two or more may be the
/// one that does not run, so each is read as a branch. So a `cd` among them may
/// not have moved the line (`cd.\a\b.bat` moves it or runs the file).
pub(crate) fn add_readings(split: &mut Split, units: Vec<Unit>, depth: usize) {
    let mut units = units.into_iter();
    let Some(mut first) = units.next() else {
        return;
    };
    let rest: Vec<Unit> = units.collect();
    if rest.is_empty() {
        add(split, first, depth);
        return;
    }
    if !rest.iter().all(|_| split.count_fork(MAX_FORKS)) {
        first.depth = depth;
        split.problem(
            Rule::Unreadable,
            "reads in too many ways to judge each",
            Some(first.program.text()),
        );
        split.push(first);
        return;
    }
    split.enter_branches(1);
    add(split, first, depth);
    for unit in rest {
        add(split, unit, depth);
    }
    split.leave_branches(1);
}

/// Adds `unit`, and each of `others` as another reading of it.
///
/// Each other reading is the same command with its words read as zsh reads them
/// with `extendedglob` on. Each is judged, so the riskier counts. Each is a
/// fork, as [`Launch::Either`] makes. So a line past [`MAX_FORKS`] of them is
/// unreadable.
pub(crate) fn add_either(split: &mut Split, unit: Unit, others: Vec<Unit>, depth: usize) {
    let program = unit.program.text().to_string();
    add(split, unit, depth);
    for other in others {
        if !split.count_fork(MAX_FORKS) {
            split.problem(
                Rule::Unreadable,
                "reads in too many ways to judge each",
                Some(&program),
            );
            return;
        }
        add(split, other, depth);
    }
}

fn add_unit(split: &mut Split, unit: Unit, depth: usize) {
    add_launched(split, unit, depth, MAX_WRAPPERS, None);
}
