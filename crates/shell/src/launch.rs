//! Taking the wrappers off a program, and reading the scripts it runs.
//!
//! `sudo rm` is `rm`, run as root. A program started with a script (`bash -c`,
//! `cmd /c`, `powershell -Command`, `eval`, `trap`, `Invoke-Expression`) has
//! that script split in its own grammar. A package runner (`npx`, `uvx`,
//! `bunx`) is a wrapper for the program it names.
//!
//! The work is in two layers. `read/` says what a program does with its
//! arguments, as a [`Launch`], and never touches the split. The folder `add/`
//! is the driver: it takes `&mut Split` and applies each `Launch`. This file
//! holds the entry points, `Launch`, the limits, and the names the rest of the
//! crate reads.

use crate::inline_code::{Code, Language};
use crate::located::Source;
use crate::unit::{Arg, Reads, Split, Unit};
use crate::{Rule, Shell};

mod add;
mod read;

use add::wrapper_loop::add_launched;
use read::families::{launch, Launched};
use read::wrappers::start_process;

// What the rules and the walkers read of a program's arguments. Each name is
// defined in `read/`; this list is the only way in from outside `launch`.
pub(super) use read::commands::{coproc, is_stdin, sourced};
pub(crate) use read::commands::{coproc_name, is_assignment, opens_group, Operands};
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
    valued_options, Dashed, FishCodes, Load, Options, ShellFamily, BUN_VALUES, DENO_VALUES,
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

/// How many wrappers may stand in front of a program before the line is
/// too wrapped to read.
const MAX_WRAPPERS: usize = 16;

/// How many times one line may fork into two readings (see
/// [`Launch::Either`]): each fork is one more reading to judge, so this
/// bounds the work whatever the line does. A plain line has none or a few.
const MAX_FORKS: usize = 32;

/// The most commands a line may give fish in all, nested ones too, when each
/// unit gives it more than one: each is read alone and with the others.
const MAX_FISH_CODES: usize = 16;

/// What a program does with the rest of its arguments.
#[derive(Clone, PartialEq)]
pub(super) enum Launch {
    /// It is the program the rules judge.
    Itself,
    /// It runs the program at `start` with the arguments after it.
    Runs(usize),
    /// `xargs`: it runs the program at `start` with what its input gives,
    /// put where `replace` stands or after the arguments.
    Input {
        start: usize,
        replace: Option<String>,
    },
    /// It runs another unit, built from its own parameters.
    Replace(Box<Unit>),
    /// It runs `script` in `shell`; the [`Source`] says which of its
    /// arguments the script is, for the ranges of the line's findings.
    Script(Shell, Arg, Source),
    /// It runs `script` in `shell`, in a folder of its own choosing that
    /// the line does not say (`git submodule foreach`).
    Elsewhere(Shell, Arg, Source),
    /// It runs a script given encoded.
    Encoded,
    /// It reads its commands from its input.
    Reads(Reads),
    /// It is the program the rules judge. Besides, it runs each of these
    /// commands through `shell` (`tar --to-command`, `zip -TT`). It runs them
    /// from a folder only known when it runs when `moves` (`tar -C`).
    Commands {
        shell: Shell,
        commands: Vec<Arg>,
        moves: bool,
    },
    /// It runs `code`, given inline, in `language`.
    Inline(Language, Code),
    /// It runs a script it downloads.
    Downloaded,
    /// It runs a script only known when it runs: a variable, a substitution,
    /// a process substitution, which is a download when what it runs
    /// downloads (`python3 <(curl …)`).
    Unread(Arg),
    /// It runs commands the grammar cannot read, said in the reason.
    Opaque(&'static str),
    /// It is read as the inner launch says, as far as it can be. The line is
    /// unknown for the reason: what is read is not all it says (fish syntax the
    /// guard cannot spell as POSIX).
    Unsure(&'static str, Box<Launch>),
    /// The line reads two ways and each is judged, so the riskier one
    /// counts.
    Either(Box<Launch>, Box<Launch>),
    /// It does what the inner launch says, with the `time` of the script it
    /// runs the program and not the shell's word. This is the second reading of
    /// a script handed to a `sh`, which may be dash (see `both_readings`, in
    /// `add/scripts.rs`).
    Plain(Box<Launch>),
    /// It does what the inner launch says, started in the folder its own option names.
    ///
    /// Examples are `env -C DIR`, `pnpm --dir DIR` and `start /d DIR`. What
    /// it runs has its relative paths judged from there, and the rest of the
    /// line from where it was. The folder is read as a path of the shell
    /// given, or of the line's own shell when none is. `wsl --cd` names a
    /// folder of its Linux shell.
    In(Arg, Option<Shell>, Box<Launch>),
}

pub(crate) fn add(split: &mut Split, unit: Unit, depth: usize) {
    let outer = split.options.scope_hidden(false);
    // What a wrapper in front of the program sets is the program's only,
    // and so is the folder it starts the program in.
    let options = split.program_env.node_options.len();
    let paths = split.program_env.python_path.len();
    let zip = split.program_env.zip_env.clone();
    let variables = split.program_env.argument_variables.len();
    let environment = split.program_env.own_environments;
    let folders = split.locations.folders_mark();
    add_unit(split, unit, depth);
    split.leave_folders(folders);
    split.program_env.node_options.truncate(options);
    split.program_env.python_path.truncate(paths);
    split.program_env.zip_env = zip;
    split.program_env.truncate_argument_variables(variables);
    split.restore_carried();
    split.program_env.own_environments = environment;
    split.options.unscope_hidden(outer);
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
/// - a program only known when it runs.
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

/// Add `units`, the readings of one command (cmd's `echo\x.exe` may run `echo`
/// or the file). Each is judged, so the riskier one counts. Each of two or more
/// may be the one that does not run, so each is read as a branch. So a `cd`
/// among them may not have moved the line (`cd.\a\b.bat` moves it or runs the
/// file).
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
    if !rest.iter().all(|_| split.work.fork(MAX_FORKS)) {
        first.depth = depth;
        split.problem(
            Rule::Unreadable,
            "reads in too many ways to judge each",
            Some(first.program.text()),
        );
        split.push(first);
        return;
    }
    split.depth.branches += 1;
    add(split, first, depth);
    for unit in rest {
        add(split, unit, depth);
    }
    split.depth.branches -= 1;
}

/// Add `unit`, and each of `others` as another reading of it: the same
/// command with its words read as zsh reads them with `extendedglob` on.
/// Each is judged, so the riskier counts; each is a fork, as
/// [`Launch::Either`] makes, so a line past [`MAX_FORKS`] of them is
/// unreadable.
pub(crate) fn add_either(split: &mut Split, unit: Unit, others: Vec<Unit>, depth: usize) {
    let program = unit.program.text().to_string();
    add(split, unit, depth);
    for other in others {
        if !split.work.fork(MAX_FORKS) {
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
